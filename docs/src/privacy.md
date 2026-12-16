# Privacy

tellegen parses dropped case files in your browser. The current public demo
does not upload those files to the tellegen backend.

## Current Demo

- Dropped `.m`, `.raw`, `.aux`, `.epc`, `.pwb`, `.dss`, `.pwd`, `.csv`,
  `.json`, and `.geojson` files stay on your device.
- The browser uses local file contents to draw the map and calculate power flow or optimal power flow.
- The tellegen backend receives ordinary page and API requests for the bundled
  demo cases.
- Files and saved studies open with external maps off. The map and geographic
  diagrams still show the network. In **Settings**, allow external maps for
  the current case or study, or turn them off again. Switching cases,
  opening a file, replacing coordinates, inspecting another saved state or
  reloading ends permission. When several files share the map, close the
  others before allowing external maps for one.
- Public examples use external maps by default. Select **Disable external
  maps for all cases** in **Settings** to turn them off in this browser.
  Only that opt-out persists. An empty map needs no external provider.
- When enabled, the basemap comes from CARTO (`*.basemaps.cartocdn.com`) when the
  deployment has a CARTO basemap key, with OpenFreeMap
  (`tiles.openfreemap.org`) as the fallback. Without a key, OpenFreeMap leads
  and CARTO is the fallback. Your browser requests the style, tiles, fonts
  and sprites directly from whichever provider is on screen, so that provider
  receives your IP address, your user agent, and the map area you view.
  This can reveal where the case sits. The requests exclude your case
  files and equipment data. Turning maps off stops new requests. It cannot
  recall requests already sent.

## Browser agents

Check the case and access status in **Agent**. Some untouched public examples
start with read access on. For a local file or saved state, **Allow read access**
lets an agent read names, network data and results, including results from
attached contingency files. The agent may send this information to its provider.
Only share data you have permission to disclose.

Review changes and downloads separately. **Revoke access** stops further
access to the current case. It cannot recall data already shared.
See [agent permissions](webmcp.md#manage-access).

## Offline storage

The service worker stores the public workspace and local solver for this
deployment. It caches bundled example files as you use them. It leaves API
requests, query strings, dropped files, saved analyses, calculation results,
agent messages, external maps and analytics out of that cache. It never
queues usage counts. [Working offline](local-case-files.md#working-offline)
explains how to prepare for a trip.

Export saved analyses before clearing site data. Your browser can erase
them along with the offline cache.

## Optional usage counts

The standalone demo sends no usage counts until you check **Share optional
usage counts in this browser** in **Menu → Privacy**. You can turn counts off
in the same place. This choice leaves map requests and agent access unchanged.
An embedded demo, local or preview build, unlisted origin, browser
privacy signal (Do Not Track or Global Privacy Control), or unavailable
storage prevents collection. An earlier opt-out remains in force until
you explicitly turn counts on.

Each request to [Umami Cloud](https://umami.is/privacy) contains a site code
and one fixed event name. Umami receives network information including your
IP address and browser headers. It can derive session identifiers and store
event times, device details and approximate location. Tellegen
sends no page path, referring address, filenames, case or study details,
measurements, error text, prompts, tool names, inputs or result values. It
loads no tracking script and sets no analytics cookie or visitor ID.

- Each selection or drop in the case importer can count the start, opening a
  case or a generic error, and displaying the first result. Files opened
  together share one attempt.
- A tab session counts each feature once, including analysis, export, stop,
  retry, water controls, agent setup, availability and first tool use.
  Reloading the tab keeps those flags. Failed requests are dropped.
- A local flag with a day-rounded, seven-day expiry distinguishes a first
  visit from a return. Only the category leaves the browser, once per tab
  session. A new tab can count as a return. Clearing site data or waiting
  until the flag expires can count as a first visit.

Turning counts off stops new requests and clears local analytics flags when
storage works. If the site cannot save your choice, retry on the Privacy page.
A previous opt-in may still apply in other tabs or on your next visit.

## Future Opt In Sharing

If tellegen adds a sharing feature, it will be explicit. The action will say
what will be sent and will require a separate confirmation before upload.

Planned defaults for shared files:

- Raw shared files will be retained for 180 days.
- Derived aggregate statistics may be retained without a fixed end date.
- Each upload will return a share id that can be used to request deletion.
- Shared files will not be sold or used for third party advertising.

## Hosting And Legal Notes

The public demo is intended to run on Hetzner infrastructure. Before accepting
uploaded user files, the operator will conclude Hetzner's Data Processing
Agreement and publish controller contact details.

- [Hetzner data protection notes](https://docs.hetzner.com/general/company-and-policy/data-protection-at-hetzner/)
- [GDPR Article 5](https://gdpr-info.eu/art-5-gdpr/)
- [GDPR Article 6](https://gdpr-info.eu/art-6-gdpr/)
- [GDPR Article 13](https://gdpr-info.eu/art-13-gdpr/)

## Monthly event totals

Use `npm run --silent report:usage -- --input totals.json --month 2026-11`
with exported event counts. The command ignores event properties and page
views. It withholds small groups and small remainders, including related
setup and availability counts. Missing figures do not imply zero use.
The report counts actions. A visitor can take the same action in several
tabs. See the [report guide](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/usage)
for the input format and scope.
