// made by CasualArclamp
//! What the IP tab shows of a generic stream: frames for each stream (ISI),
//! the IP packets that DecSAT's GSE decoder finds in them, and what can be
//! read from those packets: top talkers, DNS names, SIP calls and SAP
//! session announcements. Packets also go to a live Wireshark and to a pcap
//! file when these are on.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Instant, SystemTime};

use decsat_gse::IpPacket;
use decsat_ip::dns::DnsRx;
use decsat_ip::mcast::{sap_sdp, udp_payload};
use decsat_ip::{IpStats, PcapWriter};

/// One stream (ISI) of the carrier.
#[derive(Debug, Clone, Copy, Default)]
pub struct IsiRow {
    pub frames: u64,
    pub bytes: u64,
}

/// One SIP dialog, by its Call-ID.
#[derive(Debug, Clone)]
pub struct SipCall {
    pub from: String,
    pub to: String,
    /// The last request or status line.
    pub state: String,
    pub messages: u64,
    pub src: IpAddr,
    pub dst: IpAddr,
    pub last: f64,
}

/// One SAP announcement (a multicast session).
#[derive(Debug, Clone)]
pub struct SapRow {
    pub name: String,
    pub group: Option<IpAddr>,
    pub port: Option<u16>,
    pub media: String,
    pub count: u64,
    pub last: f64,
}

pub struct IpState {
    t0: Instant,
    pub frames: u64,
    pub ip_packets: u64,
    pub ip_bytes: u64,
    pub isi: BTreeMap<u8, IsiRow>,
    pub stats: IpStats,
    pub dns: DnsRx,
    pub sip: BTreeMap<String, SipCall>,
    pub sap: BTreeMap<String, SapRow>,
    wireshark: Option<(Child, PcapWriter<ChildStdin>)>,
    record: Option<PcapWriter>,
    pub record_path: Option<String>,
    pub error: Option<String>,
}

impl Default for IpState {
    fn default() -> Self {
        Self {
            t0: Instant::now(),
            frames: 0,
            ip_packets: 0,
            ip_bytes: 0,
            isi: BTreeMap::new(),
            stats: IpStats::default(),
            dns: DnsRx::new(),
            sip: BTreeMap::new(),
            sap: BTreeMap::new(),
            wireshark: None,
            record: None,
            record_path: None,
            error: None,
        }
    }
}

/// Where Wireshark is installed.
fn wireshark_exe() -> Option<std::path::PathBuf> {
    [
        "C:/Program Files/Wireshark/Wireshark.exe",
        "/usr/bin/wireshark",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .find(|p| p.is_file())
}

impl IpState {
    /// Seconds since the stream started.
    pub fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// Start over for a new stream; Wireshark and the recording stay on.
    pub fn reset(&mut self) {
        let ws = self.wireshark.take();
        let rec = self.record.take();
        let path = self.record_path.take();
        *self = Self::default();
        self.wireshark = ws;
        self.record = rec;
        self.record_path = path;
    }

    pub fn frame(&mut self, bbframe: &[u8]) {
        self.frames += 1;
        let row = self.isi.entry(bbframe[1]).or_default();
        row.frames += 1;
        row.bytes += bbframe.len() as u64;
    }

    pub fn packet(&mut self, p: &IpPacket) {
        self.ip_packets += 1;
        self.ip_bytes += p.data.len() as u64;
        self.stats.add(&p.info);
        let now = self.now();
        if let Some((payload, sport, dport)) = udp_payload(&p.data, &p.info) {
            let src = (p.info.src, sport);
            let dst = (p.info.dst, dport);
            if [53, 5353, 5355].iter().any(|&x| x == sport || x == dport) {
                self.dns.udp(src, dst, payload, now);
            }
            if (sport == 5060 || dport == 5060)
                && let Some(m) = decsat_ip::ed137::sip(payload)
            {
                {
                    let c = self.sip.entry(m.call_id.clone()).or_insert(SipCall {
                        from: m.from.clone(),
                        to: m.to.clone(),
                        state: String::new(),
                        messages: 0,
                        src: p.info.src,
                        dst: p.info.dst,
                        last: now,
                    });
                    c.state = m.start.clone();
                    c.messages += 1;
                    c.last = now;
                }
            }
            if dport == 9875
                && let Some(s) = sap_sdp(payload)
            {
                {
                    let name = s.name.clone().unwrap_or_else(|| "(no name)".into());
                    let key = format!("{name}|{:?}|{:?}", s.group, s.port);
                    let media = [s.media.clone(), s.encoding.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let r = self.sap.entry(key).or_insert(SapRow {
                        name,
                        group: s.group,
                        port: s.port,
                        media,
                        count: 0,
                        last: now,
                    });
                    r.count += 1;
                    r.last = now;
                }
            }
        }
        let at = SystemTime::now();
        if let Some((_, w)) = &mut self.wireshark
            && w.write(at, &p.data).and_then(|()| w.flush()).is_err()
        {
            // Wireshark closed.
            self.wireshark = None;
        }
        if let Some(w) = &mut self.record
            && let Err(e) = w.write(at, &p.data)
        {
            self.error = Some(format!("pcap: {e}"));
            self.record = None;
        }
    }

    pub fn wireshark_on(&mut self) -> bool {
        if let Some((c, _)) = &mut self.wireshark
            && matches!(c.try_wait(), Ok(Some(_)))
        {
            self.wireshark = None;
        }
        self.wireshark.is_some()
    }

    /// Start Wireshark reading a live pcap from its standard input.
    pub fn start_wireshark(&mut self) {
        let Some(exe) = wireshark_exe() else {
            self.error = Some("Wireshark was not found".into());
            return;
        };
        let child = Command::new(exe)
            .args(["-k", "-i", "-"])
            .stdin(Stdio::piped())
            .spawn();
        match child {
            Ok(mut c) => {
                let stdin = c.stdin.take().expect("piped stdin");
                match PcapWriter::new(stdin) {
                    Ok(w) => self.wireshark = Some((c, w)),
                    Err(e) => self.error = Some(format!("Wireshark: {e}")),
                }
            }
            Err(e) => self.error = Some(format!("Wireshark: {e}")),
        }
    }

    /// Stop feeding Wireshark (its window stays open with what it has).
    pub fn stop_wireshark(&mut self) {
        self.wireshark = None;
    }

    pub fn recording(&self) -> bool {
        self.record.is_some()
    }

    pub fn start_record(&mut self, path: &Path) {
        match PcapWriter::create(path) {
            Ok(w) => {
                self.record = Some(w);
                self.record_path = Some(path.display().to_string());
            }
            Err(e) => self.error = Some(format!("{}: {e}", path.display())),
        }
    }

    pub fn stop_record(&mut self) {
        if let Some(mut w) = self.record.take() {
            let _ = w.flush();
        }
    }
}
