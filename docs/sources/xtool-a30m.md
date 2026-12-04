# XTOOL A30M VCI protocol (interoperability notes)

Studied for interoperability with an A30M the user owns (EU Software Directive 2009/24/EC, Art. 6). Everything here is our own description of how the app talks to the dongle: framing, fields and sequences. No XTOOL code, decompiled source, library, database or key is in this repository.

Confidence tags used below:

- **code**: read in the app's own logic (Java decompile or native disassembly), with the addresses given so the claim can be checked again.
- **inferred**: follows from code we read, but the step that proves it was not read.
- **unverified**: a guess that needs a live probe.

## The app

| Field | Value |
|---|---|
| App | Anyscan (XTOOL), the companion app of the A30, A30D and A30M |
| Package | `com.xtooltech.XtoolAnyscan` |
| Version | 4.40.63 (version code 44063), min SDK 24, target SDK 36 |
| Download | Google Play, fetched with `apkeep` as an XAPK (base APK plus 20 splits) |
| Base APK SHA-256 | `97823e4ad3cf07d5c59371e4bbb17d2f85adee2b0e97a1259012743d8bde1114` |
| `config.arm64_v8a.apk` SHA-256 | `c58be61fca01903838ad19393f185c4a3a7a66bc18ecb38a5d7caecf278d2f36` |
| Signing certificate SHA-256 | `2a21ba732ae06ce55f9b043263459c5873e9af5296bd024e8aef8c6d0d270eab` (all 21 APKs, checked with `apksigner verify --print-certs`) |
| Certificate DN | `CN=Android, OU=Android, O=Google Inc., L=Mountain View, ST=California, C=US` |

The DN is the generic one Android Studio puts in a debug style key, not a Google key. The same certificate signs every split, and the file came from Google Play through `apkeep`, so it is XTOOL's upload key (or the Play app signing key for their listing). There is no other XTOOL certificate to compare with. A second XTOOL app fetched the same way, `com.xtooltech.ANYMOBIL` 2.4.7, is signed by a different key (`eb2010058d0698b4d212c6e107b5fcdc42a42203f17f15ff28234fd3742fa92a`) with the same generic DN, so the DN alone proves nothing either way.

Why this app: the Java side picks the A30M by its Bluetooth name. When it looks for the last used dongle it takes the name part before the first `-` and accepts `ZJD`, `A30`, `A30D`, `A30M` and `ZB` (code, `com.diagnosis.DiagnosticApplicationPlugin`). So the A30M advertises as `A30M-<something>` (inferred).

## Method and tools

- `apkeep` to fetch from Google Play, `apksigner` to check the certificate.
- `jadx` 1.5 for the Java side, read only for the Bluetooth plumbing and the native method list.
- Ghidra 12.2 headless (AArch64) on `lib/arm64-v8a/libxtool_r27d.so` from `config.arm64_v8a.apk`. That library holds the link code: the frame builder `CIcm`, and one transport class per link (`CBluetooth`, `CUsbAndroid`, `CWifiForAndroid`, `CSocketForAndroid`, `CSocketForVDI`, `CUart`, `CMvciForAndroid`, `CMvciDoip`, `CM600Comm`). Symbols are not stripped, so names come from the binary.
- Every framing claim was rebuilt in a small Python script outside the repository, which builds frames with random sequence numbers and payloads and checks the checksum rule both ways.
- Static analysis only. The APK was never installed or run, and no XTOOL server was contacted beyond the download.

Addresses below are virtual addresses as `nm -D` prints them, for `libxtool_r27d.so` unless libvin is named. Ghidra shows them plus `0x100000`.

## Link layer

