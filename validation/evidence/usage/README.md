# Monthly demo counts

Keep reports local. The command writes a JSON summary to standard output and
leaves this directory unchanged. To test it without a connection, provide an
array of aggregate event rows such as `[{"x":"visit.first","y":40}]`.

```sh
npm run --silent report:usage -- --input monthly-totals.json --month 2026-11
```

An authorized operator can set `UMAMI_API_KEY` and replace `--input FILE`
with `--live` to read only the hosted demo's aggregate event counts. Never
commit an API key, input or report. The command makes no requests by default.

Use complete UTC months within one deployment of the version 2 counter.
A current month ends at the report time. Avoid combining months across
event changes or comparing a partial month with a complete month.

- Each file selection or drop starts an attempt. Opening, a generic error
  and seeing the first result are counted at most once per attempt.
- Feature shares use opted-in tab sessions. Each feature counts once per
  session, including tool setup, first completed tool use and exports.
  A visit is a return if a day-rounded local flag is still valid within a
  seven-day window. Several tabs can represent the same person.
- A missing, inconsistent or small count produces `null`. Counts and their
  complements must each reach ten. Linked import stages are withheld together.
  Setup and its two availability outcomes must also pass together and add up.
  First use is independent because tools work without opening Connect.
  Consent, cleared storage, lost events and visits spanning a month boundary
  can bias the estimates. They cannot establish why someone left.
