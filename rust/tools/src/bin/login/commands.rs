//! Systemd runs ExecCondition as the unit's own user. Those two commands
//! must never bind a socket, reconcile a marker or write session state.
use super::*;
use std::process::ExitCode;

fn normal_boot(cmdline: &str) -> bool {
    !cmdline.split_ascii_whitespace().any(|arg| {
        matches!(
            arg,
            "single"
                | "rescue"
                | "emergency"
                | "systemd.unit=rescue.target"
                | "systemd.unit=emergency.target"
                | "finn.install"
                | "finn.recovery"
        ) || [
            "archisobasedir=",
            "archisolabel=",
            "archisodevice=",
            "finn.install=",
            "finn.recovery=",
        ]
        .iter()
        .any(|prefix| arg.starts_with(prefix))
    })
}

fn allowed(greeter: bool, complete: bool, installed: bool, signed_in: bool, cmdline: &str) -> bool {
    if greeter {
        complete && installed && !signed_in && normal_boot(cmdline)
    } else {
        !complete || signed_in
    }
}

fn condition(greeter: bool) -> io::Result<bool> {
    let complete = Path::new(env!("kSystemOobeCompletePath")).try_exists()?;
    let signed_in = marker()?.is_some();
    if !greeter {
        return Ok(allowed(false, complete, false, signed_in, ""));
    }
    let installed = Path::new(env!("kInstalledPath")).try_exists()?;
    let cmdline = fs::read_to_string("/proc/cmdline")?;
    Ok(allowed(true, complete, installed, signed_in, &cmdline))
}

#[derive(Debug, PartialEq)]
struct Provision<'a> {
    name: &'a str,
    linger: bool,
    restart: bool,
}

fn parse(args: &[String]) -> Option<Provision<'_>> {
    let (mut name, mut linger, mut restart) = (None, false, true);
    for arg in args {
        match arg.as_str() {
            "--linger" if !linger => linger = true,
            "--no-restart" if restart => restart = false,
            value if name.is_none() && is_valid_username(value) => name = Some(value),
            _ => return None,
        }
    }
    Some(Provision {
        name: name?,
        linger,
        restart,
    })
}

fn provision(options: Provision<'_>) -> io::Result<()> {
    let _guard = lock()?;
    if marker()?.is_some() {
        return Err(io::Error::other("session already marked"));
    }
    let local = list_accounts(&AccountPolicy::default(), "");
    let user = local
        .accounts
        .iter()
        .find(|a| local.error.is_empty() && a.username == options.name && supported(a))
        .ok_or_else(|| io::Error::other("enabled local account with a password required"))?;
    confirm(user)?;
    // --linger preserves the provisioning manager's existing setting. It
    // must not silently enable persistence for a non-lingering account.
    if !options.linger
        && !Command::new("/usr/bin/loginctl")
            .args(["disable-linger", options.name])
            .status()?
            .success()
    {
        return Err(io::Error::other("cannot disable provisioning linger"));
    }
    if !options.restart {
        // The setup process lives in the original shell's cgroup. Its caller
        // must be allowed to finish before systemd restarts that shell.
        if let Err(e) = publish(user, false, None) {
            cleanup()?;
            return Err(e);
        }
        return Ok(());
    }
    let result = launch_or_rollback(user, false, None);
    greeter(result.is_err());
    result
}

pub fn dispatch(args: &[String]) -> Option<ExitCode> {
    let op = args.first()?.as_str();
    let usage = ExitCode::from(2);
    match op {
        "--help" | "-h" | "help" if args.len() == 1 => {
            println!("Usage: finn-login-auth [--may-start-greeter | --may-start-session | --clear-lock-state | --login-user NAME [--linger] [--no-restart] | --logout | --socket TEST_PATH [--service NAME]]");
            return Some(ExitCode::SUCCESS);
        }
        "--may-start-greeter" | "--may-start-session" if args.len() == 1 => {
            return Some(if condition(op == "--may-start-greeter").unwrap_or(false) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
        "--unlock-directory" if args.len() == 1 => {
            return Some(if directory::unlock() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            });
        }
        "--socket" | "--service" => return None,
        "--logout" | "--clear-lock-state" if args.len() == 1 => (),
        "--login-user" => (),
        _ => return Some(usage),
    }
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("finn-login-auth: {op} requires root");
        return Some(ExitCode::from(77));
    }
    let result = match op {
        "--login-user" => match parse(&args[1..]) {
            Some(options) => provision(options),
            None => return Some(usage),
        },
        "--clear-lock-state" => clear_lock(),
        "--logout" => logout(None),
        _ => unreachable!(),
    };
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("finn-login-auth: {op}: {e}");
            ExitCode::FAILURE
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_and_signed_out_desktops_are_distinct() {
        for installed in [false, true] {
            for complete in [false, true] {
                for active in [false, true] {
                    assert_eq!(
                        allowed(true, complete, installed, active, "quiet"),
                        installed && complete && !active
                    );
                    assert_eq!(
                        allowed(false, complete, installed, active, "quiet"),
                        !complete || active
                    );
                }
            }
        }
    }

    #[test]
    fn installer_and_recovery_never_show_greeter() {
        for token in [
            "archisobasedir=iso",
            "archisolabel=usb",
            "archisodevice=/dev/sda",
            "finn.install",
            "finn.install=1",
            "finn.recovery",
            "finn.recovery=0",
            "single",
            "rescue",
            "emergency",
            "systemd.unit=rescue.target",
            "systemd.unit=emergency.target",
        ] {
            assert!(!allowed(
                true,
                true,
                true,
                false,
                &format!("quiet\t{token} rw")
            ));
        }
        assert!(normal_boot("root=/dev/rescue finn.recoverytest=1"));
    }

    #[test]
    fn provisioning_requires_one_unambiguous_name() {
        let valid = ["--linger".into(), "ada".into(), "--no-restart".into()];
        assert_eq!(
            parse(&valid),
            Some(Provision {
                name: "ada",
                linger: true,
                restart: false
            })
        );
        for bad in [
            "",
            "ada bob",
            "--linger",
            "--help ada",
            "ada --linger --linger",
            "ada --no-restart --no-restart",
            "../ada",
            "ada --other",
        ] {
            assert_eq!(
                parse(&bad.split_whitespace().map(String::from).collect::<Vec<_>>()),
                None
            );
        }
    }
}
