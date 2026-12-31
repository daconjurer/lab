//! The cell's telemetry as its two readers get it: a recording read back from its file, and the live view's client.
//! The recordings' tests pause tokio's time, which the clock runs on, so every time in a file is exact.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use lab_capabilities::CapabilityState;
use lab_capabilities::heating::v1::HeatingState;
use lab_capabilities::stirring::v1::StirringState;
use lab_clock::Clock;
use lab_gateway::cell::{Availability, DeviceHandle, DeviceState};
use lab_gateway::telemetry::Telemetry;
use lab_quantities::{RotationalSpeed, Temperature};
use prost::Message;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

/// Two numbers, as the heating and stirring messages hold them: the target, then the measured value.
#[derive(Clone, PartialEq, Message)]
struct Pair {
    #[prost(double, tag = "1")]
    target: f64,
    #[prost(double, tag = "2")]
    measured: f64,
}

#[derive(Clone, PartialEq, Message)]
struct Number {
    #[prost(int32, tag = "1")]
    value: i32,
}

/// An empty directory of the test `name`'s own.
fn directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "lab-gateway-telemetry-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("the temporary directory is writable");
    path
}

/// A clock 20 times faster than real time that starts at a whole second, 1000 s after 1970.
fn clock() -> Clock {
    Clock::anchored(UNIX_EPOCH + Duration::from_secs(1000), 20.0).expect("the speed is valid")
}

/// The device `rct-1` in `state`, and the channel its actor would publish on.
fn device(state: DeviceState) -> (watch::Sender<DeviceState>, DeviceHandle) {
    let (publisher, states) = watch::channel(state);
    let id = "rct-1".parse().expect("a valid ID");
    let handle = DeviceHandle::new(id, "ika_rct_digital", Vec::new(), states);
    (publisher, handle)
}

/// Heating at `celsius` towards 80 °C and stirring at 399 rpm towards 400 rpm, read at `at`.
fn available(at: SystemTime, celsius: u16) -> DeviceState {
    DeviceState {
        at,
        availability: Availability::Available,
        states: vec![
            CapabilityState::Heating(HeatingState {
                target: Temperature::from_whole_celsius(80),
                temperature: Temperature::from_whole_celsius(celsius),
            }),
            CapabilityState::Stirring(StirringState {
                target: RotationalSpeed::from_whole_rpm(400),
                speed: RotationalSpeed::from_whole_rpm(399),
            }),
        ],
    }
}

