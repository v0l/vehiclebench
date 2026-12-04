# commaai/opendbc

Sample: `data/samples/opendbc_toyota_prius_2010_pt.sample.dbc` (6 of 26 messages from one file, taken at commit `66b4002800e30b0ca28f91f73e7dd872da147c76`, 25 Nov 2026).

## Fetch

```bash
git clone --depth 1 https://github.com/commaai/opendbc.git
ls opendbc/opendbc/dbc
```

61 `.dbc` files, 3,916 message definitions in total.

## Licence

MIT, text in `LICENSE` at the repository root, copyright Comma.ai, Inc. 2020. No per file headers. Keep the LICENSE text next to any file we copy.

## Watch for

- These are broadcast messages between ECUs, not diagnostic requests. They give live data without any diagnostic session, but only from a bus we can reach, and only on the cars listed.
- Most files are for cars that openpilot supports, so steering, brake, cruise and wheel speed signals are common and body and powertrain detail is not.
- Some files are generated from brand files in `opendbc/dbc/generator`. Copy the generated output, not the pieces.
- Signal names come from community reverse engineering. Treat scaling as unverified until checked on a car.
- The sample file header is trimmed, it is not a loadable DBC by itself.
- The repo's `opendbc/car/uds.py` carries the standard data identifier names. We copied only the names and numbers into `data/samples/standard_uds_dids.csv`, which are facts.
