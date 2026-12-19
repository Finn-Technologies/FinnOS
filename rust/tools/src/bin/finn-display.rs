//! DRM sysfs & compositor display mode inspection / configuration CLI.
//! Never fabricates modes when no connected DRM output reports them.

use finn_system::display::{
    format_mode, parse_mode_string, probe_display_modes, qt_connector_name, DRM_CLASS_PATH,
};
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

fn compositor_resolution() -> Option<(i32, i32)> {
    let text = fs::read_to_string("/run/finn/state/windows.tsv").ok()?;
    let first = text.lines().next()?;
    let rest = first.strip_prefix("#OUT\t")?;
    let (w_s, h_s) = rest.split_once('\t')?;
    Some((w_s.trim().parse().ok()?, h_s.trim().parse().ok()?))
}

fn list_modes(json_out: bool) -> ExitCode {
    let probe = probe_display_modes(Path::new(DRM_CLASS_PATH));
    if json_out {
        match serde_json::to_string_pretty(&probe) {
            Ok(s) => {
                println!("{s}");
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("finn-display: {e}");
                return ExitCode::from(1);
            }
        }
    }
    println!(
        "connector\t{}",
        if probe.connector.is_empty() {
            "none"
        } else {
            &probe.connector
        }
    );
    println!(
        "device\t{}",
        if probe.device.is_empty() {
            "none"
        } else {
            &probe.device
        }
    );
    if let Some((w, h)) = compositor_resolution() {
        println!("compositor\t{w}x{h}");
    }
    if !probe.hardware_detected {
        println!("modes\tno DRM modes reported by the graphics device");
        return ExitCode::SUCCESS;
    }
    if let Some(native) = probe.modes.iter().find(|m| m.native) {
        println!("native\t{}", format_mode(*native));
    }
    for mode in &probe.modes {
        println!(
            "mode\t{}\t{}",
            format_mode(*mode),
            if mode.refresh_hz > 0 {
                "reported"
            } else {
                "auto"
            }
        );
    }
    ExitCode::SUCCESS
}

fn validate_set_mode(spec: &str, custom: bool) -> ExitCode {
    let Some(wanted) = parse_mode_string(spec) else {
        eprintln!("Invalid mode '{spec}'. Use WIDTHxHEIGHT[@HZ].");
        return ExitCode::from(2);
    };
    if custom
        && (wanted.width < 640
            || wanted.width > 7680
            || wanted.height < 480
            || wanted.height > 4320
            || (wanted.refresh_hz != 0 && !(24..=240).contains(&wanted.refresh_hz)))
    {
        eprintln!("Custom mode is outside 640x480..7680x4320 at 24-240 Hz.");
        return ExitCode::from(2);
    }

    let probe = probe_display_modes(Path::new(DRM_CLASS_PATH));
    if !probe.hardware_detected {
        eprintln!("No connected DRM output reports usable display modes.");
        return ExitCode::from(2);
    }
    let supported = probe.modes.iter().any(|m| {
        m.width == wanted.width
            && m.height == wanted.height
            && (wanted.refresh_hz == 0 || m.refresh_hz == wanted.refresh_hz)
    });
    if !supported && !custom {
        eprintln!("Unsupported display mode {spec} on {}.", probe.connector);
        for m in &probe.modes {
            eprintln!("  {}", format_mode(*m));
        }
        return ExitCode::from(2);
    }

    let mode_str = format_mode(wanted);
    let device = if probe.device.is_empty() {
        "/dev/dri/card0"
    } else {
        &probe.device
    };
    let json = serde_json::json!({
        "device": device,
        "outputs": [{
            "name": qt_connector_name(&probe.connector),
            "mode": mode_str,
        }]
    });
    let kms_path = Path::new("/etc/finn/kms.json");
    if let Err(e) = fs::write(kms_path, format!("{}\n", serde_json::to_string_pretty(&json).unwrap())) {
        eprintln!("Could not write {}: {e} (root privileges required)", kms_path.display());
        return ExitCode::from(3);
    }
    println!("Requested {mode_str} on {}.", probe.connector);
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("list") => list_modes(args.iter().any(|a| a == "--json")),
        Some("set") => {
            let Some(mode) = args.get(1) else {
                eprintln!("Usage: finn-display set WIDTHxHEIGHT[@HZ] [--custom]");
                return ExitCode::from(2);
            };
            validate_set_mode(mode, args.iter().any(|a| a == "--custom"))
        }
        Some("--help") | Some("-h") => {
            println!("Usage: finn-display [list [--json] | set WIDTHxHEIGHT[@HZ] [--custom]]");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("finn-display: unknown command '{other}'");
            ExitCode::from(2)
        }
    }
}
