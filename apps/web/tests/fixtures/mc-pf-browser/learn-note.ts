import { mount } from 'svelte';
import '../../../../../packages/svelte/src/lib/styles.css';
import LearnNoteView from '../../../../../packages/svelte/src/lib/components/learn/LearnNoteView.svelte';
import { LEARN_NOTES } from '../../../../../packages/svelte/src/lib/learn/notes.js';

// A note the package ships, alone in the page: `?note=synth` (the default) or another
// id, and `?theme=dark` for the dark palette.
const params = new URLSearchParams(location.search);
const id = params.get('note') ?? 'synth';
const target = document.getElementById('app')!;
target.dataset.theme = params.get('theme') === 'dark' ? 'dark' : 'light';
const entry = LEARN_NOTES.find((candidate) => candidate.id === id);
if (!entry) throw new Error(`no ${id} note`);
mount(LearnNoteView, { target, props: { note: await entry.load() } });
