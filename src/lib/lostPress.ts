/**
 * The first press after an HTML drag, told as the press it is.
 *
 * WebKitGTK, the engine the window is drawn by on Linux, sends no `pointerup`
 * and no `pointercancel` when a press turns into an HTML drag (a shape from
 * the palette, a page tab, a device on its way to a rack). It goes on
 * counting the button as held, so the next press, a new one to whoever makes
 * it, comes as `mousedown` alone, with no `pointerdown` before it. Its moves
 * and its release are told as usual. Everything here that starts on
 * `pointerdown` missed that press: the first link drawn after a drop was not
 * made, nor the first box on empty canvas.
 *
 * So a `mousedown` no `pointerdown` came before is given one, at the same
 * element and the same place, ahead of every listener. Where that is refused
 * (`preventDefault`), the `mousedown` goes no further, as in any engine. The
 * one other `mousedown` that has no `pointerdown` of its own is that of a
 * second button pressed while a first is held, and is left alone.
 */

/** The `buttons` bit of each `button`. */
const BIT: Record<number, number> = { 0: 1, 1: 4, 2: 2, 3: 8, 4: 16 };

type Presses = Pick<Window, 'addEventListener' | 'removeEventListener'> & { PointerEvent?: typeof PointerEvent };

/** Starts mending presses for a window; returns the way to stop. `real` says
 *  whether an event is the engine's own and not one made by a script. */
export function mendLostPresses(win: Presses = window as unknown as Presses, real: (e: Event) => boolean = (e) => e.isTrusted): () => void {
  let told = false;
  // The mouse's own id, as its moves give it: what a listener captures the
  // pointer by has to be a pointer the engine knows.
  let mouse = 1;
  const down = (): void => {
    told = true;
  };
  const move = (e: Event): void => {
    const p = e as PointerEvent;
    if (p.pointerType === 'mouse') mouse = p.pointerId;
  };
  const press = (e: Event): void => {
    const had = told;
    told = false;
    if (had || !real(e)) return;
    const m = e as MouseEvent;
    if (m.buttons !== BIT[m.button]) return;
    const Make = win.PointerEvent;
    if (!Make || !m.target) return;
    const made = new Make('pointerdown', {
      bubbles: true, cancelable: true, composed: true, view: m.view, detail: 0,
      pointerId: mouse, pointerType: 'mouse', isPrimary: true, pressure: 0.5, width: 1, height: 1,
      button: m.button, buttons: m.buttons,
      clientX: m.clientX, clientY: m.clientY, screenX: m.screenX, screenY: m.screenY,
      ctrlKey: m.ctrlKey, shiftKey: m.shiftKey, altKey: m.altKey, metaKey: m.metaKey,
    });
    const taken = !m.target.dispatchEvent(made);
    told = false;
    if (taken) m.stopImmediatePropagation();
  };
  const passive = { capture: true, passive: true };
  win.addEventListener('pointerdown', down, { capture: true });
  win.addEventListener('pointermove', move, passive);
  win.addEventListener('mousedown', press, { capture: true });
  return () => {
    win.removeEventListener('pointerdown', down, { capture: true });
    win.removeEventListener('pointermove', move, passive);
    win.removeEventListener('mousedown', press, { capture: true });
  };
}
