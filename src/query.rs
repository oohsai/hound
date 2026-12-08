//! Turns plain English ("pdfs from last week", "screenshots over 5 mb") into a structured [`Query`].

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    Screenshot,
    Video,
    Audio,
    Document,
    Spreadsheet,
    Presentation,
    Archive,
    Installer,
}

impl Kind {
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Image => &[
                "png", "jpg", "jpeg", "heic", "gif", "webp", "tiff", "bmp", "svg", "raw", "cr2",
                "dng",
            ],
            Kind::Screenshot => &["png", "jpg", "jpeg", "heic"],
            Kind::Video => &["mp4", "mov", "m4v", "mkv", "avi", "webm"],
            Kind::Audio => &["mp3", "m4a", "wav", "aac", "flac", "aiff", "ogg"],
            Kind::Document => &[
                "pdf", "doc", "docx", "pages", "txt", "rtf", "md", "odt", "epub",
            ],
            Kind::Spreadsheet => &["xls", "xlsx", "numbers", "csv", "tsv", "ods"],
            Kind::Presentation => &["ppt", "pptx", "key", "odp"],
            Kind::Archive => &["zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz"],
            Kind::Installer => &["dmg", "pkg", "mpkg"],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Image => "images",
            Kind::Screenshot => "screenshots",
            Kind::Video => "videos",
            Kind::Audio => "audio",
            Kind::Document => "documents",
            Kind::Spreadsheet => "spreadsheets",
            Kind::Presentation => "presentations",
            Kind::Archive => "archives",
            Kind::Installer => "installers",
        }
    }

    fn matches(self, path: &Path) -> bool {
        let ext = extension_lower(path);
        if !self.extensions().contains(&ext.as_str()) {
            return false;
        }
        if self == Kind::Screenshot {
            return is_screenshot_name(path);
        }
        true
    }
}

/// macOS names screenshots "Screenshot 2026-…" (older systems: "Screen Shot …").
pub fn is_screenshot_name(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    name.starts_with("screenshot")
        || name.starts_with("screen shot")
        || name.starts_with("cleanshot")
}

/// Screenshot by name *and* an image extension.
pub fn is_screenshot_name_ext(path: &Path) -> bool {
    is_screenshot_name(path)
        && Kind::Screenshot
            .extensions()
            .contains(&extension_lower(path).as_str())
}

fn extension_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Folder {
    Downloads,
    Documents,
    Desktop,
    Pictures,
}

impl Folder {
    pub fn path(self) -> Option<PathBuf> {
        match self {
            Folder::Downloads => dirs::download_dir(),
            Folder::Documents => dirs::document_dir(),
            Folder::Desktop => dirs::desktop_dir(),
            Folder::Pictures => dirs::picture_dir(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Folder::Downloads => "Downloads",
            Folder::Documents => "Documents",
            Folder::Desktop => "Desktop",
            Folder::Pictures => "Pictures",
        }
    }
}

/// A parsed search. Every populated field narrows the result (they are AND-ed together).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Words that must appear in the file name (case-insensitive).
    pub terms: Vec<String>,
    /// File categories; a file matches if it is in *any* of them or has *any* of `exts`.
    pub kinds: Vec<Kind>,
    /// Explicit extensions such as `pdf` or `docx`, lower-case without the dot.
    pub exts: Vec<String>,
    /// Modified at or after this moment.
    pub since: Option<DateTime<Local>>,
    /// Modified strictly before this moment.
    pub before: Option<DateTime<Local>>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    pub folders: Vec<Folder>,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        *self == Query::default()
    }

    /// Does this file satisfy every filter? Used by the fallback walker and by tests.
    pub fn matches(&self, path: &Path, size: u64, modified: SystemTime) -> bool {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !self.terms.iter().all(|t| name.contains(t.as_str())) {
            return false;
        }
        if !(self.kinds.is_empty() && self.exts.is_empty()) {
            let ext = extension_lower(path);
            let by_kind = self.kinds.iter().any(|k| k.matches(path));
            let by_ext = self.exts.contains(&ext);
            if !(by_kind || by_ext) {
                return false;
            }
        }
        let modified: DateTime<Local> = modified.into();
        if self.since.is_some_and(|s| modified < s) || self.before.is_some_and(|b| modified >= b) {
            return false;
        }
        if self.min_size.is_some_and(|m| size <= m) || self.max_size.is_some_and(|m| size >= m) {
            return false;
        }
        if !self.folders.is_empty() {
            let inside = self
                .folders
                .iter()
                .filter_map(|f| f.path())
                .any(|root| path.starts_with(root));
            if !inside {
                return false;
            }
        }
        true
    }

    /// A short human description of what was understood, e.g. `pdf · since Dec 1 · over 5 MB`.
    pub fn describe(&self) -> String {
        self.pills().join(" · ")
    }

    /// One short label per understood filter, for showing as tags next to the search box.
    pub fn pills(&self) -> Vec<String> {
        let mut parts: Vec<String> = Vec::new();
        parts.extend(self.terms.iter().map(|t| format!("“{t}”")));
        parts.extend(self.kinds.iter().map(|k| k.label().to_string()));
        parts.extend(self.exts.iter().map(|e| format!(".{e}")));
        if let Some(s) = self.since {
            parts.push(format!("since {}", s.format("%b %-d %Y")));
        }
        if let Some(b) = self.before {
            parts.push(format!("before {}", b.format("%b %-d %Y")));
        }
        if let Some(m) = self.min_size {
            parts.push(format!("over {}", crate::fmt::size(m)));
        }
        if let Some(m) = self.max_size {
            parts.push(format!("under {}", crate::fmt::size(m)));
        }
        parts.extend(self.folders.iter().map(|f| format!("in {}", f.label())));
        parts
    }
}

