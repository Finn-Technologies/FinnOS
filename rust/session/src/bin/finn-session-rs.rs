use finn_session_client::broker::{run, BrokerConfig};
use std::{
    env, io,
    sync::atomic::{AtomicBool, Ordering},
};

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_sig: libc::c_int) {
    SHUTDOWN.store(true, Ordering::Relaxed);
}

fn install_signal_handlers() -> io::Result<()> {
    for sig in [libc::SIGTERM, libc::SIGINT] {
        let mut sa: libc::sigaction = unsafe { std::mem::zeroed() };
        sa.sa_sigaction = handle_signal as *const () as usize;
        sa.sa_flags = 0;
        unsafe { libc::sigemptyset(&mut sa.sa_mask) };
        if unsafe { libc::sigaction(sig, &sa, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(config) = BrokerConfig::from_env_and_args(&args)? else {
        return Ok(());
    };
    if finn_session_client::broker::current_euid() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "run as the signed-in user",
        ));
    }
    install_signal_handlers()?;
    run(&config, &SHUTDOWN)
}
