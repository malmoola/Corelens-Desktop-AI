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

/** For an anchor's `onClick`. In a browser the anchor is left to itself. */
export function openOutside(e: MouseEvent<HTMLAnchorElement>) {
  if (!isDesktop) return;
  e.preventDefault();
  const url = e.currentTarget.href;
  ipc.openExternalUrl(url).catch((err: unknown) => {
    useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
  });
}
