# TBS 5927 on Windows: BDA extensions and STV0910 registers

Research notes for DecBlindScan. Date: 2026-12-13.

Status labels in this document:

- **Source**: the value is in the named source file. The URL is given.
- **Computed**: the value is calculated from a source struct. Nobody measured it on the device.
- **Unverified**: the value is an inference. Test it before you use it.

Local copies of the source files are in `F:\codebases\DecBlindScan-ref\` (one folder for each source).
Nobody opened the TBS device for this research. Nobody downloaded or ran an executable.

## 1. Summary

1. The TBS 5927 is a USB ("QBOX") device. Its control property set is `KSPROPERTYSET_QBOXControl`, GUID `C6EFE5EB-855A-4F1B-B7AA-87B5E1DC4113`. Use `IKsPropertySet` on the **tuner filter**, not on a pin.
2. PCIe TBS cards use a different set, `KSPROPSETID_BdaTunerExtensionProperties`, GUID `FAA8F3E5-31D4-4E41-88EF-D9EB716F6EC9`. Use `IKsPropertySet` on the tuner **input pin**.
3. CrazyCat states that for STV0910 devices "all blindscan code" is in StreamReader. The Windows driver gives only I2C access. Thus "TBS STV6120/STV0910 direct control" is register access through the I2C property.
4. The struct for the QBOX I2C property is public (AltBDA2). The call semantics (Get or Set, address format) are not public. Section 3.4 has the details.
5. No public source gives the TBS blind-scan property struct for the 5927. A reverse-engineering note for the TBS 5922 (TAS2101) gives a partial layout. Section 3.7 has the details.
6. The STV0910 register map, the spectrum method, the I/Q symbol readout and the blind-search flow are all in GPL Linux sources. Sections 4 and 5 have the details.

## 2. Sources

| Short name | What | URL | Licence |
|---|---|---|---|
| AltBDA2 | CrazyCat BDA plugin, TBS and QBOX headers and calls | https://github.com/crazycat69/AltBDA2/tree/v2.4/Sources (`qboxbda.h`, `tbsbda.h`, `tbsbda.cpp`, `BdaGraph.cpp`) | no licence file in the repo |
| astra-sm | BDA vendor extensions, TBS USB and PCIe | https://github.com/crazycat69/astra-sm/blob/event_monitor/src/hwdev/bda/vendor.c | GPL-3.0-or-later |
| MediaPortal | `TurboSight.cs`, TVE3 | https://github.com/MediaPortal/MediaPortal-1/blob/master/TvEngine3/TVLibrary/TVLibrary/Implementations/DVB/ConditionalAccess/Turbosight/TurboSight.cs | GPL-2.0 |
| TSReader | Old QBOX tune struct | https://github.com/TSReader/TSReader/blob/main/TSReader_DVBsBDA/DVBsBDASource.h | GPL-3.0 |
| TBS5922 RE | Reverse-engineering of `tbs5922.sys` blind scan (Spanish) | https://github.com/n0p/TBS5922-patches/blob/main/docs/RE-windows-blindscan.md | see repo |
| CrazyCat forum | "windows driver only provide i2c access support" | https://sourceforge.net/p/crazyscan/discussion/general/thread/2116a94a2a/ (post of 2024-07-09) and https://sourceforge.net/p/crazyscan/discussion/general/thread/b1f330e503/ | n/a |
| tbsdtv linux_media | TBS Linux tree: `tbs5927.c`, `stv091x.c`, `stv091x_regs.h`, `stv6120.c`, uapi `frontend.h` | https://github.com/tbsdtv/linux_media/tree/latest/drivers/media | GPL-2.0 |
| crazycat69 linux_media | CrazyCat Linux tree (same `stv091x.c` as TBS, plus TS speed options) | https://github.com/crazycat69/linux_media/tree/latest/drivers/media/dvb-frontends | GPL-2.0 |
| neumo-drivers | Deep Thought drivers: STV091x blind scan, spectrum, constellation | https://github.com/deeptho/neumo-drivers/blob/deepthought/neumo/frontends/stv091x_drv.c and `neumo/templates/common-frontend.h` | GPL-2.0 |
| neumo userspace | `neumo-blindscan`, `neumo-tune` | https://github.com/deeptho/blindscan and https://github.com/deeptho/neumodvb | GPL |
| v4l-updatelee | Older spectrum and constellation ioctls, STV091x | https://github.com/smp79/v4l-updatelee (`include/uapi/linux/dvb/frontend.h`, `drivers/media/dvb-frontends/stv091x.c`) | GPL-2.0 |
| Linux mainline | `stv0910.c`, `stv0910_regs.h`, `stv6111.c` (Digital Devices driver) | https://github.com/torvalds/linux/blob/master/drivers/media/dvb-frontends/stv0910.c | GPL-2.0 |

Searched with no result: a public TBS BDA SDK, the `tbs5927-src_crazycat20200825` driver source, a DVBViewer or ProgDVB TBS plugin source.

## 3. Windows BDA extensions

### 3.1 Which interface to use

| Device class | Property set GUID | Object to query | Source |
|---|---|---|---|
| TBS USB ("QBOX"), for example 5922, 5925, 5927 | `C6EFE5EB-855A-4F1B-B7AA-87B5E1DC4113` | tuner **filter** (`IBaseFilter` cast to `IKsPropertySet`) | AltBDA2 `BdaGraph.cpp` line 797-808; MediaPortal constructor; astra-sm |
| TBS PCIe and PCI | `FAA8F3E5-31D4-4E41-88EF-D9EB716F6EC9` | tuner **input pin** (MediaPortal) or tuner output pin (AltBDA2 `m_pP2`) | AltBDA2 `tbsbda.h`; MediaPortal |

Detection rules in the sources:

- AltBDA2: `QuerySupported(QBOX, KSPROPERTY_CTRL_MOTOR=3)` reports `KSPROPERTY_SUPPORT_SET`. Then the device is QBOX.
- MediaPortal: the filter name starts with `TBS` or `QBOX`, and `QuerySupported(QBOX, 1)` succeeds. Then the device is USB.

Note: TSReader `DVBsBDASource.h` has a `STATIC_KSPROPERTYSET_QBOXControl` macro with GUID `BDB891DA-1E7A-46C4-8246-7ABDE36DDB57`. Its `DEFINE_GUIDSTRUCT` string is `C6EFE5EB-…`. MSVC uses the string. Do not use the `BDB891DA` value.

### 3.2 QBOX property IDs (USB, GUID `C6EFE5EB-…`)

Source: AltBDA2 `qboxbda.h` (enum, comments by TBS staff). The IDs 0-5, 8, 9, 16, 18, 19 and 20 also appear as explicit numbers in astra-sm `vendor.c` and MediaPortal (`TbsAccess = 18`, `BlindScan = 9`, `CiAccess = 8`, `Ir = 1`). The two lists agree.

| ID | Name | Struct | Notes |
|---|---|---|---|
| 0 | `KSPROPERTY_CTRL_TUNER` | `QBOXDVBSCMD` | old tune call |
| 1 | `KSPROPERTY_CTRL_IR` | IR struct | MediaPortal uses it to detect USB |
| 2 | `KSPROPERTY_CTRL_22K_TONE` | `QBOXDVBSCMD.HZ_22K` | old |
| 3 | `KSPROPERTY_CTRL_MOTOR` | `QBOXDVBSCMD.motor[5]` | old DiSEqC, 5 bytes max |
| 4 | `KSPROPERTY_CTRL_LNBPW` | `QBOXDVBSCMD.LNB_POWER` | old |
| 5 | `KSPROPERTY_CTRL_LOCK_TUNER` | `QBOXDVBSCMD` (`lock`, `strength`, `quality`) | struct use is Unverified |
| 6 | `KSPROPERTY_CTRL_MAC` | ? | |
| 7 | `KSPROPERTY_CTRL_DEVICEID` | ? | |
| 8 | `KSPROPERTY_CTRL_CI_ACCESS` | CI | not on 5927 |
| 9 | `KSPROPERTY_CTRL_BLIND_SCAN` | **not public** | "added 2011 03 04"; see 3.7 |
| 10 | `KSPROPERTY_CTRL_I2C_ACCESS` | `QBOX_I2CACCESS_CMD` | "added 2011 09 02"; see 3.4 |
| 11 | `KSPROPERTY_CTRL_GETSNRBER` | **not public** | "added 2011 09 30" |
| 12 | `KSPROPERTY_CTRL_GETCONSTELATION` | **not public** | "added 2011 9 30" (spelling as in source) |
| 13 | `KSPROPERTY_CTRL_CHANNEL_CHANGE` | ? | |
| 14 | `KSPROPERTY_CTRL_UNICABLE` | `TBS_UNICABLEOBJ` | |
| 15 | `KSPROPERTY_CTRL_GET_MEDIAINFO` | `MEDIAINFO` | "added 2011 10 13 5925" |
| 16 | `KSPROPERTY_CTRL_INPUTMULTISTREAMID` | `MEDIAINFO` (only `StreamIdentify` is used) | MIS / ISI select |
| 17 | `KSPROPERTY_CTRL_UNKNOWN` | ? | |
| 18 | `KSPROPERTY_CTRL_TBSACCESS` | `TBS_ACCESS_STRUCT` | LNB voltage, 22 kHz, tone burst, DiSEqC |
| 19 | `KSPROPERTY_CTRL_PLPINFO` | `PLP_INFO` | DVB-T2 |
| 20 | `KSPROPERTY_CTRL_PLS` | `PLS_INFO` | "Gold and Root Code interface", 2013 |
| 21 | `KSPROPERTY_CTRL_MODCODES` | **not public** | MODCOD filter |

The TBS5922 RE note counts 13 properties in the QBOX table of `tbs5922.sys` (2013). The 5927 driver (2020) can have more. Use `QuerySupported` on each ID to find the real list.

### 3.3 PCIe property IDs (GUID `FAA8F3E5-…`), for comparison

Source: AltBDA2 `tbsbda.h`. Explicit numbers in astra-sm and MediaPortal agree (`NbcParams = 10`, `BlindScan = 11`, `StreamId = 14`, `CiAccess = 18`, `TbsAccess = 21`, `PlpInfo = 22`, `Pls = 23`).

| ID | Name | ID | Name |
|---|---|---|---|
| 0 | `DISEQC_MESSAGE` | 13 | `STREAMTYPE_PARAMS` |
| 1 | `DISEQC_INIT` | 14 | `INPUTMULTISTREAMID` |
| 2 | `SCAN_FREQ` | 15 | `MACADDR` |
| 3 | `CHANNEL_CHANGE` | 16 | `SETHV` |
| 4 | `DEMOD_INFO` | 17 | `SET22K` |
| 5 | `EFFECTIVE_FREQ` | 18 | `CI_ACCESS` |
| 6 | `SIGNAL_STATUS` | 19 | `UNICABLE` |
| 7 | `LOCK_STATUS` | 20 | `PMT_ACCESS` |
| 8 | `ERROR_CONTROL` | 21 | `TBSACCESS` |
| 9 | `CHANNEL_INFO` | 22 | `PLPINFO` |
| 10 | `NBC_PARAMS` | 23 | `PLS` |
| 11 | `BLIND_SCAN` | 24 | `MODCODES` |
| 12 | `GET_MEDIAINFO` | 25 | `TBSI2CACCESS` ("added 20140617 … For TBS PCI-E bridge I2C interface") |

All names have the prefix `KSPROPERTY_BDA_`.

### 3.4 I2C access (raw demod and tuner access)

Source: AltBDA2 `qboxbda.h`. Property: QBOX ID 10, `KSPROPERTY_CTRL_I2C_ACCESS`.

```c
#define MAX_QBOX_I2C 128
typedef struct _i2caccess_cmd {
    unsigned char chip_add;                  // "chip address"
    unsigned char data[MAX_QBOX_I2C];        // "input command"
    unsigned char nbdata;                    // "input command lenth"
    unsigned char outbuffer[MAX_QBOX_I2C];   // "outbuffer"
    unsigned char nlenth;                    // "outbuffer lenth"
} QBOX_I2CACCESS_CMD;                        // Computed: 259 bytes, no padding
```

Rust layout (Computed):

```rust
#[repr(C)]
struct QboxI2cAccessCmd {
    chip_add: u8,
    data: [u8; 128],
    nbdata: u8,
    outbuffer: [u8; 128],
    nlenth: u8,
} // size_of = 259
```

Unknown items. No public code calls this property. Test these items on the device:

1. Is `chip_add` the 7-bit address (`0x68`) or the 8-bit write address (`0xD0`)? The Linux USB bridge code sends `addr << 1` to the FX2 firmware (Section 4.2). Thus the driver can expect either form. **Unverified.**
2. The likely semantics: `data[0..nbdata]` = bytes to write (register address high, register address low, then values). `nlenth` = number of bytes to read back into `outbuffer`. **Unverified.**
3. Write with `Set` and read with `Get`, or both with `Get` (the in-buffer is also the out-buffer). AltBDA2 uses `Get` with the same buffer as in and out for the old PCIe DiSEqC call. **Unverified.**
4. CrazyCat states that the driver only gives I2C access to StreamReader. Thus StreamReader most likely uses this property or a newer ID. ID 25 `TBSI2CACCESS` is in the PCIe set only. **Unverified.**

Safe first test: call `QuerySupported(C6EFE5EB-…, 10)` and log the support flags. Then read STV0910 `MID` (register `0xF100`). The expected value is `0x51` (Section 4.3).

### 3.5 LNB voltage, 22 kHz tone, tone burst, DiSEqC

Property: QBOX ID 18 `KSPROPERTY_CTRL_TBSACCESS` (PCIe: ID 21). Call `Set(guid, id, NULL, 0, &cmd, sizeof cmd)`. MediaPortal also uses `Get` for DiSEqC reply reads.

Source: AltBDA2 `qboxbda.h`; astra-sm; MediaPortal (`TbsAccessParamsSize = 0x218`).

```c
typedef enum { TBSACCESS_LNBPOWER = 0, TBSACCESS_DISEQC = 1, TBSACCESS_22K = 2 } TBSAccessMode;
typedef enum { LNBPWR_OFF = 0, LNBPWR_18V = 1, LNBPWR_13V = 2, LNBPWR_ON = 3 } TBSLNBPowerMode;
  // LNBPWR_ON: "sets automatically to last H/V state and keeps changing after tune requests"
