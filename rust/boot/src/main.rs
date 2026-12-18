use finn_boot::{select, Entry};
use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let usage = || {
        io::Error::other("usage: finn-boot-inspect ESP [LoaderEntryDefault [LoaderEntryOneShot]]")
    };
    let root = PathBuf::from(args.next().ok_or_else(usage)?);
    let default = args.next();
    let once = args.next();
    if args.next().is_some() {
        return Err(usage());
    }
    let loader = match fs::read_to_string(root.join("loader/loader.conf")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        r => r?,
    };
    let mut entries = Vec::new();
    for (folder, extension) in [("loader/entries", "conf"), ("EFI/Linux", "efi")] {
        let files = match fs::read_dir(root.join(folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            r => r?,
        };
        for file in files {
            let file = file?;
            let path = file.path();
            if !file.file_type()?.is_file()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
            {
                continue;
            }
            let id = file
                .file_name()
                .into_string()
                .map_err(|_| io::Error::other("invalid entry filename"))?;
            let entry = if extension == "conf" {
                Entry::parse(&id, &fs::read_to_string(&path)?)
            } else {
                Entry::uki(&id, &format!("/{folder}/{id}"), &fs::read(&path)?)
            };
            match entry {
                Some(e) => entries.push(e),
                None => eprintln!("Ignoring malformed or unsupported entry {id:?}"),
            }
        }
    }
    let chosen = select(&mut entries, &loader, default.as_deref(), once.as_deref())
        .ok_or_else(|| io::Error::other("no recognized entries"))?
        .id
        .clone();
    for e in entries {
        println!(
            "{} {:?} {:?} {:?}",
            if e.id == chosen { "*" } else { " " },
            e.system(),
            e.id,
            e.title
        )
    }
    Ok(())
}
