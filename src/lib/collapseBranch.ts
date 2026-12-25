import { t } from '../i18n';
import { isDevice, isShape } from './deviceKind';
import { tiersFor } from './hierarchyLayout';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

/**
 * Folding away what hangs off one device.
 *
 * "I need to select device and collops, anything connected to it gets
 * collapsed, when I expand everhting expands." On a two-hundred device estate
 * a distribution switch with forty access points under it is forty icons of
 * noise while you are looking at something else.
 *
 * **Not the same as `collapse.ts`**, which folds a *grouped site* into one
 * box. This folds a *branch* of the topology into the device that holds it,
 * and the two can be used together.
 *
 * **"Anything connected to it" has to mean what hangs below it**, and that is
 * the whole of the design. Taken literally — every neighbour — collapsing an
 * access switch would swallow the core and with it the rest of the network.
 * What a reader means by collapsing a branch is the branch.
 *
 * **A view, never the document.** Nothing here deletes or moves anything; it
 * returns a set of ids to leave out of the drawing.
 */

/** Everything hanging below `id`, excluding `id` itself — it stays on the
 *  page holding the branch, and is what you click to get it back. */
export function hiddenByCollapsing(id: string, nodes: TopoNode[], edges: TopoEdge[]): Set<string> {
  return branchFolder(nodes, edges)(id);
}

/**
 * The same, with the page read once: the neighbours and the tiers are
 * built on the first call and reused, so asking for every device's branch
 * — which the auto-fold and the Arrange menu do — walks the page once per
 * device rather than once per device per device.
 */
export function branchFolder(nodes: TopoNode[], edges: TopoEdge[]): (id: string) => Set<string> {
  const ids = new Set(nodes.map((n) => n.id));
  const near = new Map<string, string[]>();
  for (const n of nodes) near.set(n.id, []);
  for (const e of edges) {
    if (!ids.has(e.source) || !ids.has(e.target)) continue;
    near.get(e.source)!.push(e.target);
    near.get(e.target)!.push(e.source);
  }

  // Which way is up. `tiersFor` is the layout's own answer — built from the
  // link direction the crawl proved and what a MAC table showed is
  // plugged into what — so a branch folds the same way the diagram is
  // already drawn, rather than inventing a second opinion about hierarchy.
  let tier: Map<string, number> | null = null;
  const tierOf = (x: string) => {
    if (!tier) {
      tier = tiersFor(
        nodes.map((n) => ({
          id: n.id,
          deviceType: (n.data as DeviceNodeData).deviceType,
          width: 0,
          height: 0,
        })),
        edges.map((e) => ({ source: e.source, target: e.target })),
      );
    }
    return tier.get(x) ?? 0;
  };
  return (id: string) => hiddenBelow(id, ids, near, tierOf);
}

function hiddenBelow(id: string, ids: Set<string>, near: Map<string, string[]>, tierOf: (x: string) => number): Set<string> {
  if (!ids.has(id)) return new Set();
  const mine = tierOf(id);

  // Walk each way out of the device separately. A direction folds when
  // everything down it is further from the top than the device is — which is
  // why collapsing an access switch cannot take the core with it, and why a
  // ring that comes back round to the core is kept rather than folded.
  //
  // A way that leads up is left as soon as it is known to: a device near
  // the bottom of a large estate is joined, through its parent, to all of
  // it, and walking all of it for every device asked about took a second
  // at five thousand. What was walked on such a way is remembered, so
  // another way out that meets it is known to lead up too.
  const hidden = new Set<string>();
  const seen = new Set<string>([id]);
  const up = new Set<string>();
  for (const first of near.get(id) ?? []) {
    if (seen.has(first)) continue;
    const branch: string[] = [];
    const queue = [first];
    seen.add(first);
    let above = false;
    walk: while (queue.length > 0) {
      const at = queue.pop()!;
      branch.push(at);
      if (tierOf(at) <= mine) {
        above = true;
        break;
      }
      for (const next of near.get(at) ?? []) {
        // The collapsed device is the wall: nothing passes through it.
        if (next === id) continue;
        if (up.has(next)) {
          above = true;
          break walk;
        }
        if (seen.has(next)) continue;
        seen.add(next);
        queue.push(next);
      }
    }
    if (above) {
      for (const x of branch) up.add(x);
      for (const x of queue) up.add(x);
      continue;
    }
    for (const x of branch) hidden.add(x);
  }
  return hidden;
}

/** Every node hidden by the collapsed devices, together.
 *
 *  Collapsing two devices on the same branch is not an error: what either one
 *  folds away stays folded, and neither collapsed device is ever hidden. */
export function hiddenByAll(collapsed: Iterable<string>, nodes: TopoNode[], edges: TopoEdge[]): Set<string> {
  const hidden = new Set<string>();
  const fold = branchFolder(nodes, edges);
  for (const id of collapsed) {
    for (const h of fold(id)) hidden.add(h);
  }
  for (const id of collapsed) hidden.delete(id);
  return hidden;
}

/** What a set of nodes is, in words: "2 devices, 1 shape". A shape and a
 *  note are not counted as devices. */
export function nodesInWords(nodes: readonly TopoNode[]): string {
  const devices = nodes.filter(isDevice).length;
  const shapes = nodes.filter(isShape).length;
  const notes = nodes.length - devices - shapes;
  return [
    devices > 0 || nodes.length === 0 ? t('plural.device', { count: devices }) : '',
    shapes > 0 ? t('plural.shape', { count: shapes }) : '',
    notes > 0 ? t('plural.note', { count: notes }) : '',
  ].filter(Boolean).join(', ');
}

/** What a collapsed device is holding. */
export function foldedNodes(id: string, nodes: TopoNode[], edges: TopoEdge[]): TopoNode[] {
  const hidden = hiddenByCollapsing(id, nodes, edges);
  return nodes.filter((n) => hidden.has(n.id));
}

/** How many devices a collapsed one is holding. */
export function foldedCount(id: string, nodes: TopoNode[], edges: TopoEdge[]): number {
  return foldedNodes(id, nodes, edges).filter(isDevice).length;
}

/** Whether collapsing this device would fold anything away, a shape or a
 *  note too. A leaf holds nothing, and offering to collapse it is offering
 *  to do nothing. */
export function worthCollapsing(id: string, nodes: TopoNode[], edges: TopoEdge[]): boolean {
  return hiddenByCollapsing(id, nodes, edges).size > 0;
}

/** The menu item's words, so it says what will happen before it happens. */
export function collapseLabel(id: string, nodes: TopoNode[], edges: TopoEdge[], collapsed: Set<string>): string {
  const what = nodesInWords(foldedNodes(id, nodes, edges));
  return collapsed.has(id) ? `Expand — ${what} hidden` : `Collapse — ${what}`;
}
