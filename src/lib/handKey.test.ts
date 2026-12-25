/**
 * Space is two keys.
 *
 * Held over the diagram it is the hand that grabs it; on a button the
 * keyboard was moved to it is how the button is pressed. The hand used to
 * take every Space pressed anywhere in an open project, so no button, tab
 * or menu could be pressed from the keyboard with it, and it did not turn
 * the page while presenting.
 */
import { describe, expect, it } from 'vitest';

import { diagramCover, focusMoves, spaceIs, type Cover } from './handKey';

/** An element that is inside whatever the given selectors name. */
const inside = (...within: string[]) => ({
  closest: (selector: string) => (selector.split(',').some((s) => within.includes(s.trim())) ? {} : null),
}) as never;
const page = (...has: string[]) => ({
  querySelector: (selector: string) => (selector.split(',').some((s) => has.includes(s.trim())) ? {} : null),
}) as never;
const diagram = { registerOpen: false, toolsOpen: false, helpOpen: false };
const clear: Cover = { elsewhere: false, over: false };

describe('how the focus last moved', () => {
  it('is by the keyboard when a key moved it, and by the pointer when a click did', () => {
    const moves = focusMoves();
    expect(moves.by()).toBe('pointer');
    moves.key();
    moves.focused();
    expect(moves.by()).toBe('keyboard');
    moves.pointer();
    moves.focused();
    expect(moves.by()).toBe('pointer');
  });

  it('stays with the pointer for a button clicked and then left focused while keys are pressed', () => {
    // Clicked with the mouse, then the arrows nudge a device and Space is
    // held to move the diagram: no key moved the focus, so it is still the
    // click's.
    const moves = focusMoves();
    moves.pointer();
    moves.focused();
    moves.key();
    moves.key();
    expect(moves.by()).toBe('pointer');
  });

  it('goes back to the pointer as soon as the pointer is used, wherever the focus stays', () => {
    const moves = focusMoves();
    moves.key();
    moves.focused();
    expect(moves.by()).toBe('keyboard');
    // A press on the diagram, which takes no focus of its own.
    moves.pointer();
    expect(moves.by()).toBe('pointer');
  });
});

describe('whether the diagram is what is in use', () => {
  it('is not from another screen, with the diagram behind it', () => {
    expect(diagramCover(inside(), { ...diagram, registerOpen: true }, page())).toEqual({ elsewhere: true, over: false });
    expect(diagramCover(inside(), { ...diagram, toolsOpen: true }, page()).elsewhere).toBe(true);
    expect(diagramCover(inside(), { ...diagram, helpOpen: true }, page()).elsewhere).toBe(true);
  });

  it('is not under a menu the keyboard is in, nor under a dialog', () => {
    expect(diagramCover(inside('.cv-menu'), diagram, page())).toEqual({ elsewhere: false, over: true });
    // The assistant's chat lies over the diagram, or stands beside it: a key
    // pressed in it is not the diagram's.
    expect(diagramCover(inside('.cv-ai-chat'), diagram, page())).toEqual({ elsewhere: false, over: true });
    expect(diagramCover(inside('[role="listbox"]'), diagram, page()).over).toBe(true);
    expect(diagramCover(inside(), diagram, page('.cv-modal')).over).toBe(true);
    expect(diagramCover(null, diagram, page('[aria-modal="true"]')).over).toBe(true);
  });

  it('is otherwise', () => {
    expect(diagramCover(inside('button'), diagram, page())).toEqual(clear);
    expect(diagramCover(null, diagram, page())).toEqual(clear);
  });
});

describe('Space', () => {
  const on = (target: unknown, focusedBy: 'keyboard' | 'pointer', more: Partial<{ cover: Cover; presenting: boolean }> = {}) =>
    spaceIs({ cover: clear, presenting: false, target: target as never, focusedBy, ...more });

  it('is the hand when the keyboard is on nothing that Space presses', () => {
    expect(on(null, 'pointer')).toBe('hand');
    expect(on(inside(), 'keyboard')).toBe('hand');
    // A device or a link the keyboard is on is part of the diagram.
    expect(on(inside('[role="group"]'), 'keyboard')).toBe('hand');
  });

  it('presses the control the keyboard was moved to instead', () => {
    for (const control of ['button', 'a[href]', 'summary', '[role="button"]', '[role="tab"]', '[role="menuitem"]', '[role="menuitemcheckbox"]', '[role="menuitemradio"]', '[role="checkbox"]', '[role="switch"]', '[role="option"]', '[role="radio"]']) {
      expect(on(inside(control), 'keyboard'), control).toBe('press');
    }
  });

  it('is still the hand over a button that only kept the focus after a click', () => {
    expect(on(inside('button'), 'pointer')).toBe('hand');
    expect(on(inside('summary'), 'pointer')).toBe('hand');
    expect(on(inside('[role="tab"]'), 'pointer')).toBe('hand');
  });

  it('is never the hand on another screen or under a menu or a dialog: a press on a control, however it came by the focus, and otherwise the browser\'s', () => {
    const elsewhere = { cover: { elsewhere: true, over: false } };
    const over = { cover: { elsewhere: false, over: true } };
    expect(on(inside('button'), 'pointer', elsewhere)).toBe('press');
    expect(on(inside('summary'), 'keyboard', elsewhere)).toBe('press');
    expect(on(null, 'pointer', elsewhere)).toBe('unused');
    expect(on(inside('button'), 'pointer', over)).toBe('press');
    expect(on(inside(), 'keyboard', over)).toBe('unused');
  });

  it('turns the page while presenting, unless the keyboard is on a control', () => {
    expect(on(null, 'pointer', { presenting: true })).toBe('page');
    expect(on(inside(), 'keyboard', { presenting: true })).toBe('page');
    expect(on(inside('button'), 'pointer', { presenting: true })).toBe('press');
    // Another screen over a presentation is still another screen.
    expect(on(null, 'pointer', { presenting: true, cover: { elsewhere: true, over: false } })).toBe('unused');
  });
});
