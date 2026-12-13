<!-- made by CasualArclamp -->
# DecBlindScan

[![release](https://img.shields.io/github/v/release/CasualArclamp/DecBlindScan?logo=github&label=release)](https://github.com/CasualArclamp/DecBlindScan/releases/latest) [![downloads](https://img.shields.io/github/downloads/CasualArclamp/DecBlindScan/total?logo=github&label=downloads)](https://github.com/CasualArclamp/DecBlindScan/releases)

DecBlindScan is a blind scanner and signal analyser for DVB-S/S2 receivers.
It controls the demodulator directly, as EBSpro does.

![Discover tab](docs/img/discover.png)

- Blind scan: a list of all carriers in a band.
- RF scan: a slow AGC sweep of the band.
- I/Q: the symbols from the demodulator.
- Playback: the PSI tree and a built-in player, as in DecSAT.
- IP: GSE carriers to IP packets, with DNS, SIP, a live Wireshark feed and pcap recording.

Receivers: TBS 5927 and other TBS STV0910/STiD135 cards (Windows BDA), and the Linux DVB API.
The TBS 5927 works on Windows. The TBS 5927SE (AVL6261A) has a back end that is not tested on a real box. The other receivers are not done.
Download the exe from the [latest release](https://github.com/CasualArclamp/DecBlindScan/releases/latest). Close EBSpro before you start it.

```powershell
cargo run --release -p decblindscan
```

The design and the milestones are in [docs/DESIGN.md](docs/DESIGN.md).

Licence: GPL-3.0-or-later.
