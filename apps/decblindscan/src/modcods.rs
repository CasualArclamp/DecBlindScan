// made by CasualArclamp
//! The right column (layout A): the MODCODs of the tuned carrier, as in
//! DecSAT. Each row: the MODCOD, its share of the sampled frames, and its
//! margin (the SNR now minus the Es/N0 that the MODCOD needs). The MODCOD of
//! the last sample is lit. The counts fade (half life about 10 s), so the
//! list shows the MODCODs that are active now.

use dbs_core::{SignalInfo, dvbs2};
use eframe::egui::{self, Color32, RichText, Sense, vec2};

use crate::theme;

/// Each 480 ms poll multiplies the counts by this: half life about 10 s.
const FADE: f64 = 0.967;
/// Rows below this share are left out (a misread MODCOD).
const MIN_SHARE: f64 = 0.005;

#[derive(Default)]
pub struct Modcods {
    counts: [f64; 32],
    current: Option<u8>,
    snr_db: Option<f32>,
}

impl Modcods {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn add(&mut self, s: &SignalInfo) {
        if !s.locked {
            self.current = None;
            return;
        }
        for (c, &n) in self.counts.iter_mut().zip(&s.modcod_samples) {
            *c = *c * FADE + f64::from(n);
        }
        self.current = s.modcod;
        self.snr_db = Some(s.snr_db);
    }

    pub fn ui(&self, ui: &mut egui::Ui, carrier: Option<&str>) {
        ui.label(RichText::new("MODCODs").color(theme::ACCENT));
        if let Some(c) = carrier {
            ui.label(RichText::new(c).monospace().color(theme::MUTED).small());
        }
        ui.add_space(4.0);
        let total: f64 = self.counts[1..].iter().sum();
        if total < 1.0 {
            ui.label(
                RichText::new("Tune a DVB-S2 carrier: the frame MODCODs show here.")
                    .color(theme::MUTED),
            );
            return;
        }
        let mono = |s: String| RichText::new(s).monospace();
        egui::Grid::new("modcods")
            .num_columns(3)
            .spacing([8.0, 3.0])
            .show(ui, |ui| {
                ui.label(mono("MODCOD".into()).color(theme::MUTED));
                ui.label(mono("share".into()).color(theme::MUTED));
                ui.label(mono("margin".into()).color(theme::MUTED));
                ui.end_row();
                for m in 1..=28u8 {
                    let share = self.counts[usize::from(m)] / total;
                    if share < MIN_SHARE {
                        continue;
                    }
                    let Some((md, fec)) = dvbs2::modcod(m) else {
                        continue;
                    };
                    let now = self.current == Some(m);
                    let name = format!("{} {}", md.label(), fec.label());
                    let mut t = mono(format!("{name:<11}"));
                    t = if now {
                        t.color(theme::ACCENT).strong()
                    } else {
                        t.color(Color32::from_gray(220))
                    };
                    ui.label(t);
                    bar(ui, share as f32, now);
                    let margin = self
                        .snr_db
                        .zip(dvbs2::esn0_threshold_db(false, md, fec))
                        .map(|(s, q)| s - q);
                    match margin {
                        Some(v) => {
                            let c = if v >= 3.0 {
                                theme::GOOD
                            } else if v >= 0.0 {
                                theme::WAIT
                            } else {
                                theme::BAD
                            };
                            ui.label(mono(format!("{v:+5.1} dB")).color(c));
                        }
                        None => {
                            ui.label(mono("    –".into()).color(theme::MUTED));
                        }
                    }
                    ui.end_row();
                }
            });
        let dummy = self.counts[0] / (total + self.counts[0]);
        if dummy >= MIN_SHARE {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("dummy frames {:.0} %", dummy * 100.0))
                    .monospace()
                    .color(theme::MUTED),
            );
        }
    }
}

fn bar(ui: &mut egui::Ui, share: f32, now: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(70.0, 12.0), Sense::hover());
    ui.painter()
        .rect_filled(rect.shrink2(vec2(0.0, 2.5)), 0.0, theme::OFF);
    let mut b = rect.shrink2(vec2(0.0, 2.5));
    b.set_width((rect.width() * share.clamp(0.0, 1.0)).max(1.0));
    let c = if now {
        theme::ACCENT
    } else {
        Color32::from_gray(120)
    };
    ui.painter().rect_filled(b, 0.0, c);
}
