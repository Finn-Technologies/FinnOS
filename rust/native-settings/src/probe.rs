//! Run short device helpers off the UI thread. Drain output while the
//! helper is running so a full pipe cannot stall a large device list.
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    fs::{fcntl_getfl, fcntl_setfl, OFlags},
};
use std::{
    io::{self, Read, Write},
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
    capture(command, input, &[], timeout)
}

/// Pass a bounded intermediate image to another decoder without a
/// temporary pathname or an unbounded blocking write to its stdin.
#[cfg(feature = "sdk-preferences")]
pub fn bytes_with_data(
    command: &mut Command,
    data: &[u8],
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    if data.len() > OUTPUT_LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    capture(command, Stdio::piped(), data, timeout)
}

fn capture(
    command: &mut Command,
    input: Stdio,
    data: &[u8],
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    // nmcli converts profile names to the locale's codeset. With plain
    // C, even its terse output loses non-ASCII characters as '?'.
    let locale = match command.get_program().to_str() {
        Some("nmcli" | "finn-vpn") => "C.UTF-8",
        _ => "C",
    };
    let mut child = command
        .env("LC_ALL", locale)
        .env("NO_COLOR", "1")
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = collect(&mut child, Instant::now() + timeout, data);
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn collect(child: &mut Child, deadline: Instant, mut input: &[u8]) -> io::Result<Vec<u8>> {
    let mut pipe = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Missing output pipe"))?;
    fcntl_setfl(&pipe, fcntl_getfl(&pipe)? | OFlags::NONBLOCK)?;
    let mut writer = child.stdin.take();
    if let Some(w) = &writer {
        fcntl_setfl(w, fcntl_getfl(w)? | OFlags::NONBLOCK)?;
    }
    let mut data = Vec::new();
    let mut chunk = [0; 8192];
    let mut exit_delay = Duration::from_micros(250);
    while Instant::now() < deadline {
        let before = input.len();
        if let Some(w) = &mut writer {
            if !input.is_empty() {
                match w.write(input) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => input = &input[n..],
                    // Read the exit status even if a missing decoder
                    // closes stdin before we can finish writing.
                    Err(e) if e.kind() == io::ErrorKind::BrokenPipe => writer = None,
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                        ) => {}
                    Err(e) => return Err(e),
                }
            }
            if input.is_empty() {
                writer = None;
            }
        }
        let output = match pipe.read(&mut chunk) {
            Ok(0) => {
                if let Some(status) = child.try_wait()? {
                    // Some posix_spawn implementations report an exec
                    // failure in the child instead of returning ENOENT.
                    if status.code() == Some(127) {
                        return Err(io::ErrorKind::NotFound.into());
                    }
                    if !status.success() || !input.is_empty() {
                        return Err(io::Error::other("Device helper failed"));
                    }
                    return Ok(data);
                }
                // An open stdin may still need to drain. Never wait on
                // stdout again after EOF, as it stays readable.
                None
            }
            Ok(n) => {
                if data.len() + n > OUTPUT_LIMIT {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                data.extend_from_slice(&chunk[..n]);
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                Some(PollFd::new(&pipe, PollFlags::IN))
            }
            Err(e) => return Err(e),
        };
        if before != input.len() {
            continue;
        }

        // A decoder can wait for the rest of its input before writing
        // its first bytes. Wake on either pipe and keep the same deadline
        // even when a signal interrupts the wait.
        let send = writer.as_ref().map(|w| PollFd::new(w, PollFlags::OUT));
        let left = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec::try_from(left).map_err(|_| io::ErrorKind::InvalidInput)?;
        let ready = match (output, send) {
            (Some(r), Some(w)) => poll(&mut [r, w], Some(&timeout)),
            (Some(fd), None) | (None, Some(fd)) => poll(&mut [fd], Some(&timeout)),
            (None, None) => {
                // The exit status often follows EOF by a fraction of a
                // millisecond. Back off if the helper keeps running.
                std::thread::sleep(left.min(exit_delay));
                exit_delay = (exit_delay * 4).min(Duration::from_millis(10));
                continue;
            }
        };
        match ready {
            Ok(0) => break,
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn reports_missing_helpers_even_when_spawn_returns_a_child() {
        let timeout = Duration::from_secs(3);
        let missing = bytes(&mut Command::new("/proc/self/absent-tool"), timeout);
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        let child = bytes(Command::new("sh").args(["-c", "exit 127"]), timeout);
        assert_eq!(child.unwrap_err().kind(), io::ErrorKind::NotFound);
        let failed = bytes(Command::new("sh").args(["-c", "exit 1"]), timeout);
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::Other);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn pipes_large_input_and_output_together_and_bounds_a_stalled_reader() {
        let data = vec![0x7b; OUTPUT_LIMIT];
        let timeout = Duration::from_secs(6);
        let output = bytes_with_data(&mut Command::new("cat"), &data, timeout).unwrap();
        assert!(output == data);
        let missing = bytes_with_data(Command::new("sh").args(["-c", "exit 127"]), &data, timeout);
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        let partial = bytes_with_data(&mut Command::new("true"), &data, timeout);
        assert!(partial.is_err());
        let stalled = bytes_with_data(
            Command::new("sleep").arg("10"),
            &data,
            Duration::from_millis(40),
        );
        assert_eq!(stalled.unwrap_err().kind(), io::ErrorKind::TimedOut);
        let long = bytes_with_data(
            &mut Command::new("cat"),
            &vec![0; OUTPUT_LIMIT + 1],
            timeout,
        );
        assert_eq!(long.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }
    #[test]
    fn a_closed_output_pipe_does_not_stand_in_for_the_exit_status() {
        let result = bytes(
            Command::new("sh").args(["-c", "printf answer; exec 1>&-; sleep .05; exit 9"]),
            Duration::from_secs(3),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Other);
        let stalled = bytes(
            Command::new("sh").args(["-c", "exec 1>&-; exec sleep 5"]),
            Duration::from_millis(100),
        );
        assert_eq!(stalled.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn a_helper_can_fill_its_output_before_consuming_the_input() {
        let input = vec![0x43; OUTPUT_LIMIT / 2];
        let result = bytes_with_data(
            Command::new("sh").args(["-c", "head -c 524288 /dev/zero; cat"]),
            &input,
            Duration::from_secs(6),
        )
        .unwrap();
        assert_eq!(result.len(), OUTPUT_LIMIT);
        assert!(result[..input.len()].iter().all(|&byte| byte == 0));
        assert_eq!(&result[input.len()..], input.as_slice());
        // No output until the helper has read the entire pipe.
        let count =
            bytes_with_data(Command::new("wc").arg("-c"), &input, Duration::from_secs(6)).unwrap();
        assert_eq!(std::str::from_utf8(&count).unwrap().trim(), "524288");
        // stdout may close before the reader starts consuming data.
        let silent = bytes_with_data(
            Command::new("sh").args(["-c", "exec 1>&-; sleep .05; exec cat >/dev/null"]),
            &input,
            Duration::from_secs(6),
        )
        .unwrap();
        assert!(silent.is_empty());
    }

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
