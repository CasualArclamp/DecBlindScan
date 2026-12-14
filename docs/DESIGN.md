<!-- made by CasualArclamp -->
# DecBlindScan design

## Decisions (2026-12-13)

- Own repo, `CasualArclamp/DecBlindScan`. DecSAT crates come in as git dependencies, pinned to a commit, when the player arrives.
- Receivers:
  - TBS 5927 (STV0910 demodulator, STV6120 tuner) through the TBS BDA driver on Windows.
  - Other TBS STV0910 and STiD135 cards. These are not tested here.
  - The Linux DVB API with the CrazyCat/TBS blind-scan and spectrum calls.
- Dish control: universal LNB (LOF 9750/10600 MHz, switch at 11700 MHz), 22 kHz, V/H. DiSEqC comes later.
- Milestones, in this order:
  1. Main screen as EBSpro's Discover tab, with a simulated tuner. **Done.**
  2. RF scan: the STV0910 AGC sweep. One sweep takes tens of seconds. **Done.**
  3. Blind scan on the TBS 5927 (Blindscan 1 and 2), tune and status. **Done.**
  4. I/Q: demodulator symbols only. The receiver gives no baseband samples, so there is no waterfall. **Done.**
  5. PSI tree and built-in playback (DecSAT `decsat-video`, `decsat-ts`, `decsat-audio`). **Done.**
  6. GSE IP decoding (DecSAT `decsat-gse`, `decsat-ip`): done (IP tab, live Wireshark, pcap). Not done: SIP check on a carrier with SIP. The 49 MS/s MIS/ACM carriers show MATYPE TS/GS = 01 (generic continuous): most likely GSE. The 5927 must then give BBFRAMEs, not TS.
     - Live to Wireshark: pcap (LINKTYPE_RAW) into Wireshark's standard input, as DecSAT does (`decsat_ip::pcap::PcapWriter`).
     - A dedicated IP tab: DNS names (`decsat_ip::dns`), SIP calls (`decsat_ip::ed137` SIP reader), and other useful traffic (top talkers, multicast groups, HTTP hosts, TLS server names).
  7. DiSEqC: done (1.0, 1.1, tone burst). Linux DVB back end: not started.

## Hardware facts

From the StreamReader log of EBSpro on this machine (2026-12-13):

- `Frontend/demod IC: STV0910ADB (rev 5.1)`, `Tuner IC: STV6120_2`.
- The driver offers I2C access, the STV09XX blind scan, SignalEx/SignalInfo, MIS filtering, PLS control, MODCOD filtering and fast LNB control.
- IF range 950 to 2150 MHz.

Thus the program can read and write the demodulator registers directly. The RF scan, the blind scan and the I/Q read use these registers.
One tuner does one job at a time. The GUI sends jobs to a tuner thread (`apps/decblindscan/src/worker.rs`).

## TBS 5927 register access (measured 2026-12-13)

