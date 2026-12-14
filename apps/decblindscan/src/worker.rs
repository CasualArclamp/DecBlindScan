// made by CasualArclamp
//! The tuner thread. One tuner does one job at a time, and every front-end
//! call blocks, so the GUI sends jobs here and reads events back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::tsfeed::{TsFeed, TsShared};
use dbs_core::{
    BlindMode, Carrier, Frontend, Lnb, PlScrambling, Pol, RfPoint, ScanEvent, ScanRange,
    SignalInfo, Standard,
};

pub enum Job {
    Scan {
        lnb: Lnb,
        ranges: Vec<ScanRange>,
        mode: BlindMode,
    },
    Tune {
        lnb: Lnb,
        carrier: Carrier,
    },
    RfScan {
        lnb: Lnb,
        ranges: Vec<ScanRange>,
        step_khz: u32,
    },
    /// Pass one stream (ISI) of the tuned carrier, or all.
    Isi(Option<u8>),
    /// Manual carrier search (Transponder tab): a device blind scan of
    /// `freq_khz` +/- `range_khz`, then the nearest carrier that matches.
    Search {
        lnb: Lnb,
        freq_khz: u32,
        range_khz: u32,
        pol: Pol,
        min_sr: u32,
        standard: Option<Standard>,
        pls: Option<PlScrambling>,
        /// Search the PL scrambling code when no carrier gives a stream.
        auto_code: bool,
    },
}

pub enum Event {
    /// Scan progress: range index, RF frequency.
    Progress {
        range: usize,
        at_khz: u32,
    },
    Found(Carrier),
    Log(String),
    ScanDone {
        stopped: bool,
        elapsed: Duration,
    },
    /// One RF scan point of range `range`.
    RfPoint {
        range: usize,
        point: RfPoint,
    },
    RfDone {
        stopped: bool,
        elapsed: Duration,
    },
    /// The manual search ended: the nearest matching carrier, and the
    /// count of other carriers in the window.
    SearchDone {
        found: Option<Carrier>,
        others: usize,
        elapsed: Duration,
        /// The code that the code search found.
        code: Option<PlScrambling>,
    },
    /// The code search tries `code`, the `tried`-th code.
    CodeSearch {
        code: u32,
        tried: u32,
    },
    Signal(SignalInfo),
    /// I/Q symbols of the tuned carrier.
    Iq(Vec<(i8, i8)>),
    Error(String),
}

pub struct Worker {
    jobs: Sender<Job>,
    pub events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    /// Read I/Q symbols while a carrier is tuned (the I/Q tab is open).
    iq_on: Arc<AtomicBool>,
    iq_point: Arc<AtomicU8>,
    /// The tuned carrier's transport stream.
    pub ts: Arc<TsShared>,
}

