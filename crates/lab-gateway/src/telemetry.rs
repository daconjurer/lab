//! The cell's telemetry: each device's readings and availability, shown live in Foxglove and recorded to an MCAP file.
//!
//! Each device has one topic per capability and one for its availability, under the cell's ID, since a device's ID is
//! unique only within its cell: `/demo/rct-1/heating`, `/demo/rct-1/stirring` and `/demo/rct-1/availability`.
//! Units are in the field names, and each message's schema travels with the stream and in the file.
//!
//! Every time is the cell's clock's, so a simulated run is shown and recorded in its own time.
//! Readings carry the time they were taken; availability carries the time its state arrived here, since a recovering
//! device's state keeps the time of its last readings, which is before the device was lost.
//!
//! It only reads the devices' states: nothing can be sent to a device through a topic.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use foxglove::websocket::Capability;
use foxglove::{
    Channel, ChannelBuilder, Context, Encode, McapWriter, McapWriterHandle, ToUnixNanos,
    WebSocketServer, WebSocketServerHandle,
};
use lab_capabilities::CapabilityState;
use lab_capabilities::heating::v1::HeatingState;
use lab_capabilities::stirring::v1::StirringState;
use lab_clock::Clock;
use tokio::task::JoinSet;

use crate::cell::{self, CellId, DeviceHandle, DeviceState};

/// How often the recording is written out to its file, on the cell's clock: what a gateway that is killed outright can
/// lose of it.
const FLUSH: Duration = Duration::from_secs(60);

type Recording = McapWriterHandle<BufWriter<File>>;

/// A cell's live view and recording, either of which can be left out.
///
/// Dropping it closes the recording without reporting an error; [`stop`](Self::stop) reports it.
pub struct Telemetry {
    cell: CellId,
    clock: Clock,
    context: Arc<Context>,
    live: Option<Arc<WebSocketServerHandle>>,
    recording: Option<(PathBuf, Arc<Recording>)>,
    /// One task per device, and the one that writes the recording out.
    tasks: JoinSet<()>,
}

impl Telemetry {
    /// Starts the telemetry of the cell `cell`: a live view listening on `live`, and a new recording in the directory
    /// `recordings`, named after the cell and the time on `clock`; an existing file is never overwritten.
    ///
    /// The live view has no TLS and no authentication, so its address should not be reachable from outside the cell.
    pub async fn start(
        cell: &CellId,
        clock: Clock,
        live: Option<SocketAddr>,
        recordings: Option<&Path>,
    ) -> Result<Self, String> {
        // Its own context: the crate's default one is shared by the whole process.
        let context = Context::new();
        let live = match live {
            Some(address) => Some(Arc::new(
                WebSocketServer::new()
                    .name(format!("lab-gateway: {cell}"))
                    .context(&context)
                    // Viewers follow the cell's clock, not their own.
                    .capabilities([Capability::Time])
                    .bind(address.ip().to_string(), address.port())
                    .start()
                    .await
                    .map_err(|e| format!("the live view cannot listen on {address}: {e}"))?,
            )),
            None => None,
        };
        let recording = match recordings {
            Some(directory) => Some(record(cell, clock, &context, directory)?),
            None => None,
        };
        let mut tasks = JoinSet::new();
        if let Some((path, recording)) = &recording {
            tasks.spawn(write_out(path.clone(), Arc::clone(recording), clock));
        }
        Ok(Self {
            cell: cell.clone(),
            clock,
            context,
            live,
            recording,
            tasks,
        })
    }

    /// The live view's port, if there is one.
    pub fn live_port(&self) -> Option<u16> {
        self.live.as_ref().map(|live| live.port())
    }

    /// The recording's file, if there is one.
    pub fn recording(&self) -> Option<&Path> {
        self.recording.as_ref().map(|(path, _)| path.as_path())
    }