typedef enum { TBSBURST_OFF = 0, TBSBURST_ON = 1,
               TBSBURST_UNMODULATED = 2,   // tone burst A
               TBSBURST_MODULATED = 3 } TBS22KMode;  // tone burst B

typedef struct _tbs_access {
    TBSAccessMode   access_mode;                       // offset 0
    TBS22KMode      tbs22k_mode;                       // offset 4
    DWORD           uc_reservedtemp;                   // offset 8
    TBSLNBPowerMode LNBPower_mode;                     // offset 12
    UCHAR           uc_diseqc_send_message[128];       // offset 16
    DWORD           uc_diseqc_send_message_length;     // offset 144
    UCHAR           uc_diseqc_receive_message[128];    // offset 148
    DWORD           uc_diseqc_receive_message_length;  // offset 276
    UCHAR           uc_reserved[256];                  // offset 280
} TBS_ACCESS_STRUCT;                                    // 536 bytes = 0x218 (MediaPortal constant)
```

Use:

- 13 V: `access_mode = 0`, `LNBPower_mode = 2`.
- 18 V: `access_mode = 0`, `LNBPower_mode = 1`.
- LNB off: `access_mode = 0`, `LNBPower_mode = 0`.
- 22 kHz on or off: `access_mode = 2`, `tbs22k_mode = 1` or `0`.
- Tone burst A or B: `access_mode = 2`, `tbs22k_mode = 2` or `3`.
- DiSEqC: `access_mode = 1`, copy the message into `uc_diseqc_send_message`, set the length.

AltBDA2 maps horizontal and circular left to 18 V, vertical and circular right to 13 V (`DVBS_TBS_SetPol`).

Old alternative (2011 QBOX drivers): IDs 2, 3, 4 with `QBOXDVBSCMD`. Use ID 18 when `QuerySupported` reports SET.

```c
typedef struct {                // AltBDA2 qboxbda.h; TSReader and astra-sm agree on size
    DWORD ChannelFrequency;     // 0
    DWORD ulLNBLOFLowBand;      // 4
    DWORD ulLNBLOFHighBand;     // 8
    DWORD SymbolRate;           // 12
    BYTE  Polarity;             // 16
    BYTE  LNB_POWER;            // 17
    BYTE  HZ_22K;               // 18
    BYTE  Tone_Data_Burst;      // 19
    BYTE  DiSEqC_Port;          // 20
    BYTE  motor[5];             // 21
    BYTE  ir_code;              // 26
    BYTE  lock;                 // 27
    BYTE  strength;             // 28
    BYTE  quality;              // 29
    BYTE  FecType;              // 30
    BYTE  ModuType;             // 31
    BYTE  reserved[254];        // 32
} QBOXDVBSCMD;                  // Computed: 286 bytes of fields, sizeof 288 with default alignment
```

### 3.6 PLS, MIS (ISI) and MODCOD

PLS: QBOX ID 20 (PCIe 23). `Set(guid, id, NULL, 0, &pls, sizeof pls)`. Source: AltBDA2 `qboxbda.h`, `tbsbda.cpp`; astra-sm.

```c
typedef struct _PLS_INFO {
    UINT PlsCode;       // offset 0
    UINT PlsMode;       // offset 4: 0 = root code, 1 = gold code
    BYTE reserved[256]; // offset 8
} PLS_INFO;             // 264 bytes
```

MIS / ISI: QBOX ID 16 (PCIe 14). AltBDA2 sends a `MEDIAINFO` struct with only `StreamIdentify` set. Source: AltBDA2 `tbsbda.cpp` `DVBS_TBS_SetMIS`.

```c
typedef struct _MEDIAINFO {     // 18 x int = 72 bytes (Computed)
    int Frequency;              // kHz
    int SymbolRate;
    int Standard;               // DVB-S, DVB-S2 or DSS
    int ModCode;                // DVB-S2 only
    int PunctureRate;           // DVB-S only
    int Modulation;
    int StreamType;             // TS, or GS packetized or continuous
    int InputStream;            // SIS or MIS
    int CodingModulation;       // CCM or ACM (VCM shows as ACM)
    int InputStreamSynchro;     // ISSYI
    int NullPacketdeletion;     // NPD
    int RollOff;
    int StreamIdentify;         // ISI. offset 48
    int MATYPEOne;              // added 2010-12-17
    int MATYPETwo;
    int Spectrum;               // 0 = IQ normal, 1 = IQ swapped (added 2011-07-26)
    int Pilots;                 // 0 = off, 1 = on
    int FrameLength;            // added 2011-08-03
} MEDIAINFO;
```

Signal info: QBOX ID 15 `GET_MEDIAINFO` most likely returns this struct with `Get`. **Unverified.** No public code calls it.

MODCOD filter: QBOX ID 21 (PCIe 24). The struct is not public. Alternative: write the STV0910 `MODCODLST0`-`MODCODLSTF` registers through I2C (Section 4.6).

### 3.7 Blind scan property

QBOX ID 9 (PCIe 11). No public source gives its struct.

Partial layout from the TBS5922 RE (TAS2101 driver `tbs5922.sys`, static analysis). The Set handler copies 5 DWORDs from the input buffer:

| DWORD | Meaning in `tbs5922.sys` |
|---|---|
| 0 | unknown |
| 1 | start frequency, kHz |
| 2 | end frequency, kHz |
| 3 | non-zero = start, zero = cancel |
| 4 | polarisation |

The driver then runs a kernel thread. Status: 1 = running, 5 = done. Results: 5 DWORDs for each transponder. The note does not give the user-mode Get layout.

For the 5927, CrazyCat states that the blind scan is in StreamReader, not in the driver. Thus ID 9 can be missing or not useful on the 5927. **Unverified.** Plan to do the blind scan in DecBlindScan through I2C (Sections 4 and 5).

### 3.8 Constellation and SNR/BER properties

QBOX IDs 11 (`GETSNRBER`) and 12 (`GETCONSTELATION`) exist in the enum. The structs are not public. Alternative: read the STV0910 registers through I2C (Section 4).

## 4. STV0910 and STV6120 on the TBS 5927

### 4.1 Addresses and wiring

Source: tbsdtv `drivers/media/usb/dvb-usb/tbs5927.c` (`tbs5927_stv0910_cfg`, `tbs5927_stv6120_cfg`).

| Item | Value |
|---|---|
| STV0910 I2C address | `0x68` (7-bit), `0xD0` (8-bit write) |
| STV6120 I2C address | `0x60` (7-bit), `0xC0` (8-bit write) |
| STV0910 config | `parallel = 1`, `rptlvl = 3`, `clk = 30000000` (30 MHz crystal), `dual_tuner = 1` |
| STV6120 config | `xtal = 30000` (kHz), `Rdiv = 2` |
| Demod path used | `stv091x_attach(..., nr = 1)` gives `regoff = 0`. Thus the 5927 uses the registers named `P2_` (`0xF2xx`). |
| Tuner repeater | `dual_tuner = 1` selects `P1_I2CRPT` = `0xF12A` for the tuner gate |
| Master clock | `set_mclock(state, 135000000)` = 135 MHz |
| STV0910 register address | 16-bit, big-endian, sent before the data byte |
| STV6120 register address | 8-bit |

Note on the names: in `stv091x_regs.h`, the `P2_` registers are at `0xF2xx` and the `P1_` registers are at `0xF4xx`. In `stv091x.c`, `regoff = nr ? 0 : 0x200`. Path `nr = 1` therefore uses `0xF2xx`. Only the Linux driver gives this wiring. Nobody checked it on the device.

Repeater values (Source: tbsdtv `stv091x.c` `gate_ctrl`, `stv091x_attach`):

- Base value: `i2crpt = 0x0A | ((rptlvl & 7) << 4)` = `0x3A`.
- Gate open (tuner access on): write `(0x3A & ~0x86) | 0x80` = `0xB8` to `0xF12A`.
- Gate closed: write `(0x3A & ~0x86) | 0x02` = `0x3A` to `0xF12A`.
- At probe the driver writes `0x24` to `0xF12A` and `0xF12B` (repeater off), and `0x88` to `I2CCFG` (`0xF129`).

### 4.2 Linux USB I2C transport of the 5927 (for comparison only)

Source: tbsdtv `tbs5927.c` `tbs5927_i2c_transfer`. All are USB vendor control requests to the FX2 firmware.

| Request | Direction | Payload |
|---|---|---|
| `0x80` | OUT | `[len+1, addr<<1, bytes...]` = I2C write |
| `0x90` | OUT | `[read_len, addr<<1, reg bytes...]` = set the read pointer (addresses below `0x68`) |
| `0x92` | OUT | same as `0x90`, used when the address is `0x68` or higher |
| `0x91` | IN | read `read_len` bytes |
| `0x8A` | OUT | `[1, x]` LNB power; `[3, 0/1]` 13/18 V; `[5, x]` LED; `[6, 0]` I2C speed 100 kHz; `[7, 1]` IR on |
| `0xB8` | IN | IR remote data, 4 bytes |

On Windows, `tbs5927.sys` owns the USB device. Thus DecBlindScan cannot send these requests directly. They show the bus speed (100 kHz) and the 8-bit address form that the firmware uses.

### 4.3 Identity

| Register | Address | Value | Source |
|---|---|---|---|
| `MID` | `0xF100` | `0x51` expected (driver rejects other values) | tbsdtv `stv091x.c` `probe` |
| `DID` | `0xF101` | not checked by the driver | `stv091x_regs.h` |

### 4.4 Register addresses for each path

Source: `stv091x_regs.h` (tbsdtv and neumo, same file). The 5927 path is the `0xF2xx` column.

| Register | 5927 path (`P2_`, `0xF2xx`) | Other path (`P1_`, `0xF4xx`) | Use |
|---|---|---|---|
| `IQCONST` | `0xF200` | `0xF400` | bits 6:5 `CONSTEL_SELECT`, bits 4:0 `IQSYMB_SEL` |
| `ISYMB` | `0xF202` | `0xF402` | I symbol, signed 8-bit |
| `QSYMB` | `0xF203` | `0xF403` | Q symbol, signed 8-bit |
| `AGC1CFG` | `0xF204` | `0xF404` | |
| `AGC1CN` | `0xF206` | `0xF406` | bits 2:0 `AGCIQ_BETA` |
| `POWERI` | `0xF20A` | `0xF40A` | I power at ADC |
| `POWERQ` | `0xF20B` | `0xF40B` | Q power at ADC |
| `AGCIQIN1` | `0xF20E` | `0xF40E` | AGC1 integrator, high byte |
| `AGCIQIN0` | `0xF20F` | `0xF40F` | AGC1 integrator, low byte |
| `DEMOD` | `0xF210` | `0xF410` | bit 7 = manual roll-off |
| `DMDMODCOD` | `0xF211` | `0xF411` | bits 6:2 MODCOD, bits 1:0 type |
| `DSTATUS` | `0xF212` | `0xF412` | bit 7 `CAR_LOCK`, bits 6:5 `TMGLOCK_QUALITY`, bit 3 `LOCK_DEFINITIF` |
| `DSTATUS2` | `0xF213` | `0xF413` | |
| `DMDCFGMD` | `0xF214` | `0xF414` | bit 7 DVB-S2 on, bit 6 DVB-S on, bit 4 `SCAN_ENABLE`, bit 3 `CFR_AUTOSCAN` |
| `DMDISTATE` | `0xF216` | `0xF416` | bits 4:0 demod mode command (Section 5.1) |
| `DMDSTATE` | `0xF21B` | `0xF41B` | bits 6:5 `HEADER_MODE` |
| `DMDFLYW` | `0xF21C` | `0xF41C` | |
| `DSTATUS3` | `0xF21D` | `0xF41D` | |
| `AGC2O` | `0xF22C` | `0xF42C` | |
| `AGC2REF` | `0xF22D` | `0xF42D` | AGC2 reference |
| `AGC2I1` | `0xF236` | `0xF436` | AGC2 integrator, high byte |
| `AGC2I0` | `0xF237` | `0xF437` | AGC2 integrator, low byte |
| `CARCFG` | `0xF238` | `0xF438` | |
| `BCLC` | `0xF23A` | `0xF43A` | |
| `CARFREQ` | `0xF23D` | `0xF43D` | |
| `CFRUP1/0` | `0xF242/0xF243` | `0xF442/0xF443` | carrier search upper limit |
| `CFRLOW1/0` | `0xF246/0xF247` | `0xF446/0xF447` | carrier search lower limit |
| `CFRINIT1/0` | `0xF248/0xF249` | `0xF448/0xF449` | carrier start offset |
| `CFR2/1/0` | `0xF24C/0xF24D/0xF24E` | `0xF44C/0xF44D/0xF44E` | measured carrier offset |
| `SFRINIT1/0` | `0xF25E/0xF25F` | `0xF45E/0xF45F` | start symbol rate |
| `SFRUP1/0` | `0xF260/0xF261` | `0xF460/0xF461` | symbol rate upper limit |
| `SFRLOW1/0` | `0xF262/0xF263` | `0xF462/0xF463` | symbol rate lower limit |
| `SFR3..0` | `0xF264..0xF267` | `0xF464..0xF467` | measured symbol rate |
| `TMGREG2..0` | `0xF268..0xF26A` | `0xF468..0xF46A` | timing offset |
| `TMGOBS` | `0xF26D` | `0xF46D` | bits 7:6 `ROLLOFF_STATUS` |
| `PLROOT2/1/0` | `0xF2AC/0xF2AD/0xF2AE` | `0xF4AC/0xF4AD/0xF4AE` | PLS mode (bits 3:2 of `PLROOT2`) and 18-bit code |
| `MODCODLST0..F` | `0xF2B0..0xF2BF` | `0xF4B0..0xF4BF` | MODCOD filter list |
| `DSTATUS4` | `0xF2C5` | `0xF4C5` | |
| `TNRCFG2` | `0xF2E1` | `0xF4E1` | `0x02` = IQSWAP off (neumo probe) |
| `FECM` | `0xF333` | `0xF533` | |
| `PDELCTRL1` | `0xF350` | `0xF550` | bit 5 `FILTER_EN` (ISI filter), bit 0 `ALGOSWRST` |
| `ISIENTRY` | `0xF35E` | `0xF55E` | ISI to pass |
| `ISIBITENA` | `0xF35F` | `0xF55F` | ISI mask |
| `MATSTR1/0` | `0xF360/0xF361` | `0xF560/0xF561` | MATYPE |
| `PDELSTATUS1` | `0xF369` | `0xF569` | bit 1 `PKTDELIN_LOCK` |

Common registers: `I2CCFG` `0xF129`, `P1_I2CRPT` `0xF12A`, `P2_I2CRPT` `0xF12B`, `NCOARSE` `0xF1B3`, `SYNTCTRL` `0xF1B6`, `GENCFG` `0xFA86`.

Field code format in `stv091x_regs.h`: `0xRRRRSSMM`. `RRRR` is the register, `SS = 01` marks a signed field, `MM` is the bit mask. Example: `FSTV0910_P2_I_SYMBOL = 0xF20201FF` means register `0xF202`, signed, mask `0xFF`. The mainline `stv0910_regs.h` uses a different format with the bit position in the field code (example: `0xF2005060`).

### 4.5 Scale formulas

Source: tbsdtv `stv091x.c` and v4l-updatelee `stv091x.c`. `mclk` = 135 000 000 Hz.

- `SFRINIT` = `SR_Hz * 65536 / mclk`. Write bits 14:8 to `SFRINIT1` (`& 0x7F`) and bits 7:0 to `SFRINIT0`.
- Measured SR: `SFR` = 32-bit value of `SFR3..SFR0`. `SR = (SFR * mclk) >> 32`. Then add the timing correction `(SR * TMGREG) >> 29`, where `TMGREG` is the 24-bit signed value of `TMGREG2..0`.
- Carrier offset: `CFR` = 16-bit signed value of `CFR2:CFR1`. `offset_kHz = (CFR * (mclk / 1000)) >> 16`.
- `CFRUP` and `CFRLOW` = `(range_kHz << 16) / (mclk / 1000)`, signed 16-bit (`CFRLOW` = negative value).

### 4.6 PLS, ISI and MODCOD registers

Source: tbsdtv `stv091x.c` `SetPLS`, `SetMIS`, `SetModcode`.

- PLS: `PLROOT2 = (mode << 2) | (code >> 16)`, `PLROOT1 = code >> 8`, `PLROOT0 = code`. `mode`: 0 = root, 1 = gold. Code 18 bits. Mode 0 with code 0 becomes code 1.
- ISI filter on: set bit 5 (`0x20`) of `PDELCTRL1`, `ISIENTRY = isi`, `ISIBITENA = 0xFF`.
- ISI filter off: clear bit 5 of `PDELCTRL1`.
- MODCOD filter: clear the automatic filter in `MODCODLST1` (keep bits 1:0), then set one nibble for each MODCOD from `MODCODLSTF` down. A set nibble (`0xF`) blocks the MODCOD. A clear nibble passes it. See the source for the 9/10 special cases.

### 4.7 Lock status

Source: tbsdtv `stv091x.c` `read_status`.

1. Read `DMDSTATE`. If bit 6 (`0x40`) is set, the demod has a header.
2. Then read `DSTATUS`. Bit 7 = carrier lock. Bit 3 = definitive lock.
3. With a definitive lock, `DMDSTATE` bit 5 (`0x20`) = 1 means DVB-S. Bit 5 = 0 means DVB-S2.
4. For DVB-S2, `PDELSTATUS1` bit 1 = packet delineator lock.

## 5. Spectrum, I/Q and blind search flows

### 5.1 `DMDISTATE` commands

Source: neumo `stv091x_drv.c` (`stv091x_start_scan`, `Stop`, `spectrum_start`, `carrier_check`) and tbsdtv `stv091x.c`.

| Value | Meaning in the sources |
|---|---|
| `0x00` | blind search, zero offset |
| `0x01` | blind search, best guess |
| `0x05` | cold start, best guess |
| `0x15` | cold start, zero offset (normal tune with known SR) |
| `0x18` | warm start, all known, zero offset |
| `0x1C` | stop |
| `0x1F` | reset the demod state machine |
| `0x5C` | stop (bit 6 set; used before tuner changes) |
| `0x58` | warm start with bit 6 set (v4l-updatelee spectrum loop) |
| `0x14`, `0x11` | "search next" and "bandwidth" (in `#if 0` code; not used) |