impl Worker {
    /// Start the tuner thread. `repaint` wakes the GUI when an event arrives.
    pub fn start(mut fe: Box<dyn Frontend>, repaint: impl Fn() + Send + 'static) -> Self {
        let (jobs, job_rx) = channel::<Job>();
        let (tx, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let busy = Arc::new(AtomicBool::new(false));
        let (stop2, busy2) = (stop.clone(), busy.clone());
        let iq_on = Arc::new(AtomicBool::new(false));
        let iq_point = Arc::new(AtomicU8::new(1));
        let (iq_on2, iq_point2) = (iq_on.clone(), iq_point.clone());
        let ts = Arc::new(TsShared::default());
        let ts2 = ts.clone();
        thread::Builder::new()
            .name("tuner".into())
            .spawn(move || {
                let send = |e: Event| {
                    let ok = tx.send(e).is_ok();
                    repaint();
                    ok
                };
                // While a carrier is tuned, poll its status about twice a second,
                // and read I/Q symbols in between when the I/Q tab asks for them.
                let mut tuned = false;
                let mut feed: Option<TsFeed> = None;
                let mut last_signal = Instant::now();
                loop {
                    let iq = tuned && iq_on2.load(Ordering::Relaxed);
                    let wait = if iq { 1 } else { 500 };
                    let job = match job_rx.recv_timeout(Duration::from_millis(wait)) {
                        Ok(job) => job,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if tuned && last_signal.elapsed() >= Duration::from_millis(480) {
                                last_signal = Instant::now();
                                match fe.signal() {
                                    Ok(s) => send(Event::Signal(s)),
                                    Err(e) => send(Event::Error(e)),
                                };
                            }
                            if iq {
                                // 8 symbols: about 100 ms on the 5927.
                                match fe.iq_symbols(8, iq_point2.load(Ordering::Relaxed)) {
                                    Ok(v) => send(Event::Iq(v)),
                                    Err(e) => {
                                        iq_on2.store(false, Ordering::Relaxed);
                                        send(Event::Error(e))
                                    }
                                };
                            }
                            continue;
                        }
                        Err(_) => return,
                    };
                    // A stream filter change keeps the tune and the stream.
                    if let Job::Isi(isi) = job {
                        match fe.set_isi(isi) {
                            Ok(()) => send(Event::Log(match isi {
                                Some(i) => format!("Stream filter: ISI {i}"),
                                None => "Stream filter: all ISIs".into(),
                            })),
                            Err(e) => send(Event::Error(e)),
                        };
                        continue;
                    }
                    busy2.store(true, Ordering::Relaxed);
                    // Every job moves the tuner: the stream of the old carrier ends.
                    drop(feed.take());
                    stop2.store(false, Ordering::Relaxed);
                    match job {
                        Job::Scan { lnb, ranges, mode } => {
                            tuned = false;
                            // A blind scan uses the default PL scrambling.
                            let _ = fe.set_pls(None);
                            let t0 = Instant::now();
                            let mut stopped = false;
                            for (i, range) in ranges.iter().enumerate() {
                                send(Event::Log(format!(
                                    "Blind scan {}-{} MHz {}",
                                    range.start_khz / 1000,
                                    range.stop_khz / 1000,
                                    range.pol.label()
                                )));
                                let r = fe.blind_scan(&lnb, range, mode, &mut |e| {
                                    if stop2.load(Ordering::Relaxed) {
                                        return false;
                                    }
                                    match e {
                                        ScanEvent::Progress { at_khz } => {
                                            send(Event::Progress { range: i, at_khz })
                                        }
                                        ScanEvent::Found(c) => send(Event::Found(c)),
                                        ScanEvent::Log(s) => send(Event::Log(s)),
                                        ScanEvent::Rf(point) => {
                                            send(Event::RfPoint { range: i, point })
                                        }
                                    }
                                });
                                if let Err(e) = r {
                                    send(Event::Error(e));
                                }
                                if stop2.load(Ordering::Relaxed) {
                                    stopped = true;
                                    break;
                                }
                            }
                            send(Event::ScanDone {
                                stopped,
                                elapsed: t0.elapsed(),
                            });
                        }
                        Job::Isi(_) => {}
                        Job::Search {
                            lnb,
                            freq_khz,
                            range_khz,
                            pol,
                            min_sr,
                            standard,
                            pls,
                            auto_code,
                        } => {
                            tuned = false;
                            let t0 = Instant::now();
                            if let Err(e) = fe.set_pls(pls)
                                && pls.is_some()
                            {
                                send(Event::Error(e));
                            }
                            let range = ScanRange {
                                start_khz: freq_khz.saturating_sub(range_khz),
                                stop_khz: freq_khz + range_khz,
                                pol,
                            };
                            send(Event::Log(format!(
                                "Search {:.3} MHz +/- {} MHz {}",
                                f64::from(freq_khz) / 1000.0,
                                range_khz / 1000,
                                pol.label()
                            )));
                            let mut all = Vec::new();
                            // A window across the band switch is two scans.
                            let parts = range.split_at_switch(&lnb);
                            for part in &parts {
                                let r = fe.blind_scan(&lnb, part, BlindMode::Device, &mut |e| {
                                    if stop2.load(Ordering::Relaxed) {
                                        return false;
                                    }
                                    match e {
                                        ScanEvent::Found(c) => all.push(c),
                                        ScanEvent::Log(s) => {
                                            send(Event::Log(s));
                                        }
                                        _ => {}
                                    }
                                    true
                                });
                                if let Err(e) = r {
                                    send(Event::Error(e));
                                }
                            }
                            let code_range = parts
                                .iter()
                                .copied()
                                .find(|p| (p.start_khz..=p.stop_khz).contains(&freq_khz))
                                .unwrap_or(range);
                            let ok: Vec<Carrier> = all
                                .into_iter()
                                .filter(|c| c.freq_khz.abs_diff(freq_khz) <= range_khz)
                                .filter(|c| c.symbol_rate >= min_sr)
                                .filter(|c| standard.is_none_or(|s| c.standard == s))
                                .collect();
                            let best = ok
                                .iter()
                                .min_by_key(|c| c.freq_khz.abs_diff(freq_khz))
                                .cloned();
                            let mut code = None;
                            let mut best = best;
                            if best.is_none() && auto_code && !stop2.load(Ordering::Relaxed) {
                                send(Event::Log(
                                    "No carrier gives a stream: auto-search of the PL code".into(),
                                ));
                                let mut tried = 0u32;
                                let r = fe.pls_search(
                                    &lnb,
                                    &code_range,
                                    min_sr,
                                    &mut dbs_core::pls_search_order(),
                                    &mut |c| {
                                        tried += 1;
                                        if tried == 1 || tried.is_multiple_of(5) {
                                            send(Event::CodeSearch { code: c, tried });
                                        }
                                        !stop2.load(Ordering::Relaxed)
                                    },
                                );
                                match r {
                                    Ok(Some((c, p))) => {
                                        send(Event::Log(format!(
                                            "PL code found: {p:?} on {}",
                                            c.short_name()
                                        )));
                                        best = Some(c);
                                        code = Some(p);
                                    }
                                    Ok(None) => {}
                                    Err(e) => {
                                        send(Event::Error(e));
                                    }
                                }
                            }
                            send(Event::SearchDone {
                                others: ok.len().saturating_sub(best.is_some() as usize),
                                found: best,
                                elapsed: t0.elapsed(),
                                code,
                            });
                        }
                        Job::RfScan {
                            lnb,
                            ranges,
                            step_khz,
                        } => {
                            tuned = false;
                            let t0 = Instant::now();
                            let mut stopped = false;
                            for (i, range) in ranges.iter().enumerate() {
                                send(Event::Log(format!(
                                    "RF scan {}-{} MHz {}, {} kHz steps",
                                    range.start_khz / 1000,
                                    range.stop_khz / 1000,
                                    range.pol.label(),
                                    step_khz
                                )));
                                let r = fe.rf_scan(&lnb, range, step_khz, &mut |p| {
                                    !stop2.load(Ordering::Relaxed)
                                        && send(Event::RfPoint { range: i, point: p })
                                });
                                if let Err(e) = r {
                                    send(Event::Error(e));
                                    break;
                                }
                                if stop2.load(Ordering::Relaxed) {
                                    stopped = true;
                                    break;
                                }
                            }
                            send(Event::RfDone {
                                stopped,
                                elapsed: t0.elapsed(),
                            });
                        }
                        Job::Tune { lnb, carrier } => {
                            send(Event::Log(format!("Tune {}", carrier.short_name())));
                            match fe.tune(&lnb, &carrier) {
                                Ok(s) => {
                                    tuned = true;
                                    let locked = s.locked;
                                    send(Event::Signal(s));
                                    if locked {
                                        match fe.open_ts() {
                                            Ok(r) => feed = Some(TsFeed::start(r, ts2.clone())),
                                            Err(e) => {
                                                *ts2.error.lock().unwrap() = Some(e.clone());
                                                send(Event::Log(format!("No TS: {e}")));
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    tuned = false;
                                    send(Event::Error(e));
                                }
                            }
                        }
                    }
                    busy2.store(false, Ordering::Relaxed);
                }
            })
            .expect("spawn the tuner thread");
        Self {
            jobs,
            events,
            stop,
            busy,
            iq_on,
            iq_point,
            ts,
        }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Read I/Q symbols (true) or stop (false).
    pub fn set_iq(&self, on: bool, point: u8) {
        self.iq_point.store(point, Ordering::Relaxed);
        self.iq_on.store(on, Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }

    /// The next event, if one is waiting.
    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}
