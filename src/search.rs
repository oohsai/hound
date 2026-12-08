//! Search backends. [`SpotlightSearcher`] asks macOS's index (`mdfind`); [`WalkSearcher`] scans the
//! disk directly and is used when Spotlight is unavailable or switched off.

use crate::query::{Folder, Query};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq)]
pub struct FileHit {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Newest,
    Oldest,
    Largest,
    Smallest,
    Name,
}

impl SortKey {
    pub const ALL: [SortKey; 5] = [
        SortKey::Newest,
        SortKey::Oldest,
        SortKey::Largest,
        SortKey::Smallest,
        SortKey::Name,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortKey::Newest => "Newest",
            SortKey::Oldest => "Oldest",
            SortKey::Largest => "Largest",
            SortKey::Smallest => "Smallest",
            SortKey::Name => "Name",
        }
    }
}

/// Sort in place. Ties fall back to the path so the order is stable between runs.
pub fn sort_hits(hits: &mut [FileHit], key: SortKey) {
    let name = |h: &FileHit| {
        h.path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    hits.sort_by(|a, b| {
        let o = match key {
            SortKey::Newest => b.modified.cmp(&a.modified),
            SortKey::Oldest => a.modified.cmp(&b.modified),
            SortKey::Largest => b.size.cmp(&a.size),
            SortKey::Smallest => a.size.cmp(&b.size),
            SortKey::Name => name(a).cmp(&name(b)),
        };
        o.then_with(|| a.path.cmp(&b.path))
    });
}

pub trait Searcher {
    /// Newest matches first, at most `limit` of them.
    fn search(&self, q: &Query, limit: usize) -> io::Result<Vec<FileHit>>;
}

/// Directories that are never interesting to the user (and are enormous).
pub fn is_noise(path: &Path) -> bool {
    path.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        (s.starts_with('.') && s.len() > 1 && s != "..")
            || s == "Library"
            || s == "node_modules"
            || s == "target"
            || s.ends_with(".app")
            || s.ends_with(".photoslibrary")
            || s.ends_with(".xcodeproj")
    })
}

fn hit_for(path: PathBuf) -> Option<FileHit> {
    let md = std::fs::metadata(&path).ok()?;
    md.is_file().then(|| FileHit {
        size: md.len(),
        modified: md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        path,
    })
}

fn finish(mut hits: Vec<FileHit>, limit: usize) -> Vec<FileHit> {
    hits.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.truncate(limit);
    hits
}

fn roots_for(q: &Query) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = q.folders.iter().filter_map(|f| Folder::path(*f)).collect();
    if roots.is_empty() {
        dirs::home_dir().into_iter().collect()
    } else {
        roots
    }
}

// ---------------------------------------------------------------------------------------------
// Spotlight
// ---------------------------------------------------------------------------------------------

pub struct SpotlightSearcher {
    /// Also match words inside file contents, not just names. Slower and noisier.
    pub search_contents: bool,
}

/// Escape a user string for use inside a quoted Spotlight predicate.
fn esc(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '*')
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Build the `mdfind` predicate for a query (folders are passed separately via `-onlyin`).
pub fn spotlight_predicate(q: &Query, search_contents: bool) -> String {
    let mut clauses: Vec<String> = vec!["kMDItemContentTypeTree == \"public.item\"".into()];
    for t in &q.terms {
        let t = esc(t);
        clauses.push(if search_contents {
            format!("(kMDItemDisplayName == \"*{t}*\"cd || kMDItemTextContent == \"{t}*\"cd)")
        } else {
            format!("kMDItemDisplayName == \"*{t}*\"cd")
        });
    }
    let mut kinds: Vec<String> = Vec::new();
    for k in &q.kinds {
        if *k == crate::query::Kind::Screenshot {
            kinds.push("kMDItemIsScreenCapture == 1".into());
        }
        for e in k.extensions() {
            // Screenshots are covered by the capture flag; skip their generic image extensions.
            if *k != crate::query::Kind::Screenshot {
                kinds.push(format!("kMDItemFSName == \"*.{e}\"cd"));
            }
        }
    }
    for e in &q.exts {
        kinds.push(format!("kMDItemFSName == \"*.{}\"cd", esc(e)));
    }
    if !kinds.is_empty() {
        clauses.push(format!("({})", kinds.join(" || ")));
    }
    if let Some(s) = q.since {
        clauses.push(format!(
            "kMDItemFSContentChangeDate >= $time.iso({})",
            s.to_utc().format("%Y-%m-%dT%H:%M:%SZ")
        ));
    }
    if let Some(b) = q.before {
        clauses.push(format!(
            "kMDItemFSContentChangeDate < $time.iso({})",
            b.to_utc().format("%Y-%m-%dT%H:%M:%SZ")
        ));
    }
    if let Some(m) = q.min_size {
        clauses.push(format!("kMDItemFSSize > {m}"));
    }
    if let Some(m) = q.max_size {
        clauses.push(format!("kMDItemFSSize < {m}"));
    }
    clauses.join(" && ")
}

impl Searcher for SpotlightSearcher {
    fn search(&self, q: &Query, limit: usize) -> io::Result<Vec<FileHit>> {
        let mut cmd = Command::new("mdfind");
        cmd.arg("-0");
        for root in roots_for(q) {
            cmd.arg("-onlyin").arg(root);
        }
        cmd.arg(spotlight_predicate(q, self.search_contents));
        let out = cmd.output()?;
        if !out.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        let hits = out
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .take(20_000)
            .map(|p| {
                use std::os::unix::ffi::OsStrExt;
                PathBuf::from(std::ffi::OsStr::from_bytes(p))
            })
            .filter(|p| !is_noise(p))
            .filter_map(hit_for)
            .collect();
        Ok(finish(hits, limit))
    }
}

