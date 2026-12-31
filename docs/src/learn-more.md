# Interactive equations

<a id="learn-more-notes"></a>

Open **Learn more** beside a calculation. Focus, tap or point
at a symbol to see its meaning and unit and highlight each occurrence.
The [Svelte package](framework-quickstart.md) supplies notes for DC OPF,
AC power flow, the relaxed AC OPF (SOCWR) and AC OPF, and a note on
[synthetic grid generation](synthetic-generation.md) with ID `synth`, which
shows when a page selects it with `note="synth"`. A calculation without a
note has no **Learn more** control.

## Use it in an app

Mount `LearnMore` once inside `TellegenProvider`. It docks on the right on a
wide screen and opens as a sheet on a phone. The Network panel then shows a
**Learn more** button beside the calculation, and the command palette offers
**Learn more: the mathematics**.

Use `LearnMoreButton` in another control group. It carries
`data-tour="learn-more"` for a tour step. To supply a note for a custom
calculation, pass the host's entries as `notes` to `LearnMore` and use
`note` to select a particular ID. See the
[DC OPF source](https://github.com/eigenergy/tellegen/blob/main/packages/svelte/src/lib/learn/sources/dcopf.ts)
for an example with equations and units, and
[Notes in an app](#notes-in-an-app) to typeset your own.

To open a note from a control of your own, call `show` with its ID. The
panel opens on that note, even with no grid open, and focus moves to the
panel's title. The note stays in the panel until the panel closes; then the
panel shows the `note` the page selects, or the calculation's. Nothing opens
for an ID the page has no note for.

```svelte
<script lang="ts">
	import { getLearnMore } from '@tellegen/svelte';

	const learn = getLearnMore();
</script>

<button type="button" onclick={() => learn.show('synth')}>How the grid is made</button>
```

## Write a note

Use `LearnNoteSource` as the default export of `<dir>/sources/<id>.ts`.

| Field | Content |
| --- | --- |
| `id` | Formulation such as `dcopf` or a host-defined model ID |
| `title`, `summary` | A name and one sentence describing the calculation |
| `sections` | A short `heading`, `text` of at most two sentences and one or more display `equations` in TeX |
| `symbols` | `id`, `tex`, a plain `meaning` and a `unit` for each quantity with units |
| `sensitivities` | `id`, the derivative as `tex`, its `meaning` and `unit` |

In an equation, `\sym{id}{tex}` marks a symbol, so `\sym{lambda}{\lambda_i}`
shows $\lambda_i$ and links it to the symbol `lambda`. In a section's text,
`{lambda}` shows the symbol in place and links it the same way.

Every equation must say what the code computes. Write the note from the code,
and name the code it follows in a comment at the top of the file.

## Typeset it

The following steps apply to notes in the Tellegen repository.

Add the file to `NOTES` in `scripts/learn-math.mjs`, then run

```sh
npm run learn:math
```

The script checks that every `\sym` and `{id}` names a defined symbol, then
typesets each equation and symbol with KaTeX into
`<dir>/generated/<id>.ts`. Commit that file. No math script ships to the
browser. The panel shows this HTML, and the bundler serves KaTeX's stylesheet
and fonts from the site itself. `npm run check:web` fails when a generated
file is out of date.

Finally give the panel a way to load the note. A note the package ships goes
in `LEARN_NOTES` (`packages/svelte/src/lib/learn/notes.ts`). An app passes
its own entries to `LearnMore`. Each entry's `load` returns
`withMath(source, math)`, the note joined with its generated math.

The note and its typeset math load the first time the panel opens.

## Notes in an app

An app typesets its own notes at build time with
`@tellegen/svelte/learn-math`. The module runs in Node and loads no
component or browser code. It uses the same KaTeX options as the package's
notes.

| Export | Use |
| --- | --- |
| `typesetNote(source)` | The `LearnNote`: the source with its typeset `math` |
| `typesetMath(source)` | The `RenderedMath` alone, for a build step that writes a module |
| `LEARN_KATEX_OPTIONS` | The KaTeX options, including the `\sym` macro |
| `KATEX_VERSION` | The KaTeX version that typesets the note |

Both functions throw when a note names a symbol it does not define, defines
one twice or has TeX that KaTeX rejects.

```js
// scripts/notes.mjs, run before the build
import { writeFileSync } from 'node:fs';
import { typesetNote } from '@tellegen/svelte/learn-math';
import storage from '../src/lib/notes/storage.js';

writeFileSync('src/lib/notes/storage.json', JSON.stringify(typesetNote(storage)));
```

Give `LearnMore` an entry whose `load` imports that file. To show a note in
a popover or page of your own, render `LearnNoteView` from
`@tellegen/svelte/components` with the note as its one prop, `note`. It
needs no panel and imports KaTeX's stylesheet itself. Place it inside the
provider's `.tellegen` element, where the type and colour tokens apply.
Its symbols respond to focus, taps and the pointer as they do in the panel.

To show one symbol elsewhere, such as in a field's help, call
`noteTerm(note, id)` from `@tellegen/svelte` with a loaded note. It returns
what the note's popover shows: `html`, the typeset symbol, with its `meaning`
and `unit`, or null when the note defines no such symbol or sensitivity.
Render `html` with `{@html}`; it is KaTeX output from the note's typeset
math.

The stylesheet loads KaTeX's fonts. Vite inlines small files as `data:`
URLs, and a content security policy with `font-src 'self'` blocks those.
Keep the fonts as files:

```ts
// vite.config.ts
export default defineConfig({
	build: {
		assetsInlineLimit: (file) => (/\.(woff2?|ttf|otf)$/.test(file) ? false : undefined)
	}
});
```
