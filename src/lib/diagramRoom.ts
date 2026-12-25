/**
 * The height the diagram keeps while it is in front.
 *
 * The strip above the diagram runs on to as many rows as its controls need,
 * and a dock along the bottom is as tall as it was dragged. Each was sized
 * by itself, and the diagram had what was left: at a large interface size
 * in a small window that was 29 px, and in a smaller one nothing. Here the
 * diagram has a floor and the two give way before it, in turn: the dock is
 * drawn less tall, down to a height it can still be used at, and then the
 * strip is kept to one row with what does not fit folded behind a button at
 * its end.
 *
 * How the strip is fitted to its width (its words and its spacing given up,
 * lib/stripFit) and how many of its rows it keeps are one question, asked in
 * that order and in one go. Asked by two watchers, the first judged a strip
 * already kept to one row, which is on one row whatever it holds: the words
 * came back into it and pushed more of the controls out of sight.
 */
import { fitRow, onOneRow, watchRowFit, type RowFit } from './stripFit';

/** The diagram's floor in the interface's size, and its share of the body
 *  where that is less; the page tabs along its foot come on top. */
const LEAST_REM = 12;
const LEAST_SHARE = 1 / 3;
const PAGE_TABS_REM = 2.15384615;
/** The least an open dock is drawn at before the strip gives up its rows:
 *  its tabs, its heading and a few lines of what it shows. */
const DOCK_REM = 12;

export interface DiagramRoom {
  /** Whether the strip is kept to one row. */
  oneRow: boolean;
  /** The least height the strip and the diagram together are given, px. */
  main: number;
}

export function diagramRoom(o: {
  /** The height the strip, the diagram and the dock share, px. */
  body: number;
  /** The root font size, px. */
  rem: number;
  /** What the strip takes with all its rows, and with one, px. */
  strip: number;
  row: number;
  /** A dock open along the bottom, which can be drawn less tall; or the
   *  height of what stands there and cannot (the folded dock), px. */
  below: 'dock' | number;
}): DiagramRoom {
  const least = Math.min(LEAST_REM * o.rem, o.body * LEAST_SHARE) + PAGE_TABS_REM * o.rem;
  const below = o.below === 'dock' ? DOCK_REM * o.rem : o.below;
  const oneRow = o.strip > o.row * 1.5 && o.body - o.strip - below < least;
  return { oneRow, main: Math.ceil((oneRow ? o.row : o.strip) + least) };
}

/** What the strip is made of: each control, a menu's button or a rule. */
function pieces(strip: HTMLElement): HTMLElement[] {
  return [...strip.children].flatMap((el) => (el.classList.contains('cv-strip-group') ? [...el.children] : [el]))
    .filter((el): el is HTMLElement => el instanceof HTMLElement && !el.classList.contains('cv-strip-more'));
}

/** What the strip gives up before it runs on to another row. */
const STRIP_FIT: RowFit = { steps: ['tight'], fits: onOneRow };

/**
 * Keeps the strip fitted to its width, and the diagram its room, while the
 * window, the dock and the strip change. Returns what stops it.
 *
 * The first is `data-fit` on the strip, as `watchRowFit` has it for any row.
 * The strip is marked `data-rows="one"` where it is kept to one row, and
 * each piece past that row `data-over`: they are out of sight, not cut off,
 * so the menus of the ones that are in sight still hang below the strip.
 */
export function watchDiagramRoom(strip: HTMLElement): () => void {
  const body = strip.closest<HTMLElement>('.cv-body');
  if (!body) return watchRowFit(strip, STRIP_FIT);
  if (typeof ResizeObserver === 'undefined' || typeof MutationObserver === 'undefined') return () => undefined;
  let frame = 0;
  let width = -1;
  const now = () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    width = strip.clientWidth;
    const whole = body.clientHeight;
    const top = strip.getBoundingClientRect().top;
    const parts = pieces(strip).filter((el) => el.offsetParent !== null);
    if (whole === 0 || parts.length === 0) return;
    const row = parseFloat(getComputedStyle(strip).minHeight) || 0;
    const least = (el: HTMLElement) => el.getBoundingClientRect().bottom - top;
    // Fitted and measured with its rows, whichever way it is drawn now:
    // what it is kept to does not depend on what it was.
    delete strip.dataset.rows;
    fitRow(strip, STRIP_FIT);
    const strips = strip.getBoundingClientRect().height;
    const dock = [...body.children].find((el) => el.classList.contains('cv-panel'));
    const right = body.classList.contains('is-dock-right');
    const below = !dock || right ? 0 : dock.classList.contains('is-collapsed') ? dock.getBoundingClientRect().height : 'dock' as const;
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 13;
    const fit = diagramRoom({ body: whole, rem, strip: strips, row, below });
    if (fit.oneRow) strip.dataset.rows = 'one';
    // Past the first row by its middle: the rows overlap by a hair.
    const over = parts.map((el) => {
      const r = el.getBoundingClientRect();
      return fit.oneRow && (r.top + r.bottom) / 2 - top > row;
    });
    if (fit.oneRow) strip.style.setProperty('--strip-rows', `${Math.ceil(Math.max(...parts.map(least)) + 2)}px`);
    parts.forEach((el, i) => el.toggleAttribute('data-over', over[i]));
    body.style.setProperty('--main-least', `${fit.main}px`);
  };
  const soon = () => {
    if (!frame) frame = requestAnimationFrame(now);
  };
  // A new width is fitted before it is drawn; a height may be this fit's
  // own doing, and waits for the next frame.
  const resized = new ResizeObserver(() => (strip.clientWidth === width ? soon() : now()));
  resized.observe(body);
  resized.observe(strip);
  if (strip.parentElement) resized.observe(strip.parentElement);
  // Controls that come and go. Not attributes: the fit is one.
  const changed = new MutationObserver(soon);
  changed.observe(strip, { childList: true, subtree: true });
  now();
  return () => {
    if (frame) cancelAnimationFrame(frame);
    resized.disconnect();
    changed.disconnect();
    body.style.removeProperty('--main-least');
  };
}
