/**
 * A press the engine told as `mousedown` alone is told as `pointerdown` too.
 */
import { describe, expect, it } from 'vitest';

import { mendLostPresses } from './lostPress';

/** An event with the fields given, as a browser's would have them. */
const event = (type: string, fields: Record<string, unknown> = {}) => Object.assign(new Event(type, { bubbles: true, cancelable: true }), fields);
class FakePointer extends Event {
  constructor(type: string, init: PointerEventInit) {
    super(type, { bubbles: init.bubbles, cancelable: init.cancelable });
    const { pointerId, pointerType, button, buttons, clientX, clientY } = init;
    Object.assign(this, { pointerId, pointerType, button, buttons, clientX, clientY });
  }
}
const mouse = { button: 0, buttons: 1, clientX: 40, clientY: 60 };

/** A window whose events all land on it, and what a page listening hears. */
function rig(refuse = false) {
  const win = Object.assign(new EventTarget(), { PointerEvent: FakePointer as unknown as typeof PointerEvent });
  const stop = mendLostPresses(win as never, () => true);
  const heard: (Event & { pointerId?: number; clientX?: number; buttons?: number })[] = [];
  for (const type of ['pointerdown', 'mousedown']) win.addEventListener(type, (e) => {
    heard.push(e as never);
    if (refuse && type === 'pointerdown') e.preventDefault();
  });
  return { win, stop, heard, types: () => heard.splice(0).map((e) => e.type) };
}

describe('a press told as mousedown alone', () => {
  it('is given the pointerdown it had none of, first, at the same place and with the mouse\'s own id', () => {
    const { win, heard } = rig();
    win.dispatchEvent(event('pointermove', { pointerType: 'mouse', pointerId: 7 }));
    win.dispatchEvent(event('mousedown', mouse));
    expect(heard.map((e) => e.type)).toEqual(['pointerdown', 'mousedown']);
    expect(heard[0]).toMatchObject({ pointerId: 7, clientX: 40, clientY: 60, button: 0, buttons: 1, pointerType: 'mouse' });
  });

  it('goes no further as mousedown where its pointerdown was refused', () => {
    const { win, types } = rig(true);
    win.dispatchEvent(event('mousedown', mouse));
    expect(types()).toEqual(['pointerdown']);
  });

  it('is told once: a press with its own pointerdown is left as it is, and so is the next', () => {
    const { win, types } = rig();
    for (let i = 0; i < 2; i += 1) {
      win.dispatchEvent(event('pointerdown', { pointerId: 1 }));
      win.dispatchEvent(event('mousedown', mouse));
      expect(types()).toEqual(['pointerdown', 'mousedown']);
    }
    // The press after a drag, and the one after that, which is told in full.
    win.dispatchEvent(event('mousedown', mouse));
    expect(types()).toEqual(['pointerdown', 'mousedown']);
    win.dispatchEvent(event('pointerdown', { pointerId: 1 }));
    win.dispatchEvent(event('mousedown', mouse));
    expect(types()).toEqual(['pointerdown', 'mousedown']);
  });

  it('is not made of a second button pressed while a first is held, which has none in any engine', () => {
    const { win, types } = rig();
    win.dispatchEvent(event('mousedown', { ...mouse, button: 2, buttons: 3 }));
    expect(types()).toEqual(['mousedown']);
    win.dispatchEvent(event('mousedown', { ...mouse, button: 2, buttons: 2 }));
    expect(types()).toEqual(['pointerdown', 'mousedown']);
  });

  it('is not made of a mousedown sent by a script', () => {
    const win = Object.assign(new EventTarget(), { PointerEvent: FakePointer as unknown as typeof PointerEvent });
    mendLostPresses(win as never);
    let downs = 0;
    win.addEventListener('pointerdown', () => { downs += 1; });
    win.dispatchEvent(event('mousedown', mouse));
    expect(downs).toBe(0);
  });

  it('is left alone once mending is stopped', () => {
    const { win, stop, types } = rig();
    stop();
    win.dispatchEvent(event('mousedown', mouse));
    expect(types()).toEqual(['mousedown']);
  });
});
