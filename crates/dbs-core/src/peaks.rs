// made by CasualArclamp
//! Carrier candidates from an RF scan trace (Blindscan 1).
//!
//! The level is relative and the floor changes over the band (LNB and cable
//! slope), so each point is compared with a local floor: a low percentile of
//! the points within `FLOOR_WINDOW_KHZ`. Runs of points above the floor by
//! `threshold` are candidates. A run with a valley in it (adjacent carriers
//! with no gap) splits at the valley.

use crate::frontend::RfPoint;

/// Half width of the floor window: wider than two adjacent wide carriers.
pub const FLOOR_WINDOW_KHZ: u32 = 150_000;
/// A run wider than this splits into equal parts of about `PIECE_KHZ`:
/// no carrier is wider (72 MHz at 54 MS/s).
pub const MAX_WIDTH_KHZ: u32 = 80_000;
pub const PIECE_KHZ: u32 = 60_000;
/// A valley this deep (level units) between two parts of a run splits it.
pub const VALLEY: f32 = 2.0;

/// One candidate: RF centre and width, kHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub centre_khz: u32,
    pub width_khz: u32,
}

/// Find candidates in points that are sorted by frequency.
pub fn candidates(points: &[RfPoint], threshold: f32) -> Vec<Candidate> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    // 3-point smoothing.
    let lv: Vec<f32> = (0..n)
        .map(|i| {
            let a = points[i.saturating_sub(1)].level;
            let c = points[(i + 1).min(n - 1)].level;
            (a + 2.0 * points[i].level + c) / 4.0
        })
        .collect();
    let above: Vec<bool> = (0..n)
        .map(|i| {
            let f = points[i].rf_khz;
            let mut win: Vec<f32> = points
                .iter()
                .zip(&lv)
                .filter(|(p, _)| p.rf_khz.abs_diff(f) <= FLOOR_WINDOW_KHZ)
                .map(|(_, l)| *l)
                .collect();
            win.sort_by(f32::total_cmp);
            let floor = win[win.len() / 5];
            lv[i] > floor + threshold
        })
        .collect();
    let step = points[1].rf_khz.saturating_sub(points[0].rf_khz).max(1);
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if !above[i] {
            i += 1;
            continue;
        }
        let start = i;
        // Allow one low point inside a run.
        while i + 1 < n && (above[i + 1] || (i + 2 < n && above[i + 2])) {
            i += 1;
        }
        split(points, &lv, start, i, step, &mut out);
        i += 1;
    }
    out
}

/// Add the run `s..=e` as candidates, split at valleys deeper than `VALLEY`.
fn split(points: &[RfPoint], lv: &[f32], s: usize, e: usize, step: u32, out: &mut Vec<Candidate>) {
    let max = |a: usize, b: usize| lv[a..=b].iter().copied().fold(f32::MIN, f32::max);
    if e >= s + 4 {
        let m = (s + 2..=e - 2)
            .min_by(|&a, &b| lv[a].total_cmp(&lv[b]))
            .unwrap_or(s);
        if m > s && m < e && max(s, m).min(max(m, e)) - lv[m] >= VALLEY {
            split(points, lv, s, m - 1, step, out);
            split(points, lv, m + 1, e, step, out);
            return;
        }
    }
    let (a, b) = (points[s].rf_khz, points[e].rf_khz);
    let width = b - a + step;
    if width < 2 * step {
        return;
    }
    let parts = if width > MAX_WIDTH_KHZ {
        width.div_ceil(PIECE_KHZ)
    } else {
        1
    };
    let piece = width / parts;
    for k in 0..parts {
        out.push(Candidate {
            centre_khz: a - step / 2 + k * piece + piece / 2,
            width_khz: piece,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(f: impl Fn(u32) -> f32) -> Vec<RfPoint> {
        (0..=525)
            .map(|i| {
                let rf_khz = 11_700_000 + i * 2_000;
                RfPoint {
                    rf_khz,
                    level: f(rf_khz),
                }
            })
            .collect()
    }

    #[test]
    fn finds_a_wide_and_a_narrow_carrier_on_a_slope() {
        let pts = trace(|f| {
            let mut l = 30.0 - (f - 11_700_000) as f32 / 100_000.0;
            if f.abs_diff(12_281_000) < 33_000 {
                l += 6.0;
            }
            if f.abs_diff(12_554_000) < 4_500 {
                l += 6.0;
            }
            l
        });
        let c = candidates(&pts, 3.0);
        assert_eq!(c.len(), 2, "{c:?}");
        assert!(c[0].centre_khz.abs_diff(12_281_000) < 3_000);
        assert!(c[0].width_khz.abs_diff(66_000) < 6_000);
        assert!(c[1].centre_khz.abs_diff(12_554_000) < 3_000);
    }

    #[test]
    fn splits_three_adjacent_wide_carriers() {
        // Three 66 MHz carriers 62.6 MHz apart, with shallow dips between them.
        let pts = trace(|f| {
            let mut l: f32 = 28.0;
            for c in [12_281_000u32, 12_344_000, 12_407_000] {
                let d = f.abs_diff(c);
                if d < 30_000 {
                    l = l.max(34.0);
                } else if d < 33_000 {
                    l = l.max(31.0);
                }
            }
            l
        });
        let c = candidates(&pts, 3.0);
        let near = |x: u32| c.iter().any(|k| k.centre_khz.abs_diff(x) < 8_000);
        assert!(
            near(12_281_000) && near(12_344_000) && near(12_407_000),
            "{c:?}"
        );
    }

    #[test]
    fn flat_noise_gives_nothing() {
        let pts = trace(|f| 25.0 + ((f / 2_000) % 3) as f32 * 0.3);
        assert!(candidates(&pts, 3.0).is_empty());
    }
}
