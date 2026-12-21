//! Route every target through the signed-in FinnOS broker, including APKs.
use std::env;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt, net::UnixStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

fn socket() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("FINN_SESSION_SOCK").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(dir).join("finn/session.sock"));
    }
    let uid = std::fs::metadata("/proc/self")?.uid();
    Ok(format!("/tmp/finn-session-{uid}.sock").into())
}

fn dispatch(target: &std::ffi::OsStr) -> io::Result<()> {
    let bytes = target.as_bytes();
    if bytes.is_empty() || bytes.iter().any(|&b| b.is_ascii_control() && b != b'\t') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid target"));
    }
    let mut stream = UnixStream::connect(socket()?)?;
    let timeout = Some(Duration::from_secs(10));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    stream.write_all(&[b"APP.OPEN ", bytes, b"\n"].concat())?;
    let mut reply = String::new();
    BufReader::new(stream).take(65536).read_line(&mut reply)?;
    match reply.as_str() {
        "OK opened\n" => Ok(()),
        _ if reply.starts_with("ERR ") => Err(io::Error::other(reply[4..].trim_end().to_owned())),
        _ => Err(io::Error::other("unexpected APP.OPEN reply")),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        println!("Usage: finn-open <file | url | desktop-id>");
        return ExitCode::from(if args.is_empty() { 2 } else { 0 });
    }
    for target in args {
        if let Err(err) = dispatch(&target) {
            eprintln!("finn-open: {err}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
