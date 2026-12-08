//! Application state, background work and the top-level frame.

#[cfg(target_os = "macos")]
use crate::macos;
use crate::theme::{self, Palette};
use crate::widgets::{self, Icon};
use chrono::Local;
use eframe::egui::{self, Key, Margin, Modifiers, RichText};
use hound::cleanup::{self, Candidate};
use hound::dupes::{self, DupeGroup};
use hound::saved::{self, SavedSearches};
use hound::search::{AutoSearcher, FileHit, SortKey, sort_hits};
use hound::settings::{self, Settings};
use hound::storage::{self, StorageReport};
use hound::{Searcher, downloads, query, system};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

pub const DEBOUNCE: Duration = Duration::from_millis(120);
const MAX_RESULTS: usize = 500;

#[derive(PartialEq, Clone, Copy)]
pub enum Tab {
    Search,
    Downloads,
    Duplicates,
    Cleanup,
    Storage,
    Settings,
}

pub enum Msg {
    Results {
        generation: u64,
        query: String,
        hits: Vec<FileHit>,
        error: Option<String>,
    },
    Downloads(Vec<FileHit>),
    DupeProgress(String),
    DupeDone(Vec<DupeGroup>),
    CleanupDone(Vec<Candidate>),
    StorageProgress(usize),
    StorageDone(Box<StorageReport>),
}

pub enum Action {
    Open(PathBuf),
    Reveal(PathBuf),
    CopyPath(PathBuf),
    Trash(PathBuf),
}

pub struct App {
    pub tab: Tab,
    // search
    pub input: String,
    pub last_run: Option<String>,
    pub last_edit: Instant,
    pub contents: bool,
    pub sort: SortKey,
    pub results: Vec<FileHit>,
    pub pills: Vec<String>,
    pub selected: usize,
    pub scroll_to_selected: bool,
    pub searching: bool,
    pub generation: Arc<AtomicU64>,
    pub focus_input: bool,
    // downloads
    pub downloads: Vec<FileHit>,
    pub dl_selected: usize,
    // duplicates
    pub dupe_groups: Vec<DupeGroup>,
    pub dupe_selected: HashSet<PathBuf>,
    pub dupe_running: bool,
    pub dupe_cancel: Arc<AtomicBool>,
    pub dupe_status: String,
    pub dupe_min_mb: f64,
    pub dupe_done: bool,
    // cleanup
    pub clean_items: Vec<Candidate>,
    pub clean_selected: HashSet<PathBuf>,
    pub clean_days: u32,
    pub clean_scanned: bool,
    // storage
    pub storage: Option<StorageReport>,
    pub storage_running: bool,
    pub storage_progress: usize,
    pub storage_selected: usize,
    // persistence
    pub saved: SavedSearches,
    pub saved_path: Option<PathBuf>,
    pub settings: Settings,
    pub settings_path: Option<PathBuf>,
    // plumbing
    pub status: String,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub quitting: bool,
    #[cfg(target_os = "macos")]
    pub shell: Option<macos::Shell>,
}

/// `hound [--tab search|downloads|duplicates|cleanup|storage|settings] [--scan] [search words…]`
pub struct Launch {
    pub tab: Tab,
    pub query: String,
    pub scan: bool,
}