| Fact | Value | Confidence |
|---|---|---|
| Classic Bluetooth | RFCOMM, SPP UUID `00001101-0000-1000-8000-00805F9B34FB`, insecure socket (`createInsecureRfcommSocketToServiceRecord`). Device must be paired first, the app refuses one that is not in the paired list | code (`i1.f`, `BluetoothComm.doConnect`) |
| BLE variant | Service UUID ending `FEE7`, write characteristic `000036F5-0000-1000-8000-00805F9B34FB` (write or write without response), notify characteristic `000036F6-0000-1000-8000-00805F9B34FB` with the CCCD set to notify | code (`i1.c`, `i1.b`) |
| BLE write size | Frames are cut in 20 byte chunks. With write without response all chunks go at once, with acknowledged write one chunk per callback. No MTU request on this path | code (`i1.e.h`) |
| Which one the A30M uses | Chosen by a model profile flag `bleVCI` from XTOOL's settings. The paired list check and the name match above point to classic SPP for the A30M | inferred |
| Native side | The native library calls back into Java `com/xtooltech/platform/BluetoothComm` (classic) or `com/xtooltech/platform/BleComm` (BLE) to send and read bytes. All framing is native | code (`CBluetooth::Send` 0xdbaf0, `CBluetooth::Receive` 0xdc0d8) |
| Byte escaping | None. `Escape` is a virtual slot in every transport, but for Bluetooth, USB, Wi-Fi and MVCI it returns its input, and for the wired UART it toggles RTS and DTR instead. The frame builder never calls it | code (0xdc3a4, 0xea10c) |
| Other links in the same code | USB (`initComm(3, "USB")`), TCP socket (`initComm(4, ...)`), integrated serial port (`initComm(1, "<tty>|NONE")`). Not used by the A30M | code (`H1.v`, `H1.B`, `H1.u`) |

### Transport interface (one virtual table per link)

The object pointer points 16 bytes into the vtable. Offsets from that point, read from the `CBluetooth` vtable at 0x16e500 and the abstract `CIcm` vtable at 0x16e578:

| Offset | Slot | Role |
|---|---|---|
| 0x00 | `Init(name, 5)` | open the link, called by `InitIcm` |
| 0x08 | `Destroy` | close, called when `Init` fails |
| 0x10 | `SendPacket(buf, len)` | the frame builder below, shared by all links |
| 0x18 | `IsConnected` | checked before every write |
| 0x20 | `Clear` | flush input |
| 0x28 | `Escape(byte)` | see above, unused for framing |
| 0x30 | `Send(byte)` | one byte |
| 0x38 | `Send(buf, len)` | write a whole frame |
| 0x40 | `Receive(&byte)` | read one byte, waits up to the global timeout |
| 0x48 | `Receive(buf, n)` | read n bytes |

## Modes of the frame builder

`CIcm` has two mode fields (code, `CIcm::SendPacket` 0xdd9d0, `CIcm::ReceivePacket` 0xdcd28, `CIcm::Reset` 0xdcc48):

