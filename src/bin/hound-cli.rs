//! Command-line front-end for Hound.

use chrono::Local;
use hound::search::{AutoSearcher, WalkSearcher};
use hound::{Searcher, cleanup, downloads, dupes, fmt, query, storage};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

const HELP: &str = "\
hound-cli — find, dedupe and tidy files in plain English

USAGE
  hound-cli search <words…> [--limit N] [--contents] [--walk]   e.g. search pdfs from last week
  hound-cli explain <words…>                                    show how a search is understood
  hound-cli latest [N]                                          newest downloads
  hound-cli dupes [--min-size 1mb] [folder…]                    find identical files
  hound-cli cleanup [--days 30] [--trash]                       old screenshots and installers
  hound-cli storage [N]                                         space per category and the N biggest files

`cleanup` only lists unless you pass --trash, and --trash moves files to the Trash (never deletes).";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("hound-cli: {e}");
            1
        }
    };
    std::process::exit(code);
}

/// Pull `--flag value` out of `args`.
fn take_value(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|a| a == flag) else {
        return Ok(None);
    };
    if i + 1 >= args.len() {
        return Err(format!("{flag} needs a value"));
    }
    let v = args.remove(i + 1);
    args.remove(i);
    Ok(Some(v))
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let Some((cmd, rest)) = args.split_first() else {
        println!("{HELP}");
        return Ok(());
    };
    let mut rest = rest.to_vec();
    match cmd.as_str() {
        "search" => {
            let limit: usize = take_value(&mut rest, "--limit")?.map_or(Ok(25), |v| {
                v.parse()
                    .map_err(|_| "--limit must be a number".to_string())
            })?;
            let contents = take_flag(&mut rest, "--contents");
            let walk = take_flag(&mut rest, "--walk");
            let q = query::parse(&rest.join(" "), Local::now());
            if q.is_empty() {
                return Err("nothing to search for; try: search pdfs from last week".into());
            }
            eprintln!("Looking for: {}", q.describe());
            let hits = if walk {
                WalkSearcher { roots: None }.search(&q, limit)
            } else {
                AutoSearcher {
                    search_contents: contents,
                }
                .search(&q, limit)
            }
            .map_err(|e| e.to_string())?;
            let now = SystemTime::now();
            for h in &hits {
                println!(
                    "{:>9}  {:<14}  {}",
                    fmt::size(h.size),
                    fmt::ago(h.modified, now),
                    h.path.display()
                );
            }
            eprintln!("{} result(s)", hits.len());
            Ok(())
        }
        "explain" => {
            let q = query::parse(&rest.join(" "), Local::now());
            println!("{q:#?}");
            println!(
                "\nSpotlight predicate:\n  {}",
                hound::search::spotlight_predicate(&q, false)
            );
            Ok(())
        }
        "latest" => {
            let n: usize = rest.first().map_or(Ok(10), |v| {
                v.parse().map_err(|_| "N must be a number".to_string())
            })?;
            let dir = dirs::download_dir().ok_or("no Downloads folder")?;
            let now = SystemTime::now();
            for h in downloads::latest(&dir, n) {
                println!(
                    "{:>9}  {:<14}  {}",
                    fmt::size(h.size),
                    fmt::ago(h.modified, now),
                    h.path.display()
                );
            }
            Ok(())
        }
        "dupes" => {
            let min = match take_value(&mut rest, "--min-size")? {
                Some(v) => query::parse(&format!("over {v}"), Local::now())
                    .min_size
                    .ok_or("bad --min-size, try 1mb")?,
                None => 1_000_000,
            };
            let roots: Vec<PathBuf> = if rest.is_empty() {
                dirs::home_dir().into_iter().collect()
            } else {
                rest.iter().map(PathBuf::from).collect()
            };
            let mut last = String::new();
            let groups = dupes::find(
                &roots,
                min,
                &AtomicBool::new(false),
                &mut |stage, done, total| {
                    let line = format!(
                        "{stage:?}: {done}{}",
                        if total > 0 {
                            format!("/{total}")
                        } else {
                            String::new()
                        }
                    );
                    if line != last {
                        eprint!("\r{line:<40}");
                        last = line;
                    }
                },
            );
            eprintln!();
            let mut total = 0;
            for g in &groups {
                total += g.reclaimable();
                println!(
                    "{} each, {} copies — keep:",
                    fmt::size(g.size),
                    g.files.len()
                );
                println!("  keep   {}", g.keeper().path.display());
                for f in g.extras() {
                    println!("  extra  {}", f.path.display());
                }
            }
            println!(
                "{} group(s); {} could be reclaimed",
                groups.len(),
                fmt::size(total)
            );
            Ok(())
        }
        "cleanup" => {
            let days: u64 = take_value(&mut rest, "--days")?.map_or(Ok(30), |v| {
                v.parse().map_err(|_| "--days must be a number".to_string())
            })?;
            let do_trash = take_flag(&mut rest, "--trash");
            let home = dirs::home_dir().ok_or("no home folder")?;
            let found = cleanup::scan(&home, SystemTime::now(), Duration::from_secs(days * 86_400));
            let total: u64 = found.iter().map(|c| c.size).sum();
            for c in &found {
                println!(
                    "{:>9}  {:<14}  {}",
                    fmt::size(c.size),
                    c.reason.label(),
                    c.path.display()
                );
            }
            println!("{} file(s), {}", found.len(), fmt::size(total));
            if do_trash && !found.is_empty() {
                let paths: Vec<PathBuf> = found.into_iter().map(|c| c.path).collect();
                cleanup::trash_all(&paths).map_err(|e| e.to_string())?;
                println!("Moved to the Trash.");
            } else if !found.is_empty() {
                println!("Nothing was changed. Re-run with --trash to move these to the Trash.");
            }
            Ok(())
        }
        "storage" => {
            let n: usize = rest.first().map_or(Ok(10), |v| {
                v.parse().map_err(|_| "N must be a number".to_string())
            })?;
            let home = dirs::home_dir().ok_or("no home folder")?;
            let rep = storage::scan(&home, n, &mut |_| {});
            println!("{} in {} files\n", fmt::size(rep.total_bytes), rep.files);
            for t in &rep.totals {
                let pct = if rep.total_bytes > 0 {
                    t.bytes as f64 * 100.0 / rep.total_bytes as f64
                } else {
                    0.0
                };
                println!(
                    "{:<11} {:>9}  {:>5.1}%  {} files",
                    t.category.label(),
                    fmt::size(t.bytes),
                    pct,
                    t.files
                );
            }
            if !rep.largest.is_empty() {
                println!("\nLargest files:");
            }
            for h in &rep.largest {
                println!("{:>9}  {}", fmt::size(h.size), h.path.display());
            }
            Ok(())
        }
        "-h" | "--help" | "help" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'. Try --help")),
    }
}
