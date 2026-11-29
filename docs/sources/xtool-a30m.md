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

Addresses below are virtual addresses in `libxtool_r27d.so` as `nm -D` prints them (Ghidra shows them plus `0x100000`).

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
| Link test (`CIcm::TestVCI` 0xdef48) | `01 00 02 60 C9`, 200 ms timeout, sent up to twice | at least 5 bytes, bytes 3 and 4 both `00` means the VCI is alive | code |
| Reset (`CIcm::Reset` 0xdcc48) | the same 5 bytes `01 00 02 60 C9`, answer up to 8 bytes | any answer counts | code |
| Identity (`CIcm::GetIdentity` 0xdf068) | no traffic, returns a string stored in the object | | code |
