//! Read-only desktop compatibility status. No executable, prefix or
//! user-controlled diagnostic string crosses the SDK boundary here.
use std::{
    env,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::{Duration, Instant},
};

/// Absent flags are unknown, including when the broker predates a field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub flatpak: Option<bool>,
    pub wine: Option<bool>,
    pub runner: Option<bool>,
    pub prefix_ready: Option<bool>,
    pub android: Option<bool>,
    pub appimage_fuse: Option<bool>,
    pub xwayland: Option<bool>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid compatibility status")
}

fn parse(line: &str) -> io::Result<Status> {
    let fields = line.strip_prefix("OK ").ok_or_else(invalid)?;
    if fields.chars().any(char::is_control) {
        return Err(invalid());
    }
    let mut status = Status::default();
    for pair in fields.split('|') {
        let (key, value) = pair.split_once('=').ok_or_else(invalid)?;
        let flag = match key {
            "flatpak" => &mut status.flatpak,
            "wine" => &mut status.wine,
            "finn_win" => &mut status.runner,
            "prefix_ready" => &mut status.prefix_ready,
            "android" => &mut status.android,
            "appimage_fuse" => &mut status.appimage_fuse,
            "xwayland" => &mut status.xwayland,
            _ => continue,
        };
        if flag.is_some() {
            return Err(invalid());
        }
        *flag = Some(match value {
            "1" => true,
            "0" => false,
            _ => return Err(invalid()),
        });
    }
    if status == Status::default() {
        return Err(invalid());
    }
    Ok(status)
}

fn request(mut socket: UnixStream, timeout: Duration) -> io::Result<Status> {
    let deadline = Instant::now() + timeout;
    socket.set_write_timeout(Some(timeout))?;
    socket.write_all(b"COMPAT.STATUS\n")?;
    let mut buffer = [0u8; 4096];
    let mut line = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        socket.set_read_timeout(Some(left))?;
        let n = socket.read(&mut buffer)?;
        if n == 0 || line.len() + n > 65536 {
            return Err(invalid());
        }
        line.extend_from_slice(&buffer[..n]);
        if buffer[..n].contains(&b'\n') {
            if line.pop() != Some(b'\n') {
                return Err(invalid());
            }
            return parse(std::str::from_utf8(&line).map_err(|_| invalid())?);
        }
    }
}

/// Query the current user's session on a worker thread. A missing or
/// unsupported broker does not establish whether any runtime is installed.
pub fn status() -> io::Result<Status> {
    let absolute = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let path = match env::var_os("FINN_SESSION_SOCK").filter(|s| !s.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => absolute("XDG_RUNTIME_DIR")
            .ok_or(io::ErrorKind::NotFound)?
            .join(env!("kSessionDirectory"))
            .join(env!("kSessionSocket")),
    };
    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    request(UnixStream::connect(path)?, Duration::from_secs(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn exchange(reply: &'static [u8]) -> io::Result<Status> {
        let (client, mut peer) = UnixStream::pair().unwrap();
        let join = std::thread::spawn(move || {
            let mut request = [0u8; 14];
            peer.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"COMPAT.STATUS\n");
            for chunk in reply.chunks(3) {
                peer.write_all(chunk).unwrap();
            }
        });
        let result = request(client, Duration::from_secs(2));
        join.join().unwrap();
        result
    }

    #[test]
    fn reads_only_status_flags_and_distinguishes_prefix_from_engine() {
        let status = exchange(b"OK arch=aarch64|wine=1|finn_win=0|prefix_ready=0|prefix=/home/x|android=1|appimage_fuse=0|xwayland=1|future=value=2\n").unwrap();
        assert_eq!(
            status,
            Status {
                wine: Some(true),
                runner: Some(false),
                prefix_ready: Some(false),
                flatpak: None,
                android: Some(true),
                appimage_fuse: Some(false),
                xwayland: Some(true)
            }
        );
    }

    #[test]
    fn missing_invalid_and_duplicate_flags_cannot_imply_readiness() {
        for bad in [
            "ERR unknown command\n",
            "OK arch=unknown\n",
            "OK android=1",
            "OK wine=1|wine=0\n",
            "OK prefix_ready=y\n",
            "OK android=1\r\n",
        ] {
            assert!(exchange(bad.as_bytes()).is_err());
        }
        let (client, mut peer) = UnixStream::pair().unwrap();
        let join = std::thread::spawn(move || {
            let mut request = [0u8; 14];
            peer.read_exact(&mut request).unwrap();
            let _ = peer.write_all(&vec![b'a'; 65537]);
        });
        assert!(request(client, Duration::from_secs(2)).is_err());
        join.join().unwrap();
        let (client, _peer) = UnixStream::pair().unwrap();
        assert!(request(client, Duration::from_millis(20)).is_err());
    }
}
