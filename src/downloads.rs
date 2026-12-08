//! The newest files in Downloads, ready to drag somewhere.

use crate::search::FileHit;
use std::path::Path;
use std::time::SystemTime;

/// Browsers write to these while a download is still running.
const PARTIAL_EXTS: &[&str] = &[
    "crdownload",
    "download",
    "part",
    "partial",
    "tmp",
    "opdownload",
];

pub fn latest(dir: &Path, count: usize) -> Vec<FileHit> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut hits: Vec<FileHit> = rd
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| {
            let ext = e
                .path()
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_lowercase();
            !PARTIAL_EXTS.contains(&ext.as_str())
        })
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            md.is_file().then(|| FileHit {
                path: e.path(),
                size: md.len(),
                modified: md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            })
        })
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.modified));
    hits.truncate(count);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn newest_first_skipping_partials_and_hidden() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join("old.zip");
        let new = d.path().join("new.pdf");
        fs::write(&old, "a").unwrap();
        fs::write(&new, "b").unwrap();
        fs::write(d.path().join("video.mp4.crdownload"), "c").unwrap();
        fs::write(d.path().join(".DS_Store"), "d").unwrap();
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();

        let got = latest(d.path(), 10);
        assert_eq!(
            got.iter().map(|h| h.path.clone()).collect::<Vec<_>>(),
            vec![new, old]
        );
        assert_eq!(latest(d.path(), 1).len(), 1);
    }
}
