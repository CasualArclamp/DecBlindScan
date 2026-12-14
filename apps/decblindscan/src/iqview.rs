// made by CasualArclamp
//! The I/Q tab (layout A): a large constellation of the demodulator's
//! symbols, one small dot each, and a value panel at the right.
//! The 5927 gives one symbol for each I2C read, so the plot fills slowly.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dbs_core::{Carrier, Modulation, SignalInfo};
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Stroke, pos2, vec2};

use crate::theme;

pub const PERSIST: [usize; 3] = [500, 2_000, 10_000];

pub struct IqView {
    pub buf: VecDeque<(i8, i8)>,
    pub persist: usize,
    /// The demod tap point (STV0910 `IQSYMB_SEL`).
    pub point: u8,
    pub total: u64,
    batches: VecDeque<(Instant, usize)>,
}

impl Default for IqView {
    fn default() -> Self {
        Self {
            buf: VecDeque::new(),
            persist: 2_000,
            point: 1,
            total: 0,
            batches: VecDeque::new(),
        }
    }
}

pub enum Action {
    None,
    /// The tap point changed: tell the worker.
    Point(u8),
}

/// MER in dB for PSK: remove the phase offset with the M-th power method,
/// decide each symbol to the nearest ideal point on the mean radius.
/// `None` for APSK or too few symbols.
pub fn mer_db(symbols: &VecDeque<(i8, i8)>, modulation: Modulation) -> Option<f32> {
    let m = match modulation {
        Modulation::Qpsk => 4,
        Modulation::Psk8 => 8,
        _ => return None,
    };
    if symbols.len() < 50 {
        return None;
    }
    let z: Vec<(f32, f32)> = symbols
        .iter()
        .map(|&(i, q)| (f32::from(i), f32::from(q)))
        .collect();
    let radius = z.iter().map(|(i, q)| i.hypot(*q)).sum::<f32>() / z.len() as f32;
    // Mean of z^M gives M times the phase offset.
    let (mut sr, mut si) = (0.0f32, 0.0f32);
    for (i, q) in &z {
        let a = q.atan2(*i) * m as f32;
        sr += a.cos();
        si += a.sin();
    }
    let phi = si.atan2(sr) / m as f32;
    let step = std::f32::consts::TAU / m as f32;
    let (mut sig, mut err) = (0.0f32, 0.0f32);
    for (i, q) in &z {
        let a = q.atan2(*i) - phi;
        let k = (a / step).round();
        let ideal = k * step + phi;
        let (ri, rq) = (radius * ideal.cos(), radius * ideal.sin());
        sig += radius * radius;
        err += (i - ri).powi(2) + (q - rq).powi(2);
    }
    (err > 0.0).then(|| 10.0 * (sig / err).log10())
}

impl IqView {
    pub fn clear(&mut self) {
        self.buf.clear();
        self.total = 0;
        self.batches.clear();
    }

