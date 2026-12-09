# CATS siting and first-save checks

## Five lowest-cost sites for a 100 MW load

The CATS baseline costs $752,160.51396/h. Across all 8,870 buses, the baseline population standard deviation of LMPs is $1.61970418335/MWh. The 110% ceiling is $1.78167460169/MWh. Each row below serves all the original demand and the additional 100 MW. The coordinates come from the CATS network. The county assignment uses the [2024 US Census 1:500,000 county boundaries](https://www2.census.gov/geo/tiger/GENZ2024/kml/cb_2024_us_county_500k.zip).

| Rank | CATS bus | County | Latitude, longitude | Generation cost ($/h) | LMP standard deviation ($/MWh) |
| ---: | ---: | --- | --- | ---: | ---: |
| 1 | 2117 | Contra Costa | 38.048589, -122.221699 | 753,868.93202 | 1.603278213 |
| 2 | 1589 | Contra Costa | 38.030218, -121.874045 | 753,869.65055 | 1.604098924 |
| 3 | 3805 | Solano | 38.295626, -121.807364 | 753,871.71707 | 1.597625861 |
| 4 | 1904 | Solano | 38.276476, -121.796785 | 753,871.71717 | 1.597625995 |
| 5 | 8426 | Solano | 38.243644, -121.854097 | 753,872.12849 | 1.597683764 |

Chromium ran the branch's production build with the published CATS inputs. It called `compare_scenarios` through native WebMCP, paged the ranking, and confirmed the live case revision stayed unchanged. All 1,166 geographic candidates had coordinates. A separate Rust program solved the same scenarios. For the five lowest-cost sites, both calculations returned identical generation costs, and the LMP standard deviations agreed within $0.000000000000015/MWh. See the [browser results and coverage](browser.json).

To repeat the browser run, build the web app and save copies of the published `/api/cases` catalog and `/api/cases/cats/{case,network,solution,snapshot}` responses. For example, the prefix `/tmp/cats` expects `/tmp/cats-catalog.json`, `/tmp/cats-case.json`, `/tmp/cats-network.json`, `/tmp/cats-solution.json`, and `/tmp/cats-snapshot.json`.

```sh
node apps/web/scripts/verify-cats-comparison.mjs /tmp/cats /tmp/browser.json
```

## Independent full-network price calculation

The Rust program added 100 MW at each of the 1,166 candidate buses in turn. Each calculation started from the original CATS case and used the same series-susceptance DC OPF model as the browser. The program read every bus LMP and calculated the mean, then the population standard deviation. It requires 8,870 distinct bus prices, full service, and optimal solver status. Of the 583 optimal trials, 554 met the price-dispersion limit. The solver reported primal infeasibility at 574 buses and stopped without convergence at nine. The third and fourth eligible costs differ by approximately $0.00010/h. Full-precision costs, counts, and input digests are in [native.json](native.json).

From the repository root, supply the CATS source bus CSV and a PowerIO JSON case. The measured input was the original `base_input` artifact from the saved CATS Study. For a fresh source conversion, use `powerio serialize data/CATS/CaliforniaTestSystem.m -o /tmp/cats.pio.json`. The geographic check supports disconnected county polygons, holes, and points on the boundary.

```sh
python3 validation/evidence/studies/cats-siting/sites.py data/CATS/CATS_buses.csv apps/web/src/lib/studies/bay-area.json > /tmp/cats-sites.json
cargo run --locked -p tellegen --features sensitivity --profile release-py --example cats_siting_oracle -- /tmp/cats.pio.json /tmp/cats-sites.json > /tmp/cats-native.ndjson
```

## Results for the nine sites where the solver did not converge

For the nine sites where the first solve did not converge, we solved the same DC model using constraint generation. Seven supplied the full 100 MW addition, with costs from $753,875.47/h to $753,875.64/h and price dispersion inside the limit. Two returned primal-infeasibility certificates from Clarabel on a relaxation of the full program. Across both checks, 590 candidates yielded solutions, 561 satisfied the price-dispersion limit, and 576 were infeasible. The seven additional solutions all cost more than the fifth-ranked site. The input digest, solver errors, full-precision metrics and final constraint checks are recorded in [nine-site-solver-results.json](nine-site-solver-results.json).

The solver starts with all angle and generator bounds. It adds violated or nearly binding thermal limits and solves again, checking every thermal rating after each solve. The solver accepts a final point only when no enforceable thermal limit exceeds its tolerance and every omitted line has loading strictly below 0.999999. A minimizer of the relaxation satisfying every original constraint also minimizes the full convex program. An infeasible relaxation rules out a solution of the full program. The seven accepted trials each had a final maximum loading below 1.0 and all 8,870 nodal prices.

```sh
jq '.candidate_ids' validation/evidence/studies/cats-siting/nine-site-solver-results.json > /tmp/cats-retry.json
cargo run --locked -p tellegen --features sensitivity --profile release-py --example cats_siting_oracle -- /tmp/cats.pio.json /tmp/cats-retry.json --verify-lazy 0.98
echo '[3894]' > /tmp/cats-last.json
cargo run --locked -p tellegen --features sensitivity --profile release-py --example cats_siting_oracle -- /tmp/cats.pio.json /tmp/cats-last.json --verify-lazy 0.90
```

## Saving the captured starting case

These cold Chromium runs used the same case input, starting operating point, canonical solution, display results and geographic paths. The clock starts after the browser loads these inputs and ends at the IndexedDB transaction. It excludes the earlier network solve, map capture, and downloading the modules used to start the application. Each run used a fresh browser and origin. The worker time includes parsing and engine validation. The browser peak samples the sum of Chromium process RSS approximately every 100 ms. Timings and resident memory depend on the host.

| Measurement | Original (83718c4e) | Changed |
| --- | ---: | ---: |
| Worker time | 5,096.6 ms | 2,388.8 ms |
| Worker, transfer and JS validation | 5,475.2 ms | 2,618.2 ms |
| IndexedDB transaction | 36.7 ms (failed) | 138.3 ms |
| Save attempt | 5,511.9 ms | 2,756.5 ms |
| Sampled peak Chromium RSS | 2,009,694,208 bytes | 1,797,570,560 bytes |
| JS window heap at endpoint | 852,548,336 bytes | 490,102,013 bytes |
| Logical artifact bytes persisted | 0 | 167,547,241 |
| JSON input schema size for `create_study` | 34,640 bytes | 7,547 bytes |
| JSON input schemas for all nine Study tools | 45,725 bytes | 18,632 bytes |
| Registered tool definitions for a live DC case, with planning available | 26 | 31 |
| All input and output schemas in those definitions (uncompressed JSON) | 95,006 bytes | 62,049 bytes |
| All serialized definitions, including descriptions and annotations | 104,769 bytes | 73,412 bytes |

The last three rows use the same host capabilities and compare the descriptors passed to browser registration. Their totals include the file, Study and planning tools. The browser evidence records which schema members Chromium itself exposes through `getTools()`.

Chromium rejected the original IndexedDB value at 167,548,917 bytes against a per-record limit of 133,169,152 bytes. The request exposed this error while the transaction's error was still null. The separate 512 MiB Study artifact limit applies to the combined portable Study payload. The trace establishes the Chromium write failure. The earlier truncated JSON response has no captured request trace.

A second pair of cold runs reproduced the same oversized record with the original build and saved the case in 2.768 seconds with the final build. After the successful transaction, Chromium estimated 24,854,528 bytes in use on the origin for 167,547,241 logical artifact bytes. The captured request error, timings, entry counts, heap and sampled peak RSS are in [save-measurements.json](save-measurements.json).

Run the harness against each compiled engine distribution to measure the same capture. The input may be a portable CATS Study bundle or a captured `CreateStudy` request. The script serves the inputs on loopback and opens a temporary Playwright Chromium profile. Memory sampling uses the Unix `ps` command.

```sh
node validation/evidence/studies/cats-siting/bench-save.mjs /path/to/cats-study.json packages/engine/dist
```
