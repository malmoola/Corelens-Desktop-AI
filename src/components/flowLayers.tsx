/**
 * React Flow's two portals into its viewport, with their element found once.
 *
 * React Flow's own `ViewportPortal` and `EdgeLabelRenderer` find the element
 * they draw into with `querySelector`, inside a selector on React Flow's
 * store, so the search runs again on every change to that store: every frame
 * of a pan or a zoom. The viewport's portal comes after every link, label
 * and device in the document, and each of those searches walked all of them.
 * These keep the element they found and look again only while there is none
 * or it has left the document.
 */
import type { ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { useStore as useFlowStore, type ReactFlowState } from '@xyflow/react';

const found = new WeakMap<HTMLElement, Map<string, Element>>();

/** The element matching `selector` inside the flow's root, kept per root. */
export function layerIn(root: HTMLElement | null, selector: string): Element | null {
  if (!root) return null;
  let known = found.get(root);
  if (!known) {
    known = new Map();
    found.set(root, known);
  }
  const kept = known.get(selector);
  if (kept?.isConnected) return kept;
  const now = root.querySelector(selector);
  if (now) known.set(selector, now);
  else known.delete(selector);
  return now;
}

const viewportLayer = (s: ReactFlowState) => layerIn(s.domNode, '.react-flow__viewport-portal');
const labelLayer = (s: ReactFlowState) => layerIn(s.domNode, '.react-flow__edgelabel-renderer');

/** Draws its children in the viewport, in the diagram's own coordinates,
 *  above the devices: what React Flow's `ViewportPortal` does. */
export function ViewportPortal({ children }: { children: ReactNode }) {
  const layer = useFlowStore(viewportLayer);
  return layer ? createPortal(children, layer) : null;
}

/** Draws its children in the links' label layer, between the links and the
 *  devices: what React Flow's `EdgeLabelRenderer` does. */
export function EdgeLabelRenderer({ children }: { children: ReactNode }) {
  const layer = useFlowStore(labelLayer);
  return layer ? createPortal(children, layer) : null;
}