// ---------------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------------

struct Tok {
    text: String,
    quoted: bool,
}

fn tokenize(input: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let flush = |cur: &mut String, quoted: bool, out: &mut Vec<Tok>| {
        let text = if quoted {
            cur.trim().to_lowercase()
        } else {
            cur.trim_matches(|c: char| !c.is_alphanumeric() && c != '<' && c != '>')
                .to_lowercase()
        };
        if !text.is_empty() {
            out.push(Tok { text, quoted });
        }
        cur.clear();
    };
    for c in input.chars() {
        match c {
            '"' | '“' | '”' => {
                flush(&mut cur, in_quote, &mut out);
                in_quote = !in_quote;
            }
            c if c.is_whitespace() && !in_quote => flush(&mut cur, false, &mut out),
            c => cur.push(c),
        }
    }
    flush(&mut cur, in_quote, &mut out);
    out
}

const STOPWORDS: &[&str] = &[
    "from", "in", "on", "the", "a", "an", "of", "my", "all", "any", "files", "file", "with", "and",
    "that", "are", "were", "was", "is", "modified", "created", "named", "called", "find", "show",
    "me", "search", "for", "i", "to", "than", "over", "under", "above", "below", "bigger",
    "larger", "greater", "more", "smaller", "less", "last", "past", "previous", "this", "older",
    "before", "within", "inside", "folder", "ago", "since",
];

const KIND_WORDS: &[(&str, Kind)] = &[
    ("screenshot", Kind::Screenshot),
    ("screenshots", Kind::Screenshot),
    ("image", Kind::Image),
    ("images", Kind::Image),
    ("photo", Kind::Image),
    ("photos", Kind::Image),
    ("picture", Kind::Image),
    ("pictures", Kind::Image),
    ("pic", Kind::Image),
    ("pics", Kind::Image),
    ("video", Kind::Video),
    ("videos", Kind::Video),
    ("movie", Kind::Video),
    ("movies", Kind::Video),
    ("audio", Kind::Audio),
    ("music", Kind::Audio),
    ("song", Kind::Audio),
    ("songs", Kind::Audio),
    ("document", Kind::Document),
    ("documents", Kind::Document),
    ("docs", Kind::Document),
    ("spreadsheet", Kind::Spreadsheet),
    ("spreadsheets", Kind::Spreadsheet),
    ("presentation", Kind::Presentation),
    ("presentations", Kind::Presentation),
    ("slides", Kind::Presentation),
    ("deck", Kind::Presentation),
    ("decks", Kind::Presentation),
    ("archive", Kind::Archive),
    ("archives", Kind::Archive),
    ("installer", Kind::Installer),
    ("installers", Kind::Installer),
];

