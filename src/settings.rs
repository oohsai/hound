//! User preferences and search history, stored as JSON next to the saved searches.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Accent {
    #[default]
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
    Graphite,
}

impl Accent {
    pub const ALL: [Accent; 6] = [
        Accent::Blue,
        Accent::Purple,
        Accent::Pink,
        Accent::Orange,
        Accent::Green,
        Accent::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Blue => "Blue",
            Accent::Purple => "Purple",
            Accent::Pink => "Pink",
            Accent::Orange => "Orange",
            Accent::Green => "Green",
            Accent::Graphite => "Graphite",
        }
    }
}

const HISTORY_MAX: usize = 12;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub accent: Accent,
    /// Also search inside file contents by default.
    pub contents_default: bool,
    /// Most recent first.
    pub history: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeChoice::System,
            accent: Accent::Blue,
            contents_default: false,
            history: Vec::new(),
        }
    }
}

pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Hound").join("settings.json"))
}

impl Settings {
    /// Missing or corrupt files give the defaults.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )?;
        std::fs::rename(tmp, path)
    }

    /// Remember a search the user actually ran. Short strings are ignored; repeats move to the front.
    pub fn push_history(&mut self, query: &str) {
        let q = query.trim();
        if q.chars().count() < 3 {
            return;
        }
        self.history.retain(|h| !h.eq_ignore_ascii_case(q));
        self.history.insert(0, q.to_string());
        self.history.truncate(HISTORY_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedupes_caps_and_ignores_noise() {
        let mut s = Settings::default();
        s.push_history("pd");
        s.push_history("  ");
        assert!(s.history.is_empty());
        s.push_history("pdfs");
        s.push_history("invoices");
        s.push_history("PDFS");
        assert_eq!(s.history, vec!["PDFS", "invoices"]);
        for i in 0..30 {
            s.push_history(&format!("query {i}"));
        }
        assert_eq!(s.history.len(), HISTORY_MAX);
        assert_eq!(s.history[0], "query 29");
    }

    #[test]
    fn roundtrip_and_forward_compat() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x/settings.json");
        let s = Settings {
            theme: ThemeChoice::Dark,
            accent: Accent::Green,
            contents_default: true,
            history: vec!["a b c".into()],
        };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        // an older/newer file with missing or unknown fields still loads
        std::fs::write(&p, r#"{"theme":"Light","future_field":1}"#).unwrap();
        let l = Settings::load(&p);
        assert_eq!(l.theme, ThemeChoice::Light);
        assert_eq!(l.accent, Accent::Blue);
        std::fs::write(&p, "garbage").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
    }
}
