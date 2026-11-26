# NHTSA vPIC WMI table

Sample: `data/samples/nhtsa_vpic_wmi.csv` (20 rows, one `source` column per row).

## Fetch

```bash
curl -s "https://vpic.nhtsa.dot.gov/api/vehicles/GetWMIsForManufacturer/toyota?format=json"
```

Replace `toyota` with a maker name. The reply has a `Results` list with `WMI`, `Name`, `Country`, `VehicleType` and `DateAvailableToPublic`. Standalone database downloads are linked from https://vpic.nhtsa.dot.gov/downloads/ (formats not read yet).

## Licence

No licence file. The FAQ at https://vpic.nhtsa.dot.gov/api/home/index/faq says no licence or registration is needed and the API is free public Open Data from a government agency. Keep a copy of that FAQ text in the release notes when we ship the table.

## Watch for

- Rows exist only for makers who registered through the 565 process, so some brands or countries are missing.
- A maker name search is fuzzy: the `ford` query returned a motorcycle maker in England as well.
- The first seen WMI list is not a full VIN decoder. Do not claim model or engine from it.
- Asked politely: run batch jobs at night US Eastern time and keep requests low.
- Commas in maker names were removed in the sample, check this when generating the real file.