const EXT_WORDS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "heic", "gif", "svg", "webp", "mp4", "mov", "mkv", "mp3", "wav",
    "m4a", "zip", "rar", "7z", "dmg", "pkg", "doc", "docx", "xls", "xlsx", "csv", "ppt", "pptx",
    "key", "pages", "numbers", "txt", "md", "json", "rtf", "epub",
];

/// Parse `input` relative to `now`. Never fails: anything not understood becomes a name term.
pub fn parse(input: &str, now: DateTime<Local>) -> Query {
    let toks = tokenize(input);
    let mut q = Query::default();
    let mut terms: Vec<String> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if t.quoted {
            terms.push(t.text.clone());
            i += 1;
            continue;
        }
        if let Some(n) = try_size(&toks, i, &mut q) {
            i += n;
        } else if let Some(n) = try_time(&toks, i, now, &mut q) {
            i += n;
        } else if let Some(n) = try_folder(&toks, i, &mut q) {
            i += n;
        } else if let Some((_, kind)) = KIND_WORDS.iter().find(|(w, _)| *w == t.text) {
            if !q.kinds.contains(kind) {
                q.kinds.push(*kind);
            }
            i += 1;
        } else if let Some(ext) = ext_word(&t.text) {
            if !q.exts.contains(&ext) {
                q.exts.push(ext);
            }
            i += 1;
        } else if STOPWORDS.contains(&t.text.as_str()) {
            i += 1;
        } else {
            terms.push(singular(&t.text));
            i += 1;
        }
    }
    terms.dedup();
    q.terms = terms;
    q
}

fn ext_word(w: &str) -> Option<String> {
    if EXT_WORDS.contains(&w) {
        return Some(w.to_string());
    }
    // "pdfs", "zips", "dmgs"
    let stem = w.strip_suffix('s')?;
    EXT_WORDS.contains(&stem).then(|| stem.to_string())
}