pub fn parse_launch(args: impl Iterator<Item = String>) -> Launch {
    let mut launch = Launch {
        tab: Tab::Search,
        query: String::new(),
        scan: false,
    };
    let mut words = Vec::new();
    let mut args = args;
    while let Some(a) = args.next() {
        if a == "--tab" {
            launch.tab = match args.next().as_deref() {
                Some("downloads") => Tab::Downloads,
                Some("duplicates") => Tab::Duplicates,
                Some("cleanup") => Tab::Cleanup,
                Some("storage") => Tab::Storage,
                Some("settings") => Tab::Settings,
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

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let (tx, rx) = channel();
        let saved_path = saved::default_path();
        let saved = saved_path
            .as_deref()
            .map(SavedSearches::load)
            .unwrap_or_default();
        let settings_path = settings::default_path();
        let settings = settings_path
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default();
        theme::apply(&cc.egui_ctx, &settings);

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

        App {
            tab: launch.tab,
            input: launch.query,
            last_run: None,
            last_edit: Instant::now(),
            contents: settings.contents_default,
            sort: SortKey::Newest,
            results: Vec::new(),
            pills: Vec::new(),
            selected: 0,
            scroll_to_selected: false,
            searching: false,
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
            dupe_done: false,
            clean_items: Vec::new(),
            clean_selected: HashSet::new(),
            clean_days: 30,
            clean_scanned: false,
            storage: None,
            storage_running: false,
            storage_progress: 0,
            storage_selected: 0,
            saved,
            saved_path,
            settings,
            settings_path,
            status,
            tx,
            rx,
            quitting: false,
            #[cfg(target_os = "macos")]
            shell,
        }
    }

    /// Kick off whatever the starting tab needs.
    pub fn enter_tab(&mut self, ctx: &egui::Context, scan: bool) {
        match self.tab {
            Tab::Downloads => self.load_downloads(ctx),
            Tab::Cleanup if !self.clean_scanned => self.start_cleanup_scan(ctx),
            Tab::Duplicates if scan && !self.dupe_running => self.start_dupe_scan(ctx),
            Tab::Storage if self.storage.is_none() && !self.storage_running => {
                self.start_storage_scan(ctx)
            }
            Tab::Search => self.focus_input = true,
            _ => {}
        }
    }

    pub fn goto(&mut self, ctx: &egui::Context, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.enter_tab(ctx, false);
        }
    }

    pub fn has_shell(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.shell.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub fn save_settings(&mut self) {
        if let Some(p) = &self.settings_path
            && let Err(e) = self.settings.save(p)
        {
            self.status = format!("Could not save settings: {e}");
        }
    }

    pub fn save_saved(&mut self) {
        if let Some(p) = &self.saved_path
            && let Err(e) = self.saved.save(p)
        {
            self.status = format!("Could not save: {e}");
        }
    }

    // ---- background work -------------------------------------------------------------------

    pub fn run_search(&mut self, ctx: &egui::Context) {
        self.last_run = Some(self.input.clone());
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let q = query::parse(&self.input, Local::now());
        self.pills = q.pills();
        self.selected = 0;
        if q.is_empty() {
            // nothing typed: show what just arrived in Downloads
            self.searching = false;
            self.results = dirs::download_dir()
                .map(|d| downloads::latest(&d, 40))
                .unwrap_or_default();
            self.status = String::new();
            return;
        }
        self.searching = true;
        self.status = "Searching…".into();
        let (tx, ctx, contents, text) = (
            self.tx.clone(),
            ctx.clone(),
            self.contents,
            self.input.clone(),
        );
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
                query: text,
                hits,
                error,
            });
            ctx.request_repaint();
        });
    }

    pub fn load_downloads(&mut self, ctx: &egui::Context) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let hits = dirs::download_dir()
                .map(|d| downloads::latest(&d, 80))
                .unwrap_or_default();
            let _ = tx.send(Msg::Downloads(hits));
            ctx.request_repaint();
        });
    }

    pub fn start_dupe_scan(&mut self, ctx: &egui::Context) {
        let Some(home) = dirs::home_dir() else { return };
        self.dupe_running = true;
        self.dupe_done = false;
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
                        dupes::Stage::Sampling => "Comparing samples",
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

    pub fn start_cleanup_scan(&mut self, ctx: &egui::Context) {
        let Some(home) = dirs::home_dir() else { return };
        let (tx, ctx, days) = (self.tx.clone(), ctx.clone(), self.clean_days as u64);
        std::thread::spawn(move || {
            let items = cleanup::scan(&home, SystemTime::now(), Duration::from_secs(days * 86_400));
            let _ = tx.send(Msg::CleanupDone(items));
            ctx.request_repaint();
        });
    }

    pub fn start_storage_scan(&mut self, ctx: &egui::Context) {
        let Some(home) = dirs::home_dir() else { return };
        self.storage_running = true;
        self.storage_progress = 0;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut last = Instant::now();
            let report = storage::scan(&home, 200, &mut |n| {
                if last.elapsed() > Duration::from_millis(150) {
                    last = Instant::now();
                    let _ = tx.send(Msg::StorageProgress(n));
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(Msg::StorageDone(Box::new(report)));
            ctx.request_repaint();
        });
    }

    pub fn drain_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Results {
                    generation,
                    query,
                    mut hits,
                    error,
                } => {
                    if generation != self.generation.load(Ordering::SeqCst) {
                        continue; // a newer search superseded this one
                    }
                    self.searching = false;
                    self.status = match &error {
                        Some(e) => format!("Search failed: {e}"),
                        None => String::new(),
                    };
                    if error.is_none() && !hits.is_empty() {
                        self.settings.push_history(&query);
                        self.save_settings();
                    }
                    sort_hits(&mut hits, self.sort);
                    self.results = hits;
                    self.scroll_to_selected = true;
                }
                Msg::Downloads(h) => self.downloads = h,
                Msg::DupeProgress(s) => self.dupe_status = s,
                Msg::DupeDone(groups) => {
                    self.dupe_running = false;
                    self.dupe_done = true;
                    self.dupe_selected = groups
                        .iter()
                        .flat_map(|g| g.extras().iter().map(|f| f.path.clone()))
                        .collect();
                    self.dupe_status = String::new();
                    self.dupe_groups = groups;
                }
                Msg::CleanupDone(items) => {
                    self.clean_selected = items.iter().map(|c| c.path.clone()).collect();
                    self.clean_items = items;
                    self.clean_scanned = true;
                }
                Msg::StorageProgress(n) => self.storage_progress = n,
                Msg::StorageDone(r) => {
                    self.storage_running = false;
                    self.storage_selected = 0;
                    self.storage = Some(*r);
                }
            }
        }
    }

    pub fn apply(&mut self, action: Action) {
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
            Action::CopyPath(p) => self.status = format!("Copied {}", p.display()),
            Action::Trash(p) => match cleanup::trash_all(std::slice::from_ref(&p)) {
                Ok(()) => {
                    self.results.retain(|h| h.path != p);
                    self.downloads.retain(|h| h.path != p);
                    if let Some(s) = &mut self.storage {
                        s.largest.retain(|h| h.path != p);
                    }
                    self.status = "Moved to the Trash.".into();
                }
                Err(e) => self.status = format!("Could not move to Trash: {e}"),
            },
        }
    }

    pub fn trash_many(&mut self, paths: Vec<PathBuf>) {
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

    // ---- frame -----------------------------------------------------------------------------

    fn handle_keys(&mut self, ctx: &egui::Context) -> Option<Action> {
        let mut action = None;
        for (i, tab) in [
            Tab::Search,
            Tab::Downloads,
            Tab::Duplicates,
            Tab::Cleanup,
            Tab::Storage,
        ]
        .into_iter()
        .enumerate()
        {
            let key = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5][i];
            if ctx.input_mut(|inp| inp.consume_key(Modifiers::COMMAND, key)) {
                self.goto(ctx, tab);
            }
        }
        if ctx.input_mut(|inp| inp.consume_key(Modifiers::COMMAND, Key::Comma)) {
            self.goto(ctx, Tab::Settings);
        }
        if ctx.input_mut(|inp| inp.consume_key(Modifiers::COMMAND, Key::F)) {
            self.goto(ctx, Tab::Search);
            self.focus_input = true;
        }

        let list = match self.tab {
            Tab::Search => Some((self.results.len(), self.selected)),
            Tab::Downloads => Some((self.downloads.len(), self.dl_selected)),
            Tab::Storage => Some((
                self.storage.as_ref().map_or(0, |s| s.largest.len()),
                self.storage_selected,
            )),
            _ => None,
        };
        if let Some((len, mut sel)) = list {
            let (down, up, enter, cmd_enter) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::COMMAND, Key::Enter),
                )
            });
            if down && sel + 1 < len {
                sel += 1;
                self.scroll_to_selected = true;
            }
            if up && sel > 0 {
                sel -= 1;
                self.scroll_to_selected = true;
            }
            match self.tab {
                Tab::Search => self.selected = sel,
                Tab::Downloads => self.dl_selected = sel,
                _ => self.storage_selected = sel,
            }
            let current = match self.tab {
                Tab::Search => self.results.get(sel),
                Tab::Downloads => self.downloads.get(sel),
                _ => self.storage.as_ref().and_then(|s| s.largest.get(sel)),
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
            if self.tab == Tab::Search && !self.input.is_empty() {
                self.input.clear();
                self.last_edit = Instant::now();
            } else if self.has_shell() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        action
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = Palette::of(ui);
        egui::Panel::left("nav")
            .default_size(220.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(Margin::symmetric(12, 16)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(r, egui::CornerRadius::same(7), p.accent);
                    widgets::draw_icon(
                        ui.painter(),
                        r.shrink(4.5),
                        Icon::Search,
                        egui::Color32::WHITE,
                    );
                    ui.label(RichText::new("Hound").size(17.0).strong());
                    ui.label(
                        RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                            .monospace()
                            .size(10.5)
                            .color(p.tertiary),
                    );
                });
                ui.add_space(14.0);
                let items = [
                    (Tab::Search, Icon::Search, "Search", "Cmd 1"),
                    (Tab::Downloads, Icon::Download, "Downloads", "Cmd 2"),
                    (Tab::Duplicates, Icon::Duplicates, "Duplicates", "Cmd 3"),
                    (Tab::Cleanup, Icon::Clean, "Clean up", "Cmd 4"),
                    (Tab::Storage, Icon::Storage, "Storage", "Cmd 5"),
                ];
                ui.spacing_mut().item_spacing.y = 2.0;
                for (tab, icon, label, hint) in items {
                    if widgets::nav_item(ui, icon, label, self.tab == tab, Some(hint)).clicked() {
                        self.goto(ctx, tab);
                    }
                }

                ui.add_space(16.0);
                widgets::section_label(ui, "Saved");
                ui.add_space(2.0);
                let mut load = None;
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - 50.0).max(40.0))
                    .show(ui, |ui| {
                        for s in &self.saved.items {
                            let r = widgets::side_link(ui, Icon::Clock, &s.name);
                            if r.clicked() {
                                load = Some(s.query.clone());
                            }
                            r.context_menu(|ui| {
                                if ui.button("Remove saved search").clicked() {
                                    remove = Some(s.name.clone());
                                    ui.close();
                                }
                            });
                        }
                        if self.saved.items.is_empty() {
                            ui.label(
                                RichText::new("Use “Save search” to pin a query here.")
                                    .size(12.0)
                                    .color(p.tertiary),
                            );
                        }
                    });
                if let Some(q) = load {
                    self.input = q;
                    self.tab = Tab::Search;
                    self.last_edit = Instant::now() - DEBOUNCE;
                }
                if let Some(name) = remove {
                    self.saved.remove(&name);
                    self.save_saved();
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if widgets::nav_item(
                        ui,
                        Icon::Settings,
                        "Settings",
                        self.tab == Tab::Settings,
                        Some("Cmd ,"),
                    )
                    .clicked()
                    {
                        self.goto(ctx, Tab::Settings);
                    }
                });
            });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let p = Palette::of(ui);
        egui::Panel::bottom("status")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::symmetric(18, 7)),
            )
            .show(ui, |ui| {
                let top = ui.max_rect().top();
                let r = ui.clip_rect();
                ui.painter()
                    .hline(r.x_range(), top - 7.0, egui::Stroke::new(1.0, p.separator));
                ui.horizontal(|ui| {
                    if self.searching {
                        ui.spinner();
                    }
                    ui.label(
                        RichText::new(&self.status)
                            .monospace()
                            .size(12.0)
                            .color(p.secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for (k, what) in
                            [("Esc", "clear"), ("Cmd+Enter", "reveal"), ("Enter", "open")]
                        {
                            ui.label(RichText::new(what).size(12.0).color(p.tertiary));
                            widgets::kbd(ui, k);
                            ui.add_space(6.0);
                        }
                    });
                });
            });
    }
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
        let p = Palette::of(ui);

        if self.last_run.is_none() {
            self.run_search(&ctx);
        }
        let mut action = self.handle_keys(&ctx);

        self.sidebar(ui, &ctx);
        self.status_bar(ui);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::symmetric(22, 18)),
            )
            .show(ui, |ui| {
                let a = match self.tab {
                    Tab::Search => self.search_view(ui, &ctx),
                    Tab::Downloads => self.downloads_view(ui),
                    Tab::Duplicates => {
                        self.duplicates_view(ui, &ctx);
                        None
                    }
                    Tab::Cleanup => {
                        self.cleanup_view(ui, &ctx);
                        None
                    }
                    Tab::Storage => self.storage_view(ui, &ctx),
                    Tab::Settings => {
                        self.settings_view(ui, &ctx);
                        None
                    }
                };
                if a.is_some() {
                    action = a;
                }
            });

        if let Some(a) = action {
            self.apply(a);
        }
    }
}