### 5.2 RF level for a spectrum sweep

There are two methods in the sources.

**Method A: wideband AGC1 level** (v4l-updatelee `stv091x_get_spectrum_scan`). One point for each tuner frequency.

1. `AGC2O = 0x5B`, `AGC2REF = 0x38`, `AGCIQ_BETA = 1` (in `AGC1CN`).
2. `DMDISTATE = 0x5C`. Clear `SCAN_ENABLE` and `CFR_AUTOSCAN` in `DMDCFGMD`.
3. Open the repeater. Set the tuner low-pass filter to 1 MHz.
4. For each frequency: `DMDISTATE = 0x5C`, tune the STV6120, `SFRINIT = 0x0001`, `CFRINIT = 0`, `DMDISTATE = 0x58`, wait 3-4 ms.
5. Read `AGCIQIN1:AGCIQIN0` five times and average. Convert with the table below.
6. Close the repeater.

AGC to dBm table (v4l-updatelee `stv091x_dbm_lookup`; it applies to an STV0910 with an STV6120 or similar tuner; nobody checked it on a 5927):

| dBm | `AGCIQIN` | dBm | `AGCIQIN` |
|---|---|---|---|
| -70 | `0x07AA` | -35 | `0x98A8` |
| -65 | `0x114F` | -30 | `0xA298` |
| -60 | `0x210D` | -25 | `0xAD5A` |
| -55 | `0x2D11` | -20 | `0xB4BC` |
| -50 | `0x3A14` | -15 | `0xBB08` |
| -45 | `0x59BE` | -10 | `0xC229` |
| -40 | `0x8389` | -5 | `0xCAA1` |

