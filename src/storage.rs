//! "Where did my space go?": totals per file category plus the largest files.

use crate::query::Kind;
use crate::search::{FileHit, is_noise};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Images,
    Video,
    Audio,
    Documents,
    Archives,
    Installers,
    Code,
    Other,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Images,
        Category::Video,
        Category::Audio,
        Category::Documents,
        Category::Archives,
        Category::Installers,
        Category::Code,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Images => "Images",
            Category::Video => "Video",
            Category::Audio => "Audio",
            Category::Documents => "Documents",
            Category::Archives => "Archives",
            Category::Installers => "Installers",
            Category::Code => "Code",
            Category::Other => "Other",
        }
    }
}

const CODE_EXTS: &[&str] = &[
    "rs", "py", "js", "ts", "tsx", "jsx", "swift", "c", "h", "cpp", "hpp", "java", "kt", "go",
    "rb", "sh", "json", "toml", "yaml", "yml", "html", "css", "sql",
];

pub fn category_of(path: &Path) -> Category {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let ext = ext.as_str();
    let has = |k: Kind| k.extensions().contains(&ext);
    if has(Kind::Image) {
        Category::Images
    } else if has(Kind::Video) {
        Category::Video
    } else if has(Kind::Audio) {
        Category::Audio
    } else if has(Kind::Document) || has(Kind::Spreadsheet) || has(Kind::Presentation) {
        Category::Documents
    } else if has(Kind::Archive) {
        Category::Archives
    } else if has(Kind::Installer) {
        Category::Installers
    } else if CODE_EXTS.contains(&ext) {
        Category::Code
    } else {
        Category::Other
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CategoryTotal {
    pub category: Category,
    pub bytes: u64,
    pub files: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StorageReport {
    /// Largest category first; categories with no files are omitted.
    pub totals: Vec<CategoryTotal>,
    /// Largest file first.
    pub largest: Vec<FileHit>,
    pub total_bytes: u64,
    pub files: usize,
}

/// Walk `root` (skipping hidden folders, `Library`, app bundles…) and summarise it.
/// Hard links are counted once; symlinks are ignored.
pub fn scan(root: &Path, top_n: usize, progress: &mut dyn FnMut(usize)) -> StorageReport {
    let mut bytes = [0u64; 8];
    let mut counts = [0usize; 8];
    let mut heap: BinaryHeap<Reverse<(u64, SystemTime, PathBuf)>> = BinaryHeap::new();
    let mut seen = HashSet::new();
    let mut files = 0usize;
    let walker = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_noise(Path::new(e.file_name())));
    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(md) = entry.metadata() else { continue };
        if !seen.insert((md.dev(), md.ino())) {
            continue;
        }
        let cat = category_of(entry.path()) as usize;
        bytes[cat] += md.len();
        counts[cat] += 1;
        files += 1;
        if files.is_multiple_of(2000) {
            progress(files);
        }
        if top_n > 0 {
            let item = (
                md.len(),
                md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                entry.path().to_path_buf(),
            );
            if heap.len() < top_n {
                heap.push(Reverse(item));
            } else if heap.peek().is_some_and(|Reverse(min)| item.0 > min.0) {
                heap.pop();
                heap.push(Reverse(item));
            }
        }
    }
    let mut totals: Vec<CategoryTotal> = Category::ALL
        .iter()
        .filter(|c| counts[**c as usize] > 0)
        .map(|c| CategoryTotal {
            category: *c,
            bytes: bytes[*c as usize],
            files: counts[*c as usize],
        })
        .collect();
    totals.sort_by_key(|t| Reverse(t.bytes));
    let mut largest: Vec<FileHit> = heap
        .into_iter()
        .map(|Reverse((size, modified, path))| FileHit {
            path,
            size,
            modified,
        })
        .collect();
    largest.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    StorageReport {
        total_bytes: bytes.iter().sum(),
        totals,
        largest,
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn categories() {
        assert_eq!(category_of(Path::new("a.PNG")), Category::Images);
        assert_eq!(category_of(Path::new("a.mov")), Category::Video);
        assert_eq!(category_of(Path::new("a.xlsx")), Category::Documents);
        assert_eq!(category_of(Path::new("a.dmg")), Category::Installers);
        assert_eq!(category_of(Path::new("a.rs")), Category::Code);
        assert_eq!(category_of(Path::new("noext")), Category::Other);
    }

    #[test]
    fn scan_totals_and_largest() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("a.png"), vec![0u8; 3000]).unwrap();
        fs::write(r.join("b.png"), vec![0u8; 1000]).unwrap();
        fs::write(r.join("c.mp4"), vec![0u8; 9000]).unwrap();
        fs::write(r.join("d.txt"), vec![0u8; 10]).unwrap();
        fs::hard_link(r.join("c.mp4"), r.join("c-link.mp4")).unwrap();
        fs::create_dir(r.join(".cache")).unwrap();
        fs::write(r.join(".cache/junk.bin"), vec![0u8; 50_000]).unwrap();

        let rep = scan(r, 2, &mut |_| {});
        assert_eq!(rep.files, 4, "hard link and hidden folder are skipped");
        assert_eq!(rep.total_bytes, 13_010);
        assert_eq!(rep.totals[0].category, Category::Video);
        assert_eq!(rep.totals[1].category, Category::Images);
        assert_eq!(rep.totals[1].files, 2);
        assert_eq!(rep.largest.len(), 2);
        assert!(
            rep.largest[0].path.ends_with("c.mp4") || rep.largest[0].path.ends_with("c-link.mp4")
        );
        assert_eq!(rep.largest[1].size, 3000);
    }

    #[test]
    fn empty_dir() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(scan(d.path(), 5, &mut |_| {}), StorageReport::default());
    }
}
