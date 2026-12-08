//! Thin wrappers over the macOS command-line tools Hound relies on (`open`, `mdutil`).

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
const OPENER: &str = "open";
#[cfg(not(target_os = "macos"))]
const OPENER: &str = "xdg-open";

/// Open a file with its default app.
pub fn open(path: &Path) -> io::Result<()> {
    Command::new(OPENER)
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Show a file selected in Finder.
pub fn reveal(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-R").arg(path).spawn().map(|_| ())
    }
    #[cfg(not(target_os = "macos"))]
    {
        open(path.parent().unwrap_or(path))
    }
}

/// Is Spotlight indexing on for the startup volume? Without it `mdfind` returns nothing.
pub fn spotlight_indexing_enabled() -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    match Command::new("mdutil").arg("-s").arg("/").output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
            !text.contains("indexing disabled")
        }
        // If we cannot tell, assume it works and let the empty-result path fall back.
        Err(_) => true,
    }
}
