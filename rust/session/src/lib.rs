//! Registry snapshots and synchronous requests to the signed-in user's broker.
//! Call from a worker thread. Only the broker decides what can be executed.
use std::{
    env,
    io::{self, BufRead, BufReader, Error, ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

#[cfg(unix)]
pub mod broker;

pub const CATALOGUE: &str = env!("kCataloguePath");
pub const INSTALLED: &str = env!("kInstalledPath");
pub const ICON_DIR: &str = env!("kIconDir");
pub const STATE_DIR: &str = env!("kCompositorStateDir");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub installed: bool,
    pub name: String,
    pub icon: String,
    pub source: String,
    pub category: String,
    pub note: String,
}

/// Catalogue entries do not imply installation and cannot be launched directly.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub icon: &'a str,
    pub command: &'a str,
    pub note: &'a str,
    pub source: Option<&'a str>,
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, message.to_owned())
}

pub fn catalog(text: &str) -> io::Result<Vec<Entry<'_>>> {
    let mut ids = std::collections::HashSet::new();
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = line.split('|').map(str::trim).collect();
        if !(5..=6).contains(&fields.len()) || fields[0].is_empty() || !ids.insert(fields[0]) {
            return Err(invalid(&format!(
                "malformed or duplicate entry at line {}",
                index + 1
            )));
        }
        entries.push(Entry {
            id: fields[0],
            name: fields[1],
            icon: fields[2],
            command: fields[3],
            note: fields[4],
            source: fields.get(5).copied().filter(|s| !s.is_empty()),
        });
    }
    Ok(entries)
}

fn socket() -> io::Result<PathBuf> {
    let path = |key| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    if let Some(path) = path("FINN_SESSION_SOCK") {
        return Ok(path);
    }
    let dir = path("XDG_RUNTIME_DIR")
        .filter(|p| p.is_absolute())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::NotFound,
                "missing absolute XDG_RUNTIME_DIR or FINN_SESSION_SOCK",
            )
        })?;
    Ok(dir
        .join(env!("kSessionDirectory"))
        .join(env!("kSessionSocket")))
}

fn request(mut stream: UnixStream, command: &str) -> io::Result<BufReader<UnixStream>> {
    let timeout = Some(Duration::from_secs(10));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    stream.write_all(command.as_bytes())?;
    Ok(BufReader::new(stream))
}

fn line(reader: &mut impl BufRead) -> io::Result<String> {
    let mut data = String::new();
    reader.take(65536).read_line(&mut data)?;
    if data.pop() != Some('\n') {
        return Err(invalid("truncated or oversized session reply"));
    }
    if let Some(error) = data.strip_prefix("ERR ") {
        return Err(Error::other(error.to_owned()));
    }
    Ok(data)
}

fn snapshot(mut reader: impl BufRead) -> io::Result<Vec<App>> {
    let count = line(&mut reader)?
        .strip_prefix("OK count=")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n <= 4096)
        .ok_or_else(|| invalid("invalid APP.LIST header"))?;
    let mut apps = Vec::with_capacity(count);
    for _ in 0..count {
        let row = line(&mut reader)?;
        let columns: Vec<_> = row.split('|').collect();
        if columns.len() != 7 || columns[0].is_empty() || !matches!(columns[1], "0" | "1") {
            return Err(invalid("invalid APP.LIST entry"));
        }
        apps.push(App {
            id: columns[0].into(),
            installed: columns[1] == "1",
            name: columns[2].into(),
            icon: columns[3].into(),
            source: columns[4].into(),
            category: columns[5].into(),
            note: columns[6].into(),
        });
    }
    Ok(apps)
}

pub fn list() -> io::Result<Vec<App>> {
    snapshot(request(UnixStream::connect(socket()?)?, "APP.LIST\n")?)
}

fn launch_command(id: &str, arg: Option<&str>) -> io::Result<String> {
    let arg = arg.unwrap_or_default();
    if id.trim().is_empty() || id.chars().chain(arg.chars()).any(char::is_control) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "invalid launch id or argument",
        ));
    }
    let separator = if arg.is_empty() { "" } else { "\t" };
    Ok(format!("APP.LAUNCH {id}{separator}{arg}\n"))
}

pub fn launch(id: &str, arg: Option<&str>) -> io::Result<()> {
    let command = launch_command(id, arg)?;
    let mut reply = request(UnixStream::connect(socket()?)?, &command)?;
    match line(&mut reply)?.as_str() {
        "OK launched" => Ok(()),
        _ => Err(invalid("unexpected APP.LAUNCH reply")),
    }
}

/// Only the signed-in session broker can authorize power transitions.
pub fn power(action: &str) -> io::Result<()> {
    if !matches!(action, "suspend" | "poweroff" | "reboot") {
        return Err(invalid("unsupported power action"));
    }
    let mut reply = request(
        UnixStream::connect(socket()?)?,
        &format!("POWER.ACTION {action}\n"),
    )?;
    if line(&mut reply)? == "OK done" {
        Ok(())
    } else {
        Err(invalid("unexpected power response"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shipped_registry() {
        let entries = catalog(include_str!("../../../assets/apps.registry")).unwrap();
        assert!(entries
            .iter()
            .any(|e| e.id == "files" && e.icon == "files.svg"));
        assert!(catalog("x|a|b|c|d\nx|a|b|c|d").is_err());
    }
    #[test]
    fn socket_roundtrip() {
        let (client, mut broker) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut command = [0; 9];
            broker.read_exact(&mut command).unwrap();
            assert_eq!(&command, b"APP.LIST\n");
            broker
                .write_all(b"OK count=2\na|1|A|a.svg|native|System|\nb|0|B||flatpak||Detail\n")
                .unwrap();
        });
        let apps = snapshot(request(client, "APP.LIST\n").unwrap()).unwrap();
        server.join().unwrap();
        assert!(apps[0].installed && !apps[1].installed);
        assert_eq!(apps[1].note, "Detail");
    }
    #[test]
    fn reject_bad_frames() {
        for input in [
            "OK count=4097\n",
            "OK count=1\n",
            "OK count=0",
            "OK count=1\na|2|A||||\n",
            "ERR locked\n",
        ] {
            assert!(snapshot(input.as_bytes()).is_err());
        }
    }
    #[test]
    fn one_launch_per_request() {
        assert_eq!(
            launch_command("files", Some("A B")).unwrap(),
            "APP.LAUNCH files\tA B\n"
        );
        assert_eq!(launch_command("files", None).unwrap(), "APP.LAUNCH files\n");
        for bad in ["\nAPP.LIST", "\targ", "\r", "\0"] {
            assert!(launch_command(bad, None).is_err());
            assert!(launch_command("files", Some(bad)).is_err());
        }
    }
}
