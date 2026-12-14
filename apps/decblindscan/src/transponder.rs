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
    /// Search the code when no carrier gives a stream.
    pub auto_code: bool,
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
            auto_code: false,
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
    /// The code search runs: the current code and the count tried.
    CodeSearch {
        code: u32,
        tried: u32,
        since: std::time::Instant,
    },
    Found {
        carrier: Carrier,
        others: usize,
        elapsed: Duration,
        /// The PL code that the code search found.
        code: Option<PlScrambling>,
    },
    Nothing {
        elapsed: Duration,
    },
}

#[derive(Default)]
pub struct Transponder {
    pub state: State,
    /// The content height of the last frame, to put it in the middle.
    height: f32,
}

/// What the user asked for.
pub enum Action {
    Search,
    Stop,
    Tune(Carrier),
    Add(Carrier),
}

impl Transponder {
    /// Layout C: the form on the left; on the right the I/Q view (drawn by
    /// `iq` in a column of the given width), then the result card.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        form: &mut SearchForm,
        busy: bool,
        iq: &mut dyn FnMut(&mut egui::Ui, f32),
    ) -> Option<Action> {
        let mut action = None;
        let avail = ui.available_size();
        // The I/Q square: what the height leaves under it for the card.
        let side = (avail.y - 360.0)
            .min(avail.x - 300.0 - 16.0 - 24.0)
            .clamp(220.0, 520.0);
        // The form and the right column in the middle of the tab.
        let width = 300.0 + 16.0 + side;
        let top = ((avail.y - self.height) / 2.0).max(6.0);
        ui.add_space(top);
        let r = ui.horizontal_top(|ui| {
            ui.add_space(((avail.x - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(300.0);
                if let Some(a) = self.form(ui, form, busy) {
                    action = Some(a);
                }
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(side);
                iq(ui, side);
                ui.add_space(10.0);
                if let Some(a) = self.result(ui) {
                    action = Some(a);
                }
            });
        });
        let h = r.response.rect.height();
        if (h - self.height).abs() > 1.0 {
            self.height = h;
            ui.ctx().request_repaint();
        }
        action
    }

    /// The form; Search or Stop when its button was clicked.
    fn form(&mut self, ui: &mut egui::Ui, f: &mut SearchForm, busy: bool) -> Option<Action> {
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
                ui.label(RichText::new("Advanced").color(theme::bad()));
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
                ui.checkbox(&mut f.auto_code, "Auto-search of code")
                    .on_hover_text(
                        "When no carrier gives a stream, lock the carrier and try the PL \
                     scrambling codes: common codes first, then all 262144 Gold codes \
                     (about 10 codes a second at high symbol rates).",
                    );
            });
        ui.add_space(8.0);
        let status = match &self.state {
            State::Idle => "-".to_string(),
            State::Searching => format!("Searching {:.3} MHz ± {} MHz …", f.freq_mhz, f.range_mhz),
            State::CodeSearch { code, tried, since } => format!(
                "Code search: Gold {code} ({tried} tried, {:.0}/s)",
                f64::from(*tried) / since.elapsed().as_secs_f64().max(0.1)
            ),
            State::Found {
                elapsed,
                others,
                code,
                ..
            } => format!(
                "Found in {:.1} s{}{}",
                elapsed.as_secs_f32(),
                match code {
                    Some(PlScrambling::Gold(n)) => format!(", PL code Gold {n}"),
                    Some(PlScrambling::Root(n)) => format!(", PL code root {n}"),
                    None => String::new(),
                },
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
        let searching = matches!(self.state, State::Searching | State::CodeSearch { .. });
        let size = egui::vec2(300.0, 32.0);
        if searching {
            ui.add(egui::Button::new("Stop").min_size(size))
                .clicked()
                .then_some(Action::Stop)
        } else {
            ui.add_enabled(
                !busy,
                egui::Button::new("Search carrier  🔍").min_size(size),
            )
            .clicked()
            .then_some(Action::Search)
        }
    }

    fn result(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let State::Found {
            carrier: c, code, ..
        } = &self.state
        else {
            ui.label(RichText::new("Result").color(theme::accent()));
            ui.colored_label(
                theme::muted(),
                "Set the frequency, then click Search carrier.",
            );
            return None;
        };
        let mut action = None;
        ui.label(RichText::new("Found").color(theme::accent()));
        egui::Grid::new("search_result")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                let mut row = |k: &str, v: String| {
                    ui.colored_label(theme::muted(), k);
                    ui.label(RichText::new(v).monospace().color(theme::good()));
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
                if let Some(p) = code {
                    row(
                        "PL code",
                        match p {
                            PlScrambling::Gold(n) => format!("Gold {n}"),
                            PlScrambling::Root(n) => format!("root {n}"),
                        },
                    );
                }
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
