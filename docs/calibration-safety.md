# Calibration safety rules

Every calibration edit passes these rules in `crates/calib` before it can be saved or flashed. They protect the engine, the ECU and the user's data. They are not scoped by any country's rules.

## Limits

A parameter in a definition can carry:

- `min` and `max`: the definition's own range, a hard limit;
- `soft_min` and `soft_max`: a soft limit, crossing it needs the typed confirmation `allow <parameter>`;
- `limits = "<kind>"`: the limit kind to use. Without it a kind is picked when one of its `match` words is in the parameter name.

Hard limits also come from the data type (a value the storage cannot hold is refused) and from the physical quantity in the kind's `[[physical]]` blocks, chosen by the parameter's units.

Limit kinds are TOML files, one per kind. The shipped ones are in `data/limits`. A user folder loaded with `LimitSet::load_dir` replaces a shipped kind of the same name. The shipped files hold only physical facts (a duty cycle is 0 to 100 %, a temperature is above absolute zero) and no soft limits: soft limits and `max_step` are what the user sets.

```toml
kind = "boost"
match = ["boost"]
soft_max = 200.0
max_step = 30.0

[[physical]]
units = ["kPa"]
min = 0.0
```

`protection = true` marks an engine protection kind (rev limit, overtemperature, knock, lambda protection). Setting every value of such a parameter to zero, or switching such a switch off, needs the typed confirmation `disable <parameter>`.

## Review

`review(definition, limits, stock, new)` returns findings and the change of every changed cell against stock (old, new, delta, percent). Findings are:

| Rule | Severity |
|---|---|
| definition range, data type, physical range | refused |
| monotonic axis: a stored axis that rose or fell strictly must keep doing so | refused |
| ECU identity: the definition's ident must be in both images | refused |
| soft limit | typed confirmation |
| protection map zeroed or switched off | typed confirmation |
| neighbour jump: a step between neighbouring cells larger than the largest in the stock map, or than `max_step` | warning |

`Review::check(confirmations)` turns the first refusal or missing confirmation into an error naming the parameter and the rule.

## Checksums

A definition lists its checksum blocks:

```toml
[[checksums]]
name = "Main sum"
family = "sum16"
start = 0x00
end = 0xF0
address = 0xF0
width = 2
endian = "big"
complement = 0xF2
```

Families: `crc32` (standard reflected CRC-32, polynomial 0x04C11DB7), `sum8`, `sum16` and `sum32` (additive word sums, as in the Bosch ME7 ROMSYS layout from `docs/sources/tuning.md`), and `none` for an ECU known to have no checksum. Any other family, or a definition with no `[[checksums]]` at all, is refused for flashing. Signed families (Simos, EDC17, MED17 and others) are not implemented, so they are refused.

## Backup and identity

`BackupStore` keeps one stock image per ECU identity (hardware number, software number, VIN) with its SHA-256. A stock image is never replaced by a different one, and a damaged file is refused.

`save_tune` needs the stock backup, runs the review and the confirmations, fixes the checksums and returns a `TuneRecord`: the base identity and image hash, the definition hash, the new image hash, the confirmations used, and the per cell diff.

`check_flash` refuses a tune for another hardware or software number, an ECU with no stock backup on disk, a changed definition or image, a stock image whose checksums do not verify, and a new image that fails the checksums or the review.
