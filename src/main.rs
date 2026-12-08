//! Hound: the desktop app.

#[cfg(target_os = "macos")]
mod macos;

use chrono::Local;
use eframe::egui::{self, Key, Modifiers, RichText, text::LayoutJob};
use hound::cleanup::{self, Candidate};
use hound::dupes::{self, DupeGroup};
use hound::saved::{self, SavedSearches};
use hound::search::{AutoSearcher, FileHit};
use hound::{Searcher, downloads, fmt, query, system};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

const DEBOUNCE: Duration = Duration::from_millis(120);
const MAX_RESULTS: usize = 300;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Search,
    Downloads,
    Duplicates,
    Cleanup,
}

enum Msg {
    Results {
        generation: u64,
        hits: Vec<FileHit>,
        error: Option<String>,
    },
    Downloads(Vec<FileHit>),
    DupeProgress(String),
    DupeDone(Vec<DupeGroup>),
    CleanupDone(Vec<Candidate>),
}

enum Action {
    Open(PathBuf),
    Reveal(PathBuf),
    CopyPath(PathBuf),
    Trash(PathBuf),
}

struct App {
    tab: Tab,
    // search
    input: String,
    last_run: Option<String>,
    last_edit: Instant,
    contents: bool,
    results: Vec<FileHit>,
    selected: usize,
    scroll_to_selected: bool,
    understood: String,
    generation: Arc<AtomicU64>,
    focus_input: bool,
    // downloads
    downloads: Vec<FileHit>,
    dl_selected: usize,
    // duplicates
    dupe_groups: Vec<DupeGroup>,
    dupe_selected: HashSet<PathBuf>,
    dupe_running: bool,
    dupe_cancel: Arc<AtomicBool>,
    dupe_status: String,
    dupe_min_mb: f64,
    // cleanup
    clean_items: Vec<Candidate>,
    clean_selected: HashSet<PathBuf>,
    clean_days: u32,
    clean_scanned: bool,
    // saved searches
    saved: SavedSearches,
    saved_path: Option<PathBuf>,
    // plumbing
    status: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    quitting: bool,
    #[cfg(target_os = "macos")]
    shell: Option<macos::Shell>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        let (tx, rx) = channel();
        let saved_path = saved::default_path();
        let saved = saved_path
            .as_deref()
            .map(SavedSearches::load)
            .unwrap_or_default();

        #[allow(unused_mut)]
        let mut status = String::new();
        #[cfg(target_os = "macos")]
        let shell = match macos::Shell::install(&cc.egui_ctx) {
            Ok(s) => {
                if let Some(e) = &s.hotkey_error {
                    status = e.clone();
                }
                Some(s)
            }
            Err(e) => {
                status = format!("Menu-bar icon unavailable: {e}");
                None
            }
        };
        #[cfg(not(target_os = "macos"))]
        let _ = cc;

