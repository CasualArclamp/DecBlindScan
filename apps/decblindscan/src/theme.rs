// made by CasualArclamp
//! The DecSAT look: one neutral dark grey, sharp status colours, almost square corners.
//! Colours from DecSAT `apps/decsat-gui/src/beacon_card.rs` and `band_view.rs`.

use eframe::egui::{self, Color32, CornerRadius};

pub const GOOD: Color32 = Color32::from_rgb(110, 220, 110);
pub const WAIT: Color32 = Color32::from_rgb(240, 200, 80);
pub const BAD: Color32 = Color32::from_rgb(230, 110, 110);
pub const ACCENT: Color32 = Color32::from_rgb(140, 185, 255);
pub const MUTED: Color32 = Color32::from_gray(120);
/// A lamp that is off.
pub const OFF: Color32 = Color32::from_gray(55);

pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|style| {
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
        v.selection.bg_fill = Color32::from_rgb(42, 58, 85);
        v.selection.stroke.color = Color32::WHITE;
        v.hyperlink_color = ACCENT;
        style.spacing.item_spacing = egui::vec2(6.0, 3.0);
    });
}
