/**
 * The page every HTML document the app writes for someone outside it is
 * set in: the availability report, the before-and-after of two backup
 * runs. One self-contained file, nothing fetched, laid out for paper too.
 */

/** Text made safe to put in HTML, in an element or an attribute. */
export const esc = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

/** The shared look: ink and rules, tiles, tables, the up, down and slow
 *  tones, and the page as it prints. */
export const REPORT_STYLE = `:root{--ink:#1b2430;--dim:#5b6673;--line:#dde2e8;--band:#f4f6f9;--up:#1a7f43;--down:#c4302b;--slow:#b26a00;--none:#6b7480}
*{box-sizing:border-box}body{font:13px/1.5 -apple-system,"Segoe UI",Roboto,Helvetica,Arial,sans-serif;color:var(--ink);background:#fff;margin:0}
main{max-width:980px;margin:0 auto;padding:32px 24px 48px}h1{font-size:24px;margin:0 0 4px}
h2{font-size:17px;margin:32px 0 10px;padding-bottom:6px;border-bottom:2px solid var(--ink)}h3{font-size:14px;margin:22px 0 6px}
.sub,.note{color:var(--dim)}.note{font-size:12px}.sub{margin:0 0 18px}
.tiles{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px;margin:18px 0}
.tile{border:1px solid var(--line);border-radius:8px;padding:10px 12px}.tile b{display:block;font-size:22px}.tile span{color:var(--dim);font-size:12px}
table{width:100%;border-collapse:collapse;margin:6px 0 4px}th,td{text-align:left;padding:6px 8px;border-bottom:1px solid var(--line);vertical-align:top}
th{font-size:11px;text-transform:uppercase;letter-spacing:.04em;color:var(--dim);font-weight:600}.num{text-align:right;white-space:nowrap}
.mono{font-family:"SF Mono",Consolas,"Liberation Mono",monospace;font-size:12px;white-space:nowrap}
.st{font-weight:600}.st.up{color:var(--up)}.st.down{color:var(--down)}.st.slow{color:var(--slow)}.st.none{color:var(--none)}
.check{border:1px solid var(--line);border-radius:8px;padding:10px 14px;margin:10px 0;break-inside:avoid}
.check header{display:flex;justify-content:space-between;gap:12px;align-items:baseline;flex-wrap:wrap}.check header span{color:var(--dim);font-size:12px}
.check td{border-bottom:1px solid var(--band)}.check td:last-child{text-align:right;color:var(--dim)}
.bar{display:flex;height:8px;border-radius:4px;overflow:hidden;background:var(--band);margin:6px 0 2px}.bar i{display:block;height:100%}
.bar .up{background:var(--up)}.bar .down{background:var(--down)}.bar .slow{background:var(--slow)}.bar .none{background:#c9ced5}
@media print{main{padding:0;max-width:none}h2{break-after:avoid}.pb{break-before:page}}@page{size:Letter;margin:14mm 12mm}`;

/** The document's head and the opening of its body, `extra` added to the
 *  shared style. */
export function reportHead(title: string, extra = ''): string {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>${esc(title)}</title><style>
${REPORT_STYLE}${extra ? `\n${extra}` : ''}
</style></head><body><main>`;
}