- The tuner filter (`KSCATEGORY_BDA_NETWORK_TUNER`) supports the QBOX property set `C6EFE5EB-855A-4F1B-B7AA-87B5E1DC4113`, IDs 0-7, 9-12, 15, 16, 18-21 (`examples/ks_probe.rs`).
- ID 10 is I2C access (`QBOX_I2CACCESS_CMD`, 259 bytes). Send it as a KSPROPERTY **Get**, with the struct as the instance data and as the output buffer.
- `chip_add` is the 8-bit address. The STV0910 is `0xD0`. A 2-byte write of `F1 00` and a 1-byte read gives `0x51` (STV0910 MID).
- `crates/dbs-tbs` sends `IOCTL_KS_PROPERTY` directly with `DeviceIoControl`. There is no DirectShow graph and no StreamReader.dll.
- Writes are a KSPROPERTY **Set** with `nlenth` 0. A Get with `nlenth` 0 fails with error 31.
- Each call takes about 12 ms (about 83 calls a second), for any length from 1 to 32 bytes.
- **Hazard:** a 64-byte read blocked `tbs5927.sys` until a replug. Keep transfers at 32 bytes or less. Every call has a 2 s timeout and a cancel.
- The 5927 uses the demod path at `0xF2xx`: its AGC1 integrator is live, and the `0xF4xx` path reads 0.
- The STV6120 (`0xC0`, behind the repeater `0xF12A`) has **8-bit** register addresses. Use `read_regs8`/`write_regs8`. A 16-bit address write sends a data byte into register 0.
- Repeater: the value after a replug is `0x34`. Open = `(v & !0x86) | 0x80`, close = `v`. `0xBA` (bit 1 set) does not pass the tuner.
- The 5927 uses STV6120 **tuner 1** (registers `0x02`-`0x08`). After an EBSpro lock on IF 1927.6 MHz, tuner 1 held LO 1927.5 MHz and tuner 2 held its power-on value. The name "STV6120_2" in the StreamReader log misleads.
- Tuner calibration register bit 0 = PLL locked (it reads `0x09` after each calibration).
- LNB power is a USB request to the bridge chip, not a demod register. On Windows it is QBOX ID 18 (TBSACCESS): mode 3 switches the supply on, then mode 1 (18 V) or 2 (13 V) selects the voltage. Mode 2 alone gives no voltage. Checked with a meter.
- RF scan in the GUI (RF Scan tab): `dbs_tbs::tbs5927::Tbs5927` implements `Frontend::rf_scan`. A 2 MHz step over 11700-12750 MHz takes 18 s. Open item: above about IF 1850 MHz the level jumps between the AGC range and the floor from one step to the next. A longer settle time, or a second AGC gain stage, may fix it.
- The owner's LNB is a universal LNB. The high band (LO 10600 MHz) needs the 22 kHz tone; without the tone the sweep shows the low band (LO 9750 MHz).
- RF scan (first version, 2026-12-13): tune tuner 1 in 5 MHz steps with a 10 MHz filter (CF 0 = 5 MHz cutoff), read `AGCIQIN` (`0xF20E`). Higher = more power. It settles within one read (12 ms). Below the AGC range it reads 0 and `POWERI` falls under its target (about 145). 950-2150 MHz takes 8 s. The carriers match EBSpro's list.
- `AGC1CN` (`0xF206`) bit 7 freezes the AGC: it is set cold and after EBSpro closes (`0x99`), clear while locked (`0x19`). Clear it for a sweep.
- A cold demod (after a power cycle) has no running AGC. The setup that EBSpro writes is in the difference of two register dumps (`reg_probe dump`), cold and locked.
- I/Q: `ISYMB`/`QSYMB` is one register pair, so each symbol costs one call. That gives about 80 symbols a second.

## Licence of the reference code

The Linux STV0910 and STV6120 drivers (tbsdtv, crazycat69, updatelee, neumo) are GPL-2.0-only. That licence does not mix with GPL-3.0-or-later.
Do not copy code from them. Use only the register addresses and bit fields, which are hardware facts, and write the sequences in our own code.
The research notes are in [research/tbs-bda-and-stv0910.md](research/tbs-bda-and-stv0910.md).

## Layout

- `crates/dbs-core`: carriers, LNB arithmetic, DVB-S2 bit rates (EN 302 307-1), the `Frontend` trait, the simulator.
- `crates/dbs-tbs`: TBS BDA receivers on Windows (KS property calls, QBOX I2C).
- `apps/decblindscan`: the egui GUI.

## Unattended checks

```powershell
cargo run -p decblindscan -- --start --tune --screenshot out/tuned.png --after 13
```

`--start` starts a scan, `--tune` tunes the third carrier when the scan ends, `--screenshot` saves the window and quits.

## Blind scan on the TBS 5927 (milestone 2, 2026-12-13)

EBSpro has two methods, and DecBlindScan has both (`BlindMode`):

- **Blindscan 2** (default, "demod search"): the program steps the tuner (72 MHz filter). In each window the STV0910 searches the carrier itself, from the low edge up. After each lock the search continues above that carrier. The windows overlap by 10 MHz, so a carrier at a filter edge gets a second chance.
- **Blindscan 1** ("RF peaks"): an RF scan (2 MHz steps) gives candidates (`dbs_core::peaks`). The demod tries a blind lock at each one. Its result depends on the RF trace. One GUI run in three missed one of three adjacent 49 MS/s carriers.

The blind search (register facts from the research notes, own code):

1. `DMDISTATE` `0x5C` (stop), tune the STV6120, close the repeater.
2. `DEMOD` bit 7 clear (automatic roll-off). `DMDCFGMD |= 0xF0`. `DMDISTATE` `0x1F`. `CARCFG` `0x46`.
3. `CFRUP`/`CFRLOW`/`CFRINIT` (offsets, kHz × 65536 / 135000), `SFRINIT`/`SFRUP`/`SFRLOW` (S/s × 65536 / 135 MHz).
4. `DMDISTATE` `0x00`. Poll `DSTATUS` bit 3. A present carrier locks in 35-120 ms. The timeout is 1.5 s.
5. **Lock check**: `PDELSTATUS1` bit 1 (packet delineator) must set within 400 ms. Demod locks without it were false (wrong SR, no MODCOD, about 5 dB).

Readout after the lock:

| Value | Source | Checked against EBSpro |
|---|---|---|
| Carrier IF | tuned IF + `CFR` offset (a positive offset = above the tuned IF) | yes, within 15 kHz |
| Symbol rate | `SFR` × 135 MHz / 2^32, plus `SFR` × `TMGREG` / 2^29 | yes, within 6 kS/s at 49 MS/s |
| MODCOD | `DMDMODCOD` bits 6:2, the most common of 12 reads (ACM) | CCM yes; ACM changes from frame to frame |
| Pilots, short frames | `DMDMODCOD` bits 0 and 1 | yes |
| Roll-off | `TMGOBS` bits 7:6 (00 = 0.35, 01 = 0.25, 10 = 0.20, 11 = "Auto") | yes |
| CCM/ACM, SIS/MIS | `MATSTR1` bits 4 and 5 | yes |
| Spectral inversion | `SPECINV_DEMOD`, `0xF224` bit 7 | yes (12554 inverted, others normal) |
| SNR | own fit: 67.3 − 15.5 × log10(`NNOSPLHT`) | yes, near 12-14 dB only |
| RF level | own fit: 0.00308 × `AGCIQIN` − 149.1 dBm | yes, -39 to -50 dBm only |
| DVB-S FEC | `VITCURPUN` bits 4:0 | no DVB-S carrier to test |

Open items: the MIS stream count (`MATSTR0` changes on every read), the ACM bit rate (the table uses one MODCOD), more calibration points for SNR and level, a DVB-S test, and a test after a power cycle (cold demod).

## Tune and status (milestone 2b, 2026-12-13)

- `tune()`: LNB supply and tone (300 ms settle only on a change), tuner cutoff from the carrier width, then the blind search with `SFRLOW`/`SFRUP` at ±5 % of the known SR and a carrier span of 0.4 × SR (1-5 MHz). A lock takes 0.75-0.8 s.
- `signal()` (twice a second): the lock is `DSTATUS` bit 3 plus the stream lock. The margin is the SNR minus the QEF Es/N0 of the MODCOD of the current frame (EN 302 307-1 table 13; DVB-S from EN 300 421). L % = -75 to -25 dBm. Q % = 0 to 10 dB margin. BER is not read yet.
- The useful bit rate counts the pilot blocks. EBSpro gives 16.715 Mbit/s for 12554.561 (8PSK 3/4, pilots on); that is the value for a frame without pilots. DecBlindScan gives 16.329 Mbit/s.
- When the program closes (`Drop`), the demod stops and the LNB goes off, as in EBSpro.

## Cold start (2026-12-13)

After a power cycle (and no EBSpro) a blind scan found nothing, and `POWERI` was 2 at every frequency: no RF reached the ADC. The cause was STV6120 register `0x0A`. Its bits 3 and 4 were clear (`0x03`); every working dump had `0x1B`. `Tbs5927::init()` (called by `open()`) now sets them. With that, the cold box found the same five carriers in 32 s.

`init()` also writes the demod setup values from the EBSpro lock dump (`COLD_INIT`: `OUTCFG`, `SYNTCTRL`, `GENCFG`, `AGC1CN`, `KREFTMG2`, the carrier-loop registers, `MODCODLST1`, `NOSRAMCFG`, `PDELCTRL2/3`, `ISIBITENA`, `TSCFGH`, and 100 LDPC iterations for each MODCOD). Which of these the demod needs is not known: each test needs a power cycle.

## I/Q symbols (milestone 3, 2026-12-13)

- Write `IQCONST` (`0xF200`) = `IQSYMB_SEL` (bits 4:0), then read `ISYMB`/`QSYMB` (`0xF202`) as 2 signed bytes: one symbol for each I2C call, 60-80 symbols a second.
- Tap points on 12554.561 (8PSK 3/4, SNR 12 dB), 400 symbols each, MER from the program's own PSK decision:

| Point | Picture | MER |
|---|---|---|
| 0 | 8PSK clusters, radius 55 | 12.0 dB |
| 1 | 8PSK clusters, radius 55 (default) | 12.2 dB |
| 2 | 8PSK clusters, radius 28 | 11.9 dB |
| 3, 5, 6, 7 | a disc, no clusters | 5.7-8.1 dB |
| 4 | a ring, no clear clusters | 10.9 dB |

- The I/Q tab (layout A) reads symbols only while it is open and the carrier is locked. The MER on point 1 agrees with the demod SNR within 0.2 dB.

## Transport stream from the 5927 (milestone 5, 2026-12-13)

The TS comes through kernel streaming, with no DirectShow graph (`dbs_tbs::tspin`):