| Field | Value | Meaning |
|---|---|---|
| link type (+0x0c) | 1 | text mode. A command is sent as bytes plus `0D`, the answer is read up to `0A`, `>` or `FF`. `Reset` sends `AT Z`. This is the ELM327 style path for third party dongles | 
| link type (+0x0c) | 0 | binary XTOOL frames, below. The A30M path (inferred: the A30 family is XTOOL's own VCI) |
| relay (+0x14) | 1 | remote diagnosis: the binary frame is wrapped in JSON (`From`, `To`, `Data`, `Version` members, payload in base64) with a 2 byte length in front and sent to XTOOL's relay. Not a dongle path, not studied further |
| relay (+0x14) | 0 | direct link to the dongle |
| alt header (+0x40) | 0 or 1 | picks the start bytes and whether the host waits for an answer, see below |

## Frame format (binary mode, direct link)

Host to VCI:

```
offset  size  field
0       1     start 1: 55 (alt header: CF)
1       1     start 2: AA (alt header: 33)
2       2     sequence number, big endian
4       2     payload length N, big endian
6       2     N XOR FFFF, big endian (ones complement of the length)
8       N     payload
8+N     1     check byte: XOR of bytes 0 to 7+N
```

VCI to host: the same layout with start bytes `AA 55`.

| Rule | Detail | Confidence |
|---|---|---|
| Check byte | XOR of every byte before it, start bytes included. The code seeds it with `FF XOR seq_hi XOR seq_lo` (`FC` for the alt header), which is the same thing because `55 XOR AA = FF`, `CF XOR 33 = FC` and each length byte cancels its complement. Rebuilt in Python on 2000 random frames for both headers | code, checked |
| Answer check byte | XOR of bytes 2 to 7, then `FF`, then the payload. Same rule, since `AA XOR 55 = FF` | code, checked |
| Length check | An answer whose length field XOR its complement is not `FFFF` is dropped | code |
| Sequence | 16 bit counter, starts at 0. `CIcm::Run` (0xdea58), the call every diagnostic command goes through, adds 1 before sending, so the first command has sequence 1. Link test and reset send with the current value. Wraps at FFFF | code |
| Sequence echo | When the box status flag (+0x44, set by `SetBoxStatus`) is on, an answer whose sequence differs from the last command is skipped and the host keeps reading. When off, any sequence is accepted | code |
| Resync | In byte by byte mode the host discards bytes until it sees `AA 55`. In block mode (`SetVciOneTimeDataRecv(1)`) it reads 8 bytes, and if `AA 55` sits at offset 1 to 6 it shifts and reads the missing bytes | code |
| Maximum answer | 6144 bytes (`0x1800`), or 16384 with `SetSixteenKBSupport(true)`. An answer longer than the caller's buffer is dropped | code |
| Acknowledge | With the normal header the frame builder reads one answer (up to 16 bytes) right after each frame, and the send counts as done only if that answer arrives. `Run` then reads the real answer. So each command gets an acknowledge frame and then a data frame. With the alt header (`CF 33`) there is no acknowledge | code (that the two answers are separate frames on the wire is inferred) |
| `FE` marker | If the last payload byte is `FE` the library sets a "receive only" flag, so the next read does not send anything first | code (meaning inferred) |

Examples built by the check script, the link test payload `01 00 02 60 C9`. The link test calls the frame builder directly and does not step the counter, so right after connect it goes out with sequence 0:

```
55 AA 00 00 00 05 FF FA 01 00 02 60 C9 55    sequence 0
55 AA 00 01 00 05 FF FA 01 00 02 60 C9 54    sequence 1
```

## Timeouts and errors

| Fact | Value | Confidence |
|---|---|---|
| Byte timeout | One global value in milliseconds, used by every `Receive`. Set from the app through `SetTimeout`. Link test uses 200 ms, the relay mode 15000 ms | code |
| Stop | A global stop flag ends every read loop at once and makes the call fail | code |
| Bad frame | Wrong check byte, wrong length complement or an oversize answer: the frame is logged and dropped, the call returns 0 bytes. No NAK is sent | code |
| Retries | The link test tries twice. No general retry in the frame layer | code |

## Handshake

| Step | Payload | Answer | Confidence |
|---|---|---|---|
| Link test (`CIcm::TestVCI` 0xdef48) | `01 00 02 60 C9` (a batch holding `60 C9`), 200 ms timeout, sent up to twice | at least 5 bytes, bytes 3 and 4 (the first two data bytes of the first item) both `00` means the VCI is alive | code |
| Reset (`CIcm::Reset` 0xdcc48) | the same `01 00 02 60 C9`, answer up to 8 bytes | any answer counts | code |
| Identity (`CIcm::GetIdentity` 0xdf068) | no traffic, returns a string stored in the object | | code |
| Connect (`initBox`) | link test, version `60 C0`, identity `60 C1`, mode `60 CB`, then the firmware check below | | code |
## Payload: a batch of sub-commands

The frame payload is never a bare command. It is a batch, built by `CBatchBuffer::Add` (r27d 0xc6ff0) and by the inlined copies in `CCommEcu` (libvin):

```
offset  size  field
0       1     number of sub-commands K
1       2     length L1 of sub-command 1, big endian
3       L1    sub-command 1
...           repeated K times
```

The answer payload has the same layout, one item per answer. A length of `FFFF` ends the list early (code, r27d 0xa9024 and libvin `CCommEcu::RunBatch` 0x37aa44). `BeginBatch` and `EndBatch` let the app put several sub-commands in one frame, so one frame can set the protocol, the times and the filter at once.

Each sub-command starts with a group byte (`60` or `61`) and a command byte. So the link test payload `01 00 02 60 C9` is one sub-command, `60 C9`, of length 2. The builder rebuilt in the check script round trips batches of one and two items.

## Sub-commands

Found in `CCommEcu` in `libvin.so` (the diagnostic layer every vehicle module calls) and in the box functions of `libxtool_r27d.so`. Numbers are big endian. Confidence is code for the bytes. The meaning column is from the function name and how the app calls it.

### Box, read only

| Bytes | Answer | Meaning | Confidence |
|---|---|---|---|
| `60 20` | 2 bytes, big endian | battery voltage on the OBD socket (`GetPowerVolt`, `shareReadVehicleVoltage`). Live probe: 1 mV per bit (`30 83` = 12419 = 12.42 V against a bench supply meter at 12.47 V) | code, scale probed |
| `60 C0` | 4 bytes, the app keeps bytes 2 and 3 | firmware version (`shareGetVciVersion`). Timeout 2000 ms on Bluetooth | code |
| `60 D0` | 4 bytes, bytes 2 and 3 kept | boot loader version. The app only asks for it after `60 C8` | code |
| `60 CB` | 1 byte | which program runs (boot loader or application); polled up to three times after `60 C8` and `60 C9` | bytes code, meaning inferred |
| `60 C9` | at least 5 bytes, first two data bytes `00 00` | start or confirm the application; this is the link test | code, meaning inferred |
| `60 C1` | 16 bytes, obfuscated | serial number and hardware type, see the stop point below | code |

### Box, writes (never send in a probe)

| Bytes | Meaning | Confidence |
|---|---|---|
| `60 C8` | enter the boot loader | inferred (sent only on the firmware path and before `60 D0`) |
| `60 CA a3 a2 a1 a0 data...` | write a firmware block at a 32 bit address | code |
| `60 FE m` | work mode | code, meaning unknown |

### Bus setup

| Bytes | Meaning | Confidence |
|---|---|---|
| `60 05 p f` | select protocol `p`, `f` is a 0 or 1 flag. Id `23` is sent as `1A`. The 11 or 29 bit choice is not sent, the host keeps it (see CAN frames) | code |
| `60 01 b x` | select the bus lines: `x` holds two 4 bit line numbers. The CAN FD path sends `60 01 00 31` | bytes code, meaning inferred |
| `60 02 r3 r2 r1 r0 a b` | serial bus speed `r` in baud, plus two option bytes (likely parity and format) for K-line | bytes code, options unverified |
| `60 12 n3 n2 n1 n0 d3 d2 d1 d0` | CAN speed, two 32 bit rates (nominal and data phase, inferred from the CAN FD use) | bytes code, meaning inferred |
| `60 03 t4 t4 t3 t3 t2 t2 t1 t1` | four 16 bit timing values (`SetCommTime(t1, t2, t3, t4)`), K-line byte and frame times. The CAN FD path uses `t3 = 50`, `t4 = 10` | bytes code, units unverified |
| `60 0E x` | VCI handles ISO 15765 flow control itself when `x` is 1 (`AutoFlowControl`) | bytes code, meaning inferred |
| `60 06 x` | VCI sends the keep alive (tester present) by itself when on (`KeepCommLink`) | bytes code, meaning inferred |
| `60 10 c` | select logical channel 0 or 1; the host keeps a separate protocol state per channel | code |
| `61 06 data...` | receive filter (`SetCommFilter`), up to 254 bytes, layout not read | bytes code |
| `61 17 x` | CAN 120 ohm termination on or off | bytes code, meaning from the name |
| `61 18 x` | level of OBD pin 7 (K line) | bytes code, meaning from the name |
| `61 13 t3 t2 t1 t0` | busy time, 32 bit | bytes code, meaning unknown |
| `61 05 a b c 00 00 00 k3 k2 k1 k0` | 5 baud address init (`AddressCodeEnter`). The host raises its timeout to at least 6000 ms while it runs | bytes code, field meaning inferred |

Protocol ids, from the switch in `CProtocol::Pack` (libvin 0x376b74):

| Id | Frame packing used by the host |
|---|---|
| `01`, `0A` | KWP2000 (ISO 14230) |
| `02` | ISO 9141 |
| `03`, `04` | SAE J1850 VPW and PWM |
| `05` | Bosch KW1281 style |
| `07`, `08`, `09`, `11`, `1E`, `21` | CAN. `07` is the plain CAN id the library falls back to when CAN FD is missing |
| `15`, `16`, `17` | BMW variants |
| `1A`, `1B`, `23` | DoIP |
| `1C` | CAN FD |

Which of `07`, `08`, `09` is ISO 15765 at 500 or 250 k is not fixed by the id: the speed goes in `60 12`. Unverified.

### Sending and receiving bus frames

| Bytes | Meaning | Confidence |
|---|---|---|
| `61 04 L1 L0 frame... c` | send one bus frame (`AddFrameToBuff`). `L` is the frame length, `frame` is packed as below, `c` is one control byte from the caller | code |
| `61 25`, `61 26`, `61 27`, `61 28` | other send forms used for some protocols, same length prefix, not studied | code |
| no send | `ReceiveOnly` reads one answer frame without sending anything | code |

The control byte `c`: the values `FE` and `F9` make the library stop reading the battery voltage while the bus is busy, and `FD` is sent as `00`. That it is the count of answers to wait for is inferred.

The answer to a send is a batch with one item per frame the VCI heard back, each in the same packed form.

Packed CAN frame (`CProtocol::CAN_Pack` 0x377374, `CAN_Unpack` 0x37839c):

```
11 bit id:  [len] [id1] [id0] [data...]
29 bit id:  [80 | len] [id3] [id2] [id1] [id0] [data...]
```

Bit 7 of the first byte marks a 29 bit id. With padding on, the data is filled to 8 bytes with the pad byte and `len` is 8. Unpack strips 3 or 5 header bytes. Whether the host or the VCI splits ISO 15765 messages longer than 7 bytes is not settled; `60 0E` suggests the VCI can (unverified).

K-line frames are built whole by the host: the KWP2000 header in one of its forms (format byte with target and source, length byte, or none) and then a check byte computed by the host (`CalcCheck`: sum, inverted sum, negated sum, CRC or XOR, chosen per module). So the VCI sends K-line bytes as given (code for the host side, inferred for the VCI).

## Stop point: the identity answer is obfuscated

The 16 byte answer to `60 C1` is run through a routine named `_SeqEncDec` twice, each time with a 32 bit constant compiled into the app, before the app reads the serial number from it, and byte 15 of the result is the hardware type the library uses to decide CAN FD support (`CCommEcu::IsSupportCANFD` libvin 0x37df78). That is a key in the app, so by the issue's rule we stopped here: the routine was not read and the constants are not recorded anywhere.

What this means for a carrier:

- Nothing we saw makes the VCI demand a challenge, a key or a licence before it accepts the bus commands above. No unlock step sits between the link test and `60 05`.
- Without the decode, vehiclebench cannot show the A30M serial number or read the hardware type. Plain CAN (`07`) and K-line need neither.
- The firmware update path also has a key step (`CVCXPlusDevc::WriteFWKey`). Not studied, and vehiclebench should never update firmware.

Whether to read `_SeqEncDec` is the user's decision.

## Firmware update (described, not touched)

`initBox` runs on every connect. It reads `60 C0`, compares it with a firmware file `vci<type>.bin` the app keeps, and when they differ it sends `60 C8`, polls `60 CB`, writes the file in `60 CA` blocks, runs the key step above, then `60 C9` and polls `60 CB` again (code, r27d 0xab228). `MyExport.ignoreDownloadVci(true)` skips the check and `shareForceDownloadVci` forces it. A probe must never send `60 C8` or `60 CA`.

## First live probe (read only)

Pair the A30M (its name should start `A30M-`), open RFCOMM on UUID `00001101-0000-1000-8000-00805F9B34FB`, then send these frames one at a time and wait up to 2 s for answers. Each command should bring back an acknowledge frame and then a data frame starting `AA 55`. All were built and checked with the script:

| Step | Frame | Expect |
|---|---|---|
| link test | `55 AA 00 01 00 05 FF FA 01 00 02 60 C9 54` | answer payload `01 00 LL 00 00 ...` |
| battery voltage | `55 AA 00 02 00 05 FF FA 01 00 02 60 20 BE` | one 2 byte item, 1 mV per bit |
| firmware version | `55 AA 00 03 00 05 FF FA 01 00 02 60 C0 5F` | one 4 byte item |

Check on each answer: the start bytes, that the length and its complement XOR to `FFFF`, that the XOR of the whole frame is `00`, and whether the sequence echoes the request. Record which of the two answers is the acknowledge. Do not send `60 C8`, `60 CA`, `60 FE` or any `61` command in the first probe.

## Live probe results (real A30M, classic SPP on RFCOMM channel 4, bench supply 12.47 V)

Only `60 C9`, `60 20` and `60 C0` were sent. Fixture: `tests/fixtures/xtool_a30m_probe.log`, replayed by `crates/xtool/tests/replay.rs`.

| Question | Result |
|---|---|
| Acknowledge | Every command gets two frames with the same sequence. The first, payload `00 00 02 00 00`, is the acknowledge. The second is the data, payload `01 00 LL ...` |
| Sequence echo | Both frames echo the request sequence, including 0 for a link test right after connect |
| Check byte | XOR of all bytes of the frame including the check byte is 0 on every frame, for both frames |
| Voltage | `30 83` and `30 8E` seen: 1 mV per bit, 12.42 V and 12.43 V against 12.47 V on the supply |
| Firmware `60 C0` | Data item of 4 bytes, `77 10 27 80` in all 20 reads of a second session (spaced 0.3 s to 100 s, across 8 separate connections). The app uses bytes 2 and 3, shown as `27.80`. The earlier `00 10 00 80` was not seen again, so it was likely read before the VCI had finished starting. Bytes 0 and 1 (`77 10`) are not used and their meaning is unknown |
| Stability | Second session: no dropout and no beep. Commands at 0.3 s, 1.5 s, 5 s, 6 s, 30 s and 100 s gaps, 7 to 9 commands per connection, all answered with an acknowledge and data. Pacing and keep-alive are therefore not needed, and the earlier dropouts were not reproduced, so their cause is open (the jadx and ghidra dumps show no keep-alive timer). The supply was not logged, so a sag at a beep is not known. Fixture: six spaced `60 C0` reads |

An answer to the voltage request, built by the script for sequence 2 and a reading of `0C 1C`, would look like:

```
AA 55 00 02 00 05 FF FA 01 00 02 0C 1C EE
```

## The vehicle data packages (downloaded, not decoded)

The app pulls its data packages through its cloud update service, studied for interoperability in the same way as the link protocol. The client that did this and the downloaded packages live outside the repository:

- Update flow: an AES encrypted session (`SecuritySessionInfo`, the RSA public key is the `CLDRK` meta-data in the app manifest), `Login` with the device `ClientID`, `GetUpdateListExV2` with the serial and session, then a plain GET per package. The gateway is `apigw.iobd2.com`, the upgrade service `ugdsvc.xtooltech.com`, the package host from the list itself. `LanguageCode` must be `EN`; `USA` and `ENU` return error 5.
- The list for the user's A30M held 126 packages, 6.93 GB, all `.zip`: 61 with a data tree, 25 service functions (EPB, BMS reset, oil and the rest), 40 aliases that point at another tree with `link.txt`. MD5 in the list for every package, and the server ETag matched where it was sent.
- Each zip unpacks to `Vehicles/<region>/<DG_ make>/<version>/`. A data tree holds `EN_DATA.MDB` (the make data, 0.6 to 129 MB, also `DATA.MDB` in some packages), up to four `libscan*.so` engines, and the AUTOOL container files: `XTOOL_00/` per ECU or per chassis module tables (BMW has 2,552), `XTOOL_01/` and `XTOOL_02/` numbered data files, `XTOOL_0000` to `XTOOL_0003` directories of `.tab` files, or numbered `XTOOLnnnn.BIN` at the version root (Nissan has 1,193). Plus `en.cfg` (display name), `icon.png` and, on some, `supt.json`, `zoo.bin`, `vci.bin` and ADAS picture folders.
- Every `.MDB`, `.tab` and `.bin` data file starts with the 16 byte header `41 55 54 4F 4F 4C 01 08 00 00 00 00 05 00 00 00` (`AUTOOL` plus version bytes), or `...01 05...` in 6 packages, then two 4 byte timestamps and the body. `libscan.so` carries `Copyright (c) 2010, AUTOOL CO.,LTD.` next to `//LibDiag Version:`, and `libdpack.so` in the app holds `AUTOOL CO.,LTD.` with the pack licence calls (`PackageTool.GenerateLicense`/`ValidateLicense`), so the engine and the pack format are AUTOOL's LibDiag, licensed by XTOOL.
- The container format is decoded (3 Dec, Ghidra on `libscan.so`, function `FUN_05160784`/`FUN_05160380`): 32 byte header = `AUTOOL` magic (6), two mode bytes, 7 reserved, BE u32 record count at offset 15, record name size byte at 19, and a 12 byte cipher key at 20. Then an index of `count` records, each `[name bytes][4 byte BE value]`, then per record a `[4 byte BE size][size bytes payload]` block whose payload can itself be an AUTOOL container (MDBs nest one level). Every read is decrypted as a whole with the stream restarted: `out[i] = ((table[i % 57] XOR in[i]) nibble swap, XOR 0xFF) minus (key[i % 12] XOR key[11 - i%12])`, where table mode 1 is the ASCII string `All Rights Reserved. \nCopyright (c) 2010, AUTOOL CO.,LTD.` and mode 2 the 2022 XTOOL variant. Payload fields are `[2 byte BE count]` then `[2 byte BE len][bytes]` pairs. Decoded JSON for every container lives in `/mnt/data/tmp/xtool-a30m/db/decoded`, the decoder is `db/autool3.py`, and a per make digest (models, function menus, DTC counts, live data params, special function names) is `db/digest/vehicles_digest.json`. First cut: 2.0 million DTC records, 88,888 live data parameters and 1,111 special function names across the 61 data makes.
- `link.json` in a service package maps its menu entries to makes by region path, and `link.txt` in an alias package names the tree it reuses (`Asia/DG_HYUNDAI` for KIA).
- The catalogue of what the A30M covers (tree shape and counts only, no vendor payload) is recorded outside the repository next to the extracted trees, with the scanner in `scripts/db/scan_packages.py`. Nothing from the packages is checked into the repository.
