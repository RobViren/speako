//! Optional config.toml: flat `key = "value"` and `key = true|false` lines, `#` comments. A missing file means
//! defaults; a bad line warns and is ignored. From the environment, only the XDG_* variables and SPEAKO_MODEL_DIR
//! (which beats the file's weights_dir) are read.

use crate::weights::Weights;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub weights_dir: PathBuf,
    /// Which rule chose weights_dir: "default", "config", "SPEAKO_MODEL_DIR" or whatever the caller sets.
    pub weights_from: &'static str,
    pub rules: PathBuf,
    pub log: PathBuf,
    pub log_enabled: bool,
    /// The config file these values came from, if one was read.
    pub file: Option<PathBuf>,
}

/// $VAR if set and absolute, else ~/fallback.
pub fn xdg(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()) {
        Some(d) => d,
        None => home().join(fallback),
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("speako")
}

impl Default for Config {
    fn default() -> Config {
        Config {
            weights_dir: crate::weights::data_dir(),
            weights_from: "default",
            rules: config_dir().join("rules.tsv"),
            log: xdg("XDG_STATE_HOME", ".local/state").join("speako/decisions.tsv"),
            log_enabled: true,
            file: None,
        }
    }
}

impl Config {
    /// $XDG_CONFIG_HOME/speako/config.toml, else ~/.config/speako/config.toml.
    pub fn path() -> PathBuf {
        config_dir().join("config.toml")
    }

    /// The default config file over the defaults; a missing file gives the defaults.
    pub fn load() -> Config {
        Config::load_from(&Config::path())
    }

    /// `path` over the defaults, then SPEAKO_MODEL_DIR over weights_dir.
    pub fn load_from(path: &Path) -> Config {
        let mut c = match std::fs::read_to_string(path) {
            Ok(text) => {
                let (mut c, warnings) = Config::parse(&text);
                for w in warnings {
                    eprintln!("speako: {}: {w}", path.display());
                }
                c.file = Some(path.to_path_buf());
                c
            }
            Err(_) => Config::default(),
        };
        if let Some(d) = std::env::var_os(crate::weights::MODEL_DIR_VAR).filter(|d| !d.is_empty()) {
            c.weights_dir = PathBuf::from(d);
            c.weights_from = crate::weights::MODEL_DIR_VAR;
        }
        c
    }

    /// Values from `text` over the defaults, plus one warning per ignored line.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let mut c = Config::default();
        let mut warnings = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            if let Err(e) = c.set_line(raw) {
                warnings.push(format!("line {}: {e}, ignored", i + 1));
            }
        }
        (c, warnings)
    }

    fn set_line(&mut self, raw: &str) -> Result<(), String> {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            return Ok(());
        }
        let (key, value) = line.split_once('=').ok_or("expected key = value")?;
        let value = value.trim();
        let parsed = if let Some(rest) = value.strip_prefix('"') {
            let end = rest.find('"').ok_or("unterminated string")?;
            let tail = rest[end + 1..].trim();
            if !tail.is_empty() && !tail.starts_with('#') {
                return Err("text after the closing quote".into());
            }
            Value::Str(&rest[..end])
        } else {
            match value.split('#').next().unwrap_or("").trim() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                v => return Err(format!("{v:?} is not a quoted string or true/false")),
            }
        };
        let path = |v: Value| match v {
            Value::Str("") => Err("empty path".to_string()),
            Value::Str(s) => Ok(expand(s)),
            Value::Bool(_) => Err("expected a quoted path".into()),
        };
        match key.trim() {
            "weights_dir" => (self.weights_dir, self.weights_from) = (path(parsed)?, "config"),
            "rules" => self.rules = path(parsed)?,
            "log" => self.log = path(parsed)?,
            "log_enabled" => match parsed {
                Value::Bool(b) => self.log_enabled = b,
                Value::Str(_) => return Err("log_enabled takes true or false".into()),
            },
            k => return Err(format!("unknown key {k:?}")),
        }
        Ok(())
    }

    pub fn weights(&self) -> Weights {
        Weights::at(self.weights_dir.clone())
    }

    /// The decision log path when logging is on.
    pub fn log_path(&self) -> Option<PathBuf> {
        self.log_enabled.then(|| self.log.clone())
    }
}

enum Value<'a> {
    Str(&'a str),
    Bool(bool),
}

fn expand(s: &str) -> PathBuf {
    match s.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_defaults() {
        let c = Config::load_from(Path::new("/nonexistent/speako/config.toml"));
        assert_eq!(c, Config::default());
        assert!(c.log_enabled && c.file.is_none());
        assert!(c.rules.ends_with("speako/rules.tsv") && c.log.ends_with("speako/decisions.tsv"));
    }

    #[test]
    fn reads_values() {
        let (c, w) = Config::parse(
            "# speako\n\nweights_dir = \"/models/kokoro\"\nrules=\"/r/rules.tsv\"  # mine\nlog = \"~/x.tsv\"\n\
             log_enabled = false # quiet\n",
        );
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.weights_dir, PathBuf::from("/models/kokoro"));
        assert_eq!(c.rules, PathBuf::from("/r/rules.tsv"));
        assert_eq!(c.log, home().join("x.tsv"));
        assert!(!c.log_enabled && c.log_path().is_none());
    }

    #[test]
    fn malformed_lines_warn_and_keep_defaults() {
        let text = "weights_dir\nrules = /bare/path\nlog = \"open\nlog_enabled = \"yes\"\ncolour = \"red\"\n\
                    weights_dir = \"\"\nlog = \"a\" b\nlog_enabled = maybe\nrules = \"/ok.tsv\"\n";
        let (c, w) = Config::parse(text);
        assert_eq!(w.len(), 8, "{w:?}");
        assert!(w[0].starts_with("line 1:") && w[7].starts_with("line 8:"));
        let d = Config::default();
        assert_eq!((c.weights_dir, c.log, c.log_enabled), (d.weights_dir, d.log, d.log_enabled));
        assert_eq!(c.rules, PathBuf::from("/ok.tsv"));
    }
}
