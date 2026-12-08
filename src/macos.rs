//! macOS-only shell integration: a menu-bar icon and a global shortcut that summon the window
//! from any app. Events are forwarded over a channel and the egui context is poked so
//! `App::logic` runs even while the window is hidden.

use eframe::egui;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::sync::mpsc::{Receiver, channel};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

pub enum ShellEvent {
    Toggle,
    Show,
    Quit,
}

pub struct Shell {
    pub rx: Receiver<ShellEvent>,
    /// Set if the shortcut could not be registered (e.g. another app owns it).
    pub hotkey_error: Option<String>,
    _tray: TrayIcon,
    _hotkeys: Option<GlobalHotKeyManager>,
}

/// A magnifying glass drawn procedurally, as a monochrome "template" image that macOS tints
/// for light/dark menu bars.
fn tray_icon_rgba() -> (Vec<u8>, u32, u32) {
    const N: u32 = 44;
    let mut px = vec![0u8; (N * N * 4) as usize];
    let (cx, cy, r, w) = (18.0f32, 18.0f32, 11.0f32, 3.6f32);
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let ring = ((fx - cx).hypot(fy - cy) - r).abs();
            // handle: a thick line from the ring toward the bottom-right corner
            let (ax, ay, bx, by) = (cx + r * 0.72, cy + r * 0.72, 38.0, 38.0);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((fx - ax) * dx + (fy - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let handle = (fx - (ax + t * dx)).hypot(fy - (ay + t * dy));
            let d = (ring - w / 2.0).min(handle - w / 2.0);
            let alpha = (0.5 - d).clamp(0.0, 1.0); // 1px anti-aliased edge
            let i = ((y * N + x) * 4) as usize;
            px[i + 3] = (alpha * 255.0) as u8; // RGB stays black; macOS tints template icons
        }
    }
    (px, N, N)
}

impl Shell {
    pub fn install(ctx: &egui::Context) -> Result<Shell, String> {
        let (tx, rx) = channel();

        // --- menu-bar icon -------------------------------------------------------------------
        let menu = Menu::new();
        let show = MenuItem::new("Show Hound", true, None);
        let quit = MenuItem::new("Quit Hound", true, None);
        menu.append_items(&[&show, &PredefinedMenuItem::separator(), &quit])
            .map_err(|e| e.to_string())?;
        let (rgba, w, h) = tray_icon_rgba();
        let tray = TrayIconBuilder::new()
            .with_icon(Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?)
            .with_icon_as_template(true)
            .with_tooltip("Hound")
            .with_menu(Box::new(menu))
            .build()
            .map_err(|e| e.to_string())?;
        {
            let (tx, ctx) = (tx.clone(), ctx.clone());
            let (show_id, quit_id) = (show.id().clone(), quit.id().clone());
            MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
                if ev.id == show_id {
                    let _ = tx.send(ShellEvent::Show);
                } else if ev.id == quit_id {
                    let _ = tx.send(ShellEvent::Quit);
                }
                ctx.request_repaint();
            }));
        }

        // --- global shortcut: Cmd+Shift+Space -----------------------------------------------
        let hotkey = HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Space);
        let (manager, hotkey_error) = match GlobalHotKeyManager::new() {
            Ok(m) => match m.register(hotkey) {
                Ok(()) => (Some(m), None),
                Err(e) => (
                    Some(m),
                    Some(format!("Could not register Cmd+Shift+Space: {e}")),
                ),
            },
            Err(e) => (None, Some(format!("Global shortcuts unavailable: {e}"))),
        };
        {
            let ctx = ctx.clone();
            let id = hotkey.id();
            GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                if ev.id == id && ev.state == HotKeyState::Pressed {
                    let _ = tx.send(ShellEvent::Toggle);
                    ctx.request_repaint();
                }
            }));
        }

        Ok(Shell {
            rx,
            hotkey_error,
            _tray: tray,
            _hotkeys: manager,
        })
    }
}
