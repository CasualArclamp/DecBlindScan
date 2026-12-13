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
  2. RF scan: the STV0910 AGC sweep. One sweep takes tens of seconds.
  3. Blind scan on the TBS 5927.
  4. I/Q: demodulator symbols only. The receiver gives no baseband samples, so there is no waterfall.
  5. PSI tree and built-in playback.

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