        App {
            tab: launch.tab,
            input: launch.query,
            last_run: None,
            last_edit: Instant::now(),
            contents: false,
            results: Vec::new(),
            selected: 0,
            scroll_to_selected: false,
            understood: String::new(),
            generation: Arc::new(AtomicU64::new(0)),
            focus_input: true,
            downloads: Vec::new(),
            dl_selected: 0,
            dupe_groups: Vec::new(),
            dupe_selected: HashSet::new(),
            dupe_running: false,
            dupe_cancel: Arc::new(AtomicBool::new(false)),
            dupe_status: String::new(),
            dupe_min_mb: 1.0,
            clean_items: Vec::new(),
            clean_selected: HashSet::new(),
            clean_days: 30,
            clean_scanned: false,
            saved,
            saved_path,
            status,
            tx,
            rx,
            quitting: false,
            #[cfg(target_os = "macos")]
            shell,
        }
    }

    fn has_shell(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.shell.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    // ---- background work -------------------------------------------------------------------

    fn run_search(&mut self, ctx: &egui::Context) {
        self.last_run = Some(self.input.clone());
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let q = query::parse(&self.input, Local::now());
        self.understood = q.describe();
        self.selected = 0;
        if q.is_empty() {
            // nothing typed: show what just arrived in Downloads
            self.results = dirs::download_dir()
                .map(|d| downloads::latest(&d, 40))
                .unwrap_or_default();
            self.status = if self.results.is_empty() {
                String::new()
            } else {
                "Recent downloads".into()
            };
            return;
        }
        self.status = "Searching…".into();
        let (tx, ctx, contents) = (self.tx.clone(), ctx.clone(), self.contents);
        std::thread::spawn(move || {
            let res = AutoSearcher {
                search_contents: contents,
            }
            .search(&q, MAX_RESULTS);
            let (hits, error) = match res {
                Ok(h) => (h, None),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            let _ = tx.send(Msg::Results {
                generation,
                hits,
                error,
            });
            ctx.request_repaint();
        });
    }

    fn load_downloads(&mut self, ctx: &egui::Context) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let hits = dirs::download_dir()
                .map(|d| downloads::latest(&d, 60))
                .unwrap_or_default();
            let _ = tx.send(Msg::Downloads(hits));
            ctx.request_repaint();
        });
    }

    fn start_dupe_scan(&mut self, ctx: &egui::Context) {
        let Some(home) = dirs::home_dir() else { return };
        self.dupe_running = true;
        self.dupe_groups.clear();
        self.dupe_selected.clear();
        self.dupe_status = "Starting…".into();
        self.dupe_cancel = Arc::new(AtomicBool::new(false));
        let (tx, ctx, cancel) = (self.tx.clone(), ctx.clone(), self.dupe_cancel.clone());
        let min = (self.dupe_min_mb * 1e6) as u64;
        std::thread::spawn(move || {
            let mut last = Instant::now();
            let groups = dupes::find(&[home], min, &cancel, &mut |stage, done, total| {
                if last.elapsed() > Duration::from_millis(100) {
                    last = Instant::now();
                    let label = match stage {
                        dupes::Stage::Scanning => "Scanning folders",
                        dupes::Stage::Sampling => "Comparing file sizes and samples",
                        dupes::Stage::Hashing => "Confirming identical contents",
                    };
                    let text = if total > 0 {
                        format!("{label}: {done} of {total}")
                    } else {
                        format!("{label}: {done} files")
                    };
                    let _ = tx.send(Msg::DupeProgress(text));
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(Msg::DupeDone(groups));
            ctx.request_repaint();
        });
    }

    fn start_cleanup_scan(&mut self, ctx: &egui::Context) {
        let Some(home) = dirs::home_dir() else { return };
        let (tx, ctx, days) = (self.tx.clone(), ctx.clone(), self.clean_days as u64);
        std::thread::spawn(move || {
            let items = cleanup::scan(&home, SystemTime::now(), Duration::from_secs(days * 86_400));
            let _ = tx.send(Msg::CleanupDone(items));
            ctx.request_repaint();
        });
    }

    fn drain_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Results {
                    generation,
                    hits,
                    error,
                } => {
                    if generation != self.generation.load(Ordering::SeqCst) {
                        continue; // a newer search superseded this one
                    }
                    self.status = match &error {
                        Some(e) => format!("Search failed: {e}"),
                        None if hits.is_empty() => "No files match.".into(),
                        None => format!(
                            "{} result{}",
                            hits.len(),
                            if hits.len() == 1 { "" } else { "s" }
                        ),
                    };
                    self.results = hits;
                    self.scroll_to_selected = true;
                }
                Msg::Downloads(h) => self.downloads = h,
                Msg::DupeProgress(s) => self.dupe_status = s,
                Msg::DupeDone(groups) => {
                    self.dupe_running = false;
                    self.dupe_selected = groups
                        .iter()
                        .flat_map(|g| g.extras().iter().map(|f| f.path.clone()))
                        .collect();
                    self.dupe_status = if groups.is_empty() {
                        "No duplicates found.".into()
                    } else {
                        String::new()
                    };
                    self.dupe_groups = groups;
                }
                Msg::CleanupDone(items) => {
                    self.clean_selected = items.iter().map(|c| c.path.clone()).collect();
                    self.clean_items = items;
                    self.clean_scanned = true;
                }
            }
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Open(p) => {
                if let Err(e) = system::open(&p) {
                    self.status = format!("Could not open: {e}");
                }
            }
            Action::Reveal(p) => {
                if let Err(e) = system::reveal(&p) {
                    self.status = format!("Could not reveal: {e}");
                }
            }
            Action::CopyPath(p) => {
                // handled in ui() where a context is at hand
                self.status = format!("Copied {}", p.display());
            }
            Action::Trash(p) => match cleanup::trash_all(std::slice::from_ref(&p)) {
                Ok(()) => {
                    self.results.retain(|h| h.path != p);
                    self.downloads.retain(|h| h.path != p);
                    self.status = "Moved to the Trash.".into();
                }
                Err(e) => self.status = format!("Could not move to Trash: {e}"),
            },
        }
    }

    fn trash_many(&mut self, paths: Vec<PathBuf>) {
        match cleanup::trash_all(&paths) {
            Ok(()) => {
                let gone: HashSet<&PathBuf> = paths.iter().collect();
                for g in &mut self.dupe_groups {
                    g.files.retain(|f| !gone.contains(&f.path));
                }
                self.dupe_groups.retain(|g| g.files.len() > 1);
                self.dupe_selected.retain(|p| !gone.contains(p));
                self.clean_items.retain(|c| !gone.contains(&c.path));
                self.clean_selected.retain(|p| !gone.contains(p));
                self.status = format!(
                    "Moved {} file(s) to the Trash. You can put them back from there.",
                    paths.len()
                );
            }
            Err(e) => self.status = format!("Could not move to Trash: {e}"),
        }
    }

    #[cfg(target_os = "macos")]
    fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
}

