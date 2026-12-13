// made by CasualArclamp
//! The tuner thread. One tuner does one job at a time, and every front-end
//! call blocks, so the GUI sends jobs here and reads events back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use dbs_core::{BlindMode, Carrier, Frontend, Lnb, RfPoint, ScanEvent, ScanRange, SignalInfo};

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
    Signal(SignalInfo),
    Error(String),
}

pub struct Worker {
    jobs: Sender<Job>,
    pub events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
}

impl Worker {
    /// Start the tuner thread. `repaint` wakes the GUI when an event arrives.
    pub fn start(mut fe: Box<dyn Frontend>, repaint: impl Fn() + Send + 'static) -> Self {
        let (jobs, job_rx) = channel::<Job>();
        let (tx, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let busy = Arc::new(AtomicBool::new(false));
        let (stop2, busy2) = (stop.clone(), busy.clone());
        thread::Builder::new()
            .name("tuner".into())
            .spawn(move || {
                let send = |e: Event| {
                    let ok = tx.send(e).is_ok();
                    repaint();
                    ok
                };
                // While a carrier is tuned, poll its status about twice a second.
                let mut tuned = false;
                loop {
                    let job = match job_rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(job) => job,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if tuned {
                                match fe.signal() {
                                    Ok(s) => send(Event::Signal(s)),
                                    Err(e) => send(Event::Error(e)),
                                };
                            }
                            continue;
                        }
                        Err(_) => return,
                    };
                    busy2.store(true, Ordering::Relaxed);
                    stop2.store(false, Ordering::Relaxed);
                    match job {
                        Job::Scan { lnb, ranges, mode } => {
                            tuned = false;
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
                                    send(Event::Signal(s));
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
        }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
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
