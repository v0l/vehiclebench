# DoIP (ISO 13400-2)

Used by `crates/doip` and `crates/doip-sim`. Read Dec 2026 from public summaries only. ISO 13400-2 is a paid standard and was not opened; nothing below is its text.

## Pages

- https://scapy.readthedocs.io/en/latest/api/scapy.contrib.automotive.doip.html and https://raw.githubusercontent.com/secdev/scapy/master/scapy/contrib/automotive/doip.py (GPL-2.0, read only): payload type list, header field order, version bytes 01 to 04 with their inverses FE to FB, the field layout per payload type, activation response codes, diagnostic nack codes, generic header nack codes, further action 00 and 10.
- https://gsasindia.com/blog/doip-explained-iso-13400-diagnostics-over-ip (copyrighted article): the three phases, the announcement layout with the optional sync byte (32 or 33 bytes), the activation request with an optional 4 byte OEM field (7 or 11 bytes), tester addresses 0E00 to 0FFF and ECU addresses 0001 to 0DFF (as python-doipclient documents them), A_DOIP_CTRL 2 s, announce 3 times every 0.5 s, T_TCP_INITIAL_INACTIVITY 2 s, T_TCP_GENERAL_INACTIVITY 300 s, T_TCP_ALIVE_CHECK 0.5 s, port 3496 for TLS, and the read VIN example `02 FD 80 01 00 00 00 07 0E 00 02 01 22 F1 90`.
- https://auto-st.com/glossary/doip: the activation request example `02 FD 00 05 00 00 00 07 0E 00 00 00 00 00 00` and a read VIN example to logical address 1001.
- https://cdn.vector.com/cms/content/know-how/_application-notes/AN-IND-1-026_DoIP_in_CANoe.pdf (search snippet only): tester 0E80, ECU and gateway 1000, functional address E400 as typical settings. vehiclebench uses 0E80 and E400 as defaults; both can be changed.

## Choices of our own

- A logical address travels inside an `isotp::CanId` in the reserved range `1D0D xxxx` and prints as `DoIP xxxx`, so the UDS client, `CanObd` and the module scan run unchanged.
- The simulator gives each CAN module the logical address of its OBD request id (7E0 is 07E0, 18DA10F1 is 0010). Real cars use maker addresses; there the scan finds modules by the functional request and by a scan profile.
- The client waits for the 8002 acknowledge after each diagnostic message and treats 8003 as a refusal named by its code.

## Unverified

- No real DoIP gateway has been tried. The defaults, the activation types a real gateway accepts and the timing are from the summaries only.