// ---- rendering helpers ----------------------------------------------------------------------

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn parent_display(p: &Path) -> String {
    let parent = p.parent().unwrap_or(p);
    match dirs::home_dir().and_then(|h| parent.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(rel) if rel.as_os_str().is_empty() => "~".into(),
        Some(rel) => format!("~/{}", rel.display()),
        None => parent.display().to_string(),
    }
}

fn two_line(ui: &egui::Ui, title: &str, subtitle: &str, selected: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = egui::FontId::proportional(12.5);
    let title_color = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().strong_text_color()
    };
    let sub_color = if selected {
        ui.visuals().selection.stroke.color.gamma_multiply(0.85)
    } else {
        ui.visuals().weak_text_color()
    };
    job.append(
        title,
        0.0,
        egui::TextFormat {
            font_id: body,
            color: title_color,
            ..Default::default()
        },
    );
    job.append(
        &format!("\n{subtitle}"),
        0.0,
        egui::TextFormat {
            font_id: small,
            color: sub_color,
            ..Default::default()
        },
    );
    job
}

/// A scrolling, keyboard-selectable list of files. Returns an action for the caller to apply.
fn file_list(
    ui: &mut egui::Ui,
    hits: &[FileHit],
    selected: &mut usize,
    scroll_to: &mut bool,
) -> Option<Action> {
    let mut action = None;
    let now = SystemTime::now();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (i, hit) in hits.iter().enumerate() {
                let sub = format!(
                    "{} · {} · {}",
                    parent_display(&hit.path),
                    fmt::size(hit.size),
                    fmt::ago(hit.modified, now)
                );
                let job = two_line(ui, &file_name(&hit.path), &sub, i == *selected);
                let resp = ui.add(
                    egui::Button::selectable(i == *selected, job)
                        .min_size(egui::vec2(ui.available_width(), 0.0)),
                );
                if resp.clicked() {
                    *selected = i;
                }
                if resp.double_clicked() {
                    action = Some(Action::Open(hit.path.clone()));
                }
                if i == *selected && *scroll_to {
                    resp.scroll_to_me(None);
                    *scroll_to = false;
                }
                resp.context_menu(|ui| {
                    if ui.button("Open").clicked() {
                        action = Some(Action::Open(hit.path.clone()));
                        ui.close();
                    }
                    if ui.button("Show in Finder").clicked() {
                        action = Some(Action::Reveal(hit.path.clone()));
                        ui.close();
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(hit.path.display().to_string());
                        action = Some(Action::CopyPath(hit.path.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Move to Trash").clicked() {
                        action = Some(Action::Trash(hit.path.clone()));
                        ui.close();
                    }
                });
            }
        });
    action
}

