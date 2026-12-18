# Solve a network in the browser

Use `@tellegen/engine` to build an application with your own controls.
This example reads a MATPOWER file, runs DC optimal power flow (OPF),
adds 1 MW at bus 2 and displays the recalculated cost. The network stays
in the browser.

For a ready-made map, inspector and controls, start with the
[Svelte viewer](framework-quickstart.md). For a script or notebook, use
[Python](python.md).

## Create the app

Download [case3.m](https://github.com/eigenergy/tellegen/blob/main/python/tellegen/mcp/examples/case3.m)
using **Download raw file**. This synthetic case has two generators and
90 MW of demand at bus 2.

In an empty directory, with Node.js and npm installed, run

```sh
npm init -y
npm install @tellegen/engine
npm install --save-dev vite
```

Save this as `index.html`.

```html
<!doctype html>
<html lang="en">
  <meta charset="utf-8">
  <title>DC dispatch</title>
  <label>MATPOWER case <input type="file" accept=".m"></label>
  <pre role="status"></pre>
  <script type="module" src="/main.js"></script>
</html>
```

Save the calculation as `main.js` next to `index.html`.

```js
import { createStudy, formatOf, ingestCase } from '@tellegen/engine';

const input = document.querySelector('input');
const output = document.querySelector('pre');

input.addEventListener('change', async () => {
  const file = input.files[0];
  if (!file) return;
  input.disabled = true;
  output.textContent = 'Calculating…';
  let study;
  try {
    const format = formatOf(file.name);
    if (!format) throw new Error('Choose a MATPOWER file.');
    const bytes = new Uint8Array(await file.arrayBuffer());
    const grid = await ingestCase(bytes, format);
    study = await createStudy(grid.module_json, 'dcopf');
    const base = await study.currentSolution();
    const edit = { 2: 1 };
    const { solution } = await study.commit(grid.name, edit, {}, null);
    const cost = result => result.objective?.toFixed(2) ?? 'unavailable';
    output.textContent = [
      'Generation cost per hour',
      'Base case       ' + cost(base),
      '+1 MW at bus 2  ' + cost(solution)
    ].join('\n');
  } catch (error) {
    output.textContent = error.message;
  } finally {
    study?.free();
    input.disabled = false;
  }
});
```

Run `npx vite`, open the local URL it prints and choose `case3.m`.
The input file must have generator costs and a bus numbered 2. Use
`npx vite build` for a deployable `dist/` directory. Serve it over HTTP on
localhost or HTTPS on your host, including the generated workers and
WebAssembly files.

## Check the result

Generation cost rises from **626.95** per hour at 90 MW to **638.48**
per hour at 91 MW. The extra MW costs approximately **11.53** in the
case’s cost units over one hour. This difference includes the whole
1 MW step. A marginal price describes an infinitesimal change.
Compare the same calculation in [Python](python.md) or [Rust](native.md).

`ingestCase` delegates format handling to PowerIO. `createStudy` solves the
initial operating point. `commit` takes the complete sets of demand and
rating changes relative to the original network. The empty object leaves
ratings unchanged. The final `null` requests no sensitivities. `free`
releases the retained study even if a call fails.

To compare a linear estimate with the new solution, call
`await study.preview(edit)` **before** committing. Its `objectiveDelta`
is a change in cost, so compare it with the difference between the two
calculated costs. An estimate can be unavailable or unreliable when the
binding constraints change.

See the [14-bus example](https://github.com/eigenergy/tellegen/tree/main/examples/browser-minimal)
for TypeScript and a price sensitivity. The [engine API](engine-api.md)
also covers solver capabilities, error handling and HTTP requests.
