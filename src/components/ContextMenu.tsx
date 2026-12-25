import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

export interface MenuItem {
  label: string;
  /** Not called for an item with `children`, which opens them instead. */
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
  /** Shown after the label, such as why the item is disabled. */
  note?: ReactNode;
  /** A submenu: the item opens these beside it. */
  children?: MenuItem[];
}

/** A group of items as one entry that opens them; none when it would be empty. */
export function submenu(label: string, children: MenuItem[]): MenuItem[] {
  if (children.length === 0) return [];
  if (children.length === 1) return children;
  return [{ label, onSelect: () => {}, children }];
}

interface MenuProps {
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
}

/**
 * A menu at the pointer, drawn at the top of the application and not
 * inside whatever opened it.
 *
 * Where it is opened is often a strip or a pane that scrolls, clips or has
 * a stacking order of its own, and a menu drawn inside one is cut at its
 * edge or left underneath the panel beside it: the page tabs' menu went
 * under the dock, with Delete out of reach. So it is drawn in the
 * application's own element, which is where the theme's classes are, in
 * the window it was opened in.
 */
export function ContextMenu(props: MenuProps) {
  const anchor = useRef<HTMLSpanElement>(null);
  const [host, setHost] = useState<Element | null>(null);
  useLayoutEffect(() => {
    const el = anchor.current;
    setHost(el?.closest('.cv-app') ?? el?.ownerDocument.body ?? null);
  }, []);
  return (
    <>
      <span ref={anchor} hidden />
      {host && createPortal(<Menu {...props} />, host)}
    </>
  );
}

function Menu({ x, y, items, onClose }: MenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  // Where it can actually be drawn. A menu opened near the bottom of the
  // window used to run off the edge, and the items past the edge were simply
  // unreachable — which is worst for the longest menus, the ones most likely
  // to have the item being looked for.
  const [at, setAt] = useState({ x, y });

  // Before it is painted: it stood where it was opened for a frame, its
  // last entries past the window's edge, and then jumped.
  useLayoutEffect(() => {
    const box = ref.current?.getBoundingClientRect();
    if (!box) return;
    const margin = 8;
    // Lifted rather than flipped: a menu that jumps above the pointer puts a
    // different item under the cursor than the one that was there a moment
    // ago, which is how people click the wrong thing.
    const view = ref.current?.ownerDocument.defaultView ?? window;
    const nextY = Math.max(margin, Math.min(y, view.innerHeight - box.height - margin));
    const nextX = Math.max(margin, Math.min(x, view.innerWidth - box.width - margin));
    if (nextX !== at.x || nextY !== at.y) setAt({ x: nextX, y: nextY });
  }, [x, y, at.x, at.y]);

  // The listeners are put on once and read the newest `onClose` through
  // this. Whoever opens the menu hands in a new function on every render,
  // and a listener replaced while a key is being delivered hears nothing:
  // the canvas's own Escape handler ran first, re-rendered, and the menu's
  // listener was swapped out from under the same keypress.
  const close = useRef(onClose);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  close.current = onClose;

  useEffect(() => {
    const away = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) close.current();
    };
    // Before anything else hears it, and nothing else does: Escape closes
    // what is on top, and the selection underneath is the next press's.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      e.preventDefault();
      close.current();
    };
    // The window the menu is drawn in, which is not always the main one.
    const view = ref.current?.ownerDocument.defaultView ?? window;
    view.addEventListener('mousedown', away);
    view.addEventListener('keydown', esc, true);
    ref.current?.querySelector('button')?.focus();
    return () => {
      view.removeEventListener('mousedown', away);
      view.removeEventListener('keydown', esc, true);
    };
  }, []);

  return (
    <div className="cv-menu" style={{ left: at.x, top: at.y }} ref={ref} role="menu" onKeyDown={arrows}>
      <Items items={items} onClose={onClose} />
    </div>
  );
}

/** Up and down move between a menu's own items; past the ends, round. */
function arrows(e: React.KeyboardEvent<HTMLDivElement>) {
  if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
  const here = (e.target as HTMLElement).closest('[role="menu"]');
  if (!here) return;
  const own = Array.from(here.querySelectorAll<HTMLButtonElement>(':scope > button:not(:disabled)'));
  const i = own.indexOf(e.target as HTMLButtonElement);
  if (own.length === 0) return;
  e.preventDefault();
  e.stopPropagation();
  own[(i + (e.key === 'ArrowDown' ? 1 : own.length - 1)) % own.length]?.focus();
}

/**
 * A menu's items, a submenu's beside the item that opens it. A submenu
 * opens when the pointer rests on its item, on a click, or on → or Enter,
 * and closes on ← or when another item is chosen; it sits to the right, or
 * to the left where the window has no room.
 */
function Items({ items, onClose }: { items: MenuItem[]; onClose: () => void }) {
  const [open, setOpen] = useState<number | null>(null);
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  const sub = useRef<HTMLDivElement>(null);
  const show = (i: number, focus: boolean) => {
    const b = buttons.current[i]?.getBoundingClientRect();
    if (!b) return;
    setOpen(i);
    setAt({ x: b.right - 2, y: b.top - 4 });
    if (focus) requestAnimationFrame(() => sub.current?.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus());
  };
  useLayoutEffect(() => {
    const box = sub.current?.getBoundingClientRect();
    const anchor = open === null ? undefined : buttons.current[open]?.getBoundingClientRect();
    if (!box || !anchor || !at) return;
    const view = sub.current?.ownerDocument.defaultView ?? window;
    const margin = 8;
    const x = box.right > view.innerWidth - margin ? Math.max(margin, anchor.left - box.width + 2) : at.x;
    const y = Math.max(margin, Math.min(at.y, view.innerHeight - box.height - margin));
    if (x !== at.x || y !== at.y) setAt({ x, y });
  }, [open, at]);
  return (
    <>
      {items.map((item, i) => (
        <button
          key={item.label}
          ref={(el) => {
            buttons.current[i] = el;
          }}
          type="button"
          role="menuitem"
          className={[item.danger ? 'is-danger' : '', item.children ? 'has-submenu' : '', open === i ? 'is-open' : ''].filter(Boolean).join(' ')}
          disabled={item.disabled}
          aria-haspopup={item.children ? 'menu' : undefined}
          aria-expanded={item.children ? open === i : undefined}
          onMouseEnter={() => (item.children ? show(i, false) : setOpen(null))}
          onKeyDown={(e) => {
            if (item.children && (e.key === 'ArrowRight' || e.key === 'Enter' || e.key === ' ')) {
              e.preventDefault();
              e.stopPropagation();
              show(i, true);
            }
          }}
          onClick={() => {
            if (item.children) {
              show(i, false);
              return;
            }
            item.onSelect();
            onClose();
          }}
        >
          {item.label}
          {item.note && <> {item.note}</>}
          {item.children && <span className="cv-menu-more" aria-hidden="true">›</span>}
        </button>
      ))}
      {open !== null && items[open]?.children && at && (
        <div
          className="cv-menu cv-submenu"
          role="menu"
          ref={sub}
          style={{ position: 'fixed', left: at.x, top: at.y }}
          onKeyDown={(e) => {
            if (e.key === 'ArrowLeft') {
              e.preventDefault();
              e.stopPropagation();
              const back = open;
              setOpen(null);
              buttons.current[back]?.focus();
            }
          }}
        >
          <Items items={items[open]!.children!} onClose={onClose} />
        </div>
      )}
    </>
  );
}
