# Hound

Plain-English file search for macOS, written in Rust. Type what you mean and get files back:

```
pdfs from last week
screenshots over 5 mb
invoices from this year
"tax return" in documents
videos larger than 1.5 gb
files older than 90 days
```

Hound also finds **duplicate files**, lists your **latest downloads**, and **cleans up** old screenshots and
installers. Nothing is ever deleted permanently: everything goes to the Trash so you can put it back.

It lives in the menu bar and opens from anywhere with **Cmd+Shift+Space**.

> Hound is an original implementation inspired by the feature set of a Mac file-finder app. It shares no code,
> artwork or branding with it.

## Build and run

Needs a Mac and a [Rust toolchain](https://rustup.rs).

```bash
cargo run --release                          # the app
cargo run --release -- pdfs from last week   # open with a search already typed
cargo run --release --bin hound-cli -- search screenshots over 5 mb
cargo test                                   # 27 unit tests, run on any OS
```

Build a universal (Apple Silicon + Intel) `Hound.app` and `Hound.dmg`:

```bash
scripts/bundle.sh
HOUND_BUNDLE_ID=com.yourname.hound HOUND_SIGN_IDENTITY="Developer ID Application: …" scripts/bundle.sh
```

By default the app is ad-hoc signed, so the first launch needs right-click, then Open. To share it
with other people, sign with a Developer ID and notarize it.

## What it understands

| You type | Meaning |
|---|---|
| `pdf`, `pdfs`, `png`, `docx`, `zips`… | that file extension |
| `screenshots`, `photos`, `videos`, `music`, `documents`, `spreadsheets`, `slides`, `archives`, `installers` | a category |
| `today`, `yesterday`, `this week/month/year` | since the start of that period |
| `last week`, `last month`, `last 3 days`, `past 2 weeks` | a rolling window back from now (month = 30 days) |
| `last year`, `2024` | that calendar year |
| `older than 30 days` | not modified since |
| `over 5 mb`, `larger than 1.5gb`, `under 200kb`, `>5mb` | file size (decimal units, like Finder) |
| `in downloads`, `on desktop`, `in documents`, `in pictures` | limit to a folder |
| `"project plan"` | an exact phrase in the file name |
| anything else | words that must appear in the file name (`invoices` also matches `invoice`) |

`hound-cli explain <words>` shows exactly how a search was understood and the Spotlight query it produces.

## How it works

* **Search** runs on Spotlight's index via `mdfind`, so it is instant. If Spotlight indexing is switched off,
  or `mdfind` fails, Hound falls back to scanning the disk itself (slower, but it works).
* **Duplicates**: group by size, then hash a head/tail sample, then confirm with a full BLAKE3 hash. Hard links
  are not reported as duplicates. The oldest copy is kept.
* **Clean up**: screenshots (`Screenshot …`, `Screen Shot …`) and `.dmg`/`.pkg` installers older than N days,
  in Desktop, Pictures and Downloads.
* The window can be closed and Hound keeps running in the menu bar. Choose **Quit Hound** from the menu-bar
  icon to exit.
* Saved searches are stored in `~/Library/Application Support/Hound/saved.json`.

Layout: `src/query.rs` (parser), `src/search.rs` (Spotlight and fallback), `src/dupes.rs`, `src/cleanup.rs`,
`src/downloads.rs`, `src/saved.rs` (all UI-free and unit-tested), `src/main.rs` (egui app), `src/macos.rs`
(menu-bar icon and global shortcut), `src/bin/hound-cli.rs`.

## Permissions

macOS will ask for access to Desktop, Documents, Downloads and removable volumes the first time Hound looks
there. If results seem to be missing, grant Hound **Full Disk Access** in System Settings, then Privacy & Security.

## Status and known gaps

Verified on Linux: all unit tests pass, the CLI works end to end in a throwaway home folder (search,
duplicates, clean-up, real Trash), and the GUI launches and renders every tab under a virtual display.
The whole crate also type-checks and lints cleanly for `aarch64-apple-darwin` and `x86_64-apple-darwin`.

**Not yet run on a real Mac**, so these need a first-run check there: the Spotlight (`mdfind`) path,
the menu-bar icon, the Cmd+Shift+Space shortcut and waking the hidden window from it, moving files to the
Trash through `NSFileManager`, and `scripts/bundle.sh`. If the shortcut is taken by another app, the status
bar says so.

Not implemented: look-alike photo detection and "copy text from image" (both want Apple's Vision framework),
Shortcuts/Siri actions, drag-out of files to other apps, auto-update, and the `Contents` option matches words
inside files only through Spotlight.