    /// Shows and records `device`'s states from now on, starting with its latest.
    pub fn follow(&mut self, device: &DeviceHandle) {
        let topics = Topics::new(&self.context, &format!("/{}/{}", self.cell, device.id()));
        let mut states = device.states();
        let (clock, live) = (self.clock, self.live.clone());
        self.tasks.spawn(async move {
            loop {
                let state = states.borrow_and_update().clone();
                let now = clock.timestamp();
                topics.log(&state, now);
                if let Some(live) = &live {
                    live.broadcast_time(now.to_unix_nanos());
                }
                // The actor is gone, and its last state is logged.
                if states.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    /// Stops following the devices, closes the recording, which completes its file, and stops the live view.
    pub async fn stop(mut self) -> Result<(), String> {
        // The tasks share both handles, so they go first.
        self.tasks.shutdown().await;
        let closed = match self.recording.take() {
            Some((path, recording)) => Arc::into_inner(recording)
                .ok_or("it is still in use".to_owned())
                .and_then(|recording| recording.close().map_err(|e| e.to_string()))
                .map(drop)
                .map_err(|e| format!("the recording {} is incomplete: {e}", path.display())),
            None => Ok(()),
        };
        if let Some(live) = self.live.take().and_then(Arc::into_inner) {
            // Dropping the shutdown handle disconnects the viewers at once.
            drop(live.stop());
        }
        closed
    }
}

/// Creates the recording's file in `directory`, with the cell's ID in its metadata.
fn record(
    cell: &CellId,
    clock: Clock,
    context: &Arc<Context>,
    directory: &Path,
) -> Result<(PathBuf, Arc<Recording>), String> {
    let since_epoch = clock.timestamp().duration_since(UNIX_EPOCH);
    let seconds = since_epoch
        .map_err(|_| "the cell's clock is before 1970")?
        .as_secs();
    let path = directory.join(format!("{cell}-{seconds}.mcap"));
    let failed = |e| format!("cannot record to {}: {e}", path.display());
    let recording = McapWriter::new()
        .context(context)
        .create_new_buffered_file(&path)
        .map_err(failed)?;
    let metadata = BTreeMap::from([("id".to_owned(), cell.to_string())]);
    recording.write_metadata("cell", metadata).map_err(failed)?;
    Ok((path, Arc::new(recording)))
}

/// Writes the recording out every [`FLUSH`], so that it survives the gateway being killed.
async fn write_out(path: PathBuf, recording: Arc<Recording>, clock: Clock) {
    loop {
        clock.sleep(FLUSH).await;
        if let Err(error) = recording.flush() {
            eprintln!("lab-gateway: cannot record to {}: {error}", path.display());
        }
    }
}

/// One device's topics; each is advertised with its first message, so a device shows only what it has.
struct Topics {
    heating: Channel<Heating>,
    stirring: Channel<Stirring>,
    availability: Channel<DeviceAvailability>,
}

impl Topics {
    fn new(context: &Arc<Context>, device: &str) -> Self {
        let topic = |name| ChannelBuilder::new(format!("{device}/{name}")).context(context);
        Self {
            heating: topic("heating").build(),
            stirring: topic("stirring").build(),
            availability: topic("availability").build(),
        }
    }

    /// Logs `state`, which arrived at `now`, each part on its own topic.
    fn log(&self, state: &DeviceState, now: std::time::SystemTime) {
        // A device that is not available has no new readings: a recovering one still shows its last.
        if state.availability == cell::Availability::Available {
            for reading in &state.states {
                match reading {
                    CapabilityState::Heating(heating) => {
                        self.heating.log_with_time(&heating.into(), state.at);
                    }
                    CapabilityState::Stirring(stirring) => {
                        self.stirring.log_with_time(&stirring.into(), state.at);
                    }
                }
            }
        }
        let availability = state.availability.into();
        self.availability
            .log_with_time(&DeviceAvailability { availability }, now);
    }
}

#[derive(Encode)]
struct Heating {
    target_c: f64,
    temperature_c: f64,
}

impl From<&HeatingState> for Heating {
    fn from(state: &HeatingState) -> Self {
        Self {
            target_c: state.target.as_celsius(),
            temperature_c: state.temperature.as_celsius(),
        }
    }
}

#[derive(Encode)]
struct Stirring {
    target_rpm: f64,
    speed_rpm: f64,
}

impl From<&StirringState> for Stirring {
    fn from(state: &StirringState) -> Self {
        Self {
            target_rpm: state.target.as_rpm(),
            speed_rpm: state.speed.as_rpm(),
        }
    }
}

#[derive(Encode)]
struct DeviceAvailability {
    availability: Availability,
}

/// [`cell::Availability`] as it is recorded: the numbers, in this order from 0, are what `foxglove/layout.json` matches.
#[derive(Clone, Copy, Encode)]
enum Availability {
    Available,
    Recovering,
    Unavailable,
}

impl From<cell::Availability> for Availability {
    fn from(availability: cell::Availability) -> Self {
        match availability {
            cell::Availability::Available => Self::Available,
            cell::Availability::Recovering => Self::Recovering,
            cell::Availability::Unavailable => Self::Unavailable,
        }
    }
}
