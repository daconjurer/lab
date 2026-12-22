//! The gateway's clock under simulation: in step with the simulator's, read once from its control port.

use std::time::{Duration, SystemTime};

use lab_clock::Clock;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// How long the simulator may take to reply, in real time.
const TIMEOUT: Duration = Duration::from_secs(5);

/// A clock in step with that of the simulator whose control port is at `addr`, as `host:port`.
pub async fn anchored_to(addr: &str) -> Result<Clock, String> {
    let (timestamp, speed) = Clock::real()
        .timeout(TIMEOUT, read_time(addr))
        .await
        .map_err(|_| format!("no reply within {TIMEOUT:?}"))??;
    Clock::anchored(timestamp, speed)
}

/// Asks the control port for the `time`: the simulator's timestamp and its speed.
async fn read_time(addr: &str) -> Result<(SystemTime, f64), String> {
    let read = async {
        let mut stream = BufReader::new(TcpStream::connect(addr).await?);
        stream.write_all(b"time\n").await?;
        let mut reply = String::new();
        // `ok 2` and its two lines, or one line with an error.
        for _ in 0..3 {
            stream.read_line(&mut reply).await?;
            if !reply.starts_with("ok") {
                break;
            }
        }
        Ok::<_, std::io::Error>(reply)
    };
    let reply = read.await.map_err(|e| e.to_string())?;
    parse_time(&reply).ok_or_else(|| format!("unexpected reply to time: {:?}", reply.trim_end()))
}

/// The timestamp and the speed in a reply to `time`, or `None` if it is anything else.
fn parse_time(reply: &str) -> Option<(SystemTime, f64)> {
    let mut lines = reply.lines();
    if lines.next()? != "ok 2" {
        return None;
    }
    let seconds = lines.next()?.strip_prefix("timestamp ")?.parse().ok()?;
    let speed = lines.next()?.strip_prefix("speed ")?.parse().ok()?;
    let since_epoch = Duration::try_from_secs_f64(seconds).ok()?;
    Some((SystemTime::UNIX_EPOCH.checked_add(since_epoch)?, speed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_reply_to_time_is_read() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1500);
        assert_eq!(
            parse_time("ok 2\ntimestamp 1.500\nspeed 20\n"),
            Some((at, 20.0))
        );
        for reply in [
            "",
            "error unknown command\n",
            "ok 2\n",
            "ok 2\ntimestamp 1.500\n",
            "ok 2\ntimestamp -1\nspeed 20\n",
            "ok 2\ntimestamp 1e300\nspeed 20\n",
            "ok 2\nspeed 20\ntimestamp 1.500\n",
        ] {
            assert_eq!(parse_time(reply), None, "{reply:?}");
        }
    }
}
