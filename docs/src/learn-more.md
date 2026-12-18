# Interactive equations

<a id="learn-more-notes"></a>

Open **Learn more** beside a DC OPF calculation. Focus, tap or point
at a symbol to see its meaning and unit and highlight each occurrence.
The [Svelte package](framework-quickstart.md) supplies the DC OPF note.
A calculation without a note has no **Learn more** control.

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
for an example with equations and units.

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
