//! The gateway's clock under simulation: in step with the simulator's, read once from its control port.

use std::time::Duration;

use lab_clock::Clock;
use labsim::control::{self, Time};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// How long the simulator may take to reply, in real time.
const TIMEOUT: Duration = Duration::from_secs(5);

/// A clock in step with that of the simulator whose control port is at `addr`, as `host:port`.
pub async fn anchored_to(addr: &str) -> Result<Clock, String> {
    let reply = Clock::real()
        .timeout(TIMEOUT, ask_time(addr))
        .await
        .map_err(|_| format!("no reply within {TIMEOUT:?}"))??;
    control::parse::<Time>(&reply)?.clock()
}

/// Asks the control port for the `time` and returns its reply line.
async fn ask_time(addr: &str) -> Result<String, String> {
    let ask = async {
        let mut stream = BufReader::new(TcpStream::connect(addr).await?);
        stream.write_all(b"time\n").await?;
        let mut reply = String::new();
        stream.read_line(&mut reply).await?;
        Ok::<_, std::io::Error>(reply)
    };
    ask.await.map_err(|e| e.to_string())
}
