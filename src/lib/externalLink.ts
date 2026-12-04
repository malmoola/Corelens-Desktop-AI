/**
 * A link out of the application, opened in the system's browser.
 *
 * A link with `target="_blank"` asks for a new window. A browser opens a
 * tab; the installed application refuses every new window but its own dock,
 * so such a link did nothing and said nothing. There is one command that
 * opens an address outside, the one links on devices and notes use, and a
 * link in the application's own text goes through it too.
 */
import type { MouseEvent } from 'react';

import { ipc, isDesktop } from './ipc';
import { useStore } from '../state/store';

function openInBrowser(url: string) {
  ipc.openExternalUrl(url).catch((err: unknown) => {
    useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
  });
}

/** For an anchor's `onClick`. In a browser the anchor is left to itself. */
export function openOutside(e: MouseEvent<HTMLAnchorElement>) {
  if (!isDesktop) return;
  e.preventDefault();
  openInBrowser(e.currentTarget.href);
}

/** Where React Flow's credit on the canvas leads. */
export const REACT_FLOW_SITE = 'https://reactflow.dev';

/**
 * For the canvas's click and middle-click handlers: a click on React Flow's credit opens its
 * site in the system's browser and never in this window. The credit is
 * React Flow's own anchor, so it is caught on the way down rather than
 * given a handler of its own, and the address opened is this one, not
 * whatever the anchor happens to say. Any other click passes untouched.
 */
export function openAttribution(e: MouseEvent<HTMLElement>) {
  const target = e.target as Element | null;
  if (!target?.closest?.('.react-flow__attribution')) return;
  // The middle button asks for a new window as well, and opens the same
  // way; the right one is left to the menu.
  if (e.button !== 0 && e.button !== 1) return;
  e.preventDefault();
  if (isDesktop) openInBrowser(REACT_FLOW_SITE);
  else window.open(REACT_FLOW_SITE, '_blank', 'noopener,noreferrer');
}