**Method B: narrowband AGC2 level** (neumo `stv091x_spectrum_start`, `stv091x_narrow_band_signal_power_dbm`). Better for narrow carriers.

1. `CFRUP = 0`, `DMDISTATE = 0x18`, then `0x5C`.
2. `SFRINIT` = resolution (default 500 kHz). Tuner bandwidth = 2 x resolution.
3. `DMDISTATE = 0x5C`, `0x1C`, `0x18`.
4. For each frequency (step = resolution): tune the STV6120, then compute:
   `P_dB = 20*log10(AGC2REF) - 20*log10(AGC2_INTEGRATOR) + (-0.52 dBm - AGC1_gain_dB) + 7.991 dB`.
   `AGC2_INTEGRATOR` = `AGC2I1:AGC2I0`. `AGC1_gain_dB` comes from `AGCIQIN` through the STV6120 gain table (`Gain_RFAGC_LookUp` in tbsdtv `drivers/media/tuners/stv6120.c`).
5. Smooth with a 3-point average.

A third, finer method is in neumo `stv091x_carrier_check`. It holds the tuner and steps `CFRINIT` in 0.5 MHz steps with `SFRINIT` = 0.5 MSps. It reads `AGC2_INTEGRATOR` after 5 ms at each step and finds rising and falling edges (`STV0910_BLIND_SEARCH_AGC2BANDWIDTH = 40`). This is the ST reference "carrier search" method.

