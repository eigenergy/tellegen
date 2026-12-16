# Privacy

tellegen parses dropped case files in your browser. The current public demo
does not upload those files to the tellegen backend.

## Current Demo

- Dropped `.m`, `.raw`, `.aux`, `.epc`, `.pwb`, `.dss`, `.pwd`, `.csv`,
  `.json`, and `.geojson` files stay on your device.
- The browser uses local file contents to draw the map and calculate power flow or optimal power flow.
- The tellegen backend receives ordinary page and API requests for the bundled
  demo cases.
- The public site (tellegen.dev and www.tellegen.dev) sends aggregate usage
  counts to [Umami Cloud](https://umami.is/privacy), a service of Umami
  Software, Inc.: page visits, actions, completion status, counts and
  calculation timings. The site's own code (`@tellegen/analytics`) posts each
  count to Umami's collection address; no third-party script runs on the page
  and no cookie is set. Each count carries a fixed event name, values from a
  fixed list and one of the public page addresses. Analytics exclude uploaded
  filenames and contents, study names and goals, equipment identities,
  coordinates, electrical values, agent prompts, error text, search
  parameters, fragments and referring addresses. The request carries the
  browser's IP address and identification, which Umami turns into a visitor
  hash with a monthly salt and an approximate country, keeps neither as a
  field of the record, and may hold in its operational logs; records are kept
  for two years in the United States. Do Not Track and
  Global Privacy Control are respected, local and preview addresses send
  nothing, and the in-app privacy page has a switch to turn the counts off in
  your browser.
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