fn details(ui: &mut egui::Ui, hit: &FileHit) -> Option<Action> {
    let mut action = None;
    ui.add_space(6.0);
    ui.label(RichText::new(file_name(&hit.path)).heading());
    ui.add_space(4.0);
    ui.label(RichText::new(parent_display(&hit.path)).weak());
    ui.add_space(8.0);
    let kind = hit
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| "—".into());
    for (k, v) in [
        ("Size", fmt::size(hit.size)),
        ("Modified", fmt::date(hit.modified)),
        ("Kind", kind),
    ] {
        ui.label(RichText::new(k).weak().small());
        ui.label(v);
        ui.add_space(4.0);
    }
    ui.add_space(12.0);
    if ui.button("Open  (Enter)").clicked() {
        action = Some(Action::Open(hit.path.clone()));
    }
    if ui.button("Show in Finder  (Cmd+Enter)").clicked() {
        action = Some(Action::Reveal(hit.path.clone()));
    }
    if ui.button("Move to Trash").clicked() {
        action = Some(Action::Trash(hit.path.clone()));
    }
    action
}

impl eframe::App for App {
    /// Runs on every repaint request, including while the window is hidden. This is where
    /// menu-bar and global-shortcut events are handled.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_messages();

        #[cfg(target_os = "macos")]
        {
            let mut events = Vec::new();
            if let Some(shell) = &self.shell {
                while let Ok(ev) = shell.rx.try_recv() {
                    events.push(ev);
                }
            }
            for ev in events {
                match ev {
                    macos::ShellEvent::Show => {
                        self.show_window(ctx);
                        self.focus_input = true;
                    }
                    macos::ShellEvent::Toggle => {
                        let visible = ctx.input(|i| i.viewport().focused.unwrap_or(false));
                        if visible {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                        } else {
                            self.show_window(ctx);
                            self.focus_input = true;
                            self.tab = Tab::Search;
                        }
                    }
                    macos::ShellEvent::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }

        // Closing the window keeps Hound alive in the menu bar, so the shortcut keeps working.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.has_shell() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // First frame: run the empty search so recents show immediately.
        if self.last_run.is_none() {
            self.run_search(&ctx);
        }

        // ---- keyboard ----
        let mut action: Option<Action> = None;
        if self.tab == Tab::Search || self.tab == Tab::Downloads {
            let list_len = if self.tab == Tab::Search {
                self.results.len()
            } else {
                self.downloads.len()
            };
            let sel = if self.tab == Tab::Search {
                &mut self.selected
            } else {
                &mut self.dl_selected
            };
            let (down, up, enter, cmd_enter) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::COMMAND, Key::Enter),
                )
            });
            if down && *sel + 1 < list_len {
                *sel += 1;
                self.scroll_to_selected = true;
            }
            if up && *sel > 0 {
                *sel -= 1;
                self.scroll_to_selected = true;
            }
            let current = if self.tab == Tab::Search {
                self.results.get(self.selected)
            } else {
                self.downloads.get(self.dl_selected)
            };
            if let Some(h) = current {
                if cmd_enter {
                    action = Some(Action::Reveal(h.path.clone()));
                } else if enter {
                    action = Some(Action::Open(h.path.clone()));
                }
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if !self.input.is_empty() {
                self.input.clear();
                self.last_edit = Instant::now();
            } else if self.has_shell() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.tab = Tab::Search;
            self.focus_input = true;
        }

        // ---- sidebar ----
        egui::Panel::left("nav")
            .default_size(190.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("Hound").heading());
                ui.add_space(8.0);
                let before = self.tab;
                ui.selectable_value(&mut self.tab, Tab::Search, "Search");
                ui.selectable_value(&mut self.tab, Tab::Downloads, "Downloads");
                ui.selectable_value(&mut self.tab, Tab::Duplicates, "Duplicates");
                ui.selectable_value(&mut self.tab, Tab::Cleanup, "Clean up");
                if before != self.tab {
                    match self.tab {
                        Tab::Downloads => self.load_downloads(&ctx),
                        Tab::Cleanup if !self.clean_scanned => self.start_cleanup_scan(&ctx),
                        Tab::Search => self.focus_input = true,
                        _ => {}
                    }
                }
                ui.add_space(14.0);
                ui.label(RichText::new("Saved searches").weak());
                let mut load = None;
                let mut remove = None;
                for s in &self.saved.items {
                    ui.horizontal(|ui| {
                        if ui.link(&s.name).clicked() {
                            load = Some(s.query.clone());
                        }
                        if ui.small_button("×").on_hover_text("Remove").clicked() {
                            remove = Some(s.name.clone());
                        }
                    });
                }
                if self.saved.items.is_empty() {
                    ui.label(
                        RichText::new("Press Save next to a search to keep it here.")
                            .weak()
                            .small(),
                    );
                }
                if let Some(q) = load {
                    self.input = q;
                    self.tab = Tab::Search;
                    self.last_edit = Instant::now() - DEBOUNCE;
                }
                if let Some(name) = remove {
                    self.saved.remove(&name);
                    if let Some(p) = &self.saved_path {
                        let _ = self.saved.save(p);
                    }
                }
            });

        // ---- status bar ----
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&self.status).weak());
                if self.tab == Tab::Search && !self.understood.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(format!("Understood: {}", self.understood)).weak());
                }
            });
        });

        // ---- main area ----
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Search => {
                ui.horizontal(|ui| {
                    let edit = egui::TextEdit::singleline(&mut self.input)
                        .hint_text("Search, or try “pdfs from last week”")
                        .font(egui::TextStyle::Heading)
                        .desired_width((ui.available_width() - 190.0).max(120.0));
                    let resp = ui.add(edit);
                    if self.focus_input {
                        resp.request_focus();
                        self.focus_input = false;
                    }
                    if resp.changed() {
                        self.last_edit = Instant::now();
                    }
                    let can_save = !self.input.trim().is_empty();
                    if ui.add_enabled(can_save, egui::Button::new("Save")).on_hover_text("Keep this search in the sidebar").clicked() {
                        let name = self.input.trim().to_string();
                        self.saved.upsert(&name, &name);
                        if let Some(p) = &self.saved_path
                            && let Err(e) = self.saved.save(p)
                        {
                            self.status = format!("Could not save: {e}");
                        }
                    }
                    if ui.checkbox(&mut self.contents, "Contents").on_hover_text("Also search inside files").changed() {
                        self.last_run = Some(String::from("\u{0}")); // differs from any input, forces a re-run
                        self.last_edit = Instant::now() - DEBOUNCE;
                    }
                });
                ui.add_space(6.0);

                // debounce
                if self.last_run.as_deref() != Some(self.input.as_str()) {
                    if self.last_edit.elapsed() >= DEBOUNCE {
                        self.run_search(&ctx);
                    } else {
                        ctx.request_repaint_after(DEBOUNCE);
                    }
                }

                if self.results.is_empty() && !self.input.trim().is_empty() && !self.status.starts_with("Searching") {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Nothing found").heading());
                        ui.label(RichText::new("Try “pdfs from last week”, “screenshots over 5 mb” or “invoices this year”.").weak());
                    });
                } else {
                    let selected_hit = self.results.get(self.selected).cloned();
                    egui::Panel::right("detail").default_size(270.0).min_size(200.0).show(ui, |ui| {
                        if let Some(h) = &selected_hit {
                            if let Some(a) = details(ui, h) {
                                action = Some(a);
                            }
                        } else {
                            ui.add_space(20.0);
                            ui.label(RichText::new("Select a file to see its details.").weak());
                        }
                    });
                    egui::CentralPanel::default().show(ui, |ui| {
                        if let Some(a) = file_list(ui, &self.results, &mut self.selected, &mut self.scroll_to_selected) {
                            action = Some(a);
                        }
                    });
                }
            }
            Tab::Downloads => {
                ui.heading("Latest downloads");
                ui.label(RichText::new("Double-click to open, or press Enter.").weak());
                ui.add_space(6.0);
                if self.downloads.is_empty() {
                    ui.label(RichText::new("Nothing in Downloads yet.").weak());
                } else if let Some(a) = file_list(ui, &self.downloads, &mut self.dl_selected, &mut self.scroll_to_selected) {
                    action = Some(a);
                }
            }
            Tab::Duplicates => self.duplicates_ui(ui, &ctx),
            Tab::Cleanup => self.cleanup_ui(ui, &ctx),
        });

        if let Some(a) = action {
            self.apply(a);
        }
    }
}