The TBS Linux driver (`tbsdtv/linux_media`) and the CrazyCat Linux driver (`crazycat69/linux_media`) have no spectrum code for the STV0910. Spectrum code exists only in neumo and v4l-updatelee.

### 5.3 Raw symbol I/Q readout

Source: neumo `stv091x_constellation_start_`; v4l-updatelee `stv091x_get_consellation_samples`.

1. Write `IQCONST` (`0xF200` on the 5927 path). neumo: `CONSTEL_SELECT` (bits 6:5) = 0, `IQSYMB_SEL` (bits 4:0) = `constel_select`. neumodvb uses `constel_select = 1` as the default. v4l-updatelee writes the caller value directly to `IQCONST`.
2. Read 2 bytes from `ISYMB` (`0xF202`) with one I2C read. Byte 0 = `ISYMB`, byte 1 = `QSYMB`. Both are signed 8-bit.
3. Repeat for each sample. Each sample is one I2C transaction, so the rate is low (one symbol for each read, not continuous).

Both sources store byte 0 (`ISYMB`) in the `imag` field and byte 1 (`QSYMB`) in the `real` field. This can be a deliberate swap or an error. **Unverified.**

The meaning of each `IQSYMB_SEL` value (which point in the demod chain) is not in the public sources. **Unverified.**

