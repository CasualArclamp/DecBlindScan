// made by CasualArclamp
//! The RF Scan tab: one level trace for each scan range, drawn as a line plot.
//! There is no waterfall: one sweep takes tens of seconds.

use dbs_core::{Carrier, Pol, RfPoint};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, pos2};

use crate::theme;

/// The step choices, kHz.
pub const STEPS_KHZ: [u32; 4] = [1_000, 2_000, 5_000, 10_000];

pub struct Trace {
    pub pol: Pol,
    pub points: Vec<RfPoint>,
}

pub struct RfScan {
    pub step_khz: u32,
    pub traces: Vec<Trace>,
    /// Show the Discover carriers as bands under the traces.
    pub show_carriers: bool,
}

impl Default for RfScan {
    fn default() -> Self {
        Self {
            step_khz: 2_000,
            traces: Vec::new(),
            show_carriers: true,
        }
    }
}

pub fn pol_colour(p: Pol) -> Color32 {
    match p {
        Pol::V => theme::accent(),
        Pol::H => theme::wait(),
        Pol::L => theme::good(),
        Pol::R => theme::bad(),
    }
}

/// A grid step of 1, 2 or 5 times a power of ten, about `span / n`.
fn nice_step(span: f32, n: f32) -> f32 {
    let raw = (span / n).max(1e-6);
    let mag = 10f32.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag)
}

impl RfScan {
    pub fn clear(&mut self) {
        self.traces.clear();
    }

    /// Add one point. A new range index starts a new trace.
    pub fn push(&mut self, range: usize, pol: Pol, p: RfPoint) {
        while self.traces.len() <= range {
            self.traces.push(Trace {
                pol,
                points: Vec::new(),
            });
        }
        self.traces[range].points.push(p);
    }

    /// The plot. `span_khz` is the RF span to show when there is no trace yet.
    pub fn plot(&self, ui: &mut egui::Ui, span_khz: (u32, u32), carriers: &[Carrier]) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 1.0, Color32::from_rgb(10, 11, 17));

        let all = || self.traces.iter().flat_map(|t| t.points.iter());
        let (x0, x1) = (span_khz.0 as f32 / 1000.0, span_khz.1 as f32 / 1000.0);
        let (mut y0, mut y1) = all().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p.level), hi.max(p.level))
        });
        if y0 > y1 {
            (y0, y1) = (0.0, 40.0);
        }
        let pad = ((y1 - y0) * 0.08).max(1.0);
        (y0, y1) = (y0 - pad, y1 + pad);

        let plot = Rect::from_min_max(
            rect.min + egui::vec2(44.0, 8.0),
            rect.max - egui::vec2(10.0, 22.0),
        );
        let to_screen = |mhz: f32, level: f32| {
            pos2(
                plot.left() + (mhz - x0) / (x1 - x0).max(1e-3) * plot.width(),
                plot.bottom() - (level - y0) / (y1 - y0) * plot.height(),
            )
        };

        // Grid and labels.
        let grid = Stroke::new(1.0, Color32::from_white_alpha(16));
        let text = Color32::from_gray(170);
        let font = FontId::monospace(10.0);
        let xs = nice_step(x1 - x0, 12.0);
        let mut x = (x0 / xs).ceil() * xs;
        while x <= x1 {
            let sx = to_screen(x, y0).x.round() + 0.5;
            p.line_segment([pos2(sx, plot.top()), pos2(sx, plot.bottom())], grid);
            p.text(
                pos2(sx, plot.bottom() + 3.0),
                Align2::CENTER_TOP,
                format!("{x:.0}"),
                font.clone(),
                text,
            );
            x += xs;
        }
        let ys = nice_step(y1 - y0, 6.0);
        let mut y = (y0 / ys).ceil() * ys;
        while y <= y1 {
            let sy = to_screen(x0, y).y.round() + 0.5;
            p.line_segment([pos2(plot.left(), sy), pos2(plot.right(), sy)], grid);
            p.text(
                pos2(plot.left() - 4.0, sy),
                Align2::RIGHT_CENTER,
                format!("{y:.0}"),
                font.clone(),
                text,
            );
            y += ys;
        }
        p.text(
            pos2(rect.left() + 4.0, rect.top() + 4.0),
            Align2::LEFT_TOP,
            "level",
            font.clone(),
            theme::muted(),
        );

        // Discover carriers as bands.
        if self.show_carriers {
            for c in carriers {
                let f = c.freq_khz as f32 / 1000.0;
                let half = c.width_hz() as f32 / 2e6;
                if f + half < x0 || f - half > x1 {
                    continue;
                }
                let a = to_screen((f - half).max(x0), y1);
                let b = to_screen((f + half).min(x1), y0);
                let col = pol_colour(c.pol);
                p.rect_filled(Rect::from_two_pos(a, b), 0.0, col.gamma_multiply(0.10));
            }
        }

        // Traces.
        for t in &self.traces {
            let pts: Vec<Pos2> = t
                .points
                .iter()
                .map(|q| to_screen(q.rf_khz as f32 / 1000.0, q.level))
                .collect();
            if pts.len() >= 2 {
                p.add(egui::Shape::line(pts, Stroke::new(1.2, pol_colour(t.pol))));
            }
        }

        // Hover read-out: RF frequency and the nearest point of each trace.
        if let Some(h) = resp.hover_pos().filter(|h| plot.contains(*h)) {
            let mhz = x0 + (h.x - plot.left()) / plot.width() * (x1 - x0);
            p.line_segment(
                [pos2(h.x, plot.top()), pos2(h.x, plot.bottom())],
                Stroke::new(1.0, Color32::from_white_alpha(60)),
            );
            let mut lines = vec![format!("{mhz:.1} MHz")];
            for t in &self.traces {
                let dist = |q: &&RfPoint| (q.rf_khz as f32 / 1000.0 - mhz).abs();
                if let Some(q) = t.points.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))) {
                    lines.push(format!("{}: {:.1}", t.pol.label(), q.level));
                }
            }
            p.text(
                pos2(plot.right() - 6.0, plot.top() + 6.0),
                Align2::RIGHT_TOP,
                lines.join("\n"),
                FontId::monospace(11.0),
                Color32::WHITE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::nice_step;

    #[test]
    fn grid_steps_are_1_2_5() {
        assert_eq!(nice_step(1200.0, 12.0), 100.0);
        assert_eq!(nice_step(40.0, 6.0), 10.0);
        assert_eq!(nice_step(9.0, 6.0), 2.0);
    }
}
