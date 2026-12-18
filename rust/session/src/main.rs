use finn_session_client::{catalog, launch, list, CATALOGUE};
use std::io;

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") if args.len() == 1 => {
            for app in list()? {
                println!(
                    "{}|{}|{}|{}|{}|{}|{}",
                    app.id,
                    u8::from(app.installed),
                    app.name,
                    app.icon,
                    app.source,
                    app.category,
                    app.note
                );
            }
        }
        Some("catalog") if args.len() <= 2 => {
            let text = std::fs::read_to_string(args.get(1).map_or(CATALOGUE, String::as_str))?;
            for entry in catalog(&text)? {
                println!("{}|{}|{}", entry.id, entry.name, entry.icon);
            }
        }
        Some("launch") if (2..=3).contains(&args.len()) => {
            launch(&args[1], args.get(2).map(String::as_str))?
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "usage: finn-session-client list | catalog [PATH] | launch ID [ARG]",
            ))
        }
    }
    Ok(())
}
