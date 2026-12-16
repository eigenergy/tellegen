# Learn more notes

The **Learn more** panel shows the mathematics behind the calculation on
screen: the problem in equations, what each symbol means, and what each
sensitivity the app shows is. Pointing at a symbol, focusing it or tapping it
marks every place it appears and shows its meaning and unit.

`@tellegen/svelte` ships a note for DC OPF. A calculation with no note shows no
Learn more control.

## Use it in an app

Mount `LearnMore` once inside `TellegenProvider`. It docks on the right on a
wide screen and opens as a sheet on a phone. The Network panel then shows a
**Learn more** button beside the calculation, and the command palette offers
**Learn more: the mathematics**.

```svelte
<script lang="ts">
	import { LearnMore, LearnMoreButton, TellegenShell } from '@tellegen/svelte';
</script>

<TellegenShell />
<LearnMore />
```

`LearnMoreButton` places the same control anywhere else; it carries
`data-tour="learn-more"` for a tour step. `LearnMore` takes a page's own notes
and can name the one to show whatever the calculation:

```svelte
<LearnMore notes={[UAE_NOTE]} note="uae-power-water" />
```

## Write a note

A note is data, `LearnNoteSource`, in a file `<dir>/sources/<id>.ts` whose
default export is the note:

- `id`: the formulation id (`dcopf`) or a model id a page names.
- `title`, and `summary`: one sentence saying what is solved.
- `sections`: each a short `heading`, `text` of at most two sentences, and one
  or more display `equations` in TeX.
- `symbols`: `id`, `tex`, a plain `meaning`, and a `unit` unless it has none.
- `sensitivities`: `id`, the derivative as `tex`, `meaning` and `unit`.

In an equation, `\sym{id}{tex}` marks a symbol, so `\sym{lambda}{\lambda_i}`
shows $\lambda_i$ and links it to the symbol `lambda`. In a section's text,
`{lambda}` shows the symbol in place and links it the same way.

Every equation must say what the code computes. Write the note from the code,
and name the code it follows in a comment at the top of the file.

## Typeset it

Add the file to `NOTES` in `scripts/learn-math.mjs`, then run

```sh
npm run learn:math
```

The script checks that every `\sym` and `{id}` names a defined symbol, then
typesets each equation and symbol with KaTeX into
`<dir>/generated/<id>.ts`. Commit that file. No math script ships to the
browser: the panel shows this HTML, and the bundler serves KaTeX's stylesheet
and fonts from the site itself. `npm run check:web` fails when a generated
file is out of date.

Finally give the panel a way to load the note. A note the package ships goes
in `LEARN_NOTES` (`packages/svelte/src/lib/learn/notes.ts`); an app passes its
own to `LearnMore`, as the UAE demo does in
`apps/web/src/lib/demos/uae/learn/index.ts`. Each entry's `load` returns
`withMath(source, math)`, the note joined with its generated math.

The note and its typeset math load the first time the panel opens.
