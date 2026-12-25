/**
 * Which engine draws the window.
 *
 * The application's window is the system's own web view: WebKit on a Mac
 * and on Linux, Chromium on Windows. They put a page together differently,
 * and one rule of the stylesheet is worth having in one and costly in the
 * other: a layer for the drawing while it is dragged about. Chromium moves
 * such a layer without painting it again and keeps of it only the tiles
 * near the window; WebKit keeps the whole of it, as large as the sheet, for
 * as long as the drag lasts. So the page says once, on its root element,
 * which engine it is in, and the stylesheet asks for that layer only where
 * the answer is Chromium (`[data-engine="blink"]`). In WebKit a pan slides
 * the pane instead (lib/panSlide.ts), a layer of a size known beforehand.
 *
 * Read from what the engine calls itself. Every Chromium says `Chrome/`,
 * WebView2 included; WebKit never does. Anything else is `other` and gets
 * neither: no layer is the choice that cannot go wrong.
 */
export type Engine = 'blink' | 'webkit' | 'other';

export function engineOf(userAgent: string): Engine {
  if (/\b(?:Headless)?Chrom(?:e|ium)\//.test(userAgent)) return 'blink';
  if (/\bAppleWebKit\//.test(userAgent)) return 'webkit';
  return 'other';
}

/** Writes the engine on the page's root element, for the stylesheet. */
export function markEngine(root: HTMLElement = document.documentElement, userAgent: string = navigator.userAgent): Engine {
  const engine = engineOf(userAgent);
  root.dataset.engine = engine;
  return engine;
}
