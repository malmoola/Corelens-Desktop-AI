/**
 * Which link the pointer is on, so it can be marked, and which device.
 *
 * The pointer lands on the link's band in the label layer, which has to sit
 * above the node layer to be clickable, while the line is drawn in the edge
 * layer below it; the line is never `:hover`. One shared value says which
 * link it is, for the mark and for the port chips that wait to be pointed at.
 *
 * Deliberately not in the app store: this changes on every pointer move across
 * a diagram, and putting it there would put a hover into the undo history and
 * into every save.
 */

import { createElement, useSyncExternalStore } from 'react';

let traced: string | null = null;
const listeners = new Set<() => void>();

/** Marks the link under the pointer, or clears it with `null`. */
export function setTraced(id: string | null): void {
  if (traced === id) return;
  traced = id;
  for (const l of listeners) l();
}

// Any press ends tracing: pointing at a link and then pressing to pan
// or drag would keep that link marked for as long as the button was held.
// Nothing re-traces until the pointer next enters a link with no button down.
if (typeof window !== 'undefined') {
  window.addEventListener('pointerdown', () => setTraced(null), true);
}

export function tracedEdge(): string | null {
  return traced;
}

let pointed: string | null = null;

/** Names the device under the pointer, or none with `null`: the port chips
 *  kept for hovering show at that device's end of each of its links. */
export function setPointed(id: string | null): void {
  if (pointed === id) return;
  pointed = id;
  for (const l of listeners) l();
}

export function pointedDevice(): string | null {
  return pointed;
}

export function subscribeTraced(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Marks the traced link, and only it, as a single stylesheet rule.
 *
 * Pointing at a link changes the look of that link and nothing else. It used
 * to fade every other link as well; on a dense page a hand moving across it
 * crosses a link every few pixels, and the whole drawing flickered between
 * drawn and washed out for as long as the pointer moved. The mark is the
 * link's own clickable band showing in the selection colour, the way a
 * device's ring band shows, and the port chips kept for hovering show for it.
 *
 * One rule rather than a value each link reads, so pointing at a link
 * re-renders none of them.
 */
export function TraceMark() {
  const id = useSyncExternalStore(subscribeTraced, tracedEdge, tracedEdge);
  const device = useSyncExternalStore(subscribeTraced, pointedDevice, pointedDevice);
  if (id === null && device === null) return null;
  const rules: string[] = [];
  if (id !== null) {
    const quoted = JSON.stringify(id);
    rules.push(
      `.cv-edge-hit path[data-id=${quoted}] { stroke: var(--canvas-accent); stroke-opacity: 0.22; }`,
      // Port chips kept for hovering show for the link being pointed at.
      `.cv-edge-port:is(.is-crowded, .is-on-hover)[data-edge=${quoted}] { visibility: visible !important; }`,
    );
  }
  if (device !== null) {
    // And at the device being pointed at, as they do at one selected: the
    // chip at its end of each of its links, where there is room for it.
    rules.push(`.cv-edge-port.is-on-hover:not(.is-crowded)[data-node=${JSON.stringify(device)}] { visibility: visible !important; }`);
  }
  return createElement('style', null, rules.join(''));
}
