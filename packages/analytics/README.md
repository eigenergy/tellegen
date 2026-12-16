# `@tellegen/analytics`

`createUsageCounter(options, window)` counts fixed feature names after an
explicit opt-in. Supply a website code, exact HTTPS origins and a feature
list. Use `setEnabled(true)` only when the visitor opts in and
`setEnabled(false)` to withdraw. Call `visit()` at startup, `track(name)` on
a feature action and `onStorage(event.key)` on storage changes in other tabs.
Pass `beginImport` to the optional `TellegenProvider` file import callback.
A new counter makes no requests on construction.

A visit sends one first or returning category based on a local flag that
expires after seven days. Feature and visit flags last for a tab session.
The counter sends just the website code and event name to Umami with no
cookies, referrer, collector token, event properties or retries. Blocked
storage, browser privacy signals and embedded pages disable collection.

### Custom vocabularies

For sites managing their own consent flow, `createAnalytics` provides the
following lower-level functions.

- **Sanitise.** A `Vocabulary` lists the page paths, event names, property
  keys and property values a site may report. Every payload is rebuilt from
  it. The client drops unlisted keys and values, clamps numbers to
  non-negative integers and reports unknown paths as the root.
- **Send.** A sender posts each payload straight to Umami Cloud's collection
  address (`https://gateway.umami.is/api/send`) from the site's own code. No
  third-party script runs on the page, so a content security policy keeps
  `script-src 'self'` and adds one host to `connect-src`.

Call this interface only with consent. It checks HTTPS, listed hosts, Do Not
Track, Global Privacy Control and any configured opt-out. It does not require
a saved opt-in itself.

```sh
npm install @tellegen/analytics
```

```ts
import { createAnalytics, localStorageOptOut, checkVocabulary } from '@tellegen/analytics';

const vocabulary = {
	pages: { '/': 'Site', '/privacy': 'Privacy' },
	events: { 'feature.export': [] },
	enums: {},
	numbers: new Set<string>()
};
if (checkVocabulary(vocabulary).length) throw new Error('fix the vocabulary');

const analytics = createAnalytics({
	...vocabulary,
	website: 'your-umami-website-id',
	hosts: ['example.org', 'www.example.org'],
	optOut: localStorageOptOut('umami.disabled')
});

function onExport(consented: boolean) {
	if (consented) analytics.track('feature.export');
}
```

`eventCredits(vocabulary, name)` gives what one occurrence costs against an
Umami quota (the event plus each stored property), so a site can pin its
budget in a test. `sanitize` returns the exact payload an event would send,
for tests that assert nothing private is in it.
