use gtk::{gio, prelude::*};
use std::{io, path::PathBuf};
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Preferences {
    pub dark: bool,
    pub reduced: bool,
    pub accent: Option<String>,
}
pub fn user_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    home.is_absolute()
        .then(|| home.join(env!("kUserSettingsRel")))
}
impl Preferences {
    fn merge(&mut self, text: &str) {
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let v = value.trim();
            let enabled = matches!(v, "1" | "true" | "on" | "yes");
            match key.trim() {
                "dark" => self.dark = enabled,
                "reduced_motion" => self.reduced = enabled,
                "accent"
                    if v.len() == 7
                        && v.starts_with('#')
                        && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    self.accent = Some(v.into())
                }
                _ => {}
            }
        }
    }
    pub fn load() -> Self {
        let mut p = Self::default();
        for path in [Some(PathBuf::from(env!("kSettingsPath"))), user_path()]
            .into_iter()
            .flatten()
        {
            if let Ok(data) = std::fs::read_to_string(path) {
                p.merge(&data)
            }
        }
        p
    }
}
pub fn change(key: &str, enabled: bool) -> io::Result<()> {
    if !matches!(key, "dark" | "reduced_motion") {
        return Err(io::Error::other("Unsupported preference"));
    }
    let path = user_path().ok_or_else(|| io::Error::other("Home directory unavailable"))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let file = gio::File::for_path(&path);
    let setting = format!("{key}={}\n", u8::from(enabled));
    if !path.try_exists()? {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        return std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
            .write_all(setting.as_bytes());
    }
    if !path.symlink_metadata()?.is_file() {
        return Err(io::Error::other("Expected a regular settings file"));
    }
    let (bytes, etag) = file
        .load_contents(gio::Cancellable::NONE)
        .map_err(io::Error::other)?;
    let etag = etag.ok_or_else(|| io::Error::other("Cannot verify settings version"))?;
    let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    let mut next = String::new();
    for line in text.lines() {
        if !line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            next.push_str(line);
            next.push('\n');
        }
    }
    next.push_str(&setting);
    file.replace_contents(
        next.as_bytes(),
        Some(&etag),
        false,
        gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
        gio::Cancellable::NONE,
    )
    .map_err(io::Error::other)?;
    Ok(())
}
#[test]
fn user_overrides_and_css_input() {
    let mut p = Preferences::default();
    p.merge("dark=1\naccent=#Ffab12");
    p.merge("dark = 0\n reduced_motion = true\naccent=#AAAAAA;}");
    assert!(!p.dark && p.reduced);
    assert_eq!(p.accent.as_deref(), Some("#Ffab12"));
}
