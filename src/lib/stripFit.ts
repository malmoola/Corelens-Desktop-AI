/**
 * A row of controls fitted to the room it has.
 *
 * The canvas strip is as wide as the canvas, and the canvas is what is left
 * once the shapes, the inspector and a dock down the right have taken their
 * columns: 360 px in a 1280 px window is ordinary. The strip used to judge
 * its room by the window's width, and to clip what did not fit, so beside an
 * open dock the controls past its edge could not be reached at all. The top
 * bar had the same fault the other way round: its parts gave way all at
 * once, so the save state was cut to "Sa…" while the clock kept its room.
 *
 * A row is fitted by what it holds instead. It is drawn whole first; if
 * that does not fit, it gives way one step at a time, in the order the
 * caller names, until it does. Each step is a word in the row's `data-fit`
 * attribute and the stylesheet says what the step gives up: the least
 * needed thing first. What the last step still cannot fit is the
 * stylesheet's to deal with (the canvas strip runs on to a second row).
 *
 * Measured, not computed: which controls a row holds depends on what is
 * selected and what is running, and their widths on the interface's size.
 */

export interface RowFit {
  /** The steps of giving way, in order; each is a `data-fit` value. */
  steps: readonly string[];
  /** Whether the row, as it is drawn now, fits. */
  fits: (row: HTMLElement) => boolean;
  /** Called with the row drawn whole, before it is judged: for a length a
   *  later step needs and only the whole row shows. */
  whole?: (row: HTMLElement) => void;
  /**
   * The part of the row whose text is watched as well as its controls: a
   * name that is typed, a state that changes. Not the whole row where part
   * of it ticks (a clock) without changing width.
   */
  text?: string;
}

/** Whether a row that may run on to further rows is on one: no taller than
 *  one and a half of its own least height. */
export function onOneRow(row: HTMLElement): boolean {
  const one = parseFloat(getComputedStyle(row).minHeight);
  return !(Number.isFinite(one) && one > 0) || row.getBoundingClientRect().height <= one * 1.5;
}

/** Draws the row at the first step it fits at, or at the last. */
export function fitRow(row: HTMLElement, fit: RowFit): void {
  // Judged whole first: only then is it known whether anything need go.
  row.removeAttribute('data-fit');
  fit.whole?.(row);
  for (const step of fit.steps) {
    if (fit.fits(row)) return;
    row.setAttribute('data-fit', step);
  }
}

/**
 * Keeps `row` fitted while its width or what it holds changes. Returns what
 * stops it. Where the engine cannot report sizes the row is drawn whole.
 */
export function watchRowFit(row: HTMLElement, fit: RowFit): () => void {
  if (typeof ResizeObserver === 'undefined' || typeof MutationObserver === 'undefined') return () => undefined;
  // The part whose text is watched is watched for its width as well: it is
  // what gives way when the rest of the row grows.
  const part = fit.text ? row.querySelector<HTMLElement>(fit.text) : null;
  let width = -1;
  let partWidth = -1;
  let frame = 0;
  const now = () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    fitRow(row, fit);
    width = row.clientWidth;
    partWidth = part?.clientWidth ?? -1;
  };
  // Heights change with the fit itself; only a width is news, and not the
  // width the last fit left.
  const resized = new ResizeObserver(() => {
    if (row.clientWidth !== width || (part?.clientWidth ?? -1) !== partWidth) now();
  });
  resized.observe(row);
  if (part) resized.observe(part);
  // Controls that come and go, once for however many changed together and
  // before the next frame is drawn. Not attributes: the fit is one, and a
  // menu that opens changes nothing about the row.
  const changed = new MutationObserver(() => {
    if (!frame) frame = requestAnimationFrame(now);
  });
  changed.observe(row, { childList: true, subtree: true });
  if (part) changed.observe(part, { childList: true, characterData: true, subtree: true });
  now();
  return () => {
    if (frame) cancelAnimationFrame(frame);
    resized.disconnect();
    changed.disconnect();
  };
}
