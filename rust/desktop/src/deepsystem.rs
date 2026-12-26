//! Compatibility for development registries using `finn-desktop-rs deepsystem`.
//! Replace this process before it presents a second, legacy conversation.
use std::{env, os::unix::process::CommandExt, process::Command};

pub fn page() -> gtk::Box {
    let error = match env::current_exe() {
        Ok(exe) => Command::new(exe.with_file_name("finn-deepsystem"))
            .args(env::args_os().skip(2))
            .exec(),
        Err(error) => error,
    };
    eprintln!("Cannot start the native DeepSystem client: {error}");
    std::process::exit(1)
}
