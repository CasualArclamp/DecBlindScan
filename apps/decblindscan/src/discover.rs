// made by CasualArclamp
//! The Discover table: one row for each carrier that the blind scan found.
//! The columns follow EBSpro's Discover tab.

use dbs_core::Carrier;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Freq,
    Pol,
    Sr,
    Fec,
    Standard,
    Modulation,
    Inversion,
    RollOff,
    Pilot,
    Coding,
    Level,
    Snr,
    Width,
    BitRate,
    Info,
}

const COLS: [(Col, &str, f32); 15] = [
    (Col::Freq, "Frequency (MHz)", 124.0),
    (Col::Pol, "Polarization", 78.0),
    (Col::Sr, "SR (kS/s)", 66.0),
    (Col::Fec, "FEC", 38.0),
    (Col::Standard, "Standard", 60.0),
    (Col::Modulation, "Modulation", 72.0),
    (Col::Inversion, "Spectral inv.", 92.0),
    (Col::RollOff, "RollOff", 52.0),
    (Col::Pilot, "Pilot", 40.0),
    (Col::Coding, "Coding", 50.0),
    (Col::Level, "RF level", 60.0),
    (Col::Snr, "SNR", 104.0),
    (Col::Width, "Carrier width", 100.0),
    (Col::BitRate, "Bit rate", 112.0),
    (Col::Info, "Information", 200.0),
];

pub struct Discover {
    pub carriers: Vec<Carrier>,
    pub selected: Option<usize>,
    sort: Col,
    ascending: bool,
}

/// What the user did in the table this frame.
pub enum Action {
    None,
    Tune(usize),
}

impl Default for Discover {
    fn default() -> Self {
        Self {
            carriers: Vec::new(),
            selected: None,
            sort: Col::Freq,
            ascending: true,
        }
    }
}

fn mod_label(c: &Carrier) -> String {
    match (c.standard, c.modulation) {
        (dbs_core::Standard::DvbS2, dbs_core::Modulation::Qpsk) => "QPSK-S2".into(),
        _ => c.modulation.label().into(),
    }
}

fn cmp(a: &Carrier, b: &Carrier, col: Col) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    let f = |x: f64, y: f64| x.partial_cmp(&y).unwrap_or(Equal);
    match col {
        Col::Freq | Col::Info => a.freq_khz.cmp(&b.freq_khz),
        Col::Pol => a.pol.cmp(&b.pol),
        Col::Sr => a.symbol_rate.cmp(&b.symbol_rate),
        Col::Fec => a.fec.cmp(&b.fec),
        Col::Standard => a.standard.cmp(&b.standard),
        Col::Modulation => a.modulation.cmp(&b.modulation),
        Col::Inversion => a.inverted.cmp(&b.inverted),
        Col::RollOff => a.roll_off.cmp(&b.roll_off),
        Col::Pilot => a.pilots.cmp(&b.pilots),
        Col::Coding => a.coding.cmp(&b.coding),
        Col::Level => f(a.rf_level_dbm.into(), b.rf_level_dbm.into()),
        Col::Snr => f(a.snr_db.into(), b.snr_db.into()),
        Col::Width => f(a.width_hz(), b.width_hz()),
        Col::BitRate => f(a.bit_rate().unwrap_or(0.0), b.bit_rate().unwrap_or(0.0)),
    }
    .then(a.freq_khz.cmp(&b.freq_khz))
}

/// SNR colour: below 6 dB red, below 10 dB amber.
fn snr_colour(snr: f32) -> Color32 {
    if snr < 6.0 {
        theme::BAD
    } else if snr < 10.0 {
        theme::WAIT
    } else {
        Color32::from_gray(210)
    }
}

impl Discover {
    pub fn clear(&mut self) {
        self.carriers.clear();
        self.selected = None;
    }

    /// Add a carrier and keep the sort order. The selection stays on the same carrier.
    pub fn push(&mut self, c: Carrier) {
        let keep = self.selected.map(|i| self.carriers[i].freq_khz);
        self.carriers.push(c);
        self.resort();
        if let Some(f) = keep {
            self.selected = self.carriers.iter().position(|c| c.freq_khz == f);
        }
    }

