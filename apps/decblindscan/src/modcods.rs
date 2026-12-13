// made by CasualArclamp
//! The right column (layout A): the MODCODs of the tuned carrier, as in
//! DecSAT. Each row: the MODCOD, its share of the sampled frames, and its
//! margin (the SNR now minus the Es/N0 that the MODCOD needs). The MODCOD of
//! the last sample is lit. The counts fade (half life about 10 s), so the
//! list shows the MODCODs that are active now.
//!
//! Above the MODCODs: the carrier facts as EBSpro lists them, live from
//! the demod where it gives them (MODCOD, frame type, pilots, MATYPE), and
//! the MIS stream filter.

use std::collections::BTreeSet;

use dbs_core::{Carrier, SignalInfo, Standard, dvbs2};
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
    /// The ISIs seen since the tune.
    isis: BTreeSet<u8>,
    /// The ISI filter now (`None` = all streams).
    pub isi: Option<u8>,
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
        self.isis.extend(s.isi_list());
    }

    /// The carrier facts. Returns a new ISI filter when the user picks one.
    pub fn info(
        &mut self,
        ui: &mut egui::Ui,
        c: &Carrier,
        s: Option<&SignalInfo>,
    ) -> Option<Option<u8>> {
        let s = s.filter(|s| s.locked);
        let s2 = c.standard == Standard::DvbS2;
        let live = self.current.and_then(dvbs2::modcod);
        let (md, fec) = match live {
            Some((m, f)) => (m.label().to_string(), f.label().to_string()),
            None => (
                c.modulation.label().to_string(),
                c.fec.map_or("-".into(), |f| f.label().to_string()),
            ),
        };
        let matype = s.and_then(|s| s.matype);
        let onoff = |b: bool| if b { "ON" } else { "OFF" };
        let roll_off = match matype.map(|m| m & 3) {
            Some(0) => "0.35".to_string(),
            Some(1) => "0.25".to_string(),
            Some(2) => "0.20".to_string(),
            _ => c.roll_off.map_or("Auto".into(), |r| r.label().to_string()),
        };
        let mut rows: Vec<(&str, String)> = vec![
            ("Frequency", format!("{:.3} MHz", c.freq_mhz())),
            ("Polarization", c.pol.label().into()),
            (
                "Symbol Rate",
                format!("{:.3} kS/s", f64::from(c.symbol_rate) / 1e3),
            ),
            ("Standard", c.standard.label().into()),
            ("Modulation", md),
            ("FEC", fec),
            ("RollOff", roll_off),
            (
                "Pilot",
                s.and_then(|s| s.pilots)
                    .or(c.pilots)
                    .map_or("-".into(), |p| onoff(p).into()),
            ),
            (
                "Spectrum",
                if c.inverted { "Inverted" } else { "Normal" }.into(),
            ),
        ];
        if s2 {
            let short = s.and_then(|s| s.short_frames).unwrap_or(c.short_frames);
            rows.push((
                "Frame Type",
                if short { "Short Frame" } else { "Long Frame" }.into(),
            ));
            if let Some(m) = matype {
                rows.push((
                    "Code Mode",
                    if m & 0x10 != 0 { "CCM" } else { "ACM/VCM" }.into(),
                ));
                let st = match m >> 6 {
                    3 => "Transport",
                    1 => "Continuous",
                    0 => "Packetized",
                    _ => "GSE-HEM",
                };
                rows.push(("Stream type", st.into()));
                rows.push(("ISSYI", onoff(m & 0x08 != 0).into()));
                rows.push(("NPD", onoff(m & 0x04 != 0).into()));
            } else {
                rows.push(("Code Mode", c.coding.label().into()));
            }
        }
        let dbm = s.map_or(c.rf_level_dbm, |s| s.rf_level_dbm);
        rows.push(("RF Level", format!("{dbm:.0} dBm")));
        let rate = s
            .map(|s| s.ts_bitrate)
            .filter(|&r| r > 0.0)
            .or(c.bit_rate());
        rows.push((
            "BitRate",
            rate.map_or("-".into(), |r| format!("{:.3} Mbit/s", r / 1e6)),
        ));
        rows.push(("CarrierWidth", format!("{:.3} MHz", c.width_hz() / 1e6)));
        egui::Grid::new("carrier_info")
            .num_columns(2)
            .spacing([10.0, 3.0])
            .show(ui, |ui| {
                for (k, v) in rows {
                    ui.label(RichText::new(k).color(theme::MUTED));
                    ui.label(RichText::new(v).monospace().color(theme::GOOD));
                    ui.end_row();
                }
            });
        // MIS: the streams seen, and the demod's ISI filter.
        let mis = matype.is_some_and(|m| m & 0x20 == 0) || !self.isis.is_empty();
        let mut pick = None;
        // Some operators count frames in MATYPE-2 (12281 V on 2026-12-13: it
        // goes up by one each frame, all 256 values): then it names no
        // streams, and a filter would pass 1 frame in 256.
        let counter = self.isis.len() > 32;
        if s2 && mis && counter {
            ui.add_space(4.0);
            ui.label(RichText::new("MIS: ISI byte counts frames").color(theme::MUTED))
                .on_hover_text(
                    "This carrier puts a frame counter in MATYPE-2 (more than 32 values \
                     seen), so the stream count is not known and the filter is off.",
                );
        } else if s2 && mis {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("MIS ({})", self.isis.len())).color(theme::MUTED));
                let text = self.isi.map_or("all".into(), |i| i.to_string());
                egui::ComboBox::from_id_salt("isi")
                    .selected_text(text)
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(self.isi.is_none(), "all").clicked() {
                            pick = Some(None);
                        }
                        for &i in &self.isis {
                            if ui
                                .selectable_label(self.isi == Some(i), i.to_string())
                                .clicked()
                            {
                                pick = Some(Some(i));
                            }
                        }
                    })
                    .response
                    .on_hover_text("Pass only this stream (ISI) to the Player and IP tabs");
            });
        }
        if let Some(p) = pick {
            self.isi = p;
        }
        pick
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