1. Make an instance of each pin with `KsCreatePin` (ksuser.dll):
   - receiver filter pin 1 (output): `MEDIATYPE_Stream` / `KSDATAFORMAT_SUBTYPE_BDA_MPEG2_TRANSPORT`, standard medium;
   - receiver filter pin 0 (input) and tuner filter pin 1 (output): `MEDIASUBTYPE_MPEG2_TRANSPORT` with a `BDA_TRANSPORT_INFO` format (188-byte packets, 96256-byte frames), TBS medium `{F102C41F-7FA1-4842-A0C8-DC41176EC844}` id `0x8C803EA0`; the tuner output connects to the receiver input (`PinToHandle`);
   - tuner filter pin 0 (input): `KSDATAFORMAT_TYPE_BDA_ANTENNA`. Without it, the tuner output stays "not connected".
2. Set every pin to ACQUIRE, PAUSE, then RUN (`KSPROPERTY_CONNECTION_STATE`).
3. Read 96256-byte buffers with `IOCTL_KS_READ_STREAM` (`0x2F4017`, function 5).

Findings:

- The driver gives back full buffers at once. About 10 in 11 are all zero; `dbs_core::ts::TsAligner` drops them and finds the sync.
- After a cold start `TSSYNC` (`0xF375`) is `0x20`, and the sync byte comes out as `0x00`. EBSpro has `0x00`, which gives `0x47`. `init()` now writes `TSSYNC` and `TSCFGL` (`0xF374` = `0x20`).
- 12554.561 V: 16.319 Mbit/s for 10 s, the same as `TSBITRATE`. The only continuity gaps are in the first 214 packets. ffprobe shows one H.264 1080 programme with four MP2 tracks, and ffmpeg decodes pictures.

## Player tab (layout C, 2026-12-13)

- DecSAT crates `decsat-ts`, `decsat-video` and `decsat-audio` come in as git dependencies, pinned to tag `v1.9.0`.
- After a tune that locks, the worker opens the TS (`Frontend::open_ts`). A `ts` thread (`tsfeed.rs`) aligns the packets, feeds `decsat_ts::TsAnalyser`, and hands batches to the player tap. Every new job stops the stream.
- The tab: services on the left (click one to play), the picture on the right, and the PID table under them (type, service, Mbit/s with a bar, CC errors, scrambled). The first service with video plays at once.
- The simulator plays a TS file: set `DBS_SIM_TS` to its path.
- Hardware check, 12554.561 V: 4599 pictures in about 95 s (50/s), 0 dropped, one ffmpeg start, clock "sound". ffmpeg reported 374 decode errors; most likely these are from the start, before the first full picture (not checked).

## Generic streams on the 5927 (milestone 6, started 2026-12-13)

12281.743 V (49086 kS/s): BBHEADER MATYPE1 = `0x43` (generic continuous, MIS, ACM, roll-off 0.20). MATYPE2 (ISI) changes from frame to frame: many streams. UPL = 0. DFL is 15928 or 42960 bits.

Experiments, with `ts_probe` and `TS_REGS` (writes after the tune):

| Setting | What came out |
|---|---|
| EBSpro TS values | about 0.8 Mbit/s of bytes, no TS sync, bytes repeated 2-4 times, idle value 0x08 |
| `FRAME_MODE` (PDELCTRL2 `0xF351` bit 1) | one buffer in 3 s, mostly 0x08 |
| `TSFIFO_EMBINDVB` (TSCFGL `0xF374` bit 2) | a BBHEADER (CRC-8 good) about every 500 bytes; after it, either 0x08 fill or about 500 bytes of data. The rest of each data field is lost. |
| `EMBINDVB` + `FRAME_MODE` (+ `TSINSDELM/L` = `0x17/0xFF`) | almost nothing |

The USB bridge seems to take only the first ~500 bytes of each frame. `TSSTATEM` (`0xF370`) is `0xFA` after a lock: `TSFRAME_MODE` is already set.

EBSpro's StreamReader.dll lists "Turbosight BBFrame streaming support", "Force DVB-S2 BBframe mode" (with "Encapsulated in TS, PID 270" for the STiD135), and its StreamReader.ini has a `FrameMode=1` key for direct hardware control. EBSpro run with `FrameMode=1` on this carrier: it showed MIS (4), about 318 kbit/s on stream 0, and SYNC 250 / TEI 212 / CC 233 errors. The registers it left:

- `PDELCTRL2` = `0xA1` (`FORCE_CONTINUOUS`; `FRAME_MODE` off)
- `TSCFGL` = `0x24` (`EMBINDVB`)
- `TSINSDELM/L` = `0x17/0xFF`
- `TSDLYSET` = `00 78 C0`

With these values the 5927 gives whole frames: header, data field, and 30-31 bytes that the demod adds. Filler frames (data field all 0x08) are clean. But in frames with data, 41-53 % of the bytes are repeats of the byte before (`a2a2a2`, `f1f1f1f1`). `TSFIFO_MANSPEED` 1-3, `TSFIFO_DVBCI` and `TSFIFO_DUTY50` do not change this. An ISI filter (`PDELCTRL1` `FILTER_EN`) passes only stream 0, which is all filler.

