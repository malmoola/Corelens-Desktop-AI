/**
 * A menu dropped from a row of controls, kept inside the window.
 *
 * How much room there is under a row depends on where the row ends, and the
 * canvas strip runs on to a second and a third row where the canvas is
 * narrow. A height worked out in the stylesheet from the window alone takes
 * the row as one, and a menu opened from the third ran past the bottom of the
 * window with its last button in it, out of reach however far it was
 * scrolled. So the room is measured when a menu opens, and again if the
 * window changes under it, and the stylesheet's height is what it gives.
 *
 * Sideways a menu hangs from one edge of its button, and where the interface
 * is drawn large the button may be too near the window's edge for the menu's
 * width: it is then moved over by what would be outside.
 */

/** The air kept under a menu, and the least a menu is given. */
const GAP = 8;
const LEAST = 120;

/** Gives an open menu the height there is from its top to the bottom of the
 *  window, as `--menu-room`, and a place between the window's sides. */
export function giveMenuRoom(menu: HTMLElement): void {
  const room = window.innerHeight - menu.getBoundingClientRect().top - GAP;
  menu.style.setProperty('--menu-room', `${Math.max(LEAST, Math.floor(room))}px`);
  // The part of the window the row is in: beside it a chat may be docked.
  const shell = menu.closest('.cv-shell')?.getBoundingClientRect();
  const left = (shell?.left ?? 0) + GAP;
  const right = Math.min(shell?.right ?? window.innerWidth, window.innerWidth) - GAP;
  menu.style.transform = '';
  menu.style.maxWidth = `${Math.max(LEAST, Math.floor(right - left))}px`;
  const box = menu.getBoundingClientRect();
  const over = box.right > right ? right - box.right : box.left < left ? left - box.left : 0;
  if (Math.abs(over) >= 1) menu.style.transform = `translateX(${Math.round(over)}px)`;
}

/** Keeps every menu of `row` inside the window. Returns what stops it. */
export function keepMenusInWindow(row: HTMLElement): () => void {
  const fit = () => {
    for (const menu of row.querySelectorAll<HTMLElement>('details[open] > .cv-dropdown-menu')) giveMenuRoom(menu);
  };
  // A disclosure's own event, which does not bubble.
  row.addEventListener('toggle', fit, true);
  window.addEventListener('resize', fit);
  // The row may take another height a moment after the window changed, as
  // its own fit is worked out, and its menus hang from where it ends then.
  const sized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
  sized?.observe(row);
  return () => {
    sized?.disconnect();
    row.removeEventListener('toggle', fit, true);
    window.removeEventListener('resize', fit);
  };
}
