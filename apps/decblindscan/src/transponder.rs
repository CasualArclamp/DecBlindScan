// made by CasualArclamp
//! Transponder tab (layout A): a manual carrier search, as EBSpro's
//! "Search Carrier" panel. The form is on the left, the result card on the
//! right with Tune and Add to list.

use std::time::Duration;

use dbs_core::{Carrier, PlScrambling, Pol, Standard};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

use crate::theme;

/// The minimum symbol rates of the combo, kS/s.
const MIN_SR: [u32; 7] = [100, 250, 500, 1000, 2000, 5000, 10000];

/// The search form, saved in the settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchForm {
    pub freq_mhz: f64,
    pub range_mhz: u32,
    /// Vertical/right (true) or horizontal/left.
    pub vertical: bool,
    pub min_sr_ksps: u32,
    /// None = Auto.
    pub standard: Option<Standard>,
    /// 0 = off, 1 = root, 2 = Gold.
    pub pls_mode: u8,
    pub pls_code: u32,
}

impl Default for SearchForm {
    fn default() -> Self {
        Self {
            freq_mhz: 12_554.0,
            range_mhz: 5,
            vertical: true,
            min_sr_ksps: 100,
            standard: None,
            pls_mode: 0,
            pls_code: 0,
        }
    }
}

impl SearchForm {
    pub fn pol(&self) -> Pol {
        if self.vertical { Pol::V } else { Pol::H }
    }

    pub fn pls(&self) -> Option<PlScrambling> {
        match self.pls_mode {
            1 => Some(PlScrambling::Root(self.pls_code)),
            2 => Some(PlScrambling::Gold(self.pls_code)),
            _ => None,
        }
    }
}

/// What the result of the last search is.
#[derive(Default)]
pub enum State {
    #[default]
    Idle,
    Searching,
    Found {
        carrier: Carrier,
        others: usize,
        elapsed: Duration,
    },
    Nothing {
        elapsed: Duration,
    },
}

#[derive(Default)]
pub struct Transponder {
    pub state: State,
}

/// What the user asked for.
pub enum Action {
    Search,
    Tune(Carrier),
    Add(Carrier),
}

