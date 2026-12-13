// made by CasualArclamp
//! Transport-stream packets out of a byte stream: find the 0x47 sync,
//! keep it, and drop the bytes between packets (the empty, all-zero buffers
//! that the TBS driver gives back).

/// One MPEG-TS packet.
pub const TS_LEN: usize = 188;

/// Cuts a byte stream into 188-byte packets.
#[derive(Debug, Default)]
pub struct TsAligner {
    buf: Vec<u8>,
    /// Bytes dropped while out of sync.
    pub skipped: u64,
}

impl TsAligner {
    /// Add bytes; returns the whole packets now ready.
    pub fn push(&mut self, data: &[u8]) -> Vec<[u8; TS_LEN]> {
        if data.iter().all(|&b| b == 0) {
            return Vec::new();
        }
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        let mut i = 0;
        while i + TS_LEN <= self.buf.len() {
            let synced = self.buf[i] == 0x47
                && (i + 2 * TS_LEN > self.buf.len() || self.buf[i + TS_LEN] == 0x47);
            if synced {
                out.push(self.buf[i..i + TS_LEN].try_into().expect("188 bytes"));
                i += TS_LEN;
            } else {
                i += 1;
                self.skipped += 1;
            }
        }
        self.buf.drain(..i);
        out
    }
}

/// The PID of a packet.
pub fn pid(p: &[u8; TS_LEN]) -> u16 {
    u16::from_be_bytes([p[1] & 0x1F, p[2]])
}

/// Counts continuity-counter gaps (lost packets) for each PID.
#[derive(Debug, Default)]
pub struct CcCheck {
    last: std::collections::HashMap<u16, u8>,
    /// Gaps seen.
    pub errors: u64,
}

impl CcCheck {
    pub fn check(&mut self, p: &[u8; TS_LEN]) {
        let pid = pid(p);
        if pid == 0x1FFF || p[3] & 0x10 == 0 {
            return;
        }
        let cc = p[3] & 0x0F;
        if let Some(prev) = self.last.insert(pid, cc)
            && cc != (prev + 1) & 0x0F
            && cc != prev
        {
            self.errors += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(pid: u16, cc: u8) -> [u8; TS_LEN] {
        let mut p = [0xAAu8; TS_LEN];
        p[0] = 0x47;
        p[1] = (pid >> 8) as u8;
        p[2] = pid as u8;
        p[3] = 0x10 | cc;
        p
    }

    #[test]
    fn aligns_across_pieces_and_skips_zero_buffers() {
        let mut bytes = vec![1, 2, 3];
        for cc in 0..6 {
            bytes.extend_from_slice(&pkt(0x100, cc));
        }
        let mut a = TsAligner::default();
        let mut got = a.push(&bytes[..200]);
        assert!(a.push(&[0u8; 500]).is_empty());
        got.extend(a.push(&bytes[200..]));
        assert_eq!(got.len(), 6);
        assert_eq!(a.skipped, 3);
        let mut c = CcCheck::default();
        got.iter().for_each(|p| c.check(p));
        assert_eq!(c.errors, 0);
        c.check(&pkt(0x100, 9));
        assert_eq!(c.errors, 1);
    }
}
