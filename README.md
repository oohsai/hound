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

Hound also finds **duplicate files**, shows **where your storage went**, lists your **latest downloads**, and
**cleans up** old screenshots and installers. Nothing is ever deleted permanently: everything goes to the
Trash so you can put it back.

It lives in the menu bar and opens from anywhere with **Cmd+Shift+Space**.

## Features

* **Plain-English search** on Spotlight, with one-click filter chips (PDF, Images, Screenshots, Today, Over 10 MB…),
  tags showing exactly how your query was understood, and sorting by newest, oldest, largest, smallest or name.
* **Inspector** with an image thumbnail, size, date and kind, plus Open, Show in Finder, Copy path and Trash.
* **Duplicates**, **Clean up** and **Storage** (space per category with a stacked bar, and the largest files).
* **Saved searches** (right-click to remove) and **recent searches**.
* **Light, dark or system theme** and six accent colours, in an Apple-style design with vector icons.
* **Keyboard first**: Cmd+1 to Cmd+5 switch screens, Cmd+, opens Settings, Cmd+F focuses search, Up and Down
  move, Enter opens, Cmd+Enter shows in Finder, Esc clears.

> Hound is an original implementation inspired by the feature set of a Mac file-finder app. It shares no code,
> artwork or branding with it.

## Build and run

Needs a Mac and a [Rust toolchain](https://rustup.rs).

```bash
cargo run --release                          # the app
cargo run --release -- pdfs from last week   # open with a search already typed
cargo run --release --bin hound-cli -- search screenshots over 5 mb
cargo test                                   # 36 unit tests, run on any OS
cargo run --release -- --tab storage         # open straight to a screen (search, downloads, duplicates, cleanup, storage, settings)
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
* Saved searches, settings and recent searches are stored in `~/Library/Application Support/Hound/`.

Layout: `src/query.rs` (parser), `src/search.rs` (Spotlight and fallback), `src/dupes.rs`, `src/cleanup.rs`,
`src/downloads.rs`, `src/storage.rs`, `src/saved.rs`, `src/settings.rs`, `src/chips.rs` (all UI-free and
unit-tested), `src/app.rs` (state and background work), `src/views.rs` (screens), `src/theme.rs` and
`src/widgets.rs` (design system), `src/macos.rs` (menu-bar icon and global shortcut), `src/bin/hound-cli.rs`.

## Permissions

macOS will ask for access to Desktop, Documents, Downloads and removable volumes the first time Hound looks
there. If results seem to be missing, grant Hound **Full Disk Access** in System Settings, then Privacy & Security.

## Status and known gaps

Verified on Linux: all 36 unit tests pass, the CLI works end to end in a throwaway home folder (search,
duplicates, clean-up, real Trash), and the GUI launches and renders every screen in light and dark under a virtual display (including image
preview and the fallback for images that cannot be decoded).
The whole crate also type-checks and lints cleanly for `aarch64-apple-darwin` and `x86_64-apple-darwin`.

**Not yet run on a real Mac**, so these need a first-run check there: the Spotlight (`mdfind`) path,
the menu-bar icon, the Cmd+Shift+Space shortcut and waking the hidden window from it, moving files to the
Trash through `NSFileManager`, and `scripts/bundle.sh`. If the shortcut is taken by another app, the status
bar says so.

The app uses egui's bundled font, not San Francisco, so type is close to but not exactly the system look.

Not implemented: look-alike photo detection and "copy text from image" (both want Apple's Vision framework),
Shortcuts/Siri actions, drag-out of files to other apps, auto-update, and the `Contents` option matches words
inside files only through Spotlight.