    pub fn push(&mut self, v: &[(i8, i8)]) {
        self.buf.extend(v.iter().copied());
        while self.buf.len() > self.persist {
            self.buf.pop_front();
        }
        self.total += v.len() as u64;
        let now = Instant::now();
        self.batches.push_back((now, v.len()));
        while self
            .batches
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(3))
        {
            self.batches.pop_front();
        }
    }

    /// Symbols a second over the last 3 s.
    fn rate(&self) -> f32 {
        match (self.batches.front(), self.batches.back()) {
            (Some(a), Some(b)) if b.0 > a.0 => {
                let n: usize = self.batches.iter().skip(1).map(|x| x.1).sum();
                n as f32 / b.0.duration_since(a.0).as_secs_f32()
            }
            _ => 0.0,
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        carrier: Option<&Carrier>,
        signal: Option<SignalInfo>,
    ) -> Action {
        let mut action = Action::None;
        let Some(c) = carrier else {
            ui.label("Tune a carrier first: double-click it in the Discover tab.");
            return action;
        };
        let avail = ui.available_size();
        let side = (avail.y - 4.0).min(avail.x - 260.0).max(200.0);
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
            self.plot(ui, rect);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.set_width(240.0);
                let s = signal.unwrap_or_default();
                ui.label(
                    RichText::new(c.short_name())
                        .strong()
                        .color(theme::accent()),
                );
                let fec = c.fec.map_or("-", |f| f.label());
                ui.label(format!("{} {}", c.modulation.label(), fec));
                ui.add_space(6.0);
                egui::Grid::new("iqvals")
                    .num_columns(2)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        ui.label("Lock");
                        let (t, col) = if s.locked {
                            ("yes", theme::good())
                        } else {
                            ("no", theme::bad())
                        };
                        ui.label(RichText::new(t).color(col));
                        ui.end_row();
                        ui.label("SNR");
                        ui.label(RichText::new(format!("{:.1} dB", s.snr_db)).monospace());
                        ui.end_row();
                        ui.label("MER");
                        let mer = mer_db(&self.buf, c.modulation)
                            .map_or("-".to_string(), |m| format!("{m:.1} dB"));
                        ui.label(RichText::new(mer).monospace());
                        ui.end_row();
                        ui.label("Symbols");
                        ui.label(RichText::new(self.total.to_string()).monospace());
                        ui.end_row();
                        ui.label("Rate");
                        ui.label(RichText::new(format!("{:.0} /s", self.rate())).monospace());
                        ui.end_row();
                        ui.label("Point");
                        let before = self.point;
                        egui::ComboBox::from_id_salt("iqpoint")
                            .width(80.0)
                            .selected_text(self.point.to_string())
                            .show_ui(ui, |ui| {
                                for p in 0..8u8 {
                                    ui.selectable_value(&mut self.point, p, p.to_string());
                                }
                            });
                        if self.point != before {
                            self.clear();
                            action = Action::Point(self.point);
                        }
                        ui.end_row();
                        ui.label("Persist");
                        egui::ComboBox::from_id_salt("iqpersist")
                            .width(80.0)
                            .selected_text(self.persist.to_string())
                            .show_ui(ui, |ui| {
                                for p in PERSIST {
                                    ui.selectable_value(&mut self.persist, p, p.to_string());
                                }
                            });
                        ui.end_row();
                    });
                ui.add_space(6.0);
                if ui.button("Clear").clicked() {
                    self.clear();
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "One symbol for each I2C read: the plot fills at 60-80 symbols a second.",
                    )
                    .small()
                    .color(theme::muted()),
                );
            });
        });
        action
    }

    fn plot(&self, ui: &egui::Ui, rect: Rect) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 1.0, Color32::from_rgb(10, 11, 17));
        let c = rect.center();
        let grid = Stroke::new(1.0, Color32::from_white_alpha(18));
        let cx = c.x.round() + 0.5;
        let cy = c.y.round() + 0.5;
        p.line_segment([pos2(cx, rect.top()), pos2(cx, rect.bottom())], grid);
        p.line_segment([pos2(rect.left(), cy), pos2(rect.right(), cy)], grid);
        let scale = rect.width() / 2.0 / 128.0;
        // One physical pixel for each symbol, snapped to the pixel grid. A
        // mesh has no edge smoothing, so a 1-pixel square keeps its colour.
        let ppp = ui.ctx().pixels_per_point();
        let px = 1.0 / ppp;
        let dot = theme::accent();
        let mut mesh = egui::Mesh::default();
        for &(i, q) in &self.buf {
            let x = ((c.x + f32::from(i) * scale) * ppp).floor() / ppp;
            let y = ((c.y - f32::from(q) * scale) * ppp).floor() / ppp;
            mesh.add_colored_rect(Rect::from_min_size(pos2(x, y), vec2(px, px)), dot);
        }
        p.add(egui::Shape::mesh(mesh));
        p.text(
            rect.left_top() + vec2(4.0, 4.0),
            Align2::LEFT_TOP,
            format!("{} symbols", self.buf.len()),
            FontId::monospace(10.0),
            theme::muted(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mer_of_clean_8psk_is_high_and_noise_lowers_it() {
        let ring = |noise: f32| -> VecDeque<(i8, i8)> {
            (0..800)
                .map(|n| {
                    let a = (n % 8) as f32 * std::f32::consts::TAU / 8.0 + 0.3;
                    let e = noise * ((n * 7919 % 97) as f32 / 97.0 - 0.5);
                    ((70.0 * a.cos() + e) as i8, (70.0 * a.sin() - e) as i8)
                })
                .collect()
        };
        let clean = mer_db(&ring(0.0), Modulation::Psk8).unwrap();
        let noisy = mer_db(&ring(20.0), Modulation::Psk8).unwrap();
        assert!(clean > 25.0, "{clean}");
        assert!(noisy < clean - 5.0, "{noisy}");
    }
}
