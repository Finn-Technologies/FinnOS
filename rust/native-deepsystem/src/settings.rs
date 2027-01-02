use reqwest::Url;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub const PRESETS: &[(&str, &str)] = &[
    ("CoreAI", ""),
    ("Ollama", "http://127.0.0.1:11434/v1"),
    ("LM Studio", "http://127.0.0.1:1234/v1"),
    ("OpenAI", "https://api.openai.com/v1"),
    ("OpenRouter", "https://openrouter.ai/api/v1"),
    ("OpenCode Zen", "https://opencode.ai/zen/v1"),
    ("OpenCode Go", "https://opencode.ai/zen/go/v1"),
    ("NVIDIA NIM", "https://integrate.api.nvidia.com/v1"),
    ("Command Code", "https://api.commandcode.ai/provider/v1"),
    ("Groq", "https://api.groq.com/openai/v1"),
    ("Together", "https://api.together.xyz/v1"),
    ("AI API", "https://api.aiapi.network/v1"),
];

pub fn endpoint(base: &str) -> Result<(Url, bool), String> {
    let err = "Use an HTTPS API base or an HTTP loopback IP.";
    if base.contains(['\\', '?', '#', '@'])
        || base.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(err.into());
    }
    let url = Url::parse(base).map_err(|_| err)?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    let authority = base
        .split_once("://")
        .and_then(|(_, tail)| tail.split('/').next())
        .ok_or(err)?;
    if local
        && !["127.0.0.1", "[::1]"].iter().any(|ip| {
            authority == *ip
                || authority
                    .strip_prefix(ip)
                    .is_some_and(|p| p.starts_with(':'))
        })
    {
        return Err(err.into());
    }
    if !url.has_host()
        || !(url.scheme() == "https" || (local && url.scheme() == "http"))
        || url.port() == Some(0)
    {
        return Err(err.into());
    }
    Ok((url, local))
}

