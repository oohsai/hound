//! Finds byte-identical files. Cheap checks run first so only real candidates get fully hashed:
//! size, then a hash of the head and tail, then a hash of the whole file.

use crate::search::is_noise;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq)]
pub struct DupeFile {
    pub path: PathBuf,
    pub modified: SystemTime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DupeGroup {
    pub size: u64,
    /// `files[0]` is the copy to keep (oldest; ties broken by shorter path). The rest are extras.
    pub files: Vec<DupeFile>,
}

impl DupeGroup {
    pub fn keeper(&self) -> &DupeFile {
        &self.files[0]
    }

    pub fn extras(&self) -> &[DupeFile] {
        &self.files[1..]
    }

    /// Space freed by removing every extra.
    pub fn reclaimable(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Stage {
    Scanning,
    Sampling,
    Hashing,
}

const SAMPLE: u64 = 64 * 1024;

fn sample_hash(path: &Path, size: u64) -> io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    h.update(&size.to_le_bytes());
    let mut buf = vec![0u8; SAMPLE.min(size) as usize];
    f.read_exact(&mut buf)?;
    h.update(&buf);
    if size > SAMPLE {
        f.seek(SeekFrom::Start(size - SAMPLE))?;
        f.read_exact(&mut buf)?;
        h.update(&buf);
    }
    Ok(*h.finalize().as_bytes())
}

fn full_hash(path: &Path) -> io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(*h.finalize().as_bytes())
}

/// Scan `roots` for duplicate files of at least `min_size` bytes.
///
/// * Symlinks are ignored and hard links to the same data count as a single file.
/// * `cancel` can be flipped from another thread; the partial result is then discarded.
/// * `progress(stage, done, total)` is called periodically; `total` is 0 while unknown.
pub fn find(
    roots: &[PathBuf],
    min_size: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Stage, usize, usize),
) -> Vec<DupeGroup> {
    // 1. group by size
    let mut by_size: HashMap<u64, Vec<(PathBuf, SystemTime)>> = HashMap::new();
    let mut seen_inodes = std::collections::HashSet::new();
    let mut scanned = 0usize;
    for root in roots {
        let walker = WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !is_noise(Path::new(e.file_name())));
        for entry in walker.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(md) = entry.metadata() else { continue };
            if md.len() < min_size.max(1) || !seen_inodes.insert((md.dev(), md.ino())) {
                continue;
            }
            by_size.entry(md.len()).or_default().push((
                entry.path().to_path_buf(),
                md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ));
            scanned += 1;
            if scanned.is_multiple_of(500) {
                progress(Stage::Scanning, scanned, 0);
            }
        }
    }
    by_size.retain(|_, v| v.len() > 1);

    // 2. group by head/tail sample
    let total: usize = by_size.values().map(Vec::len).sum();
    let mut done = 0usize;
    let mut sampled: Vec<(u64, Vec<(PathBuf, SystemTime)>)> = Vec::new();
    for (size, files) in by_size {
        let mut buckets: HashMap<[u8; 32], Vec<(PathBuf, SystemTime)>> = HashMap::new();
        for f in files {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            if let Ok(h) = sample_hash(&f.0, size) {
                buckets.entry(h).or_default().push(f);
            }
            done += 1;
            progress(Stage::Sampling, done, total);
        }
        sampled.extend(
            buckets
                .into_values()
                .filter(|v| v.len() > 1)
                .map(|v| (size, v)),
        );
    }

    // 3. confirm with a full hash
    let total: usize = sampled.iter().map(|(_, v)| v.len()).sum();
    let mut done = 0usize;
    let mut groups = Vec::new();
    for (size, files) in sampled {
        let mut buckets: HashMap<[u8; 32], Vec<(PathBuf, SystemTime)>> = HashMap::new();
        for f in files {
            if cancel.load(Ordering::Relaxed) {
                return Vec::new();
            }
            if let Ok(h) = full_hash(&f.0) {
                buckets.entry(h).or_default().push(f);
            }
            done += 1;
            progress(Stage::Hashing, done, total);
        }
        for (_, mut v) in buckets {
            if v.len() < 2 {
                continue;
            }
            v.sort_by(|a, b| {
                a.1.cmp(&b.1)
                    .then(a.0.as_os_str().len().cmp(&b.0.as_os_str().len()))
                    .then(a.0.cmp(&b.0))
            });
            groups.push(DupeGroup {
                size,
                files: v
                    .into_iter()
                    .map(|(path, modified)| DupeFile { path, modified })
                    .collect(),
            });
        }
    }
    groups.sort_by(|a, b| {
        b.reclaimable()
            .cmp(&a.reclaimable())
            .then_with(|| a.files[0].path.cmp(&b.files[0].path))
    });
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    fn run(root: &Path) -> Vec<DupeGroup> {
        find(
            &[root.to_path_buf()],
            1,
            &AtomicBool::new(false),
            &mut |_, _, _| {},
        )
    }

    #[test]
    fn finds_true_copies_only() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let big = vec![7u8; 300_000];
        fs::write(r.join("a.bin"), &big).unwrap();
        fs::create_dir(r.join("sub")).unwrap();
        fs::write(r.join("sub/a copy.bin"), &big).unwrap();
        // same size, same head and tail, different middle: must NOT match
        let mut tricky = big.clone();
        tricky[150_000] = 9;
        fs::write(r.join("tricky.bin"), &tricky).unwrap();
        fs::write(r.join("unique.txt"), "hello").unwrap();
        // make the nested copy the older one so it becomes the keeper
        fs::File::options()
            .write(true)
            .open(r.join("sub/a copy.bin"))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(1000))
            .unwrap();

        let g = run(r);
        assert_eq!(g.len(), 1, "{g:?}");
        assert_eq!(g[0].files.len(), 2);
        assert_eq!(g[0].size, 300_000);
        assert!(g[0].keeper().path.ends_with("a copy.bin"));
        assert_eq!(g[0].extras().len(), 1);
        assert_eq!(g[0].reclaimable(), 300_000);
    }

    #[test]
    fn hard_links_and_symlinks_are_not_duplicates() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("orig.txt"), "same bytes").unwrap();
        fs::hard_link(r.join("orig.txt"), r.join("hard.txt")).unwrap();
        std::os::unix::fs::symlink(r.join("orig.txt"), r.join("sym.txt")).unwrap();
        assert!(run(r).is_empty());
    }

    #[test]
    fn min_size_and_cancel() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("x1"), "tiny").unwrap();
        fs::write(d.path().join("x2"), "tiny").unwrap();
        assert!(
            find(
                &[d.path().to_path_buf()],
                1000,
                &AtomicBool::new(false),
                &mut |_, _, _| {}
            )
            .is_empty()
        );
        assert_eq!(run(d.path()).len(), 1);
        assert!(
            find(
                &[d.path().to_path_buf()],
                1,
                &AtomicBool::new(true),
                &mut |_, _, _| {}
            )
            .is_empty()
        );
    }

    #[test]
    fn empty_files_are_ignored() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("e1"), "").unwrap();
        fs::write(d.path().join("e2"), "").unwrap();
        assert!(run(d.path()).is_empty());
    }
}
