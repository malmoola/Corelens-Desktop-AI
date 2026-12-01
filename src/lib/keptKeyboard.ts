/**
 * The keyboard kept inside whatever is drawn over the window.
 *
 * A dialog over the window says what is behind it is not in play: a click
 * meets its backdrop. The keyboard has to be told the same. Without this,
 * Tab walked out of a dialog into the fields behind it, which could then be
 * changed while the dialog was open, the very thing a question asks about
 * included.
 *
 * `ref={keepKeyboardIn}` on a dialog's box is all a dialog does. While its
 * box is in the page and shown, Tab and Shift+Tab go round what is in it,
 * and a focus that lands outside it by any other way comes back to it.
 *
 * Where two are open, the keyboard belongs to the one drawn on top, which
 * is the one later in the page (they share one layer): a question stays on
 * top of an approval that arrives under it, and the approval has the
 * keyboard again when the question is answered. A box that is in the page
 * and not shown, because the screen it belongs to is hidden, keeps nothing:
 * it must not take Tab from the screen a person is looking at.
 *
 * Only what is drawn over a dialog's backdrop uses this. The shortcut list
 * and the traceroute card lie over the diagram and leave its keys working
 * (find, the command palette), so the keyboard is not theirs to keep; the
 * command palette lies under the chat and keeps Tab in its own field.
 */

/** The boxes that are open, in the order they opened. */
const open: HTMLElement[] = [];
let listening = false;

const STOPS = 'input, button, select, textarea, a[href], summary, [tabindex]';

/** Whether an element is drawn at all: it, and everything it is in. */
const shown = (el: HTMLElement) => el.getClientRects().length > 0;

/** What Tab stops at inside a box, in order: shown, enabled, reachable. */
export function stopsIn(box: HTMLElement): HTMLElement[] {
  return [...box.querySelectorAll<HTMLElement>(STOPS)].filter(
    (el) => !el.hasAttribute('disabled') && el.tabIndex >= 0 && el.getAttribute('aria-hidden') !== 'true' && shown(el),
  );
}

/**
 * Which of two boxes is drawn over the other: the one later in the page.
 * Kept apart so it can be held by a test without a page.
 */
export function later<T>(a: T, b: T, follows: (first: T, second: T) => boolean): T {
  return follows(a, b) ? b : a;
}

/** The box that has the keyboard now, forgetting any that have gone. */
function onTop(): HTMLElement | null {
  let top: HTMLElement | null = null;
  for (let i = open.length - 1; i >= 0; i -= 1) {
    const box = open[i];
    if (!box?.isConnected) {
      open.splice(i, 1);
      continue;
    }
    if (!shown(box)) continue;
    top = top === null ? box : later(top, box, (first, second) => Boolean(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING));
  }
  return top;
}

/**
 * Where a Tab pressed at `at` goes, when it must not go where the browser
 * would send it: to the first stop from the last (or from outside), to the
 * last from the first going back. Null where the browser's own move stays
 * inside.
 */
export function nextStop(stops: HTMLElement[], at: Element | null, back: boolean, inside: boolean): HTMLElement | null {
  const first = stops[0];
  const last = stops[stops.length - 1];
  if (!first || !last) return null;
  if (!inside) return back ? last : first;
  if (back && at === first) return last;
  if (!back && at === last) return first;
  return null;
}

function onKey(e: KeyboardEvent) {
  if (e.key !== 'Tab') return;
  const box = onTop();
  if (!box) return;
  const stops = stopsIn(box);
  const at = document.activeElement;
  const inside = at instanceof Node && box.contains(at);
  if (stops.length === 0) {
    // Nothing to stop at: the keyboard still does not leave.
    e.preventDefault();
    return;
  }
  const to = nextStop(stops, at, e.shiftKey, inside);
  if (to) {
    e.preventDefault();
    to.focus();
  }
}

function onFocus(e: FocusEvent) {
  const box = onTop();
  if (!box || !(e.target instanceof Node) || box.contains(e.target)) return;
  // Behind the dialog by some other way: a script, an assistive tool, a
  // click that got through. Back to where the dialog begins.
  stopsIn(box)[0]?.focus();
}

/**
 * A dialog's box, for React's `ref`. Called with the box when it is drawn
 * and with nothing when it goes; a box that has gone is forgotten the next
 * time the keyboard is used.
 */
export function keepKeyboardIn(box: HTMLElement | null): void {
  if (!box) return;
  if (!open.includes(box)) open.push(box);
  if (!listening) {
    listening = true;
    // On the window and first, so nothing behind the dialog hears the key.
    window.addEventListener('keydown', onKey, true);
    document.addEventListener('focusin', onFocus);
  }
}