impl App {
    fn duplicates_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Duplicate files");
        ui.label(RichText::new("Finds files with identical contents across your home folder. One copy of each is always kept.").weak());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.dupe_running, |ui| {
                ui.label("Ignore files smaller than");
                ui.add(
                    egui::DragValue::new(&mut self.dupe_min_mb)
                        .range(0.0..=10_000.0)
                        .speed(0.1)
                        .suffix(" MB"),
                );
                if ui.button("Scan").clicked() {
                    self.start_dupe_scan(ctx);
                }
            });
            if self.dupe_running && ui.button("Cancel").clicked() {
                self.dupe_cancel.store(true, Ordering::SeqCst);
            }
            if self.dupe_running {
                ui.spinner();
            }
            ui.label(RichText::new(&self.dupe_status).weak());
        });
        ui.add_space(6.0);
        if self.dupe_groups.is_empty() {
            return;
        }
        let total: u64 = self
            .dupe_groups
            .iter()
            .flat_map(|g| g.extras().iter().map(|_| g.size))
            .sum();
        let chosen: Vec<PathBuf> = self.dupe_selected.iter().cloned().collect();
        let chosen_bytes: u64 = self
            .dupe_groups
            .iter()
            .map(|g| {
                g.size
                    * g.extras()
                        .iter()
                        .filter(|f| self.dupe_selected.contains(&f.path))
                        .count() as u64
            })
            .sum();
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} groups · up to {} to reclaim",
                self.dupe_groups.len(),
                fmt::size(total)
            ));
            let label = format!(
                "Move {} selected to Trash ({})",
                chosen.len(),
                fmt::size(chosen_bytes)
            );
            if ui
                .add_enabled(!chosen.is_empty(), egui::Button::new(label))
                .clicked()
            {
                self.trash_many(chosen);
            }
        });
        ui.separator();
        let mut toggles: Vec<(PathBuf, bool)> = Vec::new();
        let mut reveal = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (gi, g) in self.dupe_groups.iter().enumerate() {
                    let header = format!(
                        "{} · {} copies · {} each",
                        file_name(&g.keeper().path),
                        g.files.len(),
                        fmt::size(g.size)
                    );
                    egui::CollapsingHeader::new(header)
                        .id_salt(gi)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Keep").strong());
                                if ui.link(format!("{}", g.keeper().path.display())).clicked() {
                                    reveal = Some(g.keeper().path.clone());
                                }
                            });
                            for f in g.extras() {
                                let mut on = self.dupe_selected.contains(&f.path);
                                if ui.checkbox(&mut on, f.path.display().to_string()).changed() {
                                    toggles.push((f.path.clone(), on));
                                }
                            }
                        });
                }
            });
        for (p, on) in toggles {
            if on {
                self.dupe_selected.insert(p);
            } else {
                self.dupe_selected.remove(&p);
            }
        }
        if let Some(p) = reveal {
            self.apply(Action::Reveal(p));
        }
    }

    fn cleanup_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Clean up");
        ui.label(RichText::new("Old screenshots and installers. Files only ever go to the Trash, so you can put them back.").weak());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Older than");
            ui.add(
                egui::DragValue::new(&mut self.clean_days)
                    .range(1..=3650)
                    .suffix(" days"),
            );
            if ui.button("Rescan").clicked() {
                self.start_cleanup_scan(ctx);
            }
        });
        ui.add_space(6.0);
        if self.clean_items.is_empty() {
            ui.label(
                RichText::new(if self.clean_scanned {
                    "Nothing to clean up here. Your Mac looks tidy."
                } else {
                    "Scanning…"
                })
                .weak(),
            );
            return;
        }
        let chosen: Vec<PathBuf> = self
            .clean_items
            .iter()
            .filter(|c| self.clean_selected.contains(&c.path))
            .map(|c| c.path.clone())
            .collect();
        let bytes: u64 = self
            .clean_items
            .iter()
            .filter(|c| self.clean_selected.contains(&c.path))
            .map(|c| c.size)
            .sum();
        let label = format!(
            "Move {} selected to Trash ({})",
            chosen.len(),
            fmt::size(bytes)
        );
        if ui
            .add_enabled(!chosen.is_empty(), egui::Button::new(label))
            .clicked()
        {
            self.trash_many(chosen);
        }
        ui.separator();
        let mut toggles: Vec<(PathBuf, bool)> = Vec::new();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for c in &self.clean_items {
                    let mut on = self.clean_selected.contains(&c.path);
                    let text = format!(
                        "{}  ·  {}  ·  {}  ·  {}",
                        file_name(&c.path),
                        c.reason.label(),
                        fmt::size(c.size),
                        parent_display(&c.path)
                    );
                    if ui.checkbox(&mut on, text).changed() {
                        toggles.push((c.path.clone(), on));
                    }
                }
            });
        for (p, on) in toggles {
            if on {
                self.clean_selected.insert(p);
            } else {
                self.clean_selected.remove(&p);
            }
        }
    }
}