impl Transponder {
    pub fn ui(&mut self, ui: &mut egui::Ui, form: &mut SearchForm, busy: bool) -> Option<Action> {
        let mut action = None;
        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(300.0);
                if self.form(ui, form, busy) {
                    action = Some(Action::Search);
                }
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(320.0);
                if let Some(a) = self.result(ui) {
                    action = Some(a);
                }
            });
        });
        action
    }

    /// The form; true when Search carrier was clicked.
    fn form(&mut self, ui: &mut egui::Ui, f: &mut SearchForm, busy: bool) -> bool {
        egui::Grid::new("search_form")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("Frequency (MHz)");
                ui.add(
                    egui::DragValue::new(&mut f.freq_mhz)
                        .range(3_000.0..=22_000.0)
                        .speed(0.1)
                        .fixed_decimals(3),
                );
                ui.end_row();
                ui.label("Search range (MHz)");
                ui.add(
                    egui::DragValue::new(&mut f.range_mhz)
                        .range(1..=60)
                        .prefix("± "),
                );
                ui.end_row();
                ui.label("Polarization");
                egui::ComboBox::from_id_salt("search_pol")
                    .selected_text(if f.vertical { "V/R" } else { "H/L" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.vertical, true, "V/R");
                        ui.selectable_value(&mut f.vertical, false, "H/L");
                    });
                ui.end_row();
                ui.label("Minimal SR (kS/s)");
                egui::ComboBox::from_id_salt("search_minsr")
                    .selected_text(f.min_sr_ksps.to_string())
                    .show_ui(ui, |ui| {
                        for v in MIN_SR {
                            ui.selectable_value(&mut f.min_sr_ksps, v, v.to_string());
                        }
                    });
                ui.end_row();
            });
        ui.add_space(8.0);
        egui::Frame::group(ui.style())
            .corner_radius(2.0)
            .show(ui, |ui| {
                ui.set_width(286.0);
                ui.label(RichText::new("Advanced").color(theme::BAD));
                egui::Grid::new("search_adv")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Standard");
                        let label = |s: Option<Standard>| s.map_or("Auto", |s| s.label());
                        egui::ComboBox::from_id_salt("search_std")
                            .selected_text(label(f.standard))
                            .show_ui(ui, |ui| {
                                for s in [None, Some(Standard::DvbS), Some(Standard::DvbS2)] {
                                    ui.selectable_value(&mut f.standard, s, label(s));
                                }
                            });
                        ui.end_row();
                        ui.label("PL scrambling");
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("search_pls")
                                .width(60.0)
                                .selected_text(
                                    ["Off", "Root", "Gold"][usize::from(f.pls_mode.min(2))],
                                )
                                .show_ui(ui, |ui| {
                                    for (i, t) in ["Off", "Root", "Gold"].into_iter().enumerate() {
                                        ui.selectable_value(&mut f.pls_mode, i as u8, t);
                                    }
                                });
                            ui.add_enabled(
                                f.pls_mode != 0,
                                egui::DragValue::new(&mut f.pls_code).range(0..=262_143),
                            );
                        });
                        ui.end_row();
                    });
                ui.add_enabled(
                    false,
                    egui::Checkbox::new(&mut false, "Auto-search of code"),
                )
                .on_disabled_hover_text("Not done yet.");
            });
        ui.add_space(8.0);
        let status = match &self.state {
            State::Idle => "-".to_string(),
            State::Searching => format!("Searching {:.3} MHz ± {} MHz …", f.freq_mhz, f.range_mhz),
            State::Found {
                elapsed, others, ..
            } => format!(
                "Found in {:.1} s{}",
                elapsed.as_secs_f32(),
                if *others > 0 {
                    format!(" ({others} more in the window)")
                } else {
                    String::new()
                }
            ),
            State::Nothing { elapsed } => {
                format!("No carrier ({:.1} s)", elapsed.as_secs_f32())
            }
        };
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(4.0)
            .show(ui, |ui| {
                ui.set_width(292.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(status).monospace()));
            });
        ui.add_space(6.0);
        let go = ui.add_enabled(
            !busy,
            egui::Button::new("Search carrier  🔍").min_size(egui::vec2(300.0, 32.0)),
        );
        go.clicked()
    }

    fn result(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let State::Found { carrier: c, .. } = &self.state else {
            ui.label(RichText::new("Result").color(theme::ACCENT));
            ui.colored_label(
                theme::MUTED,
                "Set the frequency, then click Search carrier.",
            );
            return None;
        };
        let mut action = None;
        ui.label(RichText::new("Found").color(theme::ACCENT));
        egui::Grid::new("search_result")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                let mut row = |k: &str, v: String| {
                    ui.colored_label(theme::MUTED, k);
                    ui.label(RichText::new(v).monospace().color(theme::GOOD));
                    ui.end_row();
                };
                row("Frequency", format!("{:.3} MHz", c.freq_mhz()));
                row("Polarization", c.pol.label().into());
                row(
                    "Symbol rate",
                    format!("{:.3} kS/s", f64::from(c.symbol_rate) / 1000.0),
                );
                row("Standard", c.standard.label().into());
                row("Modulation", c.modulation.label().into());
                row("FEC", c.fec.map_or("-".into(), |f| f.label().into()));
                row(
                    "Pilot",
                    c.pilots
                        .map_or("-".into(), |p| if p { "ON" } else { "OFF" }.into()),
                );
                row("Coding", c.coding.label().into());
                row("SNR", format!("{:.1} dB", c.snr_db));
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Tune").clicked() {
                action = Some(Action::Tune(c.clone()));
            }
            if ui.button("Add to list").clicked() {
                action = Some(Action::Add(c.clone()));
            }
        });
        action
    }
}
