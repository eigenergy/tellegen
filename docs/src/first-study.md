# Compare two demand sites

A new load needs 140 MW. Would the grid serve it more easily in Grand
Rapids or Kalamazoo? Compare both sites on a synthetic grid with real place
names and fictional equipment, generation and demand.

## Open the base case

1. Open [Tellegen](https://tellegen.dev/) and choose **Generate**.
2. Keep **Southern Michigan**, seed **42**, and choose **Open grid**.
3. In **Network**, check for **DC OPF**, 60 buses and 87 lines. The
   precomputed result costs about 33,600 per hour.
   Under **Peak loading**, look for line 5 between buses 1 and 32.

DC optimal power flow (OPF) schedules generation to meet demand at least
cost within the model’s limits. This calculation ignores real power
losses and reactive power. Use [AC power flow](calculations.md) to
investigate voltage magnitudes and losses.

## Compare 140 MW at each site

Choose **Compare two sites**. Keep both sites checked and **Change (MW)**
at **140**, then choose **Run comparison**. Each trial adds 140 MW to the
same base case. Neither trial includes the other site.

| Operating point | Generation cost per hour | Peak line loading |
| --- | ---: | ---: |
| Base case | 33,599.98 | 50.65% |
| Grand Rapids, bus 3 | 39,340.59 | 65.23% |
| Kalamazoo, bus 15 | 39,340.59 | 98.02% |

**The two sites cost the same to the displayed precision.** The peak
loading is **32.79 percentage points** higher for Kalamazoo. Moving
the load changes the transfers between buses, even with the same total demand.

## Inspect the peak line

Choose **Apply** for Kalamazoo. After the calculation finishes, choose
**Inspect peak line**. Follow line 9 from bus 3 to bus 36. It sends
98.02 MW against a rating of 100 MW, leaving 1.98 MW of margin on that
line. A load increase can change several flows at once. This margin alone
cannot tell you how much additional demand the system can serve.

Line 9 started at 35.9% loading. The comparison starts at 50.65% because
it reports the **maximum over all rated lines**. A different line held
that maximum before the edit.

## Undo and save

1. Return to **Compare** and choose **Undo applied scenario**. The live
   case returns to the previous dispatch.
2. Check both results in the ranking. Enter **Two candidate sites** in
   **Comparison name** and choose **Save comparison**.
3. Open **Saved studies** and choose **Two candidate sites, comparison**
   from the list. Check the peak loading for **bus:3** and **bus:15**.
   In **Comparison record**, find **Scenario applied** and **Application undone**.
4. To keep editing the base case, choose **New study**. Check that the
   live case has 60 buses. Enter **Michigan base** in
   **Study name** and choose **Save study**. Select **History** to find
   the starting state. Both items appear in the list the next time you
   open [Saved studies](studies.md) in this browser.

## Try 150 MW

Choose **Case → Live case** to return to the unedited grid. Open
**Compare → Edit comparison**. Both sites are still selected. Enter
**150** in **Change (MW)** and choose **Run comparison**.

Grand Rapids solves and Kalamazoo is infeasible. Open **Failure details**
for Kalamazoo. A solver failure has no new operating cost or
line loadings to compare. An infeasible DC OPF concerns the chosen model,
dispatch limits and operating assumptions. It does not establish a
physical limit for the city.
