//! Small display helpers.

use chrono::{DateTime, Local};
use std::time::SystemTime;

/// Decimal sizes, matching what Finder shows ("5.2 MB").
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

pub fn date(t: SystemTime) -> String {
    let d: DateTime<Local> = t.into();
    d.format("%b %-d, %Y %H:%M").to_string()
}

/// "3 min ago", "2 days ago", falling back to a date for anything older than ~3 months.
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        86_400..=7_775_999 => format!("{} d ago", secs / 86_400),
        _ => date(t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sizes() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_500), "1.5 KB");
        assert_eq!(size(5_200_000), "5.2 MB");
        assert_eq!(size(3_000_000_000_000), "3.0 TB");
    }

    #[test]
    fn relative() {
        let now = SystemTime::now();
        assert_eq!(ago(now - Duration::from_secs(5), now), "just now");
        assert_eq!(ago(now - Duration::from_secs(300), now), "5 min ago");
        assert_eq!(ago(now - Duration::from_secs(2 * 86_400), now), "2 d ago");
    }
}