/// `hound [--tab search|downloads|duplicates|cleanup] [--scan] [search words…]`
struct Launch {
    tab: Tab,
    query: String,
    scan: bool,
}

fn parse_launch(args: impl Iterator<Item = String>) -> Launch {
    let mut launch = Launch {
        tab: Tab::Search,
        query: String::new(),
        scan: false,
    };
    let mut words = Vec::new();
    let mut args = args.peekable();
    while let Some(a) = args.next() {
        if a == "--tab" {
            launch.tab = match args.next().as_deref() {
                Some("downloads") => Tab::Downloads,
                Some("duplicates") => Tab::Duplicates,
                Some("cleanup") => Tab::Cleanup,
                _ => Tab::Search,
            };
        } else if a == "--scan" {
            launch.scan = true;
        } else if !a.starts_with("-psn_") {
            // (macOS may pass a process-serial-number argument when launching from Finder)
            words.push(a);
        }
    }
    launch.query = words.join(" ");
    launch
}

fn main() -> eframe::Result {
    let launch = parse_launch(std::env::args().skip(1));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hound")
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([680.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Hound",
        options,
        Box::new(move |cc| {
            let scan = launch.scan;
            let mut app = App::new(cc, launch);
            match app.tab {
                Tab::Downloads => app.load_downloads(&cc.egui_ctx),
                Tab::Cleanup => app.start_cleanup_scan(&cc.egui_ctx),
                Tab::Duplicates if scan => app.start_dupe_scan(&cc.egui_ctx),
                _ => {}
            }
            Ok(Box::new(app))
        }),
    )
}
