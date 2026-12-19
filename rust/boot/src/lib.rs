#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{string::String, vec::Vec};

pub mod splash;

#[derive(Debug, Default)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub version: String,
    pub sort_key: String,
    pub linux: String,
    pub efi: String,
    pub initrd: Vec<String>,
    pub options: String,
}

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
pub enum System {
    FinnOS,
    Windows,
    MacOS,
    Linux,
    Recovery,
}

fn fields(text: &str) -> impl DoubleEndedIterator<Item = (&str, &str)> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.starts_with('#'))
        .filter_map(|s| s.split_once(char::is_whitespace))
        .map(|(k, v)| (k, v.trim()))
}

pub fn loader_default(text: &str) -> Option<&str> {
    fields(text)
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case("default"))
        .map(|(_, v)| v)
}

impl Entry {
    pub fn parse(id: &str, text: &str) -> Option<Self> {
        if text.contains('\0') {
            return None;
        }
        let mut e = Self {
            id: id.into(),
            title: id.into(),
            ..Self::default()
        };
        for (key, v) in fields(text) {
            match key.to_ascii_lowercase().as_str() {
                "title" => e.title = v.into(),
                "version" => e.version = v.into(),
                "sort-key" => e.sort_key = v.into(),
                "linux" => e.linux = v.into(),
                "efi" => e.efi = v.into(),
                "initrd" => {
                    if e.initrd.len() == 4 {
                        return None;
                    }
                    e.initrd.push(v.into())
                }
                "options" => {
                    if !e.options.is_empty() {
                        e.options.push(' ')
                    }
                    e.options.push_str(v)
                }
                _ => {}
            }
        }
        (!e.linux.is_empty() || !e.efi.is_empty()).then_some(e)
    }

    pub fn uki(id: &str, path: &str, data: &[u8]) -> Option<Self> {
        fn word(bytes: &[u8]) -> Option<usize> {
            Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize)
        }
        if !data.starts_with(b"MZ") {
            return None;
        }
        let pe = data.get(word(data.get(60..)?)?..)?;
        if !pe.starts_with(b"PE\0\0") {
            return None;
        }
        let header = pe.get(..24)?;
        let count = u16::from_le_bytes([header[6], header[7]]) as usize;
        let offset = 24 + u16::from_le_bytes([header[20], header[21]]) as usize;
        let sections = pe.get(offset..offset + count * 40)?;
        let mut e = Self {
            id: id.into(),
            title: id.into(),
            efi: path.into(),
            ..Self::default()
        };
        let mut osrel = false;
        for section in sections.chunks_exact(40) {
            let name = &section[..8];
            if name != b".osrel\0\0" && name != b".cmdline" {
                continue;
            }
            let raw = data
                .get(word(&section[20..])?..)?
                .get(..word(&section[16..])?)?;
            let text = core::str::from_utf8(raw.split(|b| *b == 0).next()?).ok()?;
            if name == b".cmdline" {
                e.options = text.into();
                continue;
            }
            if osrel || text.trim().is_empty() {
                return None;
            }
            osrel = true;
            for (key, value) in text.lines().filter_map(|s| s.split_once('=')) {
                let v = value.trim().trim_matches('"');
                match key {
                    "PRETTY_NAME" => e.title = v.into(),
                    "VERSION_ID" => e.version = v.into(),
                    "ID" => e.sort_key = v.into(),
                    _ => {}
                }
            }
        }
        osrel.then_some(e)
    }

    pub fn system(&self) -> System {
        let title = self.title.to_ascii_lowercase();
        let id = self.id.to_ascii_lowercase();
        let options = self.options.to_ascii_lowercase();
        let path = self.efi.to_ascii_lowercase();
        if title.contains("recovery")
            || id.contains("recovery")
            || options.contains("finn.recovery")
            || options.contains("finn.install")
        {
            System::Recovery
        } else if title.contains("windows")
            || path.contains("microsoft")
            || path.contains("bootmgfw")
        {
            System::Windows
        } else if title.contains("macos")
            || title.contains("mac os")
            || path.contains("apple")
            || path.contains("coreservices")
        {
            System::MacOS
        } else if title.contains("finnos")
            || id.contains("finnos")
            || self.sort_key.to_ascii_lowercase().contains("finnos")
        {
            System::FinnOS
        } else {
            System::Linux
        }
    }

    fn key(&self) -> (System, &str) {
        (
            self.system(),
            if self.sort_key.is_empty() {
                &self.id
            } else {
                &self.sort_key
            },
        )
    }
}

fn matches_id(pattern: &str, id: &str) -> bool {
    let (p, s) = (pattern.as_bytes(), id.as_bytes());
    let (mut i, mut j) = (0, 0);
    let mut star = None;
    while j < s.len() {
        match p.get(i) {
            Some(b'*') => {
                i += 1;
                star = Some((i, j))
            }
            Some(c) if *c == b'?' || c.eq_ignore_ascii_case(&s[j]) => {
                i += 1;
                j += 1
            }
            _ => {
                if let Some((resume, start)) = star {
                    i = resume;
                    j = start + 1;
                    star = Some((resume, j))
                } else {
                    return false;
                }
            }
        }
    }
    p[i..].iter().all(|c| *c == b'*')
}

pub fn select<'a>(
    entries: &'a mut [Entry],
    loader: &str,
    default: Option<&str>,
    once: Option<&str>,
) -> Option<&'a Entry> {
    entries.sort_by(|a, b| a.key().cmp(&b.key()));
    [once, default.or_else(|| loader_default(loader))]
        .into_iter()
        .flatten()
        .find_map(|pattern| entries.iter().find(|e| matches_id(pattern, &e.id)))
        .or_else(|| entries.first())
}
