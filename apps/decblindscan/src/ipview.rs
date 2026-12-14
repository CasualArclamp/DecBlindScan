// made by CasualArclamp
//! The IP tab (layout E): the streams (ISI) of a generic carrier on top,
//! and under them three panels: top talkers, DNS names, and SIP calls with
//! SAP sessions. Buttons start a live Wireshark and a pcap recording.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, RichText, Sense, vec2};
use egui_extras::{Column, TableBuilder};

use crate::theme;
use crate::tsfeed::TsShared;

/// Counters at one moment, for rates.
#[derive(Clone, Default)]
struct Snap {
    frames: u64,
    ip: u64,
    bytes: u64,
    isi: BTreeMap<u8, u64>,
}

#[derive(Default)]
pub struct IpView {
    epoch: u64,
    last: Option<(Instant, Snap)>,
    /// Rates over the last second: frames/s, IP packets/s, bit/s, and
    /// frames/s for each ISI.
    fps: f64,
    pps: f64,
    bps: f64,
    isi_fps: BTreeMap<u8, f64>,
}

fn small(ui: &mut egui::Ui, t: impl Into<String>, c: Color32) {
    ui.label(RichText::new(t.into()).monospace().color(c));
}

fn heading(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).color(theme::accent()));
}

impl IpView {
    pub fn ui(&mut self, ui: &mut egui::Ui, sh: &TsShared) {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        let epoch = sh.epoch.load(Ordering::Relaxed);
        if epoch != self.epoch {
            *self = Self {
                epoch,
                ..Self::default()
            };
        }
        if !sh.running.load(Ordering::Relaxed) || !sh.generic.load(Ordering::Relaxed) {
            if let Some(e) = sh.error.lock().unwrap().clone() {
                ui.colored_label(theme::bad(), format!("Stream: {e}"));
            }
            ui.colored_label(
                theme::muted(),
                "No generic stream. Tune a GSE carrier (MATYPE generic) in the Discover tab; \
                 TS carriers play in the Player tab.",
            );
            return;
        }
        let mut ip = sh.ip.lock().unwrap();
        // Rates, once a second.
        let snap = Snap {
            frames: ip.frames,
            ip: ip.ip_packets,
            bytes: ip.ip_bytes,
            isi: ip.isi.iter().map(|(k, v)| (*k, v.frames)).collect(),
        };
        match &self.last {
            Some((t, old)) if t.elapsed() >= Duration::from_secs(1) => {
                let dt = t.elapsed().as_secs_f64();
                self.fps = (snap.frames - old.frames) as f64 / dt;
                self.pps = (snap.ip - old.ip) as f64 / dt;
                self.bps = (snap.bytes - old.bytes) as f64 * 8.0 / dt;
                self.isi_fps = snap
                    .isi
                    .iter()
                    .map(|(k, n)| (*k, (n - old.isi.get(k).copied().unwrap_or(0)) as f64 / dt))
                    .collect();
                self.last = Some((Instant::now(), snap));
            }
            None => self.last = Some((Instant::now(), snap)),
            _ => {}
        }

        // Tool bar.
        ui.horizontal(|ui| {
            small(
                ui,
                format!(
                    "Generic stream · {:.0} frames/s · {:.0} IP packets/s · {:.2} Mbit/s IP · {} flows",
                    self.fps,
                    self.pps,
                    self.bps / 1e6,
                    ip.stats.flow_count()
                ),
                theme::fg(),
            );
            ui.separator();
            if ip.wireshark_on() {
                if ui.button("Stop Wireshark feed").clicked() {
                    ip.stop_wireshark();
                }
                small(ui, "Wireshark: live", theme::good());
            } else if ui
                .button("Wireshark")
                .on_hover_text("Start Wireshark with a live feed of the IP packets")
                .clicked()
            {
                ip.start_wireshark();
            }
            if ip.recording() {
                if ui.button("Stop recording").clicked() {
                    ip.stop_record();
                }
                let p = ip.record_path.clone().unwrap_or_default();
                small(ui, p, theme::wait());
            } else if ui.button("Record pcap").clicked() {
                ip.start_record(&record_path());
            }
        });
        if let Some(e) = ip.error.clone() {
            ui.colored_label(theme::bad(), e);
        }
        ui.separator();

        // Streams.
        heading(ui, "Streams (ISI)");
        // Bars are scaled to the busiest stream.
        let total: f64 = self.isi_fps.values().copied().fold(1.0, f64::max);
        let rows: Vec<(u8, u64, f64)> = ip
            .isi
            .iter()
            .map(|(k, r)| (*k, r.frames, self.isi_fps.get(k).copied().unwrap_or(0.0)))
            .collect();
        TableBuilder::new(ui)
            .id_salt("isi")
            .striped(true)
            .max_scroll_height(130.0)
            .column(Column::exact(60.0))
            .column(Column::exact(90.0))
            .column(Column::exact(90.0))
            .column(Column::remainder().at_least(100.0))
            .header(18.0, |mut h| {
                for t in ["ISI", "frames", "frames/s", ""] {
                    h.col(|ui| small(ui, t, theme::muted()));
                }
            })
            .body(|body| {
                body.rows(16.0, rows.len(), |mut row| {
                    let (isi, n, fps) = rows[row.index()];
                    row.col(|ui| small(ui, isi.to_string(), theme::fg()));
                    row.col(|ui| small(ui, n.to_string(), theme::fg()));
                    row.col(|ui| small(ui, format!("{fps:.1}"), theme::fg()));
                    row.col(|ui| bar(ui, fps / total));
                });
            });
        ui.separator();

        // Three panels.
        let h = ui.available_height();
        let w = (ui.available_width() - 24.0) / 3.0;
        let now = ip.now();
        let flows = ip.stats.top_flows(60);
        let dns = ip.dns.view(now, 300);
        let sip: Vec<_> = ip.sip.values().cloned().collect();
        let sap: Vec<_> = ip.sap.values().cloned().collect();
        drop(ip);
        ui.horizontal_top(|ui| {
            panel(ui, "talkers", w, h, |ui| {
                heading(ui, "Top talkers");
                for f in &flows {
                    let enc = if f.encrypted() { " enc" } else { "" };
                    small(
                        ui,
                        format!(
                            "{:>15} → {:<15} {:>7} {:>8.2} MB{enc}",
                            f.src.to_string(),
                            f.dst.to_string(),
                            f.packets,
                            f.bytes as f64 / 1e6
                        ),
                        theme::fg(),
                    );
                }
            });
            ui.separator();
            panel(ui, "dns", w, h, |ui| {
                heading(ui, &format!("DNS · {} names", dns.names_total));
                if dns.names.is_empty() {
                    small(ui, "no DNS seen yet", theme::muted());
                }
                for n in &dns.names {
                    let ans = if n.answers.is_empty() {
                        String::new()
                    } else {
                        format!(" → {}", n.answers.join(", "))
                    };
                    small(
                        ui,
                        format!("{} {}{ans}", decsat_ip::dns::type_name(n.qtype), n.name),
                        theme::fg(),
                    );
                }
            });
            ui.separator();
            panel(ui, "sipsap", w, h, |ui| {
                heading(ui, &format!("SIP · {} calls", sip.len()));
                if sip.is_empty() {
                    small(ui, "no SIP seen yet", theme::muted());
                }
                for c in &sip {
                    small(ui, format!("{} → {}", c.from, c.to), theme::fg());
                    small(
                        ui,
                        format!("   {} ({} msgs) {} → {}", c.state, c.messages, c.src, c.dst),
                        theme::muted(),
                    );
                }
                ui.add_space(8.0);
                heading(ui, &format!("SAP sessions · {}", sap.len()));
                if sap.is_empty() {
                    small(ui, "no SAP seen yet", theme::muted());
                }
                for s in &sap {
                    let at = match (s.group, s.port) {
                        (Some(g), Some(p)) => format!("{g}:{p}"),
                        (Some(g), None) => g.to_string(),
                        _ => String::new(),
                    };
                    small(ui, s.name.clone(), theme::fg());
                    small(
                        ui,
                        format!(
                            "   {at} {} ({}×, {:.0} s ago)",
                            s.media,
                            s.count,
                            now - s.last
                        ),
                        theme::muted(),
                    );
                }
            });
        });
    }
}

fn panel(ui: &mut egui::Ui, id: &str, w: f32, h: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(vec2(w, h), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(w);
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(h)
            .auto_shrink([false, false])
            .show(ui, add);
    });
}

fn bar(ui: &mut egui::Ui, frac: f64) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::off());
    let mut b = rect;
    b.set_width((rect.width() * frac.clamp(0.0, 1.0) as f32).max(1.0));
    ui.painter().rect_filled(b, 0.0, theme::accent());
}

/// Documents\DecBlindScan\ip_<unix time>.pcap
fn record_path() -> std::path::PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(|h| std::path::PathBuf::from(h).join("Documents"))
        .unwrap_or_else(std::env::temp_dir)
        .join("DecBlindScan");
    let _ = std::fs::create_dir_all(&base);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    base.join(format!("ip_{t}.pcap"))
}
