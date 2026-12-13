// made by CasualArclamp
//! BBFRAMEs out of a raw byte stream: a 10-byte BBHEADER found by its CRC-8
//! (EN 302 307 §5.1.6), then DFL bits of data field. The 5927 gives the
//! frames with some bytes repeated, so the finder checks every header and
//! looks again byte by byte after a frame.

/// BBHEADER length, bytes.
pub const BBHEADER_LEN: usize = 10;
/// The longest data field (normal frame, 9/10, 64800-bit FEC frame), bytes.
const MAX_DFL: usize = 7274;

/// CRC-8 of the BBHEADER: polynomial x^8+x^7+x^6+x^4+x^2+1 (0xD5).
pub fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0xD5
            } else {
                c << 1
            };
        }
    }
    c
}

/// A BBHEADER at the start of `h`, if one is there: TS/GS not "transport"
/// (a generic stream), a good CRC, and a DFL that can be.
pub fn header(h: &[u8]) -> Option<usize> {
    if h.len() < BBHEADER_LEN || h[0] >> 6 == 3 || crc8(&h[..9]) != h[9] {
        return None;
    }
    let dfl = u16::from_be_bytes([h[4], h[5]]) as usize;
    (dfl > 0 && dfl.is_multiple_of(8) && dfl / 8 <= MAX_DFL).then_some(dfl / 8)
}

/// Cuts a byte stream into BBFRAMEs (header and data field).
#[derive(Debug, Default)]
pub struct BbFinder {
    buf: Vec<u8>,
    /// Bytes passed over between frames.
    pub skipped: u64,
    pub frames: u64,
}

impl BbFinder {
    /// Add bytes; `f` gets each whole frame.
    pub fn push(&mut self, data: &[u8], mut f: impl FnMut(&[u8])) {
        if data.iter().all(|&b| b == 0) {
            return;
        }
        self.buf.extend_from_slice(data);
        let mut i = 0;
        while i + BBHEADER_LEN <= self.buf.len() {
            match header(&self.buf[i..]) {
                Some(dfl) => {
                    let end = i + BBHEADER_LEN + dfl;
                    if end > self.buf.len() {
                        break;
                    }
                    f(&self.buf[i..end]);
                    self.frames += 1;
                    i = end;
                }
                None => {
                    i += 1;
                    self.skipped += 1;
                }
            }
        }
        self.buf.drain(..i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(isi: u8, field: &[u8]) -> Vec<u8> {
        let dfl = (field.len() * 8) as u16;
        let mut h = vec![0x43, isi, 0, 0, (dfl >> 8) as u8, dfl as u8, 0, 0, 0];
        h.push(crc8(&h));
        h.extend_from_slice(field);
        h
    }

    #[test]
    fn finds_frames_across_pieces_and_junk() {
        let mut s = vec![8u8; 37];
        s.extend(frame(5, &[1u8; 300]));
        s.extend([8u8; 31]);
        s.extend(frame(6, &[2u8; 200]));
        let mut f = BbFinder::default();
        let mut got = Vec::new();
        f.push(&s[..250], |fr| got.push(fr.to_vec()));
        f.push(&s[250..], |fr| got.push(fr.to_vec()));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0][1], 5);
        assert_eq!(got[1].len(), 210);
        assert_eq!(f.skipped, 68);
    }
}