### 5.4 Hardware blind search and cold start

Normal tune with known SR (tbsdtv `stv091x.c` `Start`):

1. `DMDISTATE = 0x5C`, set `SFRINIT` from the SR.
2. Set `DMDCFGMD`, `FECM`, `PRVIT` and carrier loop registers. `DMDISTATE = 0x1F`. `CARCFG = 0x46`.
3. `CFRUP/CFRLOW = ±(SearchRange/2000 + 600)` kHz (subtract 680 kHz for SR at or below 5 MSps).
4. `CFRINIT = 0`, `DMDISTATE = 0x1F`, then `DMDISTATE = 0x15`.
5. Poll the lock status (Section 4.7).

Blind search (neumo `stv091x_set_search_standard`, `stv091x_start_scan`):

1. `DEMOD` bit 7 = 0 (automatic roll-off).
2. `DMDCFGMD |= 0xF0` (DVB-S2, DVB-S, `SCAN_ENABLE`, `CFR_AUTOSCAN`). For a known SR use `|= 0xC0`.
3. `FECM = 0x00`, `PRVIT = 0x7F`. Carrier loop work-around values: `ACLC2S2Q = 0x0B`, `ACLC2S28 = 0x0A`, `BCLC2S2Q = 0x84`, `BCLC2S28 = 0x84`, `CARHDR = 0x1C`.
4. `DMDISTATE = 0x1F` (reset).
5. `CARCFG = 0x46`. Set the search range (`CFRUP/CFRLOW`, `SFRUP/SFRLOW`; see `stv091x_set_search_range`). `CFRINIT = 0`.
6. `DMDISTATE = 0x00` (blind, zero offset) or `0x01` (blind, best guess).
7. Poll lock. Then read `SFR`, `CFR`, `DMDMODCOD`, `TMGOBS`, `MATSTR`.

