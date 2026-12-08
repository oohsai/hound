//! Finds clutter that is almost certainly safe to remove, and moves it to the Trash.
//! Nothing here ever deletes permanently.

use crate::query::is_screenshot_name_ext;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    OldScreenshot,
    OldInstaller,
}

impl Reason {
    pub fn label(self) -> &'static str {
        match self {
            Reason::OldScreenshot => "Old screenshot",
            Reason::OldInstaller => "Old installer",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    pub reason: Reason,
}

/// Screenshots on the Desktop / in Pictures / Downloads, and `.dmg`/`.pkg` installers in Downloads,
/// that haven't been touched for `older_than`.
pub fn scan(home: &Path, now: SystemTime, older_than: Duration) -> Vec<Candidate> {
    let mut out = Vec::new();
    let cutoff = now
        .checked_sub(older_than)
        .unwrap_or(SystemTime::UNIX_EPOCH);

    for (dir, depth) in [("Desktop", 2), ("Pictures", 2), ("Downloads", 2)] {
        for e in WalkDir::new(home.join(dir))
            .max_depth(depth)
            .into_iter()
            .flatten()
        {
            if !e.file_type().is_file() || !is_screenshot_name_ext(e.path()) {
                continue;
            }
            push_if_old(&mut out, e.path(), cutoff, Reason::OldScreenshot);
        }
    }
    for e in WalkDir::new(home.join("Downloads"))
        .max_depth(1)
        .into_iter()
        .flatten()
    {
        let ext = e
            .path()
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_lowercase();
        if e.file_type().is_file() && matches!(ext.as_str(), "dmg" | "pkg" | "mpkg") {
            push_if_old(&mut out, e.path(), cutoff, Reason::OldInstaller);
        }
    }
    out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    out
}

fn push_if_old(out: &mut Vec<Candidate>, path: &Path, cutoff: SystemTime, reason: Reason) {
    let Ok(md) = std::fs::metadata(path) else {
        return;
    };
    let modified = md.modified().unwrap_or(SystemTime::now());
    if modified <= cutoff {
        out.push(Candidate {
            path: path.to_path_buf(),
            size: md.len(),
            modified,
            reason,
        });
    }
}

/// Move files to the Trash so they can be put back.
pub fn trash_all(paths: &[PathBuf]) -> Result<(), trash::Error> {
    if paths.is_empty() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        // NSFileManager avoids the "control Finder" automation prompt that the default method triggers.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut ctx = trash::TrashContext::default();
        ctx.set_delete_method(DeleteMethod::NsFileManager);
        ctx.delete_all(paths)
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete_all(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn age(path: &Path, days: u64) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(days * 86_400))
            .unwrap();
    }

    #[test]
    fn finds_only_old_screenshots_and_installers() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        fs::create_dir_all(h.join("Desktop")).unwrap();
        fs::create_dir_all(h.join("Downloads")).unwrap();
        let old_shot = h.join("Desktop/Screenshot 2026-01-01 at 9.00.00.png");
        let new_shot = h.join("Desktop/Screenshot 2026-12-08 at 9.00.00.png");
        let other = h.join("Desktop/holiday.png");
        let old_dmg = h.join("Downloads/App.dmg");
        let new_dmg = h.join("Downloads/Fresh.dmg");
        for (p, n) in [
            (&old_shot, 5),
            (&new_shot, 5),
            (&other, 5),
            (&old_dmg, 50),
            (&new_dmg, 50),
        ] {
            fs::write(p, vec![0u8; n]).unwrap();
        }
        age(&old_shot, 90);
        age(&other, 90);
        age(&old_dmg, 90);

        let found = scan(h, SystemTime::now(), Duration::from_secs(30 * 86_400));
        let paths: Vec<_> = found.iter().map(|c| c.path.clone()).collect();
        assert_eq!(
            paths,
            vec![old_dmg.clone(), old_shot.clone()],
            "sorted biggest first"
        );
        assert_eq!(found[0].reason, Reason::OldInstaller);
        assert_eq!(found[1].reason, Reason::OldScreenshot);
    }

    #[test]
    fn missing_folders_are_fine() {
        let home = tempfile::tempdir().unwrap();
        assert!(scan(home.path(), SystemTime::now(), Duration::from_secs(1)).is_empty());
    }
}
