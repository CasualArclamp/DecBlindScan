// made by CasualArclamp
//! The transport stream of the tuned carrier: a thread reads it from the
//! front end, cuts it into packets, gives them to the PSI/SI analyser, and
//! hands them to the player through a tap when one is set.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use dbs_core::TsReader;
use dbs_core::ts::{TS_LEN, TsAligner};
use decsat_ts::TsAnalyser;

/// What the GUI shares with the stream thread.
#[derive(Default)]
pub struct TsShared {
    pub analyser: Mutex<TsAnalyser>,
    /// The player's tap: every packet batch goes here.
    pub tap: Mutex<Option<SyncSender<Vec<[u8; TS_LEN]>>>>,
    /// Bumped at each new stream (a new tune): the GUI stops its player.
    pub epoch: AtomicU64,
    pub running: AtomicBool,
    /// Packet batches the player was too slow to take.
    pub tap_dropped: AtomicU64,
    pub error: Mutex<Option<String>>,
    /// The stream is generic (BBFRAMEs with GSE), not TS.
    pub generic: AtomicBool,
    pub ip: Mutex<crate::ipstate::IpState>,
}

/// A running stream thread. Dropping it stops the stream.
pub struct TsFeed {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TsFeed {
    pub fn start(mut reader: Box<dyn TsReader>, sh: Arc<TsShared>) -> Self {
        *sh.analyser.lock().unwrap() = TsAnalyser::new();
        *sh.error.lock().unwrap() = None;
        sh.ip.lock().unwrap().reset();
        sh.generic.store(reader.generic(), Ordering::Relaxed);
        sh.epoch.fetch_add(1, Ordering::Relaxed);
        sh.running.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = thread::Builder::new()
            .name("ts".into())
            .spawn(move || {
                if reader.generic() {
                    generic(reader, &sh, &stop2);
                    sh.running.store(false, Ordering::Relaxed);
                    return;
                }
                let mut al = TsAligner::default();
                let mut buf = Vec::new();
                let mut tick = Instant::now();
                while !stop2.load(Ordering::Relaxed) {
                    match reader.read(&mut buf) {
                        Ok(0) => {}
                        Ok(_) => {
                            let packets = al.push(&buf);
                            if packets.is_empty() {
                                continue;
                            }
                            {
                                let mut a = sh.analyser.lock().unwrap();
                                packets.iter().for_each(|p| a.packet(p));
                            }
                            let mut tap = sh.tap.lock().unwrap();
                            if let Some(tx) = tap.as_ref() {
                                match tx.try_send(packets) {
                                    Ok(()) => {}
                                    Err(TrySendError::Full(_)) => {
                                        sh.tap_dropped.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Err(TrySendError::Disconnected(_)) => *tap = None,
                                }
                            }
                        }
                        Err(e) => {
                            *sh.error.lock().unwrap() = Some(e);
                            break;
                        }
                    }
                    let dt = tick.elapsed().as_secs_f64();
                    if dt >= 0.25 {
                        tick = Instant::now();
                        sh.analyser.lock().unwrap().tick(dt);
                    }
                }
                sh.running.store(false, Ordering::Relaxed);
            })
            .expect("spawn the TS thread");
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for TsFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A generic stream: BBFRAMEs, GSE to IP (DecSAT's decoder, one for all
/// ISIs, with its blind IPv4 search), and the IP tab's state.
fn generic(mut reader: Box<dyn TsReader>, sh: &TsShared, stop: &AtomicBool) {
    let mut finder = dbs_core::bbframe::BbFinder::default();
    let mut gse = decsat_gse::GseIp::new();
    let mut buf = Vec::new();
    let mut out = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        match reader.read(&mut buf) {
            Ok(0) => {}
            Ok(_) => {
                let mut ip = sh.ip.lock().unwrap();
                finder.push(&buf, |f| {
                    ip.frame(f);
                    out.clear();
                    gse.bbframe(f, &mut out);
                    for p in &out {
                        ip.packet(p);
                    }
                });
            }
            Err(e) => {
                *sh.error.lock().unwrap() = Some(e);
                break;
            }
        }
    }
}
