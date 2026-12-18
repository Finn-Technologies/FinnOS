//! Local user account inspection and safe argv plan CLI matching `tools/finn-accounts.cpp`.

use finn_system::accounts::{
    delete_argv, is_last_enabled_admin, is_valid_username, list_accounts, next_local_uid,
    useradd_argv, usermod_role_argv, AccountPolicy,
};
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let policy = AccountPolicy::default();
    let current = env::var("SUDO_USER")
        .or_else(|_| env::var("USER"))
        .unwrap_or_default();

    match args.first().map(String::as_str) {
        None | Some("list") => {
            let list = list_accounts(&policy, &current);
            if !list.error.is_empty() {
                eprintln!("finn-accounts: {}", list.error);
                return ExitCode::from(1);
            }
            if args.iter().any(|a| a == "--json") {
                println!("{}", serde_json::to_string_pretty(&list.accounts).unwrap());
                return ExitCode::SUCCESS;
            }
            println!("username\tfull_name\tuid\tgid\tadmin\tprimary\tenabled\thome\tshell");
            for a in &list.accounts {
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    a.username,
                    a.full_name,
                    a.uid,
                    a.gid,
                    if a.is_admin { 1 } else { 0 },
                    if a.is_primary { 1 } else { 0 },
                    if a.enabled_known {
                        if a.enabled { "1" } else { "0" }
                    } else {
                        "unknown"
                    },
                    a.home,
                    a.shell
                );
            }
            ExitCode::SUCCESS
        }
        Some("plan-create") => {
            let (Some(username), Some(full_name)) = (args.get(1), args.get(2)) else {
                eprintln!("Usage: finn-accounts plan-create <username> <full-name> [--admin]");
                return ExitCode::from(2);
            };
            if !is_valid_username(username) {
                eprintln!("finn-accounts: invalid username '{username}'");
                return ExitCode::from(1);
            }
            let list = list_accounts(&policy, &current);
            if list.accounts.iter().any(|a| a.username == *username) {
                eprintln!("finn-accounts: user '{username}' already exists");
                return ExitCode::from(1);
            }
            let Some(uid) = next_local_uid(&list, &policy) else {
                eprintln!("finn-accounts: no free local UID in range");
                return ExitCode::from(1);
            };
            let is_admin = args.iter().any(|a| a == "--admin");
            match useradd_argv(username, full_name, uid, is_admin, &policy) {
                Ok(argv) => {
                    println!("{}", argv.join(" "));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("finn-accounts: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("plan-role") => {
            let (Some(username), Some(role)) = (args.get(1), args.get(2)) else {
                eprintln!("Usage: finn-accounts plan-role <username> <admin|standard>");
                return ExitCode::from(2);
            };
            let admin = match role.as_str() {
                "admin" => true,
                "standard" => false,
                _ => {
                    eprintln!("finn-accounts: role must be 'admin' or 'standard'");
                    return ExitCode::from(2);
                }
            };
            let list = list_accounts(&policy, &current);
            if !list.admin_known {
                eprintln!("finn-accounts: /etc/group unreadable; refusing role change");
                return ExitCode::from(78);
            }
            if !admin && is_last_enabled_admin(&list, username) {
                eprintln!("finn-accounts: refusing to demote the last enabled admin");
                return ExitCode::from(1);
            }
            match usermod_role_argv(username, admin, &policy) {
                Ok(argv) => {
                    println!("{}", argv.join(" "));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("finn-accounts: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("plan-delete") => {
            let Some(username) = args.get(1) else {
                eprintln!("Usage: finn-accounts plan-delete <username> [--remove-home]");
                return ExitCode::from(2);
            };
            let list = list_accounts(&policy, &current);
            if !list.admin_known {
                eprintln!("finn-accounts: /etc/group unreadable; refusing delete");
                return ExitCode::from(78);
            }
            if is_last_enabled_admin(&list, username) {
                eprintln!("finn-accounts: refusing to delete the last enabled admin");
                return ExitCode::from(1);
            }
            let rm_home = args.iter().any(|a| a == "--remove-home");
            match delete_argv(username, rm_home) {
                Ok(argv) => {
                    println!("{}", argv.join(" "));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("finn-accounts: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("--help") | Some("-h") => {
            println!("Usage: finn-accounts [list [--json] | plan-create | plan-role | plan-delete]");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("finn-accounts: unknown verb '{other}'");
            ExitCode::from(2)
        }
    }
}
