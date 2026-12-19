//! Ed25519 + SHA-256/SHA-512 OTA manifest verification CLI.

use finn_tools_rs::ota::{decode_public_key_pem, sha256_hex, sha512_hex, verify_manifest};
use serde_json::Value;
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

fn load_keys(path: &Path) -> Result<Vec<[u8; 32]>, String> {
    let mut keys = Vec::new();
    if path.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(path)
            .map_err(|e| format!("cannot read key dir {}: {e}", path.display()))?
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            if p.extension().is_some_and(|ext| ext == "pem" || ext == "pub") {
                let pem = fs::read_to_string(&p)
                    .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
                keys.push(decode_public_key_pem(&pem)?);
            }
        }
    } else if path.is_file() {
        let pem = fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        keys.push(decode_public_key_pem(&pem)?);
    } else {
        return Err(format!("public key path does not exist: {}", path.display()));
    }
    if keys.is_empty() {
        return Err(format!("no public keys found in {}", path.display()));
    }
    Ok(keys)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("verify") => {
            let (Some(manifest_path), Some(key_path)) = (args.get(1), args.get(2)) else {
                eprintln!("Usage: finn-update verify <manifest.json> <pubkey.pem | key-dir>");
                return ExitCode::from(2);
            };
            let raw = match fs::read_to_string(manifest_path) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("finn-update: cannot read manifest: {e}");
                    return ExitCode::from(1);
                }
            };
            let manifest: Value = match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("finn-update: invalid JSON: {e}");
                    return ExitCode::from(1);
                }
            };
            let keys = match load_keys(Path::new(key_path)) {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("finn-update: {e}");
                    return ExitCode::from(1);
                }
            };
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .ok();
            match verify_manifest(&manifest, &keys, now) {
                Ok(kid) => {
                    println!(
                        "OK verified version={} key_id={kid}",
                        manifest["version"].as_str().unwrap_or("?")
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("finn-update: verification FAILED: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("hash") => {
            let Some(file_path) = args.get(1) else {
                eprintln!("Usage: finn-update hash <file>");
                return ExitCode::from(2);
            };
            match fs::read(file_path) {
                Ok(bytes) => {
                    println!("sha256\t{}", sha256_hex(&bytes));
                    println!("sha512\t{}", sha512_hex(&bytes));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("finn-update: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Some("--help") | Some("-h") | None => {
            println!("Usage: finn-update <verify manifest.json pubkey | hash file>");
            if args.is_empty() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Some(other) => {
            eprintln!("finn-update: unknown command '{other}'");
            ExitCode::from(2)
        }
    }
}
