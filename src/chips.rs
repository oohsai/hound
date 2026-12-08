//! One-click filter chips. Each chip is just a phrase the parser already understands, so toggling
//! a chip edits the search text and the query stays readable and editable.

pub const CHIPS: &[(&str, &str)] = &[
    ("PDF", "pdfs"),
    ("Images", "images"),
    ("Screenshots", "screenshots"),
    ("Videos", "videos"),
    ("Documents", "documents"),
    ("Today", "today"),
    ("This week", "this week"),
    ("Over 10 MB", "over 10 mb"),
    ("Downloads", "in downloads"),
];

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(|w| w.to_lowercase()).collect()
}

fn find(input: &[String], phrase: &[String]) -> Option<usize> {
    if phrase.is_empty() || phrase.len() > input.len() {
        return None;
    }
    (0..=input.len() - phrase.len()).find(|&i| input[i..i + phrase.len()] == *phrase)
}

/// Is `phrase` present in `input` as whole words?
pub fn is_active(input: &str, phrase: &str) -> bool {
    find(&words(input), &words(phrase)).is_some()
}

/// Remove `phrase` if present, otherwise append it.
pub fn toggle(input: &str, phrase: &str) -> String {
    let (iw, pw) = (words(input), words(phrase));
    match find(&iw, &pw) {
        Some(i) => {
            let mut rest = iw;
            rest.drain(i..i + pw.len());
            rest.join(" ")
        }
        None if input.trim().is_empty() => phrase.to_string(),
        None => format!("{} {}", input.trim_end(), phrase),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_on_and_off() {
        assert_eq!(toggle("", "pdfs"), "pdfs");
        assert_eq!(toggle("invoices", "this week"), "invoices this week");
        assert_eq!(toggle("invoices this week", "this week"), "invoices");
        assert_eq!(toggle("Pdfs invoices", "pdfs"), "invoices");
        assert_eq!(toggle("over 10 mb videos", "over 10 mb"), "videos");
    }

    #[test]
    fn activity_is_whole_word() {
        assert!(is_active("big pdfs here", "pdfs"));
        assert!(!is_active("bigpdfs", "pdfs"));
        assert!(!is_active("", "today"));
        assert!(is_active("files in downloads", "in downloads"));
    }

    #[test]
    fn every_chip_is_understood_by_the_parser() {
        let now = chrono::Local::now();
        for (label, phrase) in CHIPS {
            assert!(
                !crate::query::parse(phrase, now).is_empty(),
                "chip {label} ({phrase}) parses to nothing"
            );
        }
    }
}