EBSpro with "Raw data handling" on (Streaming Control menu): input about 39 Mbit/s for a 21.7 Mbit/s carrier (8PSK 3/4 at the time), MIS (6). Registers left: `PDELCTRL2` = `0xA1`, `TSCFGL` = `0x20` (no `EMBINDVB`), `TSINSDELM/L` = `0x00/0x00`, `TSDLYSET` = `00 78 C0`. With these values our reader gets about 48 Mbit/s of bytes, again with repeated bytes; few headers chain to the next frame. The input rate that EBSpro shows is also too high for the carrier, so most likely EBSpro gets the same repeats.

An EBSpro recording in raw mode (111 MB, 12281.742 V) has the same fault: 40 % of the bytes repeat the byte before, and only 487 frame headers chain to the next frame. So EBSpro gets the same damaged bytes.

Result (corrected): the bytes are not clean, but the IP still decodes. The rate argument was wrong: the carrier is ACM, and EBSpro's bit rate is for one MODCOD only.

- `examples/gse_file.rs` finds BBFRAMEs by their BBHEADER CRC-8 and gives each one to DecSAT's `GseIp`, one decoder for all ISIs. The blind IPv4 search then finds the packets.
- EBSpro recording (111 MB): 27896 frames, 21083 IP packets.
- Our 3 s capture with EBSpro's raw values (`PDELCTRL2` = `0xA1`, `TSDLYSET` = `00 78 C0`, `EMBINDVB` off): 4752 frames, 7532 IP packets (about 2500/s). tshark reads the pcap: mostly UDP to tunnel ports 18223 and 18005 (encrypted payload), plus SAP, QUIC, DNS and ICMP.
- With one `GseIp` for each ISI, a short capture gives 0 IP: the frames spread over too many ISIs for the blind search to start.

## IP tab (layout E, 2026-12-13)

- After a tune, `open_ts()` reads `MATSTR1` (`0xF360`). If TS/GS is not "transport", it writes the raw values (`RAW_OUT`), else the TS values (`TS_OUT`). The reader says which with `TsReader::generic()`.
- `dbs_core::bbframe::BbFinder` finds BBFRAMEs by the header CRC-8. One `decsat_gse::GseIp` decodes all ISIs.
- `ipstate.rs` counts frames for each ISI and gives the IP packets to:
  - `IpStats` (top talkers, encrypted flows);
  - `DnsRx` (UDP 53, 5353, 5355);
  - the SIP reader of `decsat_ip::ed137` (UDP 5060);
  - `sap_sdp` (UDP 9875);
  - a live Wireshark (`Wireshark.exe -k -i -`, pcap on its standard input) and a pcap file in `Documents\DecBlindScan`.
- Layout: streams (ISI) on top, then three panels: top talkers, DNS, SIP and SAP.
- The simulator plays a raw capture: set `DBS_SIM_RAW` to its path. `--ip` opens the tab after the tune.
- Check on the 5927 (12344 V, 49089 kS/s): 1643 frames/s, 2244 IP packets/s, 16.8 Mbit/s IP, 285 flows, DNS names. Not checked: the Wireshark button with the device (it starts Wireshark), SIP and SAP (none on these carriers).

## DiSEqC (milestone 7, 2026-12-13)

- `Lnb::diseqc` (`dbs_core::Diseqc`): none, 1.0 committed port 1-4, 1.1 uncommitted port 1-16, tone burst A or B. Scan, RF scan and tune all use it.
- Message: `E0 10 38 F0|bits` (committed; bits: 0 high band, 1 horizontal, 2-3 port) or `E0 10 39 F0|port-1` (uncommitted).
- The 5927 sends it with `TBSACCESS` (QBOX property 18), mode 1: message at byte 16, length at byte 144 (AltBDA2 `TBS_ACCESS_STRUCT`). Tone burst: mode 2 with value 2 (A) or 3 (B).
- Order at a change: supply, tone off, wait (300 ms when the supply was off, else 20 ms), message two times with 20 ms gaps, tone burst, band tone, 300 ms.
- GUI: layout A, a DiSEqC combo and a **Test** button (tune the last carrier again) under the LNB settings. Start flag: `--diseqc c1-c4|u1-u16|a|b`, `--satellite`.
- Check (a 1.0 switch, dish on port 1, nothing on port 2): `diseqc_probe` locks on port 1 each time and never on port 2, over five changes. GUI blind scan: 0 carriers on port 2, 5 on port 1. Not checked: 1.1 and tone burst (no such switch here).

## Device search

