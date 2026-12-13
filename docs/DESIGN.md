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

## Layout

- `crates/dbs-core`: carriers, LNB arithmetic, DVB-S2 bit rates (EN 302 307-1), the `Frontend` trait, the simulator.
- `apps/decblindscan`: the egui GUI.

## Unattended checks

```powershell
cargo run -p decblindscan -- --start --tune --screenshot out/tuned.png --after 13
```

`--start` starts a scan, `--tune` tunes the third carrier when the scan ends, `--screenshot` saves the window and quits.