#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    pub base: String,
    pub models: String,
    pub gguf: String,
    pub key: String,
    pub name: String,
    pub style: String,
    pub speech: String,
    pub vocabulary: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            base: String::new(),
            models: String::new(),
            gguf: String::new(),
            key: String::new(),
            name: "FinnIntelligence".into(),
            style: String::new(),
            speech: String::new(),
            vocabulary: String::new(),
        }
    }
}
impl Settings {
    pub fn provider(&self) -> &str {
        PRESETS
            .iter()
            .find(|p| p.1 == self.base)
            .map_or_else(|| self.base.split('/').nth(2).unwrap_or("Custom"), |p| p.0)
    }
    pub fn local(&self) -> bool {
        self.base.is_empty() || endpoint(&self.base).is_ok_and(|(_, local)| local)
    }
    pub fn pool(&self) -> Vec<String> {
        let source = if self.base.is_empty() {
            &self.gguf
        } else {
            &self.models
        };
        let mut ids = Vec::new();
        for id in source.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if !ids.iter().any(|s| s == id) {
                ids.push(id.to_owned());
            }
        }
        ids
    }
    pub fn validate(&self) -> Result<(), String> {
        if !self.base.is_empty() {
            endpoint(&self.base)?;
        }
        if self.key.chars().any(char::is_control) {
            return Err("Invalid API key.".into());
        }
        if self.pool().len() > 64 {
            return Err("Use up to 64 model IDs.".into());
        }
        Ok(())
    }
    fn path() -> io::Result<PathBuf> {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join(".config"))
            })
            .ok_or(io::Error::other("No user config directory"))?;
        Ok(dir.join("FinnOS").join("DeepSystem.conf"))
    }
    pub fn load() -> io::Result<Self> {
        Self::read(&Self::path()?)
    }
    fn read(path: &Path) -> io::Result<Self> {
        let mut s = Self::default();
        let mut general = false;
        let mut extra = String::new();
        let mut other_paths = String::new();
        let data = match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(s),
            r => r?,
        };
        for line in data.lines() {
            if line.starts_with('[') {
                general = line == "[General]";
                continue;
            }
            if !general {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                let v = value
                    .trim()
                    .trim_matches('"')
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\");
                match key {
                    "endpoint" => s.base = v,
                    "model" => s.models = v,
                    "additionalModels" => extra = v,
                    "modelPath" => s.gguf = v,
                    "additionalPaths" => other_paths = v,
                    "name" => s.name = v,
                    "personality" => s.style = v,
                    "speechModel" => s.speech = v,
                    "vocabulary" => s.vocabulary = v,
                    _ => {}
                }
            }
        }
        if !extra.is_empty() {
            s.models.push_str(", ");
            s.models.push_str(&extra);
        }
        if !other_paths.is_empty() {
            s.gguf.push_str(", ");
            s.gguf.push_str(&other_paths);
        }
        Ok(s)
    }
    pub fn save(&self) -> io::Result<()> {
        self.write(&Self::path()?)
    }
    fn write(&self, path: &Path) -> io::Result<()> {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let lock = fs::File::open(dir)?;
        lock.try_lock()?;
        let old = match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            r => r?,
        };
        let (first, extra) = self.models.split_once(',').unwrap_or((&self.models, ""));
        let (gguf, paths) = self.gguf.split_once(',').unwrap_or((&self.gguf, ""));
        let fields = [
            ("endpoint", self.base.as_str()),
            ("model", first),
            ("additionalModels", extra),
            ("modelPath", gguf),
            ("additionalPaths", paths),
            ("name", &self.name),
            ("personality", &self.style),
            ("speechModel", &self.speech),
            ("vocabulary", &self.vocabulary),
        ];
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        writeln!(file, "[General]")?;
        for (k, v) in fields {
            if v.contains(['\n', '\r', '\0']) {
                return Err(io::Error::other("Use one line per setting"));
            }
            let v = v.trim().replace('\\', "\\\\").replace('"', "\\\"");
            writeln!(file, "{k}=\"{v}\"")?;
        }
        let mut general = true;
        for line in old.lines() {
            if line.starts_with('[') {
                general = line == "[General]";
                if general {
                    continue;
                }
            }
            if general
                && line
                    .split_once('=')
                    .is_some_and(|(k, _)| fields.iter().any(|(key, _)| *key == k) || k == "apiKey")
            {
                continue;
            }
            if !line.is_empty() {
                writeln!(file, "{line}")?;
            }
        }
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets() {
        for (name, base) in PRESETS.iter().filter(|p| !p.1.is_empty()) {
            assert!(endpoint(base).is_ok(), "{name}");
            let s = Settings {
                base: base.to_string(),
                ..Default::default()
            };
            assert_eq!(s.provider(), *name);
        }
        assert!(PRESETS.contains(&("AI API", "https://api.aiapi.network/v1")));
    }
    #[test]
    fn privacy() {
        for base in [
            "http://localhost:80",
            "http://127.1",
            "http://2130706433",
            "http://127.0.0.1.example.org",
            "ftp://127.0.0.1",
            "https://abc@abc",
            "https://abc/a?q",
            "https://abc#tag",
            "http://[::2]",
        ] {
            assert!(endpoint(base).is_err(), "{base}");
        }
        assert!(endpoint("http://[::1]:4000/v1").unwrap().1);
        assert!(!endpoint("https://api.example.org/v1").unwrap().1);
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("settings");
        fs::write(&p, "[General]\navatar=old\nmodel=old").unwrap();
        let mut s = Settings {
            models: "fast, coder".into(),
            gguf: "/models/base.gguf, /models/code.gguf".into(),
            key: "secret".into(),
            ..Default::default()
        };
        s.write(&p).unwrap();
        let saved = fs::read_to_string(&p).unwrap();
        assert!(!saved.contains("secret"));
        assert!(saved.contains("avatar=old"));
        s.key.clear();
        assert!(Settings::read(&p).unwrap() == s);
    }
}
