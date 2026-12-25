//! Run short device helpers off the UI thread. Drain output while the
//! helper is running so a full pipe cannot stall a large device list.
use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
use std::{
    io::{self, Read},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: usize = 1024 * 1024;

pub fn run(
    program: &str,
    args: &[&str],
    unavailable: &'static str,
) -> Result<String, &'static str> {
    execute(Command::new(program).args(args), Duration::from_secs(3)).map_err(|e| match e.kind() {
        io::ErrorKind::TimedOut => "Device query timed out",
        io::ErrorKind::InvalidData => "Invalid device response",
        _ => unavailable,
    })
}

fn execute(command: &mut Command, timeout: Duration) -> io::Result<String> {
    let data = bytes(command, timeout)?;
    String::from_utf8(data).map_err(|_| io::ErrorKind::InvalidData.into())
}

pub fn bytes(command: &mut Command, timeout: Duration) -> io::Result<Vec<u8>> {
    bytes_with_input(command, Stdio::null(), timeout)
}

pub fn bytes_with_input(
    command: &mut Command,
    input: Stdio,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    let mut child = command
        .env("LC_ALL", "C")
        .env("NO_COLOR", "1")
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = collect(&mut child, Instant::now() + timeout);
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn collect(child: &mut Child, deadline: Instant) -> io::Result<Vec<u8>> {
    let mut pipe = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Missing output pipe"))?;
    fcntl_setfl(&pipe, fcntl_getfl(&pipe)? | OFlags::NONBLOCK)?;
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    while Instant::now() < deadline {
        match pipe.read(&mut chunk) {
            Ok(0) => {
                if let Some(status) = child.try_wait()? {
                    if !status.success() {
                        return Err(io::Error::other("Device helper failed"));
                    }
                    return Ok(data);
                }
            }
            Ok(n) => {
                if data.len() + n > OUTPUT_LIMIT {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                data.extend_from_slice(&chunk[..n]);
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(io::ErrorKind::TimedOut.into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn drains_large_output_and_rejects_timeouts_overflow_and_invalid_data() {
        let output = run("head", &["-c", "131072", "/dev/zero"], "head unavailable").unwrap();
        assert_eq!(output.len(), 131072);
        assert_eq!(
            run("head", &["-c", "1048577", "/dev/zero"], "missing"),
            Err("Invalid device response")
        );
        assert_eq!(
            run("printf", &["\\377"], "missing"),
            Err("Invalid device response")
        );
        assert_eq!(run("false", &[], "missing"), Err("missing"));
        let timed = execute(Command::new("sleep").arg("10"), Duration::from_millis(25));
        assert_eq!(timed.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
