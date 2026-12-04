# EV battery identifiers, our own description

Facts only: ECU, service, data identifier, byte position, scale, unit. Names are ours. Positions count from the first byte after the three byte header `62 DID` of the answer, starting at 0.

## Kia E-GMP (EV6, Ioniq 5) BMS, ECU 7E4 answers 7EC, UDS service 22

Evidence: ECU, service and DID 0101 confirmed by the Freematics issue 160 (EV6 owner) and by the Ioniq 5 CSV. Byte positions come from the Ioniq 5 CSV only, which derives from the Kona and Niro CSV. Not read on a real EV6 by us: unverified.

| DID | Byte | Length | Scale | Unit | Our name |
|---|---|---|---|---|---|
| 0101 | 1 | 1 | 0.5 | % | soc_bms |
| 0101 | 4 | 2 | 0.1 | A | requested charge current |
| 0101 | 7 | 2 signed | 0.1 | A | pack_current |
| 0101 | 9 | 2 | 0.1 | V | pack_voltage |
| 0101 | 11 | 1 signed | 1 | C | temp_max |
| 0101 | 12 | 1 signed | 1 | C | temp_min |
| 0101 | 13 to 17 | 1 signed each | 1 | C | pack temperatures 1 to 5 |
| 0101 | 20 | 1 | 0.02 | V | cell_max |
| 0101 | 21 | 1 | 1 | index | cell_max_index |
| 0101 | 22 | 1 | 0.02 | V | cell_min |
| 0101 | 23 | 1 | 1 | index | cell_min_index |
| 0101 | 26 | 1 | 0.1 | V | aux voltage |
| 0101 | 27, 31, 35, 39 | 4 each | 0.1 | Ah, Ah, kWh, kWh | cumulative charge, discharge, energy charged, energy discharged |
| 0105 | 6 to 12 | 1 signed each | 1 | C | pack temperatures 6 to 12 |
| 0105 | 13 | 2 | 0.01 | kW | available charge power |
| 0105 | 15 | 2 | 0.01 | kW | available discharge power |
| 0105 | 17 | 1 | 0.02 | V | cell deviation |
| 0105 | 22 | 2 | 0.1 | % | soh |
| 0105 | 28 | 1 | 0.5 | % | soc_display |
| 0102, 0103, 0104, 010A, 010B, 010C | 1 to 32 | 1 each | 0.02 | V | cell voltages, 32 per page, 192 cells |
| B002 on 7C6 | 3 | 3 | 1 | km | odometer |

## VW Group BMS (ECU 8C, 7E5 answers 7ED), service 22

Evidence: OVMS vehicle_vweup, MIT, e-Up family. MEB is not confirmed. A second source was not found, so the profile marks every signal `confirmed = false`.

| DID | Byte | Length | Decode | Unit | Our name |
|---|---|---|---|---|---|
| 1E3B | 0 | 2 | raw / 4 | V | pack_voltage |
| 1E3D | 0 | 2 | -(raw - 2044) / 4 | A | pack_current |
| 028C | 0 | 1 | raw / 2.5 | % | soc_bms |
| 1E33 | 0 | 2 | raw / 4096 | V | cell_max |
| 1E34 | 0 | 2 | raw / 4096 | V | cell_min |
| 2A0B | 0 | 2 signed | raw / 64 | C | pack temperature |
| 74CB | 0 | 2 | raw / 100 | Ah | capacity |
| 02BD | 1 | 3 | raw | km | odometer |
| 1E32 | 8 and 12 | 4 signed each | raw x 0.0001165084 | kWh | energy charged, energy discharged (discharge is stored negative) |
| 1E40 and up | 0 | 2 | raw / 4096 | V | cell voltages, one DID per cell |
