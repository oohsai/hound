//! Hound: plain-English file search, duplicate finder and clean-up.
//!
//! Everything in this crate except [`search::SpotlightSearcher`] is platform neutral, so the logic
//! can be unit-tested anywhere. The macOS-specific parts shell out to `mdfind`, `open` and `mdutil`.

pub mod chips;
pub mod cleanup;
pub mod downloads;
pub mod dupes;
pub mod fmt;
pub mod query;
pub mod saved;
pub mod search;
pub mod settings;
pub mod storage;
pub mod system;

pub use query::{Folder, Kind, Query};
pub use search::{FileHit, Searcher};
