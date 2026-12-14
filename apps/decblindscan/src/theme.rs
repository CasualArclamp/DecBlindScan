// made by CasualArclamp
//! The DecSAT look: one neutral grey, sharp status colours, almost square
//! corners. A dark theme (DecSAT's colours, from DecSAT
//! `apps/decsat-gui/src/beacon_card.rs` and `band_view.rs`) and a light
//! theme with darker versions of the same colours. The sun/moon switch in
//! the menu bar picks one. The scopes (RF scan, I/Q, video) stay dark.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Color32, CornerRadius, Theme};

/// The theme of the current frame (set by `sync`).
static DARK: AtomicBool = AtomicBool::new(true);

fn pick(dark: Color32, light: Color32) -> Color32 {
    if DARK.load(Ordering::Relaxed) {
        dark
    } else {
        light
    }
}

pub fn good() -> Color32 {
    pick(
        Color32::from_rgb(110, 220, 110),
        Color32::from_rgb(20, 135, 40),
    )
}
pub fn wait() -> Color32 {
    pick(
        Color32::from_rgb(240, 200, 80),
        Color32::from_rgb(170, 115, 0),
    )
}
pub fn bad() -> Color32 {
    pick(
        Color32::from_rgb(230, 110, 110),
        Color32::from_rgb(195, 40, 40),
    )
}
pub fn accent() -> Color32 {
    pick(
        Color32::from_rgb(140, 185, 255),
        Color32::from_rgb(25, 90, 205),
    )
}
pub fn muted() -> Color32 {
    pick(Color32::from_gray(120), Color32::from_gray(115))
}
/// A lamp that is off.
pub fn off() -> Color32 {
    pick(Color32::from_gray(55), Color32::from_gray(195))
}
/// Strong text (values in tables).
pub fn fg() -> Color32 {
    pick(Color32::from_gray(220), Color32::from_gray(25))
}
/// The background of a meter bar.
pub fn meter_bg() -> Color32 {
    pick(Color32::from_gray(40), Color32::from_gray(215))
}

/// Set up both themes once. `light` is the saved choice.
pub fn apply(ctx: &egui::Context, light: bool) {
    ctx.set_theme(if light { Theme::Light } else { Theme::Dark });
    for t in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(t, |style| {
            let r = CornerRadius::same(1);
            let v = &mut style.visuals;
            v.window_corner_radius = CornerRadius::same(2);
            v.menu_corner_radius = CornerRadius::same(2);
            for w in [
                &mut v.widgets.noninteractive,
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                w.corner_radius = r;
            }
            if t == Theme::Dark {
                v.selection.bg_fill = Color32::from_rgb(42, 58, 85);
                v.selection.stroke.color = Color32::WHITE;
                v.hyperlink_color = Color32::from_rgb(140, 185, 255);
            } else {
                v.selection.bg_fill = Color32::from_rgb(190, 210, 240);
                v.selection.stroke.color = Color32::BLACK;
                v.hyperlink_color = Color32::from_rgb(25, 90, 205);
            }
            style.spacing.item_spacing = egui::vec2(6.0, 3.0);
        });
    }
    sync(ctx);
}

/// Take the theme of this frame. Call once at the start of each frame.
pub fn sync(ctx: &egui::Context) {
    DARK.store(ctx.theme() == Theme::Dark, Ordering::Relaxed);
}

/// True when the light theme is on.
pub fn is_light(ctx: &egui::Context) -> bool {
    ctx.theme() == Theme::Light
}