    fn resort(&mut self) {
        let (col, asc) = (self.sort, self.ascending);
        self.carriers.sort_by(|a, b| {
            let o = cmp(a, b, col);
            if asc { o } else { o.reverse() }
        });
    }

    /// The mean SNR that the SNR header shows, as EBSpro does.
    fn mean_snr(&self) -> Option<f32> {
        (!self.carriers.is_empty()).then(|| {
            self.carriers.iter().map(|c| c.snr_db).sum::<f32>() / self.carriers.len() as f32
        })
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Action {
        let mut action = Action::None;
        let mut resort = None;
        let mean = self.mean_snr();
        let mut table = TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for (i, (_, _, w)) in COLS.iter().enumerate() {
            table = if i + 1 == COLS.len() {
                table.column(Column::remainder().at_least(*w))
            } else {
                table.column(Column::initial(*w).at_least(30.0).clip(true))
            };
        }
        table
            .header(20.0, |mut header| {
                for (col, name, _) in COLS {
                    header.col(|ui| {
                        let mut label = match (col, mean) {
                            (Col::Snr, Some(m)) => format!("SNR ({m:.1} dB)"),
                            _ => name.to_string(),
                        };
                        if col == self.sort {
                            label.push_str(if self.ascending { " ⬆" } else { " ⬇" });
                        }
                        let text = RichText::new(label).strong();
                        if ui
                            .add(egui::Label::new(text).sense(egui::Sense::click()))
                            .clicked()
                        {
                            resort = Some(col);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(18.0, self.carriers.len(), |mut row| {
                    let i = row.index();
                    let c = &self.carriers[i];
                    row.set_selected(self.selected == Some(i));
                    let auto = || "Auto".to_string();
                    let cells: [(String, Option<Color32>); 15] = [
                        (format!("{:.3}", c.freq_mhz()), Some(theme::ACCENT)),
                        (c.pol.label().into(), None),
                        (format!("{}", (c.symbol_rate + 500) / 1000), None),
                        (c.fec.map_or_else(auto, |f| f.label().into()), None),
                        (c.standard.label().into(), None),
                        (mod_label(c), None),
                        (
                            (if c.inverted { "Inverted" } else { "Normal" }).into(),
                            None,
                        ),
                        (c.roll_off.map_or_else(auto, |r| r.label().into()), None),
                        (
                            c.pilots
                                .map_or_else(auto, |p| (if p { "ON" } else { "OFF" }).into()),
                            None,
                        ),
                        (c.coding.label().into(), None),
                        (format!("{:.0} dBm", c.rf_level_dbm), None),
                        (format!("{:.1} dB", c.snr_db), Some(snr_colour(c.snr_db))),
                        (format!("{:.3} MHz", c.width_hz() / 1e6), None),
                        (
                            c.bit_rate()
                                .map_or_else(|| "-".into(), |r| format!("{:.3} Mbit/s", r / 1e6)),
                            None,
                        ),
                        (
                            format!(
                                "[MIS: {}, BER: {:.7}, Time to lock: {}]",
                                c.streams,
                                c.ber,
                                c.lock_ms.map_or_else(|| "- ".into(), |t| format!("{t} ")) + "ms"
                            ),
                            Some(theme::MUTED),
                        ),
                    ];
                    for (text, colour) in cells {
                        row.col(|ui| {
                            let mut t = RichText::new(text).monospace();
                            if let Some(col) = colour {
                                t = t.color(col);
                            }
                            ui.add(egui::Label::new(t).selectable(false));
                        });
                    }
                    let r = row.response();
                    if r.clicked() {
                        self.selected = Some(i);
                    }
                    if r.double_clicked() {
                        self.selected = Some(i);
                        action = Action::Tune(i);
                    }
                });
            });
        if let Some(col) = resort {
            if col == self.sort {
                self.ascending = !self.ascending;
            } else {
                self.sort = col;
                self.ascending = true;
            }
            let keep = self.selected.map(|i| self.carriers[i].freq_khz);
            self.resort();
            self.selected = keep.and_then(|f| self.carriers.iter().position(|c| c.freq_khz == f));
        }
        action
    }
}