- `Tbs5927::open` takes the first TBS tuner filter (`vid_734c`) that is a 5927 (`pid_5927`) or that has an STV0910 (`MID` `0xF100` = `0x51`). The TBS 5927SE (`pid_5929`) has an Availink AVL6261A demod, not an STV0910: `Tbs5927::open` skips it with no register access, and `dbs_tbs::open_any` opens it with the SE back end (see below). The stream pins use the filters with the same `vid_734c&pid_xxxx`.
- Not checked: a real 5927SE.

## Player: PID reset

- **Reset** next to the PID totals clears the PID counts in the analyser. PIDs that stopped (ghosts) go away, and the CC and other error counts start again from 0. The services stay.

## MODCOD column (layout A, 2026-12-13)

- A right column on every tab shows the MODCODs of the tuned DVB-S2 carrier, as DecSAT does: the share of the frames, the margin (SNR now minus the QEF Es/N0 of the MODCOD), and the current MODCOD lit.
- Source: `DMDMODCOD` (`0xF211`, bits 6:2), read 16 times in each status read (each read is about 12 ms of I2C, so about 30 samples a second). `SignalInfo::modcod_samples` carries the counts.
- The counts fade with a half life of about 10 s, so the list shows the MODCODs active now. Rows under 0.5 % are left out (misread values).
- Not possible on the 5927: the decode rate for each MODCOD (DecSAT's "good" column). The demod gives no count of bad frames for each MODCOD.
- Check on the 5927 (12406.9 V, ACM): QPSK 1/4, 8PSK 3/5, 8PSK 2/3, 8PSK 3/4 and 16APSK 2/3, margins +17.6 to +6.3 dB.

## Carrier facts (right column, 2026-12-13)

- Above the MODCODs, the right column lists the facts of the tuned carrier, as EBSpro does: frequency, polarisation, symbol rate, standard, modulation, FEC, roll-off, pilot, spectrum, frame type, code mode, stream type, ISSYI, NPD, RF level, bit rate, carrier width, MIS.
- Live from the demod: MODCOD and frame type (`DMDMODCOD`), MATYPE-1 and MATYPE-2 (`MATSTR1/0`, `0xF360-1`, 8 samples in each status read). The rest comes from the scan.
- MIS: the combo lists the ISIs seen and sets the ISI filter (`PDELCTRL1` `0x20`, `ISIENTRY`, `ISIBITENA` `0xFF`; `Job::Isi`, no retune). A tune or a new stream clears the filter.
- On 12281 V the MATYPE-2 byte is a frame counter: in a raw capture it goes up by one in 1054 of 1325 frames and takes all 256 values. EBSpro showed "MIS (6)", most likely the values of a short read. When more than 32 values come, the column says so and hides the filter.
- Not checked: the ISI filter on a real MIS carrier (none here).

## Satellites and saved settings (layout A, 2026-12-13)

- File: `%APPDATA%\DecBlindScan\settings.json` (Linux: `$XDG_CONFIG_HOME` or `~/.config`). `DBS_SETTINGS` names another file. Runs with `--screenshot` do not write the file unless `DBS_SETTINGS` is set.
- Each satellite keeps: name, position, LNB (with the DiSEqC port), scan ranges, the carriers of the last blind scan and the time of that scan.
- The app keeps: the satellite list, the current satellite, the last device, the blind scan mode, and the window (outer position, inner size).
- Top bar: a satellite combo (with the count of saved carriers), **+** (a new entry with a copy of the LNB and ranges), **Rename** (opens the Satellite tab: name and position fields) and **Delete** (not for the last entry).
- When you pick a satellite, the Discover tab shows its saved carriers and the output line says when the scan was. A blind scan replaces them.
- Saved once a second when something changed (through a temporary file), and at close. A file that does not parse is left alone and the defaults are used; the log says so.
- Checked on the simulator with a scratch file: a scan saves 8 carriers; a new start shows them; a start on the second entry loads its name, position and DiSEqC port 2. Not checked by a click: the combo switch, **+**, **Delete**, and the window restore.

## TBS 5927SE back end (AVL6261A, 2026-12-13)

Sources (all GPL-2.0-or-later, so a port into this GPL-3.0-or-later program is allowed; credit is in the file heads):

- Availink AVL62x1 SDK 3.8.6: github.com/availink/dvb-frontends-availink. Registers, commands, enums, blind-scan flow.
- AV201x tuner driver (Luis Alves): github.com/edision-open/dvb-frontends-avl62x1.
- RDA5815M tuner sequence: github.com/Duoslow/usb-dvbs2-driver (`core/rda5815m.c`).

The Availink firmware (`dvb-fe-avl62x1.fw`) has a closed licence. DecBlindScan does not ship it and does not load it: the TBS driver loads it when the box starts.

Code: `crates/dbs-tbs/src/avl62x1.rs` (chip and tuners, on an `I2c` trait, with a fake chip for the tests) and `tbs5927se.rs` (the `Frontend`).

- I2C: 24-bit big-endian memory addresses, then data. Reads in parts of 32 bytes, writes in parts of 28 data bytes (QBOX limit).
- Open: the chip id `0x62615CA8` at `0x40000`, first at 7-bit address 0x14, then 0x15. Then the ready word (`0x5AA57FF7` at `0xA0`, no soft reset at `0x110840`). Then the tuner behind the repeater (`0x11801C`: 7 open, 6 closed, written three times): an RDA5815M at 0x0C (id in registers 0 and 1), else an AV2018 at 0x62. Each step only reads. A failed step stops the open with a message.
- Commands: a 16-bit write to `0x200` (stream processor: `0xA00200`), then a wait until it reads 0 (50 x 10 ms). `HALT` 3, `ACQUIRE` 2, `BLIND_SCAN` 9.
- Tune: the SDK rule. Below 15 Msps the tuner sits half a carrier width below the carrier, and the carrier offset goes to the firmware. Both tuners tune in 1 MHz steps; the offset includes the step error. Lock: `sp_lock` and `fec_lock`, 2.5 s at most.
- Blind scan: both modes use the firmware search. Tuner steps of 40 MHz, filter 34 MHz single-sided, search range 90 %, minimum 1000 kS/s, 250 ms settle, 5 s for each step. The carrier list gives offset, symbol rate, standard, MODCOD, pilots, frame length and SNR.
- Status: SNR (x100 dB), MODCOD (16 samples), ISI list of a multistream carrier, `rfagc_gain`.
- ISI filter: `switch_stream` (stream type transport, wanted ISI).

Limits and guesses:

- Not tested on a real 5927SE: no box was at hand. The fake chip tests check the byte framing, the commands, the blind-scan list and the tuner words only.
- The I2C address, the tuner type and the 27 MHz AV2018 crystal are guesses from the Availink reference designs and other AVL6261 receivers. The open checks the first two before any write.
- The RF level in dBm is an estimate: `rfagc_gain` 25000 = -25 dBm, 55000 = -70 dBm.
- No RF scan, no I/Q symbols, no MATYPE, no generic (GSE) streams on the SE.

## TS pin medium (fix, 2026-12-14)

- The TBS driver links the tuner output pin and the receiver input pin with a medium (`KSPROPERTY_PIN_MEDIUMS`). Its id changes when the driver loads the box again: `0x8C803EA0` on 2026-12-12, `0xF8802390` on 2026-12-14.
- A stored id made every stream start fail with error 1169 (ERROR_NO_MATCH). `TsPin::open` now reads the medium of tuner pin 1 at each start.
- `examples/pin_count.rs` shows the pin instance counts and the mediums (read-only).

## Generic stream rate (fix, 2026-12-14)

After the driver loaded the box again, a generic stream gave only about 0.8 Mbit/s of real data, mostly filler frames of ISI 0. The cause and the fix:

- `TSSTATEM` (`0xF370`) bit 0 is `TSOUT_NOSYNC`: the TS output does not wait for sync bytes. A generic stream has no sync bytes.
- After a lock the register is `0xFA`, with the bit clear. In yesterday's working dump (after EBSpro) it was `0xF1`, with the bit set. The bit stays until the next driver load, so our captures worked yesterday.
- `open_ts` now sets the bit for a generic stream and clears it for a TS carrier.
- Result on 12406.9 V (ACM, 49 MS/s): 12,800 frames in 6 s (12,678 unique, 363 filler), about 86 Mbit/s of BBFRAMEs. The ACM carrier also sends 8PSK and 16APSK frames, so the rate is more than the QPSK 1/4 rate of 23.5 Mbit/s. The IP tab shows about 1,500 frames/s and 2,250 IP packets/s.

Facts found on the way:

- The driver gives back some read buffers as full (`DataUsed` = the whole buffer) but writes nothing in them. `TsPin` now clears each buffer before it queues it again, so old data does not come twice.
- `TsPin` keeps 16 reads queued in the driver. This did not change the rate, but it keeps the stream safe at high rates.
- `TSDLYSET` (`0xF392`-`0xF394`) is read-only: a measured value, not a setting. `RAW_OUT` writes to it have no effect.
- The automatic MODCOD filter (`MODCODLST1`) and the TS clock speed (`TSCFGM`, `TSSPEED`) did not change the rate.
- `ts_probe` has `TS_DUMP` (TS registers each second), `TS_REGS_AFTER` (writes after the pins run) and `TS_DEBUG` (real packets in each buffer).

## Transponder tab (layout A, 2026-12-14)

EBSpro's manual "Search Carrier" panel.

- Form: frequency, search range (+/- MHz), polarisation (V/R, H/L), minimum symbol rate (100 to 10000 kS/s). Advanced: standard (Auto, DVB-S, DVB-S2) and PL scrambling (Off, Root, Gold, with an 18-bit code). "Auto-search of code" is described below.
- The form is saved in the settings (`search`).
- `Job::Search`: the device blind scan (Blindscan 2) of the window, then the nearest carrier that matches the minimum SR and the standard. The status line gives the time and the count of other carriers in the window.
- Result card: the carrier facts, **Tune** (puts the carrier in the Discover list if it is not there, then tunes) and **Add to list** (also saved with the satellite).
- PL scrambling: `Frontend::set_pls`. On the 5927 it writes PLROOT2..0 (`0xF2AC`-`0xF2AE`: mode 0 root or 1 Gold in bits 3:2, code bits 17:0). The setting stays for the tune of the found carrier. A blind scan sets the default (root 1) again. Not on the 5927SE.
- Flags: `--transponder` opens the tab, `--search` starts a search with the saved form.
- Checked on the 5927: 12406.9 V +/- 5 MHz found 12406.938 V 49088.5 kS/s in 2.9 s. 12600 V with PLS root 1: no carrier in 2.1 s, no register error. Not checked: a carrier with a PL scrambling code other than root 1, and the Tune and Add to list buttons by a click.

## Auto-search of the PL code (2026-12-14)

- When no carrier in the window gives a stream and "Auto-search of code" is on, the worker calls `Frontend::pls_search`.
- On the 5927, the demod first locks a carrier in the window. A demod lock without a stream lock is what a scrambled carrier gives.
- A code changes only the data, not the PL header. So the demod lock stays while the codes change, and no new acquisition is necessary for each code.
- `pls_probe` on 12406.9 V: a right code gives the stream lock (`PDELSTATUS1` bit 1) in about 50 ms. A wrong code loses it after about 420 ms.
- Each code waits for 4 normal QPSK frames, at least 60 ms: about 80 ms for each code at 49 MS/s, about 10 codes a second.
- A hit is checked again: the code is set again and the stream lock must stay for 600 ms. If not, the code before is checked, because its lock can come late.
- Every 50 codes the demod lock is checked. If it went, the carrier is locked again.
- Order (`pls_search_order`): Gold 0 (the default), then common codes from community lists (not checked here), then all Gold codes 0 to 262143. All codes take about 7 hours, so the search shows its progress and has a Stop button.
- The found code goes into the form (Gold), so the tune and the next search use it.
- Checked on the 5927: with a wrong code (Gold 777) set before the search, the search found 12406.9 V with Gold 0 (order 3, 5, 7, 9, 11, 0: 2.3 s in `pls_probe`; 5.6 s in the app with the normal order). Not checked: a carrier that is really scrambled.
- The Transponder tab content is in the middle of the tab.

## Ranges across the band switch (2026-12-14)

- A user report: a range such as 10700-12750 MHz gave the error "the range is outside the tuner IF range, or it crosses the 22 kHz switch". The user had to enter each band as its own range.
- `ScanRange::split_at_switch` now splits a range at the switch frequency of a universal LNB. The low part stops 1 kHz under the switch. A single-LO LNB has no split.
- The blind scan, the RF scan and the Transponder search use it. The Satellite tab still shows the range as one row.
- `--log` opens the Log tab at start.
- Checked on the 5927: one range 11650-11750 V scanned as 11650-11699 and 11700-11750, with no error.

## Light and dark theme (2026-12-14)

- A sun/moon button at the right end of the menu bar changes between the dark and the light theme. The sun shows in the dark theme, the moon in the light theme.
- The choice is saved in the settings (`light`).
- `theme.rs` gives each status colour in two versions: DecSAT's colours for the dark theme, darker versions for the light theme (`theme::good()`, `bad()`, `wait()`, `accent()`, `muted()`, `off()`, `fg()`, `meter_bg()`). `theme::sync` takes the theme at the start of each frame.
- The scopes (RF scan, I/Q, video) stay dark in both themes.

## I/Q in the Transponder tab (layout C, 2026-12-14)

- The I/Q view moved into the Transponder tab. The separate I/Q tab is gone.
- Layout C: the search form on the left. On the right, the I/Q square, then the result card. The square size follows the window: from 220 to 520 points.
- Under the square: MER, the symbol count and the rate, then Point, Persist and Clear.
- The worker reads I/Q symbols only while the Transponder tab shows a locked carrier.
- `--iq` now opens the Transponder tab after the tune.

