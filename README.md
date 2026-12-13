<!-- made by CasualArclamp -->
# DecBlindScan

DecBlindScan is a blind scanner and signal analyser for DVB-S/S2 receivers.
It controls the demodulator directly, as EBSpro does.

![Discover tab](docs/img/discover.png)

- Blind scan: a list of all carriers in a band.
- RF scan: a slow AGC sweep of the band.
- I/Q: the symbols from the demodulator.
- Playback: the PSI tree and a built-in player, as in DecSAT.

Receivers: TBS 5927 and other TBS STV0910/STiD135 cards (Windows BDA), and the Linux DVB API.
At this time only the simulated tuner works.

```powershell
cargo run --release -p decblindscan
```

The design and the milestones are in [docs/DESIGN.md](docs/DESIGN.md).

Licence: GPL-3.0-or-later.
