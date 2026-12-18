# Benchmark results

These measurements describe the recorded builds and hardware. The PGLib
snapshot covers 198 case and variant combinations. Read the
[validation criteria](validation.md), [comparison procedure](validation.md#methodology)
and [reproduction results](#reproduction-of-pglib) together. The
[multiconductor power flow](#mc-pf-performance) and [RMS](#rms-validation)
measurements have their own inputs and environments.

[Reproduce the PGLib run](validation.md#reproducibility) and record
the source revision, corpus, features and toolchain with the results.

## Sources and versions

| tellegen | rustc | clarabel | faer | powerio | os/arch |
| --- | --- | --- | --- | --- | --- |
| `178da99` | 1.96.0 (ac68faa20 2026-05-25) | 0.11.1 | 0.24.4 | 0.7.1 | macos/aarch64 |

PGLib v23.07 (arXiv:1908.02788, CC BY 4.0). Command: `./target/release/pglib-bench --out target/pglib-bench-20260720 --book`.

## Coverage summary

198 (case, variant) rows.

| status | count |
| --- | --- |
| caveat | 50 |
| failed | 2 |
| skipped | 3 |
| solved | 143 |

## Reproduction of PGLib

Corpus roll-up of the per-case marks in the table below. "Reproduced" is an objective match (DC within 1%) or, for the SOCWR relaxation, a valid lower bound whose gap matches the published SOC gap. "Consistent" is an acceptable non-exact agreement: a DC the baseline also reports infeasible, or a SOCWR lower bound with a looser gap. "Mismatch" is a differing objective or a lower-bound violation.

| formulation | reproduced | consistent | mismatch | with baseline |
| --- | ---: | ---: | ---: | ---: |
| DC OPF | 148 | 45 | 0 | 193 |
| SOCWR (lower bound) | 183 | 6 | 0 | 189 |


## OPF correctness vs PGLib BASELINE

Tellegen's objective against the published value, per formulation: the DC OPF (constant cost included) vs the published DC, and the SOCWR relaxation (a lower bound on AC) vs the published AC. `Δgap` is Tellegen's SOC gap minus the published SOC gap. The two **reproduces** columns are DC then SOC: ✓ matches the published objective (DC within 1%), `inf✓` infeasible consistent with the published `inf.`, ✓lb a valid lower bound whose gap matches the published SOC, lb a valid bound with a looser gap, ✗ a mismatch (a converged but differing objective), — no baseline.

| case | var | buses | DC objective | PGLib DC | SOCWR objective | PGLib AC | Δgap | reproduces DC | reproduces SOC |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | :---: | :---: |
| case3_lmbd | api | 3 | 10444.4 | 10444.0 | 10194.9 | 11242.0 | -0.01 | ✓ | ✓lb |
| case3_lmbd | sad | 3 | 5856.0 | 5856.0 | 5736.2 | 5959.3 | -0.01 | ✓ | ✓lb |
| case3_lmbd | typ | 3 | 5695.9 | 5695.9 | 5736.2 | 5812.6 | -0.01 | ✓ | ✓lb |
| case5_pjm | api | 5 | 78025.2 | 78025.0 | 77571.4 | 78950.0 | -0.00 | ✓ | ✓lb |
| case5_pjm | sad | 5 | — | — | 25164.9 | 26109.0 | -0.00 | inf✓ | ✓lb |
| case5_pjm | typ | 5 | 17479.9 | 17480.0 | 14999.7 | 17552.0 | -0.01 | ✓ | ✓lb |
| case14_ieee | api | 14 | 4797.6 | 4797.6 | 5691.8 | 5999.4 | -0.00 | ✓ | ✓lb |
| case14_ieee | sad | 14 | — | — | 2179.2 | 2776.8 | -0.01 | inf✓ | ✓lb |
| case14_ieee | typ | 14 | 2051.5 | 2051.5 | 2175.7 | 2178.1 | -0.00 | ✓ | ✓lb |
| case24_ieee_rts | api | 24 | 148845.5 | 148850.0 | 149168.3 | 161220.0 | -0.00 | ✓ | ✓lb |
| case24_ieee_rts | sad | 24 | 78122.5 | 78122.0 | 69578.9 | 76918.0 | -0.01 | ✓ | ✓lb |
| case24_ieee_rts | typ | 24 | 61001.2 | 61001.0 | 63344.6 | 63352.0 | -0.01 | ✓ | ✓lb |
| case30_as | api | 30 | 3092.1 | 3092.1 | 2767.8 | 4996.2 | -0.01 | ✓ | ✓lb |
| case30_as | sad | 30 | — | — | 825.9 | 897.4 | 0.08 | inf✓ | ✓lb |
| case30_as | typ | 30 | 767.6 | 767.6 | 802.7 | 803.1 | -0.00 | ✓ | ✓lb |
| case30_ieee | api | 30 | 16145.1 | 16145.0 | 17057.8 | 18037.0 | -0.00 | ✓ | ✓lb |
| case30_ieee | sad | 30 | — | — | 7412.6 | 8208.5 | -0.00 | inf✓ | ✓lb |
| case30_ieee | typ | 30 | 7472.8 | 7472.8 | 6662.2 | 8208.5 | -0.00 | ✓ | ✓lb |
| case39_epri | api | 39 | 252754.6 | 252750.0 | 253130.4 | 256770.0 | -0.00 | ✓ | ✓lb |
| case39_epri | sad | 39 | 150669.9 | 150670.0 | 147360.5 | 148340.0 | -0.01 | ✓ | ✓lb |
| case39_epri | typ | 39 | 136889.7 | 136890.0 | 137654.1 | 138420.0 | -0.01 | ✓ | ✓lb |
| case57_ieee | api | 57 | 34081.1 | 34081.0 | 33271.6 | 36242.0 | -0.00 | ✓ | ✓lb |
| case57_ieee | sad | 57 | — | — | 38391.4 | 38663.0 | -0.01 | inf✓ | ✓lb |
| case57_ieee | typ | 57 | 34773.0 | 34773.0 | 37529.7 | 37589.0 | -0.00 | ✓ | ✓lb |
| case60_c | api | 60 | 176378.6 | 176380.0 | 181189.2 | 185000.0 | -0.01 | ✓ | ✓lb |
| case60_c | sad | 60 | — | — | 108485.3 | 113500.0 | 0.05 | inf✓ | ✓lb |
| case60_c | typ | 60 | 90700.1 | 90700.0 | 92637.0 | 92694.0 | -0.01 | ✓ | ✓lb |
| case73_ieee_rts | api | 73 | 472183.2 | 472180.0 | 488422.7 | 509850.0 | -0.01 | ✓ | ✓lb |
| case73_ieee_rts | sad | 73 | 232679.1 | 232680.0 | 212280.3 | 227600.0 | 0.00 | ✓ | ✓lb |
| case73_ieee_rts | typ | 73 | 183003.7 | 183000.0 | 189706.1 | 189760.0 | -0.01 | ✓ | ✓lb |
| case89_pegase | api | 89 | 118452.5 | 118630.0 | 113367.9 | 129570.0 | -0.01 | ✓ | ✓lb |
| case89_pegase | sad | 89 | — | — | 106491.2 | 107290.0 | 0.01 | inf✓ | ✓lb |
| case89_pegase | typ | 89 | 104919.0 | 105040.0 | 106480.8 | 107290.0 | 0.00 | ✓ | ✓lb |
| case118_ieee | api | 118 | 231291.9 | 231290.0 | 184303.2 | 249610.0 | -0.01 | ✓ | ✓lb |
| case118_ieee | sad | 118 | — | — | 96535.5 | 105160.0 | 0.03 | inf✓ | ✓lb |
| case118_ieee | typ | 118 | 93100.7 | 93101.0 | 96334.7 | 97214.0 | -0.01 | ✓ | ✓lb |
| case162_ieee_dtc | api | 162 | 111570.9 | 111570.0 | 115655.9 | 120880.0 | -0.01 | ✓ | ✓lb |
| case162_ieee_dtc | sad | 162 | 106287.8 | 106290.0 | 101655.6 | 108690.0 | -0.01 | ✓ | ✓lb |
| case162_ieee_dtc | typ | 162 | 101462.3 | 101460.0 | 101654.9 | 108080.0 | -0.01 | ✓ | ✓lb |
| case179_goc | api | 179 | 1813209.8 | 1813200.0 | 1727618.5 | 1883400.0 | 0.01 | ✓ | ✓lb |
| case179_goc | sad | 179 | — | — | 754005.8 | 762530.0 | -0.00 | inf✓ | ✓lb |
| case179_goc | typ | 179 | 751881.6 | 751880.0 | 753089.1 | 754270.0 | -0.00 | ✓ | ✓lb |
| case197_snem | api | 197 | 15689.7 | 15690.0 | 16203.0 | 16363.0 | -0.00 | ✓ | ✓lb |
| case197_snem | sad | 197 | — | — | 1.5 | 1.5 | 0.03 | inf✓ | ✓lb |
| case197_snem | typ | 197 | 1.5 | 1.5 | 1.5 | 1.5 | 0.02 | ✓ | ✓lb |
| case200_activ | api | 200 | 40129.8 | 40130.0 | 40692.9 | 40700.0 | -0.00 | ✓ | ✓lb |
| case200_activ | sad | 200 | — | — | 27556.6 | 27558.0 | -0.01 | inf✓ | ✓lb |
| case200_activ | typ | 200 | 27479.6 | 27480.0 | 27556.6 | 27558.0 | -0.01 | ✓ | ✓lb |
| case240_pserc | api | 240 | 4624856.0 | 4624800.0 | 4636792.9 | 4692200.0 | 0.00 | ✓ | ✓lb |
| case240_pserc | sad | 240 | — | — | 3237213.7 | 3405400.0 | 0.01 | inf✓ | ✓lb |
| case240_pserc | typ | 240 | 3271442.2 | 3271400.0 | 3237193.6 | 3329700.0 | -0.00 | ✓ | ✓lb |
| case300_ieee | api | 300 | 659786.2 | 659840.0 | 679566.9 | 686040.0 | -0.01 | ✓ | ✓lb |
| case300_ieee | sad | 300 | 527243.9 | 527290.0 | 550597.4 | 565700.0 | 0.06 | ✓ | ✓lb |
| case300_ieee | typ | 300 | 517802.2 | 517850.0 | 550393.8 | 565220.0 | -0.01 | ✓ | ✓lb |
| case500_goc | api | 500 | 646871.6 | 646870.0 | 663185.9 | 688290.0 | -0.00 | ✓ | ✓lb |
| case500_goc | sad | 500 | — | — | 454907.9 | 487400.0 | -0.00 | inf✓ | ✓lb |
| case500_goc | typ | 500 | 440548.6 | 440550.0 | 453838.5 | 454950.0 | -0.01 | ✓ | ✓lb |
| case588_sdet | api | 588 | 392953.8 | 392950.0 | 387619.1 | 398760.0 | -0.01 | ✓ | ✓lb |
| case588_sdet | sad | 588 | — | — | 307081.1 | 329360.0 | 0.09 | inf✓ | ✓lb |
| case588_sdet | typ | 588 | 310125.6 | 310130.0 | 306447.9 | 313140.0 | -0.00 | ✓ | ✓lb |
| case793_goc | api | 793 | 372180.2 | 372180.0 | 321148.8 | 379800.0 | -0.01 | ✓ | ✓lb |
| case793_goc | sad | 793 | — | — | 263030.4 | 285800.0 | -0.00 | inf✓ | ✓lb |
| case793_goc | typ | 793 | 258308.0 | 258310.0 | 256757.9 | 260200.0 | -0.01 | ✓ | ✓lb |
| case1354_pegase | api | 1354 | 1558525.9 | 1558500.0 | 1578360.1 | 1608200.0 | 0.01 | ✓ | ✓lb |
| case1354_pegase | sad | 1354 | — | — | 1236022.1 | 1258800.0 | 0.24 | inf✓ | ✓lb |
| case1354_pegase | typ | 1354 | 1218182.9 | 1218200.0 | 1235968.2 | 1258800.0 | 0.24 | ✓ | ✓lb |
| case1803_snem | api | 1803 | 62064.2 | 61723.0 | 46102.3 | 80240.0 | 1.70 | ✓ | lb |
| case1803_snem | sad | 1803 | — | — | 91290.5 | 106340.0 | 0.16 | inf✓ | ✓lb |
| case1803_snem | typ | 1803 | 87706.8 | 87696.0 | 90240.4 | 98335.0 | 0.20 | ✓ | ✓lb |
| case1888_rte | api | 1888 | 1961569.9 | 1961600.0 | 2013300.1 | 2019700.0 | -0.00 | ✓ | ✓lb |
| case1888_rte | sad | 1888 | 1353179.3 | 1353200.0 | 1373847.5 | 1413900.0 | 0.01 | ✓ | ✓lb |
| case1888_rte | typ | 1888 | 1352872.6 | 1352900.0 | 1373847.4 | 1402500.0 | -0.01 | ✓ | ✓lb |
| case1951_rte | api | 1951 | 2411505.2 | 2411500.0 | 2478404.2 | 2490300.0 | -0.00 | ✓ | ✓lb |
| case1951_rte | sad | 1951 | — | — | 2082719.5 | 2092400.0 | 0.00 | inf✓ | ✓lb |
| case1951_rte | typ | 1951 | 2031629.3 | 2031600.0 | 2082711.6 | 2085600.0 | -0.00 | ✓ | ✓lb |
| case2000_goc | api | 2000 | 1409993.7 | 1410000.0 | 1441231.6 | 1483900.0 | 0.01 | ✓ | ✓lb |
| case2000_goc | sad | 2000 | — | — | 977751.3 | 992880.0 | 0.00 | inf✓ | ✓lb |
| case2000_goc | typ | 2000 | 943042.6 | 943040.0 | 970446.9 | 973430.0 | -0.00 | ✓ | ✓lb |
| case2312_goc | api | 2312 | 615216.3 | 615220.0 | 546946.8 | 663440.0 | 0.03 | ✓ | ✓lb |
| case2312_goc | sad | 2312 | — | — | 444178.0 | 462350.0 | 0.00 | inf✓ | ✓lb |
| case2312_goc | typ | 2312 | 440328.5 | 440330.0 | 432953.7 | 441330.0 | -0.00 | ✓ | ✓lb |
| case2383wp_k | api | 2383 | 279125.8 | 279130.0 | 279125.8 | 279130.0 | -0.01 | ✓ | ✓lb |
| case2383wp_k | sad | 2383 | — | — | 1856608.1 | 1911200.0 | -0.00 | inf✓ | ✓lb |
| case2383wp_k | typ | 2383 | 1804090.4 | 1804100.0 | 1848908.7 | 1868200.0 | -0.01 | ✓ | ✓lb |
| case2736sp_k | api | 2736 | 977821.5 | 977820.0 | 939178.2 | 1017800.0 | -0.01 | ✓ | ✓lb |
| case2736sp_k | sad | 2736 | — | — | 1305707.8 | 1326600.0 | -0.01 | inf✓ | ✓lb |
| case2736sp_k | typ | 2736 | 1276033.7 | 1276000.0 | 1303994.5 | 1308000.0 | -0.00 | ✓ | ✓lb |
| case2737sop_k | api | 2737 | 755318.3 | 755320.0 | 733986.1 | 788310.0 | -0.01 | ✓ | ✓lb |
| case2737sop_k | sad | 2737 | — | — | 776126.6 | 790950.0 | -0.01 | inf✓ | ✓lb |
| case2737sop_k | typ | 2737 | 764009.8 | 764010.0 | 775689.9 | 777730.0 | -0.01 | ✓ | ✓lb |
| case2742_goc | api | 2742 | 505399.5 | 505400.0 | 471741.7 | 609960.0 | -0.01 | ✓ | ✓lb |
| case2742_goc | sad | 2742 | 259696.6 | 259700.0 | 271971.8 | 275710.0 | -0.00 | ✓ | ✓lb |
| case2742_goc | typ | 2742 | 259696.6 | 259700.0 | 271999.6 | 275710.0 | -0.00 | ✓ | ✓lb |
| case2746wop_k | api | 2746 | 531726.6 | 531550.0 | 511658.6 | 550480.0 | -0.01 | ✓ | ✓lb |
| case2746wop_k | sad | 2746 | — | — | 1205170.1 | 1233700.0 | -0.01 | inf✓ | ✓lb |
| case2746wop_k | typ | 2746 | 1178363.8 | 1178200.0 | 1203861.3 | 1208300.0 | -0.00 | ✓ | ✓lb |
| case2746wp_k | api | 2746 | 581827.9 | 581830.0 | 581825.1 | 581830.0 | -0.01 | ✓ | ✓lb |
| case2746wp_k | sad | 2746 | — | — | 1630588.4 | 1666900.0 | -0.01 | inf✓ | ✓lb |
| case2746wp_k | typ | 2746 | 1581425.1 | 1581400.0 | 1626493.5 | 1631700.0 | -0.01 | ✓ | ✓lb |
| case2848_rte | api | 2848 | 1488985.3 | 1489000.0 | 1527378.9 | 1531100.0 | -0.01 | ✓ | ✓lb |
| case2848_rte | sad | 2848 | — | — | 1285682.1 | 1289000.0 | 0.01 | inf✓ | ✓lb |
| case2848_rte | typ | 2848 | 1267732.3 | 1267700.0 | 1285034.3 | 1286600.0 | -0.01 | ✓ | ✓lb |
| case2853_sdet | api | 2853 | 2456065.6 | 2456100.0 | 2420923.4 | 2484300.0 | 0.01 | ✓ | ✓lb |
| case2853_sdet | sad | 2853 | — | — | 2033761.7 | 2069200.0 | 0.01 | inf✓ | ✓lb |
| case2853_sdet | typ | 2853 | 2036958.3 | 2037000.0 | 2033582.3 | 2052400.0 | 0.01 | ✓ | ✓lb |
| case2868_rte | api | 2868 | 2277460.8 | 2277500.0 | 2334871.0 | 2343900.0 | 0.01 | ✓ | ✓lb |
| case2868_rte | sad | 2868 | — | — | 2009425.4 | 2021300.0 | -0.00 | inf✓ | ✓lb |
| case2868_rte | typ | 2868 | 1966685.0 | 1966700.0 | 2007570.8 | 2009600.0 | 0.00 | ✓ | ✓lb |
| case2869_pegase | api | 2869 | 2966298.3 | 2966600.0 | 3026118.5 | 3063000.0 | 0.02 | ✓ | ✓lb |
| case2869_pegase | sad | 2869 | — | — | 2438499.1 | 2468700.0 | 0.10 | inf✓ | ✓lb |
| case2869_pegase | typ | 2869 | 2386115.8 | 2386400.0 | 2435400.7 | 2462800.0 | 0.10 | ✓ | ✓lb |
| case3012wp_k | api | 3012 | 851750.5 | 851750.0 | 728874.0 | 914590.0 | -0.00 | ✓ | ✓lb |
| case3012wp_k | sad | 3012 | — | — | 2578747.0 | 2619500.0 | -0.00 | inf✓ | ✓lb |
| case3012wp_k | typ | 3012 | 2509001.5 | 2509000.0 | 2574297.7 | 2600800.0 | -0.01 | ✓ | ✓lb |
| case3022_goc | api | 3022 | 666194.7 | 666190.0 | 594789.6 | 687360.0 | 0.02 | ✓ | ✓lb |
| case3022_goc | sad | 3022 | 599221.5 | 599220.0 | 584763.7 | 601430.0 | 0.00 | ✓ | ✓lb |
| case3022_goc | typ | 3022 | 599221.5 | 599220.0 | 584742.8 | 601380.0 | -0.00 | ✓ | ✓lb |
| case3120sp_k | api | 3120 | 1326454.4 | 1326500.0 | 1178608.6 | 1403500.0 | -0.01 | ✓ | ✓lb |
| case3120sp_k | sad | 3120 | — | — | 2141758.0 | 2174900.0 | 0.00 | inf✓ | ✓lb |
| case3120sp_k | typ | 3120 | 2087974.9 | 2088000.0 | 2135975.3 | 2148000.0 | -0.00 | ✓ | ✓lb |
| case3375wp_k | api | 3374 | 6272121.1 | 6272100.0 | 5865209.8 | 6364100.0 | -0.00 | ✓ | ✓lb |
| case3375wp_k | sad | 3374 | 7319637.3 | 7319600.0 | 7397595.4 | 7438200.0 | -0.00 | ✓ | ✓lb |
| case3375wp_k | typ | 3374 | 7317011.9 | 7317000.0 | 7397405.5 | 7438200.0 | -0.00 | ✓ | ✓lb |
| case3970_goc | api | 3970 | 1227776.4 | 1227800.0 | 1070893.9 | 1749400.0 | -0.00 | ✓ | ✓lb |
| case3970_goc | sad | 3970 | — | — | 958294.5 | 965550.0 | -0.01 | inf✓ | ✓lb |
| case3970_goc | typ | 3970 | 934219.4 | 934220.0 | 957739.2 | 960990.0 | -0.00 | ✓ | ✓lb |
| case4020_goc | api | 4020 | 1082422.1 | 1082400.0 | 1062324.8 | 1281700.0 | -0.00 | ✓ | ✓lb |
| case4020_goc | sad | 4020 | — | — | 812671.5 | 889690.0 | -0.00 | inf✓ | ✓lb |
| case4020_goc | typ | 4020 | 795061.9 | 795060.0 | 812181.5 | 822250.0 | -0.01 | ✓ | ✓lb |
| case4601_goc | api | 4601 | 796409.8 | 796410.0 | 687104.5 | 871240.0 | -0.01 | ✓ | ✓lb |
| case4601_goc | sad | 4601 | 1195553.7 | 1195500.0 | 822282.0 | 878180.0 | -0.00 | ✓ | ✓lb |
| case4601_goc | typ | 4601 | 793813.9 | 793810.0 | 821853.5 | 826240.0 | -0.01 | ✓ | ✓lb |
| case4619_goc | api | 4619 | 1010784.9 | 1010800.0 | 971704.9 | 1068800.0 | -0.01 | ✓ | ✓lb |
| case4619_goc | sad | 4619 | — | — | 474687.4 | 484350.0 | -0.01 | inf✓ | ✓lb |
| case4619_goc | typ | 4619 | 457436.6 | 457440.0 | 472392.3 | 476700.0 | -0.01 | ✓ | ✓lb |
| case4661_sdet | api | 4661 | 2670623.1 | 2670600.0 | 2623054.3 | 2731500.0 | 0.00 | ✓ | ✓lb |
| case4661_sdet | sad | 4661 | — | — | 2216647.8 | 2261000.0 | 0.00 | inf✓ | ✓lb |
| case4661_sdet | typ | 4661 | 2216303.9 | 2216300.0 | 2206725.8 | 2251300.0 | -0.01 | ✓ | ✓lb |
| case4837_goc | api | 4837 | 1209606.3 | 1209600.0 | 1200021.1 | 1291900.0 | -0.01 | ✓ | ✓lb |
| case4837_goc | sad | 4837 | — | — | 869666.7 | 877120.0 | -0.00 | inf✓ | ✓lb |
| case4837_goc | typ | 4837 | 850397.1 | 850400.0 | 868168.2 | 872260.0 | -0.00 | ✓ | ✓lb |
| case4917_goc | api | 4917 | 1703464.0 | 1703500.0 | 1434729.5 | 1717400.0 | 0.08 | ✓ | ✓lb |
| case4917_goc | sad | 4917 | 1384325.4 | 1384300.0 | 1354002.9 | 1389000.0 | -0.00 | ✓ | ✓lb |
| case4917_goc | typ | 4917 | 1383656.1 | 1383700.0 | 1353066.3 | 1387800.0 | 0.00 | ✓ | ✓lb |
| case5658_epigrids | api | 5658 | 1306345.0 | 1306300.0 | 1318822.6 | 1326800.0 | 0.00 | ✓ | ✓lb |
| case5658_epigrids | sad | 5658 | — | — | 1206615.6 | 1235800.0 | 0.00 | inf✓ | ✓lb |
| case5658_epigrids | typ | 5658 | 1195466.5 | 1195500.0 | 1205418.3 | 1207300.0 | -0.00 | ✓ | ✓lb |
| case6468_rte | api | 6468 | 2343290.4 | 2343300.0 | 2436575.4 | 2452700.0 | 0.01 | ✓ | ✓lb |
| case6468_rte | sad | 6468 | 1982819.8 | 1982800.0 | 2046409.5 | 2069700.0 | 0.01 | ✓ | ✓lb |
| case6468_rte | typ | 6468 | 1982819.8 | 1982800.0 | 2046150.9 | 2069700.0 | 0.01 | ✓ | ✓lb |
| case6470_rte | api | 6470 | 2604137.7 | 2604100.0 | 2685118.4 | 2720900.0 | 0.01 | ✓ | ✓lb |
| case6470_rte | sad | 6470 | 2139078.9 | 2139100.0 | 2198690.4 | 2241600.0 | 0.00 | ✓ | ✓lb |
| case6470_rte | typ | 6470 | 2136096.9 | 2136100.0 | 2198106.4 | 2237600.0 | 0.01 | ✓ | ✓lb |
| case6495_rte | api | 6495 | 2924495.6 | 2924500.0 | 3015652.0 | 3130400.0 | 0.01 | ✓ | ✓lb |
| case6495_rte | sad | 6495 | 2561805.3 | 2561800.0 | 2604047.9 | 3067800.0 | 0.01 | ✓ | ✓lb |
| case6495_rte | typ | 6495 | 2561788.8 | 2561800.0 | 2604047.9 | 3067800.0 | 0.01 | ✓ | ✓lb |
| case6515_rte | api | 6515 | 2959744.8 | 2959700.0 | 3057632.1 | 3129200.0 | 0.01 | ✓ | ✓lb |
| case6515_rte | sad | 6515 | 2559524.4 | 2559500.0 | 2644411.0 | 2869800.0 | 0.00 | ✓ | ✓lb |
| case6515_rte | typ | 6515 | 2559330.7 | 2559300.0 | 2644404.0 | 2825500.0 | 0.01 | ✓ | ✓lb |
| case7336_epigrids | api | 7336 | 1980097.5 | 1980100.0 | 1998086.3 | 2035500.0 | -0.00 | ✓ | ✓lb |
| case7336_epigrids | sad | 7336 | — | — | 1878684.1 | 1888400.0 | -0.01 | inf✓ | ✓lb |
| case7336_epigrids | typ | 7336 | 1855900.1 | 1855900.0 | 1878683.5 | 1882400.0 | -0.00 | ✓ | ✓lb |
| case8387_pegase | api | 8387 | 4974002.4 | 4975900.0 | 4637519.2 | 5242800.0 | 1.42 | ✓ | lb |
| case8387_pegase | sad | 8387 | 2595938.7 | 2597700.0 | 977279.0 | 2803900.0 | 5.43 | ✓ | lb |
| case8387_pegase | typ | 8387 | 2501101.0 | 2502800.0 | 822867.9 | 2771400.0 | 6.20 | ✓ | lb |
| case9241_pegase | api | 9241 | 6814526.0 | 6816300.0 | 6840605.9 | 7067900.0 | 0.27 | ✓ | ✓lb |
| case9241_pegase | sad | 9241 | — | — | 6084311.7 | 6318500.0 | 1.24 | inf✓ | lb |
| case9241_pegase | typ | 9241 | 6027173.8 | 6028700.0 | 6075800.7 | 6243100.0 | 0.14 | ✓ | ✓lb |
| case9591_goc | api | 9591 | 1470245.0 | 1470200.0 | 1346495.0 | 1570300.0 | -0.01 | ✓ | ✓lb |
| case9591_goc | sad | 9591 | — | — | 1055855.4 | 1167400.0 | -0.01 | inf✓ | ✓lb |
| case9591_goc | typ | 9591 | 1030938.8 | 1030900.0 | 1055119.5 | 1061700.0 | -0.00 | ✓ | ✓lb |
| case10000_goc | api | 10000 | 2499133.4 | 2499100.0 | — | — | — | ✓ | — |
| case10000_goc | sad | 10000 | — | — | — | — | — | inf✓ | — |
| case10000_goc | typ | 10000 | 1346114.3 | 1346100.0 | — | — | — | ✓ | — |
| case10192_epigrids | api | 10189 | 1856478.6 | 1856500.0 | 1849684.2 | 1977700.0 | -0.01 | ✓ | ✓lb |
| case10192_epigrids | sad | 10189 | — | — | 1673015.6 | 1720200.0 | -0.01 | inf✓ | ✓lb |
| case10192_epigrids | typ | 10189 | 1665551.1 | 1665600.0 | 1672591.5 | 1686900.0 | -0.00 | ✓ | ✓lb |
| case10480_goc | api | 10480 | 2712412.5 | 2712400.0 | 2709085.2 | 2863500.0 | -0.01 | ✓ | ✓lb |
| case10480_goc | sad | 10480 | — | — | 2286465.7 | 2314700.0 | -0.01 | inf✓ | ✓lb |
| case10480_goc | typ | 10480 | 2215826.2 | 2215800.0 | 2286386.9 | 2314600.0 | -0.01 | ✓ | ✓lb |
| case13659_pegase | api | 13659 | 9117036.9 | 9126300.0 | 9198494.6 | 9385800.0 | 0.15 | ✓ | ✓lb |
| case13659_pegase | sad | 13659 | — | — | 8829708.1 | 9042200.0 | 0.67 | inf✓ | lb |
| case13659_pegase | typ | 13659 | 8763111.4 | 8769900.0 | 8817544.3 | 8948000.0 | 0.07 | ✓ | ✓lb |
| case19402_goc | api | 19402 | 2458064.0 | 2458100.0 | 2449028.3 | 2583700.0 | -0.01 | ✓ | ✓lb |
| case19402_goc | sad | 19402 | 1910224.6 | 1910200.0 | 1954400.7 | 1983800.0 | -0.01 | ✓ | ✓lb |
| case19402_goc | typ | 19402 | 1897794.8 | 1897800.0 | 1954308.1 | 1977800.0 | -0.00 | ✓ | ✓lb |
| case20758_epigrids | api | 20758 | 3034846.9 | 3034800.0 | 3042940.7 | 3126500.0 | -0.01 | ✓ | ✓lb |
| case20758_epigrids | sad | 20758 | — | — | 2612726.1 | 2638200.0 | -0.00 | inf✓ | ✓lb |
| case20758_epigrids | typ | 20758 | 2572328.1 | 2572300.0 | 2608669.6 | 2618600.0 | -0.01 | ✓ | ✓lb |
| case24464_goc | api | 24464 | — | — | 2560710.2 | 2684000.0 | -0.01 | — | ✓lb |
| case24464_goc | sad | 24464 | — | — | 2605377.1 | 2654000.0 | -0.01 | — | ✓lb |
| case24464_goc | typ | 24464 | 2512811.8 | 2512800.0 | 2604171.3 | 2629500.0 | -0.01 | ✓ | ✓lb |
| case30000_goc | api | 30000 | 1700874.2 | 1700900.0 | — | — | — | ✓ | — |
| case30000_goc | sad | 30000 | 1297528.4 | 1297500.0 | — | — | — | ✓ | — |
| case30000_goc | typ | 30000 | 1092116.1 | 1092100.0 | — | — | — | ✓ | — |

## Sensitivity parity (finite differences)

Per size band. `adj−fwd` is the largest observed difference between the two implicit solve directions. `FdClean` and `coupled` are central difference relative errors per parity class, shown as median/worst. Coupled cells contain reactive quantities, squared voltage, or conductance. A central difference that crosses an active set boundary measures two local regimes, so the table keeps both median and worst values. Columns below the stated numerical floor are skipped.

| band | formulation | cases | cells | FD cols | worst adj−fwd | FdClean med/worst | coupled med/worst |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 100–1k | ac | 30 | 51 | 294 | 7.4898e-14 | 8.4965e-9 / 8.7898e-7 | — |
| 100–1k | dc | 30 | 22 | 16 | 2.6468e-13 | 4.4498e-2 / 9.2257e-1 | — |
| 100–1k | socwr | 30 | 300 | 1127 | 1.6558e-7 | 2.6745e-3 / 5.1572e5 | 8.4129e-2 / 4.1153e2 |
| 1k–10k | ac | 3 | 6 | 36 | 1.6549e-15 | 7.1479e-9 / 9.2028e1 | — |
| 1k–10k | dc | 3 | 2 | 1 | 8.6689e-21 | 8.0256e-5 / 8.0256e-5 | — |
| 1k–10k | socwr | 3 | 30 | 116 | 1.3965e-10 | 1.9303e-1 / 1.3502e0 | 1.7219e0 / 6.1760e0 |
| <100 | ac | 33 | 78 | 329 | 1.1102e-15 | 1.4183e-8 / 2.6527e-6 | — |
| <100 | dc | 33 | 26 | 48 | 1.6409e-10 | 4.0039e-6 / 1.1623e1 | — |
| <100 | socwr | 33 | 330 | 999 | 9.8460e-7 | 4.9246e-5 / 3.4204e1 | 3.9313e-3 / 2.8670e2 |

## Performance (wall time per stage)

Median milliseconds per stage, by size band. Solves are single-threaded.

| band | cases | parse | build | DC | SOCWR | AC PF | sens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| <100 | 33 | 0.08 | 0.04 | 0.74 | 4.73 | 0.22 | 385.35 |
| 100–1k | 30 | 0.28 | 0.18 | 7.64 | 65.45 | 9.60 | 6125.20 |
| 1k–10k | 108 | 2.81 | 2.13 | 165.68 | 1444.30 | 507.97 | 0.00 |
| >10k | 24 | 17.78 | 21.60 | 1297.56 | 10187.04 | 3892.62 | 0.00 |

## Limits and skips

Every capped, failed, or caveated case, with its reason (no silent truncation).

| case | var | buses | status | notes |
| --- | --- | ---: | --- | --- |
| case5_pjm | sad | 5 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case14_ieee | sad | 14 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case30_as | sad | 30 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case30_ieee | sad | 30 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case57_ieee | sad | 57 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case60_c | sad | 60 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case89_pegase | sad | 89 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case118_ieee | sad | 118 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case179_goc | sad | 179 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 4.857e1 over 5 starts |
| case197_snem | sad | 197 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case200_activ | sad | 200 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case240_pserc | sad | 240 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 7.232e1 over 5 starts |
| case500_goc | sad | 500 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case588_sdet | sad | 588 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case793_goc | sad | 793 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case1354_pegase | sad | 1354 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf. |
| case1803_snem | sad | 1803 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 1.519e0 over 5 starts; sensitivity skipped: buses 1803 exceed --max-sens-bus 1500 |
| case1951_rte | sad | 1951 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 5.113e1 over 5 starts; sensitivity skipped: buses 1951 exceed --max-sens-bus 1500 |
| case2000_goc | sad | 2000 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 1.828e0 over 5 starts; sensitivity skipped: buses 2000 exceed --max-sens-bus 1500 |
| case2312_goc | sad | 2312 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2312 exceed --max-sens-bus 1500 |
| case2383wp_k | sad | 2383 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2383 exceed --max-sens-bus 1500 |
| case2736sp_k | sad | 2736 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2736 exceed --max-sens-bus 1500 |
| case2737sop_k | sad | 2737 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2737 exceed --max-sens-bus 1500 |
| case2746wop_k | sad | 2746 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2746 exceed --max-sens-bus 1500 |
| case2746wp_k | sad | 2746 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2746 exceed --max-sens-bus 1500 |
| case2848_rte | sad | 2848 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 5.923e-1 over 5 starts; sensitivity skipped: buses 2848 exceed --max-sens-bus 1500 |
| case2853_sdet | sad | 2853 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 1.030e1 over 5 starts; sensitivity skipped: buses 2853 exceed --max-sens-bus 1500 |
| case2868_rte | sad | 2868 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 3.169e1 over 5 starts; sensitivity skipped: buses 2868 exceed --max-sens-bus 1500 |
| case2869_pegase | sad | 2869 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 2869 exceed --max-sens-bus 1500 |
| case3012wp_k | sad | 3012 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 1.335e0 over 5 starts; sensitivity skipped: buses 3012 exceed --max-sens-bus 1500 |
| case3120sp_k | sad | 3120 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 3120 exceed --max-sens-bus 1500 |
| case3970_goc | sad | 3970 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 3970 exceed --max-sens-bus 1500 |
| case4020_goc | sad | 4020 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 2.905e0 over 5 starts; sensitivity skipped: buses 4020 exceed --max-sens-bus 1500 |
| case4619_goc | sad | 4619 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 4619 exceed --max-sens-bus 1500 |
| case4661_sdet | sad | 4661 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 6.734e-1 over 5 starts; sensitivity skipped: buses 4661 exceed --max-sens-bus 1500 |
| case4837_goc | sad | 4837 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 8.525e0 over 5 starts; sensitivity skipped: buses 4837 exceed --max-sens-bus 1500 |
| case5658_epigrids | sad | 5658 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 5658 exceed --max-sens-bus 1500 |
| case7336_epigrids | sad | 7336 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; sensitivity skipped: buses 7336 exceed --max-sens-bus 1500 |
| case9241_pegase | sad | 9241 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 6.289e1 over 5 starts; sensitivity skipped: buses 9241 exceed --max-sens-bus 1500 |
| case9591_goc | sad | 9591 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 7.825e0 over 5 starts; sensitivity skipped: buses 9591 exceed --max-sens-bus 1500 |
| case10000_goc | api | 10000 | caveat | SOCWR solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 5.306e0 over 5 starts; sensitivity skipped: buses 10000 exceed --max-sens-bus 1500 |
| case10000_goc | sad | 10000 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; SOCWR solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 1.452e1 over 5 starts; sensitivity skipped: buses 10000 exceed --max-sens-bus 1500 |
| case10000_goc | typ | 10000 | caveat | SOCWR solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 1.452e1 over 5 starts; sensitivity skipped: buses 10000 exceed --max-sens-bus 1500 |
| case10192_epigrids | sad | 10189 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; bus count 10189 differs from BASELINE nodes 10192; AC power flow did not converge: best mismatch 1.441e1 over 5 starts; sensitivity skipped: buses 10192 exceed --max-sens-bus 1500 |
| case10480_goc | sad | 10480 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 5.689e0 over 5 starts; sensitivity skipped: buses 10480 exceed --max-sens-bus 1500 |
| case13659_pegase | sad | 13659 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 2.786e1 over 5 starts; sensitivity skipped: buses 13659 exceed --max-sens-bus 1500 |
| case20758_epigrids | sad | 20758 | caveat | DC infeasible (DC OPF solve infeasible: PrimalInfeasible); consistent with BASELINE inf.; AC power flow did not converge: best mismatch 2.751e-1 over 5 starts; sensitivity skipped: buses 20758 exceed --max-sens-bus 1500 |
| case24464_goc | api | 24464 | failed | DC OPF solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 1.699e1 over 5 starts; sensitivity skipped: buses 24464 exceed --max-sens-bus 1500 |
| case24464_goc | sad | 24464 | failed | DC OPF solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 2.075e1 over 5 starts; sensitivity skipped: buses 24464 exceed --max-sens-bus 1500 |
| case30000_goc | api | 30000 | caveat | SOCWR solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 3.598e0 over 5 starts; sensitivity skipped: buses 30000 exceed --max-sens-bus 1500 |
| case30000_goc | sad | 30000 | caveat | SOCWR solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 1.198e1 over 5 starts; sensitivity skipped: buses 30000 exceed --max-sens-bus 1500 |
| case30000_goc | typ | 30000 | caveat | SOCWR solve failed: DC OPF solve did not converge: NumericalError; AC power flow did not converge: best mismatch 1.198e1 over 5 starts; sensitivity skipped: buses 30000 exceed --max-sens-bus 1500 |
| case78484_epigrids | api | 78484 | skipped | timed out after 180s |
| case78484_epigrids | sad | 78484 | skipped | timed out after 180s |
| case78484_epigrids | typ | 78484 | skipped | timed out after 180s |

_198 rows; 55 skipped/failed/caveat._

## RMS dynamic simulation in the browser

WECC 240 (243 buses, 103 machines, 37 renewable plants), measured on an Apple
silicon laptop, the wasm module the web app ships (`conic`, `synth`, `rms`,
`rms-experimental`) run single-threaded in Node:

| Stage | wasm | native (release) |
|---|---|---|
| Prepare the case (`RmsCase`) | 55 ms | — |
| 20 s run, 2.5 ms step, display channels and screening | 1.2–1.5 s | 0.67 s |
| Dense small-signal modes (1,658 states) | many minutes | 8.3 s |

The four validated 20 s scenarios at 5 ms run in about 1.2 s natively in all.
The RMS features add 0.78 MB to the raw module (17.1 MB) and 285 kB (5.1 %)
gzipped, so they ship in the main module rather than a separate asset.


<a id="mc-pf-performance"></a>

<a id="mc-pf-performance-multiconductor-pf-interactive-performance"></a>

## Multiconductor PF interactive performance

A retained multiconductor power-flow session (`McPfSession` in Rust,
`createMcPfSession` in the browser engine) keeps the prepared network, the
compensation operator, its sparse LU factorization, and the last converged
voltages. This page states what an ordinary load edit is allowed to cost, how
that is measured, and the measurements behind it
([#132](https://github.com/eigenergy/tellegen/issues/132)).

<a id="mc-pf-performance-target-and-budgets"></a>

### Target and budgets

| Budget | Value | Measured |
| --- | --- | --- |
| UI-visible latency, single-branch load edit, generated ~10,000-bus feeder (9,950 buses, 32,412 terminals), Chromium on Apple M-series | ≤ 100 ms p95 | 15.6 ms p95 |
| Per-edit response | constant size, ≤ 2 KiB (`McPfSummary`) | 563–571 bytes at every size up to 676,530 terminals |
| Results-panel detail page (one bus, 20 equipment ports) | ≤ 32 KiB | ≈ 4.9 KB |
| Terminal arrays, fetched on demand | 16 bytes per terminal per quantity, transferred rather than copied | 0.5 MiB (32,412 terminals) to 10.3 MiB (676,530) |
| Network materializations during an ordinary edit | 0 | 0 |
| Live engine heap after an edit | unchanged (± 64 KiB) | unchanged (0 bytes) |
| WASM linear memory across edits | no growth | no growth over 20 edits |
| Transient heap during an edit | proportional to terminals, no network or result copy | about 85 bytes per terminal |

The 180 ms debounce that coalesces rapid edits in the Saved studies panel is a
deliberate delay and is excluded from every latency figure. Saving, exporting,
attaching geography, and opening the full result build portable documents on
demand; their cost is reported below but is not part of an ordinary edit.

<a id="mc-pf-performance-what-an-edit-costs"></a>

### What an edit costs

An ordinary edit replaces the absolute set of load-branch powers. The session
updates only the prepared current laws of the loads that changed (physical
nominal admittance is recomputed; the fixed-point compensation reference and
the LU factorization stay frozen), warm-starts from the last converged
voltages, and reduces the converged phasors to a summary: convergence,
residuals, the load voltage range and violation count, source power, passive
loss, and counts. The summary runs the same output finiteness checks as the
full result without building per-terminal records. The base network and
instance are never copied or rebuilt by an edit; `materialization_count`
counts the edited networks built for portable output, and stays zero across
ordinary edits.

The browser makes one engine round trip per edit. Terminal and equipment
detail is fetched only when a view asks for it: the Saved studies panel requests one
bus's terminals and one 20-row equipment page, `terminalVoltages()` and
`terminalCurrents()` return transferable `Float64Array`s, and `result()` still
builds the complete `McPfResult` for export. Whole-network views (the overview
and the diagram) read `resultTables()` instead: the same terminals, ports, and
source reactions as columns, moved as two transferable arrays plus one list of
names. For a 57,757-bus city model that is about 40 MB, against a 166 MiB JSON
result that the page would parse into an object per terminal and port. Detail pages
carry the solve count they describe, so a page from an older operating point is
discarded.

The four latency components are measured separately:

| Component | Meaning | How it is measured |
| --- | --- | --- |
| Numerical solve | Engine time for the edit request: the warm fixed point and the summary | `engine_ms` from the worker, split by the session profile into load evaluation, KCL residuals and compensated right-hand sides, retained LU solves, and the summary |
| Network materialization | Building an edited network for portable output | Zero per edit (`materializationCount()`); `inputModule()` and `snapshot()` are timed separately |
| Serialization and parsing | Moving the response to the page | Summary JSON in the engine, transfer (round trip minus engine time), and `JSON.parse` on the page |
| UI-visible | From the edit request to the updated state and the next animation frame | Round trip, parse, and one `requestAnimationFrame`; with the results panel open, plus its detail request |

<a id="mc-pf-performance-results"></a>

### Results

Measurements below use deterministic generated feeders
(`benchmarks::mc_feeder`), on an Apple M5 Pro (18 CPUs, 64 GiB). `feeder-10k`
and `feeder-106k` match the shapes reported in #132; `x300k` and `x650k` are
exploratory points at the SMART-DS Greensboro and San Francisco P5U
conductor-node counts. Each preset converges in 9–11 iterations with a minimum
load-branch voltage of about 0.93 pu; single-branch edits take 6–8. "Before"
is the session as of 0.3.0 (commit `ee23ab8`, which cloned the network,
rebuilt the instance, and returned the complete result on every edit), run
with the same harness, inputs, and edit sequence.

| Preset | Buses | Terminals | Lines | Transformers | Loads (branches) | Module |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `feeder-10k` | 9,950 | 32,412 | 9,299 | 650 | 7,721 (9,299) | 11.4 MiB |
| `feeder-106k` | 27,239 | 106,038 | 27,803 | 0 | 2,103 (3,391) | 21.7 MiB |
| `x300k` | 81,406 | 316,904 | 83,095 | 0 | 6,285 (10,135) | 65.1 MiB |
| `x650k` | 173,787 | 676,530 | 177,391 | 0 | 13,418 (21,636) | 139.2 MiB |

<a id="mc-pf-performance-browser"></a>

#### Browser

Chromium 153 (headless), the shipped WASM build (`release` profile,
opt-level "s"), 20 single-branch edits.

| Preset | UI-visible median / p95, before | after | Per-edit response, before | after |
| --- | ---: | ---: | ---: | ---: |
| `feeder-10k` | 147.5 / 153.3 ms | **15.2 / 15.6 ms** | 25.8 MB result + 1.4 MB load branches | 566 B |
| `feeder-106k` | 427.4 / 446.7 ms | **50.0 / 65.3 ms** | 75.9 MB + 0.5 MB | 568 B |
| `x300k` | 1,365 / 1,480 ms | **181 / 203 ms** | 227.1 MB + 1.6 MB | 569 B |

Opening the results panel adds one detail request of 0.1–0.2 ms and about
4.9 KB. Median components after the change:

| Preset | Engine solve | Load evaluation | KCL and matvec | LU solves | Summary | Transfer + parse | Materialization |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `feeder-10k` | 11.8 ms | 1.7 | 3.2 | 4.7 | 1.4 | < 0.1 ms | 0 |
| `feeder-106k` | 49.8 ms | 0.7 | 9.5 | 32.3 | 4.4 | < 0.1 ms | 0 |
| `x300k` | 180.6 ms | 2.7 | 30.8 | 121.7 | 13.1 | < 0.2 ms | 0 |

Before the change the corresponding engine call took 102.6, 299.2, and 979 ms
(solve, network copy, instance rebuild, result construction, and JSON
serialization together), and parsing the result on the page took a further
37.3, 111.5, and 356 ms. Building the complete result on demand now costs
51 / 153 / 450 ms in the engine plus 41 / 117 / 361 ms of parsing, only when
it is requested.

Creating a session (parse, prepare, factor, first solve, summary, and the load
branch list) takes 256 ms, 832 ms, and 2.79 s, compared with 428 ms, 1.22 s,
and 3.98 s when the full result was fetched with it.

<a id="mc-pf-performance-native"></a>

#### Native

`release-py` profile (opt-level 3), 20 single-branch edits; the counting
allocator reports heap bytes.

| Preset | Edit median / p95, before | after | Result or summary JSON per edit, before | after | Edit heap peak, before | after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `feeder-10k` | 42.9 / 46.8 ms + 20.8 ms JSON | **5.7 / 6.5 ms** | 24.6 MiB | 565 B | 39.1 MiB | 2.6 MiB |
| `feeder-106k` | 105.5 / 119.3 ms + 61.3 ms | **18.8 / 25.3 ms** | 72.4 MiB | 569 B | 80.2 MiB | 8.7 MiB |
| `x300k` | 356.3 / 381.5 ms + 185.1 ms | **72.4 / 79.5 ms** | 216.6 MiB | 570 B | 274.7 MiB | 25.9 MiB |
| `x650k` | 733.3 / 768.8 ms + 399.2 ms | **139.0 / 154.6 ms** | 464.4 MiB | 571 B | 570.0 MiB | 55.3 MiB |

| Preset | Load evaluation | KCL and matvec | LU solves | Summary | Cold start, before → after | Retained heap, before → after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `feeder-10k` | 0.8 ms | 1.4 | 2.4 | 0.7 | 182 → 131 ms | 106 → 67 MiB |
| `feeder-106k` | 0.4 ms | 3.7 | 11.6 | 2.1 | 442 → 391 ms | 319 → 230 MiB |
| `x300k` | 1.5 ms | 12.6 | 46.0 | 6.5 | 1.43 → 1.19 s | 968 → 667 MiB |
| `x650k` | 3.4 ms | 25.5 | 87.5 | 14.1 | 3.12 → 2.61 s | 1.86 → 1.25 GiB |

The retained heap fell because the session no longer keeps a second copy of
the stored module text and freezes the stamped admittances into compressed
rows. A feeder-wide 1.05× edit takes 9.5 ms, 31 ms, 97 ms, and 216 ms (before:
47, 129, 392, and 890 ms) and agrees with a calculation that rebuilds the model to
8.7×10⁻¹⁰ V / 3.5×10⁻⁹ A, 6.8×10⁻⁹ V / 2.0×10⁻⁸ A, 5.1×10⁻⁹ V / 2.9×10⁻⁸ A,
and 5.1×10⁻⁹ V / 4.2×10⁻⁸ A, unchanged from before, with one factorization
throughout. Every reference case and load-model test produced results identical, bit for
bit, to the previous solver. This held both for the initial power flow and
after load changes that reused the previous voltages and matrix factorization.

<a id="mc-pf-performance-memory-in-the-browser-engine"></a>

#### Memory in the browser engine

| Preset | Live heap after create | Linear memory after create | Transient per edit | Linear memory after 20 edits, before → after | Page JS heap after edits, before → after |
| --- | ---: | ---: | ---: | ---: | ---: |
| `feeder-10k` | 47.8 MiB | 115.6 MiB | 2.6 MiB | 171 → 115.6 MiB | 195 → 4.6 MiB |
| `feeder-106k` | 177.8 MiB | 394.1 MiB | 8.7 MiB | 587 → 394.1 MiB | 543 → 3.4 MiB |
| `x300k` | 508.5 MiB | 1,008 MiB | 25.9 MiB | 1,394 → 1,008 MiB | 541 → 5.1 MiB |

WASM linear memory only grows, so it records the largest transient since the
worker started; the live heap is what a session holds. Saving or exporting is
the memory high-water mark: at 106,038 terminals the snapshot takes 668 ms,
peaks at 563 MiB of engine heap, and grows linear memory to 938 MiB.

<a id="mc-pf-performance-reproduce"></a>

### Reproduce

```sh
# Native: any preset, a stored PowerIO module, or a raw BMOPF file.
just mc-pf-bench feeder-106k
cargo run -p benchmarks --profile release-py --bin mc-pf-session-bench -- --bmopf case.json
# The CI regression (deterministic checks only, never timing).
just mc-pf-regression

# Browser: build the WASM, write the modules, then run the opt-in spec.
npm run wasm
cargo run -p benchmarks --profile release-py --bin mc-pf-session-bench -- \
  --preset feeder-10k --write-module target/mc-pf-bench/modules/feeder-10k.pio.json
TELLEGEN_MC_BENCH=1 \
TELLEGEN_MC_BENCH_MODULES=$PWD/target/mc-pf-bench/modules/feeder-10k.pio.json \
  npx --prefix apps/web playwright test --config apps/web/playwright.config.ts mc-pf-bench
```

The native harness writes `native-<label>.json` and `.md`, and the browser
spec writes `browser-<label>.json`, under `target/mc-pf-bench/`.

<a id="mc-pf-performance-scope-and-limits"></a>

### Scope and limits

- The generated feeders reproduce the dimensions of the cases reported in
  #132, not their files: the original ~10,000-bus case needed 21 cold
  iterations and carried a 70.3 MB BMOPF document, while the generated preset
  needs 9 and 11.4 MiB. `--bmopf` and `--module` run the same measurements on
  a real file.
- `x650k`'s 139 MiB module exceeds the browser's 128 MiB input boundary, so
  the 676,530-terminal point is native only. A saved Study embeds its input,
  its PowerIO solution, and the full result; at 106,038 terminals that is
  about 138 MiB, beyond the same boundary. Reading back a stored solution with
  more than 65,536 terminal values needs PowerIO 0.11.4
  ([eigenergy/powerio#550](https://github.com/eigenergy/powerio/pull/550)),
  which reads up to 4,194,304 per vector; the
  document-size limit is tracked in
  [eigenergy/powerio#544](https://github.com/eigenergy/powerio/issues/544).
- With copying and result construction removed, the retained LU solves are
  the largest share of a large edit. Backend speed, conditioning, and the
  faer/KLU comparison are tracked in
  [#153](https://github.com/eigenergy/tellegen/issues/153).
- At the largest sizes the cold start is dominated by preparation (admittance
  stamping), 1.48 of 2.61 s at 676,530 terminals; the per-load lookup that
  made preparation quadratic in the load count has been removed.
- Raw SMART-DS import and nonlinear Tellegen solves of those regions are not
  established; the exploratory presets are generated models of the same size.

<a id="rms-validation-rms-validation"></a>

## RMS validation

The RMS engine is validated against
[PowerSimulationsDynamics.jl](https://github.com/Sienna-Platform/PowerSimulationsDynamics.jl)
0.16.2, an open-source tool, in the time domain. The validation runs as tests:

| Test | Cases | Data | Runs |
|---|---|---|---|
| `tests/rms_psid_validation.rs` | single-machine cases built from WECC 240 (the renewable plant included) | ships with the code | always |
| `tests/rms_psid_validation.rs` | WECC 240, four 20 s scenarios | ships with the code | release profile (`just rms-validation`; ignored in debug) |
| `tests/rms_validation.rs` | PowerSimulationsDynamics.jl's PSS/E benchmark cases (`test/benchmarks/psse`) | case data repository (`$TELLEGEN_CASE_DATA`) | where the data is |

No closed-source tool's output is used. The tests need the `rms` feature;
`just rms-test` runs the RMS suite in debug, `just rms-validation` every
validation in release (CI runs both). The comparisons simulate what
PowerSimulationsDynamics.jl simulates where tellegen's defaults differ
(`RmsOptions` with `reactive_limits: false`, `psid_saturation: true`,
`psid_converter_ramp: true`, `low_voltage_load: Exact`; one helper,
`tests/support/psid.rs`, for both test files), so they compare like with
like.

The per-quantity bounds below are regression bounds: about three (single
machines) or two (WECC 240) times what tellegen showed in the validation
study, so a change to the trajectories shows. Every run also meets two fixed
physical tolerances on every machine's speed and rotor angle against the
reference: `|Δω| < 1e-4` pu (6 mHz at 60 Hz, below governor deadbands) and
`|Δδ| < 0.5°` (small against the swings a transient stability study judges).
The largest differences are 2.1e-6 pu and 0.0076° on the single machines,
3.2e-6 pu and 0.013° on WECC 240.

<a id="rms-validation-single-machine-cases-from-wecc-240"></a>

### Single-machine cases from WECC 240

One case per model combination of WECC 240 (`tests/support/smib.rs`): the first
in-service unit with the combination, with its DYR records, dispatch, MBASE,
`ZSORCE` and voltage setpoint, on the one-machine infinite-bus system of the
PowerSimulationsDynamics.jl PSS/E benchmarks (two parallel lines scaled with
MBASE to the unit). Two events each: one line opens at 1.0 s; a three-phase
fault at the unit through half its line reactance from 1.0 to 1.1 s.

The reference is PowerSimulationsDynamics.jl's mass-matrix model with Rodas4
at `reltol = abstol = 1e-8` (`1e-6` where it does not solve at `1e-8`).
tellegen runs at a 1 ms step. Every machine channel (`vm`, `va`, `omega`,
`delta`, `pe`, `qe`, `efd`, `tm`; angles relative to the infinite bus) must
stay within three times the difference of the validation study at 1 ms:

| Models | Event | Largest `|V|` difference (pu) | Largest relative difference |
|---|---|---|---|
| GENROU, SEXS, TGOV1 | trip | 1.5e-7 | 7e-6 (pe) |
| GENROU, SEXS, TGOV1 | fault | 7.8e-6 | 2e-3 (efd) |
| GENROU, SEXS, GAST | trip | 1.5e-7 | 8e-6 (pe) |
| GENROU, SEXS, GAST | fault | 7.7e-6 | 2e-3 (efd) |
| GENROU, SEXS, HYGOV | trip | 1.7e-8 | 5e-6 (va) |
| GENROU, SEXS, HYGOV | fault | 2.1e-7 | 3e-5 (pe) |
| GENROU, SEXS, GAST, IEEEST | trip | 1.3e-6 | 2e-4 (efd) |
| GENROU, SEXS, GAST, IEEEST | fault | 3.3e-6 | 6e-4 (efd) |
| GENROU, SEXS, HYGOV, IEEEST | trip | 4.5e-5 | 7e-4 (efd) |
| GENROU, SEXS, HYGOV, IEEEST | fault | 1.7e-6 | 3e-5 (efd) |
| GENROU, SEXS, TGOV1, IEEEST | trip | 5.0e-6 | 3e-4 (efd) |
| GENROU, SEXS, TGOV1, IEEEST | fault | 3.0e-6 | 6e-5 (efd) |

The differences at 1 ms are tellegen's step error: at 0.1 ms they shrink by
one to two orders of magnitude.

The renewable plant (`REGCA1` + `REECB1` + `REPCA1`) is compared against
IDA with `dtmax = 0.1 ms` on its voltage, angle and ten states, in three
events: the line trip and a shallow fault (through 8 times the line
reactance) keep its voltage above the low-voltage gain range, so they check
tellegen's own (PSS/E) plant; a deep fault (through 1/8 of it) passes that
range and runs with PowerSimulationsDynamics.jl's gain. Its network-side
powers are not compared, since PowerSimulationsDynamics.jl 0.16.2 derives
them in post-processing.

<a id="rms-validation-wecc-240"></a>

### WECC 240

The system of PowerSimulationsDynamics.jl's tutorial (PowerSystemCaseBuilder
"WECC 240 Bus"): the raw and dyr files of this repository with the loads as
that system stores them, constant power at the solved voltage, with its 37
renewable plants (`REGCA1` + `REECB1` + `REPCA1`) set, for this comparison, to
PowerSimulationsDynamics.jl's low-voltage active current gain. The reference
is its residual model with IDA (`dtmax = 1 ms`). Four scenarios over 20 s:

- the tutorial's event, a trip of line 1101–1401 at 1.0 s;
- a trip of Palo Verde unit 1431 N (2355 MW) at 1.0 s;
- three-phase faults at bus 1032 (through j0.05 pu) and at bus 1101 (through
  j0.01 pu), 1.0 to 1.1 s.

tellegen runs at its 5 ms step on its own double-precision network. Compared
are, every 100 ms, the channel with the largest difference of every quantity
in the validation study (bus angles relative to bus 3933, rotor angles to
unit 1032 C, a tripped unit up to its trip):

| Quantity | Largest difference | Where | Bound |
|---|---|---|---|
| bus \|V\| (pu) | 1.2e-5 | bus 1131, fault at 1101 | 3e-5 |
| bus angle (rad) | 5.1e-5 | bus 1034, unit trip | 1e-4 |
| machine speed (pu) | 3.2e-6 | 1032 G, fault at 1101 | 7e-6 |
| rotor angle (rad) | 2.2e-4 | 3133 NG, fault at 1101 | 5e-4 |
| machine P (pu, 100 MVA) | 3.8e-3 | 1431 G, unit trip | 8e-3 |
| machine Q (pu, 100 MVA) | 1.2e-3 | 1131 G, fault at 1101 | 3e-3 |
| mechanical torque (pu) | 3.4e-6 | 1032 C, fault at 1101 | 7e-6 |
| field voltage (pu) | 5.3e-4 | 6533 C, fault at 1101 | 1e-3 |
| plant states (pu) | 4.3e-5 | 1032 S, fault at 1032 | 1e-4 |

The response of the whole system, from every machine speed and rotor angle
and every bus voltage on the 10 ms grid (a tripped unit up to its trip):

| Quantity | Largest difference | Bound |
|---|---|---|
| lowest machine speed (pu) | 5.5e-7 | 1.2e-6 |
| highest machine speed (pu) | 5.9e-7 | 1.2e-6 |
| mean speed at 20 s (pu) | 3.1e-10 | 1e-9 |
| largest rotor angle swing (rad) | 2.4e-5 | 5e-5 |
| lowest bus voltage (pu) | 6.9e-6 | 1.5e-5 |
| lowest bus voltage at 20 s (pu) | 1.3e-6 | 3e-6 |

<a id="rms-validation-powersimulationsdynamicsjls-psse-benchmark-cases"></a>

### PowerSimulationsDynamics.jl's PSS/E benchmark cases

`tests/rms_validation.rs` runs every case of PowerSimulationsDynamics.jl's
`test/benchmarks/psse` in tellegen and compares every channel the two tools
share. The cases and PowerSimulationsDynamics.jl's results on them are data,
read from `$TELLEGEN_CASE_DATA/rms_validation` and
`$TELLEGEN_CASE_DATA/psd-reference/refs`.

- Stage A (single-machine ladder and the IEEE 14-bus system): every shared
  channel within 1e-3.
- Stage B (the remaining cases, one model each): the same comparison, reported.

| Case | Models | Largest difference |
|---|---|---|
| `smib_gencls` | GENCLS (infinite bus), GENCLS | 3.1e-4 |
| `smib_genrou` | GENCLS (infinite bus), GENROU | 4.8e-4 |
| `smib_gensal` | GENCLS (infinite bus), GENSAL | 1.8e-4 |
| `smib_genrou_sexs` | GENCLS (infinite bus), GENROU, SEXS | 4.8e-4 |
| `smib_genrou_esac1a` | GENCLS (infinite bus), GENROU, ESAC1A | 1.3e-4 |
| `smib_gensal_exst1` | GENCLS (infinite bus), GENSAL, EXST1 | 1.3e-4 |
| `smib_genrou_sexs_tgov1` | GENCLS (infinite bus), GENROU, SEXS, TGOV1 | 4.8e-4 |
| `smib_genrou_esac1a_gast` | GENCLS (infinite bus), GENROU, ESAC1A, GAST | 1.3e-4 |
| `smib_genrou_sexs_hygov` | GENCLS (infinite bus), GENROU, SEXS, HYGOV | 4.8e-4 |
| `smib_genrou_sexs_ieeest` | GENCLS (infinite bus), GENROU, SEXS, IEEEST | 1.1e-4 |
| `ieee14` | GENROU, ESAC1A, GAST | 1.3e-4 |
| `omib_gencls` (B) | GENCLS | 3.1e-4 |
| `genrou`, `genrou_nosat`, `genrou_highsat` (B) | GENCLS, GENROU | 4.8e-4 to 5.8e-4 |
| `genroe`, `genroe_highsat` (B) | GENCLS, GENROE | 5.1e-4 |
| `gensal` (B) | GENCLS, GENSAL | 5.1e-4 |
| `gensae` (B) | GENCLS, GENSAE | 1.2e-4 |
| `sexs`, `sexs_note` (B) | GENCLS, GENROU, SEXS | 6.2e-4, 1.2e-3 |
| `esac1a`, `esac1a_sat` (B) | GENCLS, GENROU, ESAC1A | 2.9e-3, 1.1e-2 |
| `ieeest`, `ieeest_filter` (B) | GENCLS, GENROU, SEXS, IEEEST | 2.5e-4, 1.2e-4 |
| `tgov1` (B) | GENCLS, GENROU, ESAC1A, TGOV1 | 1.2e-3 |
| `gast` (B) | GENCLS, GENROU, ESAC1A, GAST | 1.2e-3 |
| `hygov` (B) | GENCLS, GENROU, SEXS, HYGOV | 6.2e-4 |
| `load_constant_power`, `load_constant_current` (B) | GENCLS, GENROU | 3.1e-4, 2.8e-4 |
| `tvc_exst1` (B) | GENCLS (infinite bus), GENSAL, EXST1, HYGOV | 1.1e-2 |

Every single branch trip of the IEEE 14-bus system runs to completion
(`ieee14_every_branch_trip_completes`). After the trip of line 1-2 the slack
machine's ESAC1A (KC = 0.2) chatters between its rectifier and limiter bounds;
a damped Newton iteration handles it, and the run agrees with
PowerSimulationsDynamics.jl to 7.8e-4 in voltage and 5e-5 in speed
(`ieee14_line_1_2_against_psd`).

<a id="rms-validation-findings"></a>

### Findings

**Tripped branch flows.** After a trip, PowerSimulationsDynamics.jl's
branch-flow post-processing still evaluates the opened line's pi model (about
0.53 pu); tellegen reports zero. Those channels are not compared.

**GENSAE electrical power.** PowerSimulationsDynamics.jl 0.16.2 computes the
GENSAE stator current in post-processing with the GENSAL formula
(`post_proc_generator.jl`): its `pe` at t = 0 is 3.49 pu against a power flow
dispatch of 1.0 pu. tellegen's `pe` is 1.0, and its `delta` and branch flows
agree with PowerSimulationsDynamics.jl to 1e-4.

**ESAC1A field voltage with KC ≠ 0 (IEEE 14-bus).** PowerSimulationsDynamics.jl
reports Efd(0) = 0.540 for machine 1, but Xad·Ifd on its own initial states is
1.2596, which steady state requires Efd to equal; tellegen's Efd(0) is 1.2596.
The machine dynamics are unaffected: `delta`, `omega` and `|V|` agree to 1e-6.

**ESAC1A field forcing (`esac1a`, `esac1a_sat`).** During the forcing at
t ≈ 1.2–1.5 s the field voltage differs from PowerSimulationsDynamics.jl by up
to 1e-2. Refining tellegen's step tenfold changes it by 1e-3 and moves it away
from the reference, so the difference comes from the reference's IDA
tolerances at the non-windup switching.


## Balanced AC OPF cleanup measurements

A matched Rust 1.96 comparison using the optimized native build recorded:

| Case | Before | After |
| --- | ---: | ---: |
| case793 | 1.337 s | 0.275 s |
| case1888 | 18.732 s | 5.240 s |
| case4661 | Failed after 275.321 s | Succeeded in 11.225 s |

Three-run WASI medians after the change were 0.426, 5.161 and 12.247 seconds.
The earlier WASI runs took 2.297 and 30.255 seconds, and failed on case4661
after 298.309 seconds. These are measurements on the recorded machine, with
other builds active, not a latency guarantee. The evidence retains electrical
residuals and raw results alongside the timings. Automatic power-flow
initialization and an extra WebAssembly optimization pass were tested and left
out because they regressed the measured workloads.

See [the reproduction instructions and raw results](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/acopf-cleanup).

## Multiconductor preparation costs

The `mc-pf-session-bench` command accepts `--cold-repeats N` to measure fresh
session preparation separately from repeated edits. On the synthetic
9,950-bus feeder, three alternating rounds of 30 starts measured preparation
medians of 154.0 → 143.9 ms, 150.8 → 139.6 ms, and 153.1 → 151.3 ms after
removing repeated ordered-map insertions. Total call time improved in two
rounds and regressed in one while other builds were active. These measurements
support a small preparation improvement; they do not establish an overall
application speedup. The electrical results and regression checks were unchanged.

See the [profile, all 180 measurements and reproduction commands](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/mc-prepare).


## Sparse solver comparison

The [faer and KLU study](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/mc-pf-klu)
uses identical matrices and right-hand sides. It reproduces the reported Austin
P3U difference of 17.473 V on an exported OpenDSS system with 431,897 unknowns.
The largest differences are mainly a common shift of phase voltages; the largest
within-bus phase-to-phase difference is 0.015 V. Changing KLU ordering also changes
the answer. Higher-precision residual refinement from both starting answers
converges to the same final double-precision vector, but this alone does not
establish the accuracy of the physical input model.

On an actual Tellegen-prepared generated tree with 316,000 unknowns and 1,895,984
nonzeros, faer and KLU agree within 6.1e-9 V. Maximum backward residuals are below
3.4e-16. Factor and retained-solve times were 0.113 s and 3.73 ms for faer, and
0.042 s and 3.01 ms for KLU AMD on the development host. Memory measurements use
different allocator methods, described with the raw results; they are not a
controlled comparison of process memory.

The full Austin source cannot currently pass Tellegen's import checks. Resource
limits, duplicate declarations and unsupported protection devices prevent a
regional prepared-system result. The study retains those failures and does not
remove source declarations to make an import pass. The generated-tree comparison
therefore does not answer the remaining regional-model question in
[issue #153](https://github.com/eigenergy/tellegen/issues/153). No production
backend was changed.