neumo walks the band with `scan_within_tuner_bw` and `stv091x_carrier_search`. It uses the AGC2 edge detector (Section 5.2) to find a carrier, then runs the blind search on it. The full user-space tool is `neumo-blindscan` (https://github.com/deeptho/blindscan).

## 6. Linux DVB API extensions (for comparison)

### 6.1 TBS and CrazyCat trees

Source: tbsdtv `include/uapi/linux/dvb/frontend.h`. The CrazyCat tree has the same standard ioctls and no extensions for spectrum or constellation.

| Ioctl | Number | Struct |
|---|---|---|
| `FE_ECP3FW_READ` / `WRITE` | `_IOR/_IOW('o', 90/91, struct ecp3_info)` | `{u8 reg; u32 data;}` |
| `FE_24CXX_READ` / `WRITE` | `'o', 92/93` | `struct mcu24cxx_info {u32 bassaddr; u8 reg; u32 data;}` |
| `FE_REGI2C_READ` / `WRITE` | `_IOR/_IOW('o', 94/95, struct usbi2c_access)` | `{u8 chip_addr; u8 reg; u8 num; u8 buf[8];}` |
| `FE_EEPROM_READ` / `WRITE` | `'o', 96/97` | `struct eeprom_info {u8 reg; u8 data;}` |
| `FE_READ_TEMP` | `_IOR('o', 98, __s16)` | |

`DTV_MAX_COMMAND` = `DTV_SCRAMBLING_SEQUENCE_INDEX` (70). There is no blind-scan, spectrum or constellation ioctl in these trees.

### 6.2 v4l-updatelee

Source: smp79/v4l-updatelee `include/uapi/linux/dvb/frontend.h`.

```c
enum fe_extended_caps { FE_CAN_SPECTRUMSCAN = 0x01, FE_CAN_IQ = 0x02,
                        FE_CAN_BLINDSEARCH = 0x04, FE_CAN_MODCOD = 0x08 };
#define DTV_MATYPE        71
#define DTV_FRAME_LEN     72
#define DTV_ENABLE_MODCOD 73

struct dvb_fe_constellation_sample  { __s8 real; __s8 imaginary; };
struct dvb_fe_constellation_samples { __u32 num; __u8 options;
                                      struct dvb_fe_constellation_sample *samples; };
#define DTV_MAX_CONSTELLATION_SAMPLES 1000
#define FE_GET_CONSTELLATION_SAMPLES _IOR('o', 84, struct dvb_fe_constellation_samples)

typedef enum spectrum_scan { SC_DB = 0, SC_DBM = 1, SC_GAIN = 2 } spectrum_scan_t;
struct dvb_fe_spectrum_scan { __u32 *freq; __u16 num_freq; __s32 *rf_level; __u32 *type; };
#define DTV_MAX_SPECTRUM_SCAN_STEPS 2000
#define FE_GET_SPECTRUM_SCAN  _IOW('o', 85, struct dvb_fe_spectrum_scan)
#define FE_GET_EXTENDED_INFO  _IOR('o', 86, struct dvb_frontend_extended_info)
```

`options` goes directly into `IQCONST`. The spectrum `rf_level` unit is 0.01 dBm x 10 (`lvl * 10`).

### 6.3 neumo (Deep Thought)

Source: deeptho/neumo-drivers `neumo/templates/common-frontend.h`.

Properties (use with `NEUMO_FE_SET_PROPERTY` / `NEUMO_FE_GET_PROPERTY`):

| Name | ID | Name | ID |
|---|---|---|---|
| `NEUMO_DTV_MATYPE` | 71 | `NEUMO_DTV_SCAN_FFT_SIZE` | 82 |
| `NEUMO_DTV_FRAME_LEN` | 72 | `NEUMO_DTV_SCAN` | 83 |
| `NEUMO_DTV_ENABLE_MODCOD` | 73 | `NEUMO_DTV_SPECTRUM` | 84 |
| `NEUMO_DTV_ALGORITHM` | 74 | `NEUMO_DTV_MAX_SYMBOL_RATE` | 85 |
| `NEUMO_DTV_SEARCH_RANGE` | 75 | `NEUMO_DTV_CONSTELLATION` | 86 |
| `NEUMO_DTV_ISI_LIST` | 76 | `NEUMO_DTV_HEARTBEAT` | 87 |
| `NEUMO_DTV_PLS_SEARCH_LIST` | 77 | `NEUMO_DTV_BITRATE` | 88 |
| `NEUMO_DTV_PLS_SEARCH_RANGE` | 78 | `NEUMO_DTV_LOCKTIME` | 89 |
| `NEUMO_DTV_SCAN_START_FREQUENCY` | 79 | `NEUMO_DTV_MATYPE_LIST` | 90 |
| `NEUMO_DTV_SCAN_END_FREQUENCY` | 80 | `NEUMO_DTV_MODCOD_LIST` | 95 |
| `NEUMO_DTV_SCAN_RESOLUTION` | 81 | `NEUMO_DTV_PLS_MODE` / `CODE` | 96 / 97 |

Ioctls:

```c
#define NEUMO_FE_SELECT_API      _IOWR('o', 100, struct neumo_dvb_select_api)
#define NEUMO_FE_SET_PROPERTY    _IOW('o', 182, struct neumo_dtv_properties)
#define NEUMO_FE_GET_PROPERTY    _IOR('o', 183, struct neumo_dtv_properties)
#define NEUMO_FE_ALGO_CTRL       _IOW('o', 184, struct neumo_dtv_algo_ctrl)
#define NEUMO_FE_SET_RF_INPUT    _IOW('o', 185, struct neumo_fe_rf_input_control)
#define NEUMO_FE_GET_EXTENDED_INFO _IOR('o', 186, struct neumo_dvb_frontend_extended_info)
#define NEUMO_FE_DISEQC_SEND_LONG_MASTER_CMD _IOW('o', 187, struct neumo_dvb_diseqc_long_master_cmd)
```

Structs:

```c
enum neumo_fe_algorithm { ALGORITHM_WARM, ALGORITHM_COLD, ALGORITHM_COLD_BEST_GUESS,
                          ALGORITHM_BLIND, ALGORITHM_BLIND_BEST_GUESS, ... };
enum neumo_dtv_fe_spectrum_method { SPECTRUM_METHOD_SWEEP, SPECTRUM_METHOD_FFT };
struct neumo_spectral_peak_t { __s32 freq; __s32 symbol_rate; __s32 snr; __s32 level; };
struct neumo_dtv_fe_spectrum {
    __u32 *freq; __s32 *rf_level; struct neumo_spectral_peak_t *candidates;
    __u32 num_freq; __u32 num_candidates; __u32 scale; __u8 spectrum_method; };
struct neumo_dtv_fe_constellation_sample { __s16 real; __s16 imag; };
struct neumo_dtv_fe_constellation { __u32 num_samples;
    struct common_dtv_fe_constellation_sample *samples; __u8 method; __u8 constel_select; };
```

The spectrum `rf_level` unit is 0.001 dB (`FE_SCALE_DECIBEL`).

The names in the task (`FE_GET_SPECTRUM`, `DTV_SCAN`, `dvb_fe_constellation_samples`) match: `FE_GET_SPECTRUM_SCAN` and `dvb_fe_constellation_samples` (v4l-updatelee), and `NEUMO_DTV_SCAN` / `NEUMO_DTV_SPECTRUM` (neumo). No tree has an ioctl named `FE_GET_SPECTRUM`.

## 7. Open items

1. `QBOX_I2CACCESS_CMD` semantics: Get or Set, 7-bit or 8-bit address, the meaning of `nbdata` and `nlenth`. Test with a read of `MID` (`0xF100`, expected `0x51`).
2. The list of property IDs that `tbs5927.sys` v1.0.0.7 supports. Use `QuerySupported` for IDs 0-31 on both GUIDs.
3. The structs for QBOX IDs 9 (blind scan), 11 (SNR/BER), 12 (constellation) and 21 (MODCODES). A static analysis of the `KSPROPERTY_SET` tables in `tbs5927.sys` can give the buffer sizes. The TBS5922 RE note describes the method.
4. The `IQSYMB_SEL` tap-point values and the `ISYMB`/`QSYMB` to I/Q mapping.
5. The 5927 demod path (`0xF2xx`) and the repeater register (`0xF12A`) are from the Linux driver only. Read `DMDSTATE` on both paths while the device is locked to confirm.
6. The rate of I2C register reads through the BDA property. Each read is one kernel call plus one or more USB control transfers. Measure it before you design the spectrum sweep and the I/Q capture.
7. Whether the driver or the BDA graph writes demod registers in parallel with DecBlindScan (for example on a tune request). Run DecBlindScan register sequences only when no BDA tune is in progress.