// ---------------------------------------------------------------------------------------------
// Fallback walker
// ---------------------------------------------------------------------------------------------

pub struct WalkSearcher {
    /// Overrides the folders derived from the query. Mostly for tests.
    pub roots: Option<Vec<PathBuf>>,
}

impl Searcher for WalkSearcher {
    fn search(&self, q: &Query, limit: usize) -> io::Result<Vec<FileHit>> {
        let roots = self.roots.clone().unwrap_or_else(|| roots_for(q));
        let mut hits = Vec::new();
        for root in roots {
            let walker = WalkDir::new(&root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    // The root itself may legitimately live under a hidden/temp path.
                    e.depth() == 0 || !is_noise(Path::new(e.file_name()))
                });
            for entry in walker.flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let Ok(md) = entry.metadata() else { continue };
                let modified = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if q.matches(entry.path(), md.len(), modified) {
                    hits.push(FileHit {
                        path: entry.path().to_path_buf(),
                        size: md.len(),
                        modified,
                    });
                    if hits.len() >= 20_000 {
                        break;
                    }
                }
            }
        }
        Ok(finish(hits, limit))
    }
}

/// Spotlight when it works, otherwise a direct scan.
pub struct AutoSearcher {
    pub search_contents: bool,
}

impl Searcher for AutoSearcher {
    fn search(&self, q: &Query, limit: usize) -> io::Result<Vec<FileHit>> {
        if cfg!(target_os = "macos") && crate::system::spotlight_indexing_enabled() {
            match (SpotlightSearcher {
                search_contents: self.search_contents,
            })
            .search(q, limit)
            {
                Ok(hits) => return Ok(hits),
                Err(_) => { /* fall through to the walker */ }
            }
        }
        WalkSearcher { roots: None }.search(q, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::parse;
    use chrono::Local;
    use std::fs;

    #[test]
    fn predicate_for_screenshots_over_5mb() {
        let q = parse("screenshots over 5 mb", Local::now());
        let p = spotlight_predicate(&q, false);
        assert!(p.contains("kMDItemIsScreenCapture == 1"));
        assert!(p.contains("kMDItemFSSize > 5000000"));
    }

    #[test]
    fn escaping() {
        // wildcards are stripped, quotes and backslashes escaped
        assert_eq!(esc("a\"b*\\"), "a\\\"b\\\\");
        let q = Query {
            terms: vec!["x\"y".into()],
            ..Default::default()
        };
        assert!(spotlight_predicate(&q, false).contains("*x\\\"y*"));
    }

    #[test]
    fn predicate_dates_are_utc_iso() {
        let q = parse("pdfs from last week", Local::now());
        let p = spotlight_predicate(&q, false);
        assert!(p.contains("kMDItemFSName == \"*.pdf\"cd"));
        assert!(p.contains("$time.iso(") && p.contains("Z)"));
    }

    #[test]
    fn walker_filters_and_sorts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("invoice_a.pdf"), vec![0u8; 3000]).unwrap();
        fs::write(root.join("invoice_b.pdf"), vec![0u8; 10]).unwrap();
        fs::write(root.join("notes.txt"), "hi").unwrap();
        fs::create_dir(root.join(".hidden")).unwrap();
        fs::write(root.join(".hidden/invoice_c.pdf"), "x").unwrap();
        fs::create_dir(root.join("node_modules")).unwrap();
        fs::write(root.join("node_modules/invoice_d.pdf"), "x").unwrap();

        let w = WalkSearcher {
            roots: Some(vec![root.to_path_buf()]),
        };
        let hits = w.search(&parse("invoices", Local::now()), 10).unwrap();
        let names: Vec<_> = hits
            .iter()
            .map(|h| h.path.file_name().unwrap().to_str().unwrap().to_string())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(
            sorted,
            ["invoice_a.pdf", "invoice_b.pdf"],
            "hidden and node_modules are skipped"
        );

        let big = w
            .search(&parse("pdfs over 1 kb", Local::now()), 10)
            .unwrap();
        assert_eq!(big.len(), 1);
        assert!(big[0].path.ends_with("invoice_a.pdf"));
    }

    #[test]
    fn sorting() {
        use std::time::Duration;
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mk = |n: &str, size: u64, age: u64| FileHit {
            path: PathBuf::from(n),
            size,
            modified: t - Duration::from_secs(age),
        };
        let mut v = vec![
            mk("/b.txt", 20, 10),
            mk("/A.txt", 5, 30),
            mk("/c.txt", 90, 20),
        ];
        let names = |v: &[FileHit]| {
            v.iter()
                .map(|h| h.path.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        sort_hits(&mut v, SortKey::Newest);
        assert_eq!(names(&v), ["/b.txt", "/c.txt", "/A.txt"]);
        sort_hits(&mut v, SortKey::Oldest);
        assert_eq!(names(&v), ["/A.txt", "/c.txt", "/b.txt"]);
        sort_hits(&mut v, SortKey::Largest);
        assert_eq!(names(&v), ["/c.txt", "/b.txt", "/A.txt"]);
        sort_hits(&mut v, SortKey::Smallest);
        assert_eq!(names(&v), ["/A.txt", "/b.txt", "/c.txt"]);
        sort_hits(&mut v, SortKey::Name);
        assert_eq!(
            names(&v),
            ["/A.txt", "/b.txt", "/c.txt"],
            "case-insensitive"
        );
    }

    #[test]
    fn limit_is_respected() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5 {
            fs::write(dir.path().join(format!("f{i}.txt")), "x").unwrap();
        }
        let w = WalkSearcher {
            roots: Some(vec![dir.path().to_path_buf()]),
        };
        assert_eq!(w.search(&parse("txt", Local::now()), 3).unwrap().len(), 3);
    }
}
