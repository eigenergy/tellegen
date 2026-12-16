# Inspect a public three-bus feeder

From the repository root, run the example against the built SDK.

```sh
npm run build:webmcp
node examples/webmcp-host/check.mjs
npm exec -- vite examples/webmcp-host
```

The check uses a fake browser and needs no server. The page uses the browser's
own WebMCP implementation. Open the address Vite prints and click **Allow access**.
Call `inspect_case` with `{}` for the 30 MW total, then `line_margin` with
`{"line_id":"1-3"}` for the 7 MW left on that line. Click **Revoke access** and
repeat either call. Expect `APPROVAL_REQUIRED` even through an old descriptor.
Leaving the page withdraws both tools. Returning through the back-forward
cache registers fresh tools with access off. The check simulates two restores
and verifies that old descriptors stay withdrawn.

This synthetic example assumes lossless radial lines. The only data live in
`feeder.mjs`. To use your own adapter, replace its `inspectCase` handler and
check the requested tool, case and revision in `authorize` at both phases.