/// "invoices" -> "invoice" so it also matches `invoice_2024.pdf`.
fn singular(w: &str) -> String {
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

fn try_size(toks: &[Tok], i: usize, q: &mut Query) -> Option<usize> {
    let t = toks[i].text.as_str();
    // Work out the direction, and where the amount starts.
    let (is_min, amount_at, inline): (bool, usize, &str) = if let Some(rest) = t.strip_prefix('>') {
        (true, i + 1, rest) // ">5mb", "> 5 mb", ">5 mb"
    } else if let Some(rest) = t.strip_prefix('<') {
        (false, i + 1, rest)
    } else {
        let is_min = match t {
            "over" | "above" | "bigger" | "larger" | "greater" | "more" => true,
            "under" | "below" | "smaller" | "less" => false,
            _ => return None,
        };
        let mut j = i + 1;
        if toks.get(j).is_some_and(|x| x.text == "than") {
            j += 1;
        }
        (is_min, j, "")
    };

    // The amount is "5mb", or "5" followed by a unit; with a symbol it may be glued to it.
    let (bytes, used) = if !inline.is_empty() {
        match parse_size_token(inline) {
            Some(b) => (b, 0),
            None => (
                apply_unit(inline.parse().ok()?, &toks.get(amount_at)?.text)?,
                1,
            ),
        }
    } else {
        let first = &toks.get(amount_at)?.text;
        match parse_size_token(first) {
            Some(b) => (b, 1),
            None => (
                apply_unit(first.parse().ok()?, &toks.get(amount_at + 1)?.text)?,
                2,
            ),
        }
    };
    if is_min {
        q.min_size = Some(bytes);
    } else {
        q.max_size = Some(bytes);
    }
    Some(amount_at - i + used)
}

/// "5mb", "1.5gb"
fn parse_size_token(s: &str) -> Option<u64> {
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    if split == 0 {
        return None;
    }
    apply_unit(s[..split].parse().ok()?, &s[split..])
}

/// Decimal units, like Finder.
fn apply_unit(n: f64, unit: &str) -> Option<u64> {
    let mult: f64 = match unit {
        "b" | "byte" | "bytes" => 1.0,
        "kb" | "kib" | "kilobyte" | "kilobytes" => 1e3,
        "mb" | "mib" | "megabyte" | "megabytes" => 1e6,
        "gb" | "gib" | "gigabyte" | "gigabytes" => 1e9,
        "tb" | "tib" | "terabyte" | "terabytes" => 1e12,
        _ => return None,
    };
    (n >= 0.0).then_some((n * mult) as u64)
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Hour,
    Day,
    Week,
    Month,
    Year,
}

fn parse_unit(s: &str) -> Option<Unit> {
    Some(match s.strip_suffix('s').unwrap_or(s) {
        "hour" => Unit::Hour,
        "day" => Unit::Day,
        "week" => Unit::Week,
        "month" => Unit::Month,
        "year" => Unit::Year,
        _ => return None,
    })
}

fn unit_duration(n: i64, u: Unit) -> Duration {
    match u {
        Unit::Hour => Duration::hours(n),
        Unit::Day => Duration::days(n),
        Unit::Week => Duration::weeks(n),
        Unit::Month => Duration::days(30 * n),
        Unit::Year => Duration::days(365 * n),
    }
}

fn parse_count(s: &str) -> Option<i64> {
    match s {
        "a" | "an" | "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        _ => s.parse().ok().filter(|n| *n > 0 && *n < 100_000),
    }
}

fn start_of_day(d: DateTime<Local>) -> DateTime<Local> {
    local_midnight(d.date_naive())
}

fn local_midnight(d: NaiveDate) -> DateTime<Local> {
    let naive = d.and_hms_opt(0, 0, 0).expect("midnight exists");
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap_or_else(|| Local.from_utc_datetime(&naive))
}

fn try_time(toks: &[Tok], i: usize, now: DateTime<Local>, q: &mut Query) -> Option<usize> {
    let w = |k: usize| toks.get(i + k).map(|t| t.text.as_str());
    let today = start_of_day(now);
    match w(0)? {
        "today" => {
            q.since = Some(today);
            Some(1)
        }
        "yesterday" => {
            q.since = Some(today - Duration::days(1));
            q.before = Some(today);
            Some(1)
        }
        "this" => {
            let since = match w(1)? {
                "week" => today - Duration::days(now.weekday().num_days_from_monday() as i64),
                "month" => local_midnight(now.date_naive().with_day(1)?),
                "year" => local_midnight(NaiveDate::from_ymd_opt(now.year(), 1, 1)?),
                _ => return None,
            };
            q.since = Some(since);
            Some(2)
        }
        "last" | "past" | "previous" => {
            // "last 3 days"
            if let (Some(n), Some(u)) = (w(1).and_then(parse_count), w(2).and_then(parse_unit)) {
                q.since = Some(now - unit_duration(n, u));
                return Some(3);
            }
            let u = parse_unit(w(1)?)?;
            if u == Unit::Year {
                let y = now.year() - 1;
                q.since = Some(local_midnight(NaiveDate::from_ymd_opt(y, 1, 1)?));
                q.before = Some(local_midnight(NaiveDate::from_ymd_opt(y + 1, 1, 1)?));
            } else {
                q.since = Some(now - unit_duration(1, u));
            }
            Some(2)
        }
        "older" | "before" => {
            let mut j = 1;
            if w(j) == Some("than") {
                j += 1;
            }
            let n = parse_count(w(j)?)?;
            let u = parse_unit(w(j + 1)?)?;
            q.before = Some(now - unit_duration(n, u));
            Some(j + 2)
        }
        y if y.len() == 4 => {
            let year: i32 = y.parse().ok().filter(|y| (1990..=2100).contains(y))?;
            q.since = Some(local_midnight(NaiveDate::from_ymd_opt(year, 1, 1)?));
            q.before = Some(local_midnight(NaiveDate::from_ymd_opt(year + 1, 1, 1)?));
            Some(1)
        }
        _ => None,
    }
}

fn try_folder(toks: &[Tok], i: usize, q: &mut Query) -> Option<usize> {
    if !matches!(
        toks[i].text.as_str(),
        "in" | "on" | "from" | "inside" | "within"
    ) {
        return None;
    }
    let folder = match toks.get(i + 1)?.text.as_str() {
        "downloads" | "download" => Folder::Downloads,
        "documents" => Folder::Documents,
        "desktop" => Folder::Desktop,
        "pictures" => Folder::Pictures,
        _ => return None,
    };
    if !q.folders.contains(&folder) {
        q.folders.push(folder);
    }
    // swallow an optional trailing word: "in downloads folder"
    Some(if toks.get(i + 2).is_some_and(|t| t.text == "folder") {
        3
    } else {
        2
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 9, 15, 30, 0).unwrap() // a Wednesday
    }

    #[test]
    fn pdfs_from_last_week() {
        let q = parse("pdfs from last week", now());
        assert_eq!(q.exts, vec!["pdf"]);
        assert_eq!(q.since, Some(now() - Duration::weeks(1)));
        assert!(q.terms.is_empty());
    }

    #[test]
    fn screenshots_over_5_mb() {
        let q = parse("screenshots over 5 mb", now());
        assert_eq!(q.kinds, vec![Kind::Screenshot]);
        assert_eq!(q.min_size, Some(5_000_000));
        assert!(q.terms.is_empty());
    }

    #[test]
    fn invoices_from_this_year() {
        let q = parse("invoices from this year", now());
        assert_eq!(q.terms, vec!["invoice"]);
        assert_eq!(
            q.since,
            Some(local_midnight(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()))
        );
    }

    #[test]
    fn compact_sizes_and_comparators() {
        assert_eq!(
            parse("videos larger than 1.5gb", now()).min_size,
            Some(1_500_000_000)
        );
        assert_eq!(parse("zips under 200kb", now()).max_size, Some(200_000));
        assert_eq!(parse(">5mb", now()).min_size, Some(5_000_000));
        assert_eq!(parse("< 10 mb", now()).max_size, Some(10_000_000));
    }

    #[test]
    fn size_words_are_not_confused_with_time() {
        let q = parse("files older than 30 days", now());
        assert_eq!(q.before, Some(now() - Duration::days(30)));
        assert_eq!(q.min_size, None);
        assert!(q.terms.is_empty());
    }

    #[test]
    fn today_yesterday_this_week() {
        let t = start_of_day(now());
        assert_eq!(parse("today", now()).since, Some(t));
        let y = parse("yesterday", now());
        assert_eq!((y.since, y.before), (Some(t - Duration::days(1)), Some(t)));
        // Wednesday: week started two days earlier.
        assert_eq!(parse("this week", now()).since, Some(t - Duration::days(2)));
    }

    #[test]
    fn last_n_units_and_last_year() {
        assert_eq!(
            parse("last 3 days", now()).since,
            Some(now() - Duration::days(3))
        );
        assert_eq!(
            parse("last 2 weeks", now()).since,
            Some(now() - Duration::weeks(2))
        );
        let ly = parse("last year", now());
        assert_eq!(
            ly.since,
            Some(local_midnight(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()))
        );
        assert_eq!(
            ly.before,
            Some(local_midnight(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()))
        );
    }

    #[test]
    fn explicit_year_and_name_terms() {
        let q = parse("tax return 2024", now());
        assert_eq!(q.terms, vec!["tax", "return"]);
        assert_eq!(
            q.since,
            Some(local_midnight(NaiveDate::from_ymd_opt(2024, 1, 1).unwrap()))
        );
        assert_eq!(
            q.before,
            Some(local_midnight(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()))
        );
    }

    #[test]
    fn folders_and_quotes() {
        let q = parse("\"project plan\" in downloads folder", now());
        assert_eq!(q.terms, vec!["project plan"]);
        assert_eq!(q.folders, vec![Folder::Downloads]);
    }

    #[test]
    fn matching_semantics() {
        let q = parse("pdfs over 1 mb", now());
        let t = SystemTime::now();
        assert!(q.matches(Path::new("/x/Report.PDF"), 2_000_000, t));
        assert!(!q.matches(Path::new("/x/Report.pdf"), 500_000, t));
        assert!(!q.matches(Path::new("/x/Report.png"), 2_000_000, t));
        let s = parse("screenshots", now());
        assert!(s.matches(Path::new("/x/Screenshot 2026-12-01 at 10.00.png"), 10, t));
        assert!(!s.matches(Path::new("/x/holiday.png"), 10, t));
    }

    #[test]
    fn empty_input_is_empty_query() {
        assert!(parse("   ", now()).is_empty());
        assert!(parse("find me the files", now()).is_empty());
    }
}
