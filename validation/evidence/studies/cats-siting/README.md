# CATS siting and first-save checks

## Five lowest-cost sites for a 100 MW load

The CATS baseline costs $752,160.51396/h. Across all 8,870 buses, the baseline population standard deviation of LMPs is $1.61970418335/MWh. The 110% ceiling is $1.78167460169/MWh. Each row below serves all the original demand and the additional 100 MW. The coordinates come from the CATS network. The county assignment uses the [2024 US Census 1:500,000 county boundaries](https://www2.census.gov/geo/tiger/GENZ2024/kml/cb_2024_us_county_500k.zip).

| Model cost rank | CATS bus | County | Latitude, longitude | Browser generation cost ($/h) | LMP standard deviation ($/MWh) |
| ---: | ---: | --- | --- | ---: | ---: |
| 1 | 2117 | Contra Costa | 38.048589, -122.221699 | 753,868.93202 | 1.603278213 |
| 2 | 1589 | Contra Costa | 38.030218, -121.874045 | 753,869.65055 | 1.604098924 |
| 3 (tie) | 3805 | Solano | 38.295626, -121.807364 | 753,871.71707 | 1.597625861 |
| 3 (tie) | 1904 | Solano | 38.276476, -121.796785 | 753,871.71717 | 1.597625995 |
| 5 | 8426 | Solano | 38.243644, -121.854097 | 753,872.12849 | 1.597683764 |

Buses 1904 and 3805 have identical optimal costs in this DC model. Bus 1904 has no existing load and one generator operating between 0 and 1.6 MW. Its only connection is a 118 MW line to 3805. Moving the added load between these buses changes only this line's flow and the leaf bus angle for any fixed dispatch. Both placements keep the flow magnitude at or below 100 MW and the angle difference below 0.66°, within the 60° angle limit. The browser's two computed costs differ by $0.000097/h.

Chromium ran the branch's production build with the CATS inputs served by tellegen.dev. It called `compare_scenarios` through native WebMCP and read all 1,166 rows. The sorted bus IDs matched an independent selection from the source coordinates and county polygons. All candidates had coordinates. The browser also checked that the live revision, edits and solution stayed unchanged, saved the five qualifying sites shown above, and reopened them in rank order after a page reload. A separate Rust program solved the same scenarios. For the five lowest-cost sites, both calculations returned identical generation costs, and the LMP standard deviations agreed within $0.000000000000015/MWh. [Browser results and coverage](browser.json).

To repeat the browser run, build the web app and save the `/api/cases` catalog and `/api/cases/cats/{case,network,solution,snapshot}` responses from tellegen.dev. For example, the prefix `/tmp/cats` expects `/tmp/cats-catalog.json`, `/tmp/cats-case.json`, `/tmp/cats-network.json`, `/tmp/cats-solution.json`, and `/tmp/cats-snapshot.json`.

```sh
node apps/web/scripts/verify-cats-comparison.mjs /tmp/cats /tmp/browser.json
```

## Independent full-network price calculation

The native program added 100 MW at each of the 1,166 candidate buses. It checked full service and independently calculated the population standard deviation in two passes over all 8,870 distinct bus LMPs. Clarabel returned 468 full-accuracy (`Solved`) and 115 reduced-accuracy (`AlmostSolved`) results under the browser’s default solver settings. Of those, 440 and 114 respectively passed the price-dispersion limit. The other 583 runs yielded 574 primal-infeasibility reports and nine convergence failures. Bus 2117 reached reduced accuracy in the browser-compatible run. Its full-accuracy retry gave $753,868.92099/h with a $0.00000363/h absolute primal–dual gap. The table retains the original browser values. [Native results and input digests](native.json).

From the repository root, supply the CATS source bus CSV and a PowerIO JSON case. The measured input was the original `base_input` artifact from the saved CATS Study. For a fresh source conversion, use `powerio serialize data/CATS/CaliforniaTestSystem.m -o /tmp/cats.pio.json`. The geographic check supports disconnected county polygons, holes, and points on the boundary.

```sh
python3 validation/evidence/studies/cats-siting/sites.py data/CATS/CATS_buses.csv apps/web/src/lib/studies/bay-area.json > /tmp/cats-sites.json
cargo run --locked -p tellegen --features sensitivity --profile release-py --example cats_siting_oracle -- /tmp/cats.pio.json /tmp/cats-sites.json > /tmp/cats-native.ndjson
```

## Full-accuracy checks across all candidates

Every reduced-accuracy result and convergence failure was retried. Across the 1,166 sites, 590 returned `Solved`, all with 8,870 finite prices. Of those, 561 met the price limit. The remaining 576 sites returned `PrimalInfeasible`. Seven of the nine original convergence failures ultimately supplied the requested load, and two gave infeasible relaxations. [Original nine-site retries](nine-site-solver-results.json).

The seven initial nonwinning dual cost estimates at or below the fifth site's generation cost all cleared it at full accuracy. Across all 585 feasible competitors outside the top five, the smallest final dual objective estimate was $753,873.03607/h, at bus 4414. This exceeds the fifth site's primal cost of $753,872.12849/h by $0.90758/h. Both objectives are numerical solver estimates. The five-site selection holds at the reported solver tolerances. [Full-accuracy results and retry settings](precision-checks.json).

Constraint generation kept all angle and generator bounds. Each round added violated or nearly binding thermal limits. Every accepted final dispatch satisfied all enforceable thermal limits to the solver's tolerance, and every omitted line had loading strictly below 0.999999. A feasible optimum of this relaxation attains the full convex program's optimum. An infeasible relaxation certifies infeasibility of the full program to the solver's tolerance. For buses 3042 and 3089, solving the full model with the source bus rows reversed changed the numerical ordering while preserving the original equations and equipment IDs.

To reproduce the precision checks after the ordinary run above, build the same native oracle, then apply the recorded settings to each group of candidates.

```sh
oracle=target/release-py/examples/cats_siting_oracle
checks=validation/evidence/studies/cats-siting/precision-checks.json
for threshold in $(jq -r '.constraint_generation_retries_by_near_binding | keys[]' "$checks"); do
  jq --arg t "$threshold" '.constraint_generation_retries_by_near_binding[$t]' "$checks" > /tmp/cats-retry.json
  "$oracle" /tmp/cats.pio.json /tmp/cats-retry.json --verify-lazy "$threshold" > "/tmp/cats-$threshold.ndjson"
done
jq '.value.data.buses |= reverse' /tmp/cats.pio.json > /tmp/cats-reordered.json
jq '.full_model_retries_with_source_bus_rows_reversed' "$checks" > /tmp/cats-retry.json
"$oracle" /tmp/cats-reordered.json /tmp/cats-retry.json > /tmp/cats-reordered.ndjson
python3 validation/evidence/studies/cats-siting/verify-precision.py /tmp/cats.pio.json /tmp
```

## Saving the captured starting case

These cold Chromium runs used the same case input, starting operating point, canonical solution, display results and geographic paths. The clock starts after the browser loads these inputs and ends at the IndexedDB transaction. The benchmark starts after the application has calculated the operating point, captured the map, and loaded its modules. Each run used a fresh browser and origin. The worker time includes parsing and engine validation. The browser peak samples the sum of Chromium process RSS approximately every 100 ms. Timings and resident memory depend on the host.

| Measurement | Original (83718c4e) | Changed |
| --- | ---: | ---: |
| Worker time | 4,966.3 ms | 2,256.0 ms |
| Worker, transfer and JS validation | 5,324.6 ms | 2,464.1 ms |
| IndexedDB transaction | 31.5 ms (failed) | 122.1 ms |
| Save attempt | 5,356.1 ms | 2,586.2 ms |
| Sampled peak Chromium RSS | 2,462,105,600 bytes | 1,807,613,952 bytes |
| JS window heap at endpoint | 1,032,980,019 bytes | 490,217,322 bytes |
| Logical artifact bytes persisted | 0 | 167,547,241 |
| JSON input schema size for `create_study` | 34,640 bytes | 7,547 bytes |
| JSON input schemas for all nine Study tools | 45,725 bytes | 18,632 bytes |
| Registered tool definitions for a live DC case, with planning available | 26 | 31 |
| All input and output schemas in those definitions (uncompressed JSON) | 95,006 bytes | 62,202 bytes |
| All serialized definitions, including descriptions and annotations | 104,769 bytes | 73,690 bytes |

The last three rows use the same host capabilities and compare the descriptors passed to browser registration. Their totals include the file, Study and planning tools. The browser evidence records which schema members Chromium itself exposes through `getTools()`.

Chromium rejected the original IndexedDB value at 167,548,917 bytes against a per-record limit of 133,169,152 bytes. The request exposed this error while the transaction's error was still null. The separate 512 MiB Study artifact limit applies to the combined portable Study payload. The trace establishes the Chromium write failure. The earlier truncated JSON response has no captured request trace.

An earlier cold run also hit the original record limit and completed the revised save in 2.768 seconds. After the successful transaction, Chromium estimated 24,854,528 bytes in use on the origin for 167,547,241 logical artifact bytes. The captured request error, timings, entry counts, heap and sampled peak RSS are in [save-measurements.json](save-measurements.json).

Run the harness against each compiled engine distribution to measure the same capture. The input may be a portable CATS Study bundle or a captured `CreateStudy` request. The script serves the inputs on loopback and opens a temporary Playwright Chromium profile. Memory sampling uses the Unix `ps` command.

```sh
node validation/evidence/studies/cats-siting/bench-save.mjs /path/to/cats-study.json packages/engine/dist
```
