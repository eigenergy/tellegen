/** Font stacks for text the CSS cannot reach: canvas drawing, deck.gl text layers and
 * exported SVG. They name the same faces as the `--font-*` tokens in styles.css:
 * Archivo in three widths, which the host registers as these families (the web
 * app's fonts.css). Without them each falls back to the system face. */
export const FONT_SANS = "'Tellegen Sans', 'Archivo Variable', Archivo, system-ui, sans-serif";
/** Dense labels on maps and diagrams. */
export const FONT_NARROW =
	"'Tellegen Narrow', 'Tellegen Sans', 'Archivo Variable', system-ui, sans-serif";
/** Display figures and headings. */
export const FONT_WIDE =
	"'Tellegen Wide', 'Tellegen Sans', 'Archivo Variable', system-ui, sans-serif";
