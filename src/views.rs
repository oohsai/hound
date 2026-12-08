//! The screen for each tab.

use crate::app::{Action, App, DEBOUNCE};
use crate::theme::{self, Palette, accent_color};
use crate::widgets::{self, Btn, Icon, file_name, parent_display, short_path};
use eframe::egui::{self, Align, Layout, Margin, RichText, vec2};
use hound::chips::{self, CHIPS};
use hound::search::{FileHit, SortKey, sort_hits};
use hound::settings::{Accent, ThemeChoice};
use hound::storage::Category;
use hound::{fmt, system};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

const EXAMPLES: &[&str] = &[
    "pdfs from last week",
    "screenshots over 5 mb",
    "videos larger than 1 gb",
    "files older than 90 days",
    "invoices this year",
    "zips in downloads",
];

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

fn heading(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    let p = Palette::of(ui);
    ui.label(RichText::new(title).size(24.0).strong());
    ui.label(RichText::new(subtitle).color(p.secondary));
    ui.add_space(12.0);
}

/// The right-hand inspector for the selected file.
fn details(ui: &mut egui::Ui, hit: &FileHit) -> Option<Action> {
    let p = Palette::of(ui);
    let mut action = None;
    let ext = hit
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let w = ui.available_width();

    // preview
    let (rect, _) = ui.allocate_exact_size(vec2(w, 150.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(12), p.card);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(12),
        egui::Stroke::new(1.0, p.separator),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(6.0);
    // Try to show the image itself; if it can't be decoded (HEIC, corrupt file…) fall back to the badge.
    let image = IMAGE_EXTS.contains(&ext.as_str()).then(|| {
        egui::Image::new(format!("file://{}", hit.path.display()))
            .maintain_aspect_ratio(true)
            .fit_to_exact_size(inner.size())
            .corner_radius(8)
    });
    match image {
        Some(img) if img.load_for_size(ui.ctx(), inner.size()).is_ok() => {
            ui.put(inner, img);
        }
        _ => widgets::badge(
            ui.painter(),
            egui::Rect::from_center_size(rect.center(), vec2(76.0, 76.0)),
            &hit.path,
            false,
        ),
    }

    ui.add_space(12.0);
    ui.label(RichText::new(file_name(&hit.path)).size(16.0).strong());
    ui.label(
        RichText::new(parent_display(&hit.path))
            .monospace()
            .size(11.5)
            .color(p.secondary),
    );
    ui.add_space(10.0);
    let kind = if ext.is_empty() {
        "—".to_string()
    } else {
        ext.to_uppercase()
    };
    let cat = hound::storage::category_of(&hit.path).label();
    for (k, v) in [
        ("Size", fmt::size(hit.size)),
        ("Modified", fmt::date(hit.modified)),
        ("Kind", format!("{kind} · {cat}")),
    ] {
        ui.horizontal(|ui| {
            ui.add_sized(
                [68.0, 18.0],
                egui::Label::new(RichText::new(k).size(12.0).color(p.tertiary)),
            );
            ui.label(RichText::new(v).monospace().size(12.5));
        });
    }
    ui.add_space(12.0);
    if widgets::button(ui, "Open", Btn::Primary, true, true).clicked() {
        action = Some(Action::Open(hit.path.clone()));
    }
    if widgets::button(ui, "Show in Finder", Btn::Secondary, true, true).clicked() {
        action = Some(Action::Reveal(hit.path.clone()));
    }
    ui.horizontal(|ui| {
        let half = (ui.available_width() - 8.0) / 2.0;
        if ui
            .add_sized(
                [half, 30.0],
                egui::Button::new(RichText::new("Copy path").size(13.5))
                    .fill(p.control)
                    .corner_radius(8),
            )
            .clicked()
        {
            ui.ctx().copy_text(hit.path.display().to_string());
            action = Some(Action::CopyPath(hit.path.clone()));
        }
        if ui
            .add_sized(
                [half, 30.0],
                egui::Button::new(RichText::new("Trash").size(13.5).color(p.danger))
                    .fill(egui::Color32::from_rgba_unmultiplied(
                        p.danger.r(),
                        p.danger.g(),
                        p.danger.b(),
                        36,
                    ))
                    .corner_radius(8),
            )
            .clicked()
        {
            action = Some(Action::Trash(hit.path.clone()));
        }
    });
    action
}

/// List on the left, inspector on the right.
fn browser(
    ui: &mut egui::Ui,
    id: &str,
    hits: &[FileHit],
    sel: &mut usize,
    scroll_to: &mut bool,
) -> Option<Action> {
    let p = Palette::of(ui);
    let mut action = None;
    *sel = (*sel).min(hits.len().saturating_sub(1));
    let selected = hits.get(*sel).cloned();
    egui::Panel::right(id)
        .default_size(300.0)
        .min_size(250.0)
        .resizable(true)
        .frame(egui::Frame::new().fill(p.bg).inner_margin(Margin {
            left: 18,
            right: 0,
            top: 4,
            bottom: 0,
        }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match &selected {
                    Some(h) => {
                        if let Some(a) = details(ui, h) {
                            action = Some(a);
                        }
                    }
                    None => {
                        ui.label(RichText::new("Select a file to inspect it.").color(p.tertiary));
                    }
                });
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.bg))
        .show(ui, |ui| {
            let now = SystemTime::now();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, hit) in hits.iter().enumerate() {
                        let resp = widgets::file_row(ui, hit, i == *sel, now);
                        if resp.clicked() {
                            *sel = i;
                        }
                        if resp.double_clicked() {
                            action = Some(Action::Open(hit.path.clone()));
                        }
                        if i == *sel && *scroll_to {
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
        });
    action
}

impl App {
    fn set_query(&mut self, q: &str) {
        self.input = q.to_string();
        self.last_edit = Instant::now() - DEBOUNCE;
        self.focus_input = true;
    }

    pub fn search_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Option<Action> {
        let p = Palette::of(ui);
        let resp = widgets::search_field(
            ui,
            &mut self.input,
            "Search files, or try “pdfs from last week”",
            egui::Id::unique("search_input"),
        );
        if self.focus_input {
            resp.request_focus();
            self.focus_input = false;
        }
        if resp.changed() {
            self.last_edit = Instant::now();
        }
        ui.add_space(10.0);

        let mut toggled = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (label, phrase) in CHIPS {
                if widgets::chip(ui, label, chips::is_active(&self.input, phrase)).clicked() {
                    toggled = Some(*phrase);
                }
            }
        });
        if let Some(phrase) = toggled {
            let q = chips::toggle(&self.input, phrase);
            self.set_query(&q);
        }

        // debounce
        if self.last_run.as_deref() != Some(self.input.as_str()) {
            if self.last_edit.elapsed() >= DEBOUNCE {
                self.run_search(ctx);
            } else {
                ctx.request_repaint_after(DEBOUNCE);
            }
        }

        ui.add_space(8.0);
        let typing = !self.input.trim().is_empty();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if typing {
                for pill in self.pills.clone() {
                    widgets::pill(ui, &pill);
                }
                if !self.searching {
                    ui.label(
                        RichText::new(format!(
                            "{} result{}",
                            self.results.len(),
                            if self.results.len() == 1 { "" } else { "s" }
                        ))
                        .size(12.5)
                        .color(p.tertiary),
                    );
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if typing {
                    let mut resort = false;
                    egui::ComboBox::from_id_salt("sort")
                        .selected_text(format!("Sort: {}", self.sort.label()))
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            for k in SortKey::ALL {
                                resort |=
                                    ui.selectable_value(&mut self.sort, k, k.label()).changed();
                            }
                        });
                    if resort {
                        sort_hits(&mut self.results, self.sort);
                        self.selected = 0;
                        self.scroll_to_selected = true;
                    }
                    if widgets::chip(ui, "Save search", false).clicked() {
                        let name = self.input.trim().to_string();
                        self.saved.upsert(&name, &name);
                        self.save_saved();
                        self.status = "Saved to the sidebar.".into();
                    }
                }
                if widgets::chip(ui, "Contents", self.contents)
                    .on_hover_text("Also search inside files")
                    .clicked()
                {
                    self.contents = !self.contents;
                    self.last_run = Some("\u{0}".into()); // differs from any input, forces a re-run
                    self.last_edit = Instant::now() - DEBOUNCE;
                }
            });
        });
        ui.add_space(10.0);

        if !typing {
            widgets::section_label(ui, "Try");
            ui.add_space(2.0);
            let mut pick = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for e in EXAMPLES {
                    if widgets::chip(ui, e, false).clicked() {
                        pick = Some(e.to_string());
                    }
                }
            });
            if !self.settings.history.is_empty() {
                ui.add_space(8.0);
                widgets::section_label(ui, "Recent searches");
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for h in self.settings.history.iter().take(8) {
                        if widgets::chip(ui, h, false).clicked() {
                            pick = Some(h.clone());
                        }
                    }
                });
            }
            if let Some(q) = pick {
                self.set_query(&q);
            }
            if !self.results.is_empty() {
                ui.add_space(10.0);
                widgets::section_label(ui, "Latest downloads");
                ui.add_space(4.0);
            }
        } else if self.results.is_empty() && !self.searching {
            widgets::empty_state(
                ui,
                Icon::Search,
                "Nothing found",
                "Try “pdfs from last week”, “screenshots over 5 mb” or fewer words.",
            );
            return None;
        }
        if self.results.is_empty() {
            return None;
        }
        browser(
            ui,
            "search_detail",
            &self.results,
            &mut self.selected,
            &mut self.scroll_to_selected,
        )
    }

    pub fn downloads_view(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        heading(
            ui,
            "Downloads",
            "Your newest files, ready to open or drag into another app.",
        );
        if self.downloads.is_empty() {
            widgets::empty_state(
                ui,
                Icon::Download,
                "Nothing in Downloads yet",
                "Files you download will show up here.",
            );
            return None;
        }
        browser(
            ui,
            "dl_detail",
            &self.downloads,
            &mut self.dl_selected,
            &mut self.scroll_to_selected,
        )
    }

    pub fn duplicates_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = Palette::of(ui);
        heading(
            ui,
            "Duplicates",
            "Files with identical contents across your home folder. One copy of each is always kept.",
        );
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!self.dupe_running, |ui| {
                    ui.label("Ignore files smaller than");
                    ui.add(
                        egui::DragValue::new(&mut self.dupe_min_mb)
                            .range(0.0..=10_000.0)
                            .speed(0.1)
                            .suffix(" MB"),
                    );
                    if widgets::button(
                        ui,
                        if self.dupe_done { "Scan again" } else { "Scan" },
                        Btn::Primary,
                        false,
                        true,
                    )
                    .clicked()
                    {
                        self.start_dupe_scan(ctx);
                    }
                });
                if self.dupe_running {
                    if widgets::button(ui, "Cancel", Btn::Secondary, false, true).clicked() {
                        self.dupe_cancel
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    ui.spinner();
                    ui.label(
                        RichText::new(&self.dupe_status)
                            .monospace()
                            .size(12.0)
                            .color(p.secondary),
                    );
                }
            });
        });
        ui.add_space(12.0);
        if self.dupe_groups.is_empty() {
            if self.dupe_done {
                widgets::empty_state(
                    ui,
                    Icon::Duplicates,
                    "No duplicates found",
                    "Every file here is unique.",
                );
            }
            return;
        }
        let total: u64 = self.dupe_groups.iter().map(|g| g.reclaimable()).sum();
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
            ui.label(
                RichText::new(fmt::size(total))
                    .monospace()
                    .size(20.0)
                    .strong(),
            );
            ui.label(
                RichText::new(format!("reclaimable in {} groups", self.dupe_groups.len()))
                    .color(p.secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = format!(
                    "Move {} to Trash ({})",
                    chosen.len(),
                    fmt::size(chosen_bytes)
                );
                if widgets::button(ui, &label, Btn::Danger, false, !chosen.is_empty()).clicked() {
                    self.trash_many(chosen);
                }
            });
        });
        ui.add_space(8.0);
        let mut toggles: Vec<(PathBuf, bool)> = Vec::new();
        let mut reveal = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for g in &self.dupe_groups {
                    widgets::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) =
                                ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::hover());
                            widgets::badge(ui.painter(), r, &g.keeper().path, false);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(file_name(&g.keeper().path)).strong());
                                ui.label(
                                    RichText::new(format!(
                                        "{} copies · {} each",
                                        g.files.len(),
                                        fmt::size(g.size)
                                    ))
                                    .size(12.0)
                                    .color(p.secondary),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("-{}", fmt::size(g.reclaimable())))
                                        .monospace()
                                        .color(p.danger),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            widgets::pill(ui, "KEEP");
                            if ui
                                .link(
                                    RichText::new(short_path(&g.keeper().path))
                                        .monospace()
                                        .size(12.0),
                                )
                                .clicked()
                            {
                                reveal = Some(g.keeper().path.clone());
                            }
                        });
                        for f in g.extras() {
                            let mut on = self.dupe_selected.contains(&f.path);
                            if ui
                                .checkbox(
                                    &mut on,
                                    RichText::new(short_path(&f.path)).monospace().size(12.0),
                                )
                                .changed()
                            {
                                toggles.push((f.path.clone(), on));
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            });
        for (path, on) in toggles {
            if on {
                self.dupe_selected.insert(path);
            } else {
                self.dupe_selected.remove(&path);
            }
        }
        if let Some(path) = reveal {
            self.apply(Action::Reveal(path));
        }
    }

    pub fn cleanup_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = Palette::of(ui);
        heading(
            ui,
            "Clean up",
            "Old screenshots and installers. Files only ever go to the Trash, so you can put them back.",
        );
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Older than");
                ui.add(
                    egui::DragValue::new(&mut self.clean_days)
                        .range(1..=3650)
                        .suffix(" days"),
                );
                if widgets::button(ui, "Rescan", Btn::Secondary, false, true).clicked() {
                    self.start_cleanup_scan(ctx);
                }
            });
        });
        ui.add_space(12.0);
        if self.clean_items.is_empty() {
            if self.clean_scanned {
                widgets::empty_state(
                    ui,
                    Icon::Clean,
                    "Nothing to clean up",
                    "Your Mac looks tidy.",
                );
            } else {
                ui.spinner();
            }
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
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(fmt::size(bytes))
                    .monospace()
                    .size(20.0)
                    .strong(),
            );
            ui.label(
                RichText::new(format!("selected of {} files", self.clean_items.len()))
                    .color(p.secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = format!("Move {} to Trash", chosen.len());
                if widgets::button(ui, &label, Btn::Danger, false, !chosen.is_empty()).clicked() {
                    self.trash_many(chosen);
                }
            });
        });
        ui.add_space(8.0);
        let mut toggles: Vec<(PathBuf, bool)> = Vec::new();
        let now = SystemTime::now();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for c in &self.clean_items {
                    widgets::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let mut on = self.clean_selected.contains(&c.path);
                            if ui.checkbox(&mut on, "").changed() {
                                toggles.push((c.path.clone(), on));
                            }
                            let (r, _) =
                                ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
                            widgets::badge(ui.painter(), r, &c.path, false);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(file_name(&c.path)).strong());
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        parent_display(&c.path),
                                        fmt::ago(c.modified, now)
                                    ))
                                    .size(12.0)
                                    .color(p.secondary),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(fmt::size(c.size)).monospace());
                                widgets::pill(ui, c.reason.label());
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
            });
        for (path, on) in toggles {
            if on {
                self.clean_selected.insert(path);
            } else {
                self.clean_selected.remove(&path);
            }
        }
    }

    pub fn storage_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Option<Action> {
        let p = Palette::of(ui);
        heading(
            ui,
            "Storage",
            "Where the space in your home folder goes, and the biggest files to review.",
        );
        let mut rescan = false;
        match &self.storage {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(format!("Scanning… {} files", self.storage_progress))
                            .monospace()
                            .color(p.secondary),
                    );
                });
                return None;
            }
            Some(rep) => {
                widgets::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(fmt::size(rep.total_bytes))
                                .monospace()
                                .size(30.0)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(format!("in {} files", rep.files)).color(p.secondary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.storage_running {
                                ui.spinner();
                            } else if widgets::button(ui, "Rescan", Btn::Secondary, false, true)
                                .clicked()
                            {
                                rescan = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let segs: Vec<(f32, egui::Color32)> = rep
                        .totals
                        .iter()
                        .map(|t| (t.bytes as f32, widgets::category_color(t.category)))
                        .collect();
                    widgets::stacked_bar(ui, &segs);
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        for t in &rep.totals {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                widgets::dot(ui, widgets::category_color(t.category));
                                ui.label(RichText::new(t.category.label()).size(12.5));
                                ui.label(
                                    RichText::new(fmt::size(t.bytes))
                                        .monospace()
                                        .size(12.0)
                                        .color(p.secondary),
                                );
                            });
                        }
                        let _ = Category::Other;
                    });
                });
            }
        }
        if rescan {
            self.storage = None;
            self.start_storage_scan(ctx);
            return None;
        }
        ui.add_space(12.0);
        widgets::section_label(ui, "Largest files");
        ui.add_space(4.0);
        let largest = self
            .storage
            .as_ref()
            .map(|s| s.largest.clone())
            .unwrap_or_default();
        browser(
            ui,
            "storage_detail",
            &largest,
            &mut self.storage_selected,
            &mut self.scroll_to_selected,
        )
    }

    pub fn settings_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = Palette::of(ui);
        heading(ui, "Settings", "Make Hound yours.");
        let mut changed = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                widgets::card(ui, |ui| {
                    widgets::section_label(ui, "Appearance");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Theme");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let before = self.settings.theme;
                            widgets::segmented(
                                ui,
                                &mut self.settings.theme,
                                &[
                                    (ThemeChoice::System, "System"),
                                    (ThemeChoice::Light, "Light"),
                                    (ThemeChoice::Dark, "Dark"),
                                ],
                            );
                            changed |= before != self.settings.theme;
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Accent");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for a in Accent::ALL.iter().rev() {
                                let color = accent_color(*a, p.dark);
                                if widgets::swatch(ui, color, self.settings.accent == *a, p.text)
                                    .on_hover_text(a.label())
                                    .clicked()
                                {
                                    self.settings.accent = *a;
                                    changed = true;
                                }
                            }
                        });
                    });
                });
                ui.add_space(10.0);
                widgets::card(ui, |ui| {
                    widgets::section_label(ui, "Search");
                    ui.add_space(6.0);
                    if ui
                        .checkbox(
                            &mut self.settings.contents_default,
                            "Also search inside file contents by default",
                        )
                        .changed()
                    {
                        self.contents = self.settings.contents_default;
                        changed = true;
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Global shortcut");
                        widgets::kbd(ui, "Cmd+Shift+Space");
                        ui.label(
                            RichText::new("opens Hound from any app")
                                .size(12.0)
                                .color(p.tertiary),
                        );
                    });
                });
                ui.add_space(10.0);
                widgets::card(ui, |ui| {
                    widgets::section_label(ui, "Data");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{} recent searches, {} saved",
                            self.settings.history.len(),
                            self.saved.items.len()
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::button(
                                ui,
                                "Clear recent searches",
                                Btn::Secondary,
                                false,
                                !self.settings.history.is_empty(),
                            )
                            .clicked()
                            {
                                self.settings.history.clear();
                                changed = true;
                            }
                        });
                    });
                    if let Some(path) = &self.settings_path
                        && let Some(dir) = path.parent()
                    {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(dir.display().to_string())
                                    .monospace()
                                    .size(11.5)
                                    .color(p.tertiary),
                            );
                            if ui.link("Show").clicked() {
                                let _ = system::open(dir);
                            }
                        });
                    }
                });
                ui.add_space(10.0);
                widgets::card(ui, |ui| {
                    widgets::section_label(ui, "About");
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Hound {} · plain-English file search for macOS, written in Rust.",
                            env!("CARGO_PKG_VERSION")
                        ))
                        .color(p.secondary),
                    );
                });
            });
        if changed {
            theme::apply(ctx, &self.settings);
            self.save_settings();
        }
    }
}
