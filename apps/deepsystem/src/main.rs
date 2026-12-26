#![deny(unsafe_code)]
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod core;
mod desktop;
mod editor;
mod engine;
mod harness;
mod network;
mod router;
mod settings;
mod ui;
mod voice;
#[cfg(target_os = "linux")]
mod window;
#[cfg(target_os = "linux")]
use finn_native::tokens;
#[allow(dead_code, clippy::wrong_self_convention, clippy::approx_constant)]
#[path = "../../../rust/apps/calculator/src/expr.rs"]
mod expr;
#[cfg(target_os = "linux")]
#[allow(clippy::chunks_exact_to_as_chunks)]
#[path = "../support/wayland.rs"]
mod wayland;

use engine::{Engine, Job, Output};
use settings::Settings;
use std::io::Read;

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.windows(2)
            .find(|p| p[0] == name)
            .map_or("", |p| p[1].as_str())
    };
    if flag("--version") {
        println!("finn-deepsystem {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let s = Settings::load().map_err(|e| e.to_string())?;
    let mut draft = String::new();
    if flag("--draft-stdin") || flag("--quick") {
        std::io::stdin()
            .take(32769)
            .read_to_string(&mut draft)
            .map_err(|_| "Invalid input.")?;
        if draft.chars().count() > 8000 {
            return Err("Please shorten the text to 8,000 characters.".into());
        }
    }
    let action = value("--action").to_lowercase();
    let custom = std::env::var("FINN_DEEPSYSTEM_INSTRUCTION").unwrap_or_default();
    std::env::remove_var("FINN_DEEPSYSTEM_INSTRUCTION");
    let rule = match action.as_str() {
        "" => None,
        "ask" if !custom.trim().is_empty() => Some(format!(
            "Answer this question about the text in the question's language. {custom}"
        )),
        a => Some(harness::instruction(a, &custom).ok_or("Unknown writing action.")?),
    };
    if flag("--quick") {
        if draft.trim().is_empty() || rule.is_none() {
            return Err("Select text and a writing action.".into());
        }
        let decision = router::Router::default().pick(&s.pool(), &draft, true, None)?;
        let messages = harness::messages(&s, &[], &draft, decision.task, rule.as_deref(), false);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let emit: engine::Emit = Box::new(|_| {});
        let job = Job::Chat {
            decision,
            messages,
            writing: true,
            shared: None,
        };
        let result = rt.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(180),
                Engine::new()?.run(job, s, &emit),
            )
            .await
            .map_err(|_| "Request timed out.".to_owned())?
        })?;
        if let Output::Answer { reply, .. } = result {
            print!("{}", reply.text)
        }
        return Ok(());
    }
    let mut app = ui::App::new(s, draft, rule, value("--open"));
    if flag("--render") {
        let mut renderer = finn_native::Renderer::new()?;
        let w = value("--width")
            .parse::<u32>()
            .unwrap_or_else(|_| app.initial_width())
            .clamp(350, 2560);
        if let Some(frame) = renderer.frame(1, 1, 1., Default::default()) {
            app.measure_prompt(&frame, w as f32);
        }
        let h = value("--height")
            .parse::<u32>()
            .unwrap_or_else(|_| app.desired_height())
            .clamp(app.minimum_height(), 1600);
        let mut frame = renderer
            .frame(
                w,
                h,
                1.,
                finn_native::Theme {
                    dark: flag("--dark"),
                    ..Default::default()
                },
            )
            .unwrap();
        frame
            .pixels
            .fill(frame.theme.color(finn_native::tokens::SURFACE_CANVAS));
        app.paint(&mut frame, w as f32, h as f32);
        return frame
            .pixels
            .save_png(value("--render"))
            .map_err(|e| e.to_string());
    }
    #[cfg(target_os = "linux")]
    return window::run(app, flag("--dictate"), flag("--voice"));
    #[cfg(not(target_os = "linux"))]
    Err("DeepSystem requires a FinnOS Wayland session.".into())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
