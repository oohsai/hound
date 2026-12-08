//! Hound: the desktop app.

mod app;
#[cfg(target_os = "macos")]
mod macos;
mod theme;
mod views;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    let launch = app::parse_launch(std::env::args().skip(1));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hound")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([760.0, 460.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Hound",
        options,
        Box::new(move |cc| {
            let scan = launch.scan;
            let mut app = app::App::new(cc, launch);
            app.enter_tab(&cc.egui_ctx, scan);
            Ok(Box::new(app))
        }),
    )
}
