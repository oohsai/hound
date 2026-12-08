//! Saved searches, kept as a small JSON file in the user's config directory.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub name: String,
    pub query: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SavedSearches {
    pub items: Vec<SavedSearch>,
}

pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Hound").join("saved.json"))
}

impl SavedSearches {
    /// A missing or corrupt file simply yields an empty list.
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
        // Write-then-rename so a crash never leaves a half-written file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )?;
        std::fs::rename(tmp, path)
    }

    /// Adds, or updates the query if the name already exists.
    pub fn upsert(&mut self, name: &str, query: &str) {
        match self.items.iter_mut().find(|s| s.name == name) {
            Some(s) => s.query = query.to_string(),
            None => self.items.push(SavedSearch {
                name: name.to_string(),
                query: query.to_string(),
            }),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.items.retain(|s| s.name != name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_upsert() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/saved.json");
        let mut s = SavedSearches::load(&p);
        assert!(s.items.is_empty());
        s.upsert("Invoices", "invoices this year");
        s.upsert("Invoices", "invoices last year");
        s.upsert("Big", "files over 1 gb");
        s.save(&p).unwrap();
        let back = SavedSearches::load(&p);
        assert_eq!(back.items.len(), 2);
        assert_eq!(back.items[0].query, "invoices last year");
        let mut back = back;
        back.remove("Big");
        assert_eq!(back.items.len(), 1);
    }

    #[test]
    fn corrupt_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("saved.json");
        std::fs::write(&p, "{ nope").unwrap();
        assert!(SavedSearches::load(&p).items.is_empty());
    }
}
