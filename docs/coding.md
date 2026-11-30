# Coding, adaptations and settings

The coding tab changes settings a control unit already offers through its own diagnostic services. Nothing is flashed.

## Parameter files

Each module is one TOML file. The shipped examples in `data/sim/coding/` are invented for the simulator network `data/sim/coding.toml` and hold no maker data. A workshop can load its own file with "import a file".

```toml
[module]
name = "sim-engine"
title = "engine"
request_id = "7E0"            # response_id defaults to the OBD pair (7E8)
software_did = "F188"         # default F188
software = ["SIMENG-SW-0101"] # the only software the file is for
source = "where the data came from"

[[setting]]
id = "idle_speed"
title = "idle speed"
group = "engine"
kind = "number"   # number, choice, bits or routine
did = "0110"
bytes = 2
units = "rpm"
min = 650
max = 1000
step = 10
scale = 1         # physical = raw * scale + offset
offset = 0
session = 3       # default 3 (extended); 1 writes in the default session
protection = true # the new value must be typed as well
```

`choice` and `bits` list their values as `[[setting.option]]` with `value` and `text`. `bits` adds `byte`, `bit` and `length`, and changes only those bits of the long coding block. `routine` gives `routine` (the UDS 31 identifier) and a `did` read before and after it, such as the distance to the next service.

## What a change does

1. The value is checked against the file: the range and step for a number, the listed options for a choice. A value outside them is never sent.
2. The write gate must be on, and the typed address must name the module. A protection limit also needs the new value typed.
3. The software identifier is read. Software the file does not list is refused.
4. The current value is read and kept, so undo can put it back.
5. The session the setting needs is entered, and the gate checks it, the battery and the token before UDS 2E (or 31) is sent.
6. A negative reply is reported as not done with its NRC. A positive reply is followed by a read back, and the change is done only when the read back matches what was sent.
7. The module goes back to the default session.

Reading a module writes a backup of every value read to `coding-backup-<module>-<time>.toml` in the app's data folder.

## Simulator

`data/sim/coding.toml` has an engine on 7E0 and a body module on 7E2. Its DIDs show each case the tab must handle: a write that needs the extended session, one allowed in the default session (`write_in_default`), one the module refuses (`refuse_write`, NRC 22), a long coding block, and a service reset routine. Run it with `NETWORK=coding TAB=coding CODING=read scripts/headless-shots.sh`.
