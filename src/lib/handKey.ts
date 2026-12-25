/**
 * Space is two keys.
 *
 * Held over the diagram it is the hand that grabs it. On a button, a tab
 * or a menu item it is how that is pressed from the keyboard. Which one a
 * press is depends on where the keyboard is and how it got there, and is
 * decided here, apart from the listeners that hear the key.
 */

/** How the focus last moved. */
export type FocusMove = 'keyboard' | 'pointer';

/**
 * Remembers how the focus last moved: `key` and `pointer` are told of
 * every key and every pointer press, `focused` of every move of the focus.
 *
 * A button keeps the focus after it is clicked, and at the next key it
 * looks to the browser exactly like one reached with Tab. The difference
 * is what moved the focus there, which only its history says. Any press of
 * the pointer hands the matter back to the pointer, wherever the focus
 * stays: a press on the diagram takes no focus of its own.
 */
export function focusMoves(): { key: () => void; pointer: () => void; focused: () => void; by: () => FocusMove } {
  let input: FocusMove = 'pointer';
  let by: FocusMove = 'pointer';
  return {
    key() {
      input = 'keyboard';
    },
    pointer() {
      input = 'pointer';
      by = 'pointer';
    },
    focused() {
      by = input;
    },
    by: () => by,
  };
}

/** What Space presses when the keyboard is on it. */
const PRESSED_BY_SPACE =
  'button, a[href], summary, [role="button"], [role="tab"], [role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"], [role="checkbox"], [role="switch"], [role="option"], [role="radio"]';

/** What is between the keyboard and the diagram. */
export interface Cover {
  /** Another screen is shown, with the diagram mounted behind it. */
  elsewhere: boolean;
  /** A menu the keyboard is in, the assistant's chat with the keyboard in it,
   *  or a dialog, is open over the diagram. */
  over: boolean;
}

/** Whether the diagram is what is in use, for a key heard by the window. */
export function diagramCover(
  target: Pick<Element, 'closest'> | null,
  screens: { registerOpen: boolean; toolsOpen: boolean; helpOpen: boolean },
  page: Pick<Document, 'querySelector'>,
): Cover {
  return {
    elsewhere: screens.registerOpen || screens.toolsOpen || screens.helpOpen,
    over:
      Boolean(target?.closest?.('.cv-menu, [role="menu"], [role="listbox"], [role="dialog"]:not(.cv-drawer), .cv-ai-chat')) ||
      page.querySelector('.cv-modal-backdrop, .cv-modal, [aria-modal="true"]') !== null,
  };
}

/** What a press of Space is, where the keyboard is now. */
export type SpaceIs =
  /** The hand that grabs the diagram. */
  | 'hand'
  /** A press of the control the keyboard is on. */
  | 'press'
  /** The next page of a presentation. */
  | 'page'
  /** Nothing of the diagram's: left to the browser. */
  | 'unused';

/**
 * What Space, pressed now, is.
 *
 * The hand only where there is a diagram to grab: not on another screen,
 * not under a menu or a dialog, and not while presenting, where it turns
 * the page. And not on a control the keyboard was moved to, which it
 * presses. Over a control that only kept the focus after a click it is
 * still the hand: clicking a toolbar button and then holding Space to move
 * the diagram must not press the button a second time.
 */
export function spaceIs(now: { cover: Cover; presenting: boolean; target: Pick<Element, 'closest'> | null; focusedBy: FocusMove }): SpaceIs {
  const onControl = Boolean(now.target?.closest?.(PRESSED_BY_SPACE));
  if (now.cover.elsewhere || now.cover.over) return onControl ? 'press' : 'unused';
  if (now.presenting) return onControl ? 'press' : 'page';
  return onControl && now.focusedBy === 'keyboard' ? 'press' : 'hand';
}