/// The messages of `topic` in `file`, in order: each one's time in seconds, and its content.
fn messages<M: Message + Default>(file: &[u8], topic: &str) -> Vec<(u64, M)> {
    mcap::MessageStream::new(file)
        .expect("the file is MCAP")
        .map(|message| message.expect("the message reads"))
        .filter(|message| message.channel.topic == topic)
        .map(|message| {
            let content = M::decode(&*message.data).expect("the message is protobuf");
            (Duration::from_nanos(message.log_time).as_secs(), content)
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_recording_has_each_reading_once_and_a_lost_device_when_it_was_lost() {
    let clock = clock();
    let directory = directory("outage");
    let mut telemetry = Telemetry::start(
        &"demo".parse().expect("a valid ID"),
        clock,
        None,
        Some(&directory),
    )
    .await
    .expect("the recording starts");
    let path = telemetry.recording().expect("a recording").to_owned();
    assert_eq!(path, directory.join("demo-1000.mcap"));
    let (publisher, handle) = device(available(clock.timestamp(), 60));
    telemetry.follow(&handle);
    let later = async |seconds| clock.sleep(Duration::from_secs(seconds)).await;

    later(1).await;
    publisher.send_replace(available(clock.timestamp(), 61));
    // The actor keeps the last readings, and their time, while it recovers the device.
    later(4).await;
    publisher.send_modify(|state| state.availability = Availability::Recovering);
    later(5).await;
    publisher.send_replace(DeviceState {
        at: clock.timestamp(),
        availability: Availability::Unavailable,
        states: Vec::new(),
    });
    later(10).await;
    publisher.send_replace(available(clock.timestamp(), 55));
    later(1).await;
    telemetry.stop().await.expect("the recording is completed");

    let file = std::fs::read(path).expect("the recording is there");
    let pair = |target, measured| Pair { target, measured };
    let heating: Vec<(u64, Pair)> = messages(&file, "/demo/rct-1/heating");
    // Published at 0, 1 and 20 s; a timer may run a millisecond late, never early.
    let round = |celsius: f64| (celsius * 1e9).round() / 1e9;
    let heating: Vec<_> = heating
        .into_iter()
        .map(|(at, p)| (at, pair(round(p.target), round(p.measured))))
        .collect();
    assert_eq!(
        heating,
        [
            (1000, pair(80.0, 60.0)),
            (1001, pair(80.0, 61.0)),
            (1020, pair(80.0, 55.0))
        ]
    );
    let stirring: Vec<(u64, Pair)> = messages(&file, "/demo/rct-1/stirring");
    assert_eq!(stirring.len(), 3);
    assert_eq!(round(stirring[0].1.target), 400.0);
    assert_eq!(round(stirring[0].1.measured), 399.0);
    let availability: Vec<(u64, Number)> = messages(&file, "/demo/rct-1/availability");
    let availability: Vec<_> = availability.iter().map(|(at, n)| (*at, n.value)).collect();
    assert_eq!(
        availability,
        [(1000, 0), (1001, 0), (1005, 1), (1010, 2), (1020, 0)]
    );

    let summary = mcap::Summary::read(&file).expect("the recording is complete");
    let index = &summary.expect("a summary").metadata_indexes[0];
    let metadata = mcap::read::metadata(&file, index).expect("the metadata reads");
    assert_eq!(metadata.name, "cell");
    assert_eq!(metadata.metadata["id"], "demo");
}

#[tokio::test(start_paused = true)]
async fn a_gateway_killed_outright_leaves_all_but_the_last_minute() {
    let clock = clock();
    let directory = directory("killed");
    let mut telemetry = Telemetry::start(
        &"demo".parse().expect("a valid ID"),
        clock,
        None,
        Some(&directory),
    )
    .await
    .expect("the recording starts");
    let (_publisher, handle) = device(available(clock.timestamp(), 60));
    telemetry.follow(&handle);
    clock.sleep(Duration::from_secs(61)).await;

    // The file as it is on disk, never closed.
    let path = telemetry.recording().expect("a recording");
    let file = std::fs::read(path).expect("the recording is there");
    let options = mcap::read::Options::IgnoreEndMagic;
    let first = mcap::MessageStream::new_with_options(&file, options.into())
        .expect("the file is MCAP")
        .next()
        .expect("a message is written")
        .expect("the message reads");
    assert_eq!(first.channel.topic, "/demo/rct-1/heating");
}

#[tokio::test(start_paused = true)]
async fn an_existing_recording_is_not_overwritten() {
    let directory = directory("existing");
    let path = directory.join("demo-1000.mcap");
    std::fs::write(&path, "an earlier run").expect("the directory is writable");
    let started = Telemetry::start(
        &"demo".parse().expect("a valid ID"),
        clock(),
        None,
        Some(&directory),
    )
    .await;
    let error = started.err().expect("the recording is refused");
    assert!(error.contains("demo-1000.mcap"), "{error}");
    assert_eq!(read(&path), "an earlier run");
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the file reads")
}

#[tokio::test]
async fn the_live_view_offers_the_device_s_topics_and_the_cell_s_time() {
    let clock = clock();
    let any_port = "127.0.0.1:0".parse().expect("an address");
    let mut telemetry = Telemetry::start(
        &"demo".parse().expect("a valid ID"),
        clock,
        Some(any_port),
        None,
    )
    .await
    .expect("the live view starts");
    let (_publisher, handle) = device(available(clock.timestamp(), 60));
    telemetry.follow(&handle);

    let port = telemetry.live_port().expect("a live view");
    let mut request = format!("ws://127.0.0.1:{port}")
        .into_client_request()
        .expect("a valid address");
    request.headers_mut().insert(
        "sec-websocket-protocol",
        HeaderValue::from_static("foxglove.sdk.v1"),
    );
    let (mut viewer, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("the viewer connects");
    // The server tells a new viewer what it is, then its topics, as JSON.
    let mut seen = String::new();
    let topics = ["heating", "stirring", "availability"].map(|t| format!("/demo/rct-1/{t}"));
    let offered = async {
        while !topics.iter().all(|topic| seen.contains(topic)) {
            let message = viewer.next().await.expect("the view stays open");
            if let Ok(text) = message.expect("the message reads").to_text() {
                seen.push_str(text);
            }
        }
    };
    let in_time = Clock::real()
        .timeout(Duration::from_secs(10), offered)
        .await;
    assert!(in_time.is_ok(), "{seen}");
    assert!(seen.contains("lab-gateway: demo"), "{seen}");
    assert!(seen.contains("\"time\""), "{seen}");
    telemetry.stop().await.expect("the live view stops");
}
