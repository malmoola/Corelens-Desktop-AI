/**
 * Where a device a result names is drawn, if it is: by its name or by one
 * of its addresses, on the page in front first and then on the others,
 * and the link on the named port of it where one is drawn. A result about
 * a device nobody drew has no place, and the panel says so rather than
 * moving the canvas to something else. Pure, so the matching is tested
 * without a canvas.
 */
import { shortPortLabel } from './portLabels';
import type { ProjectPage } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';
import { standsForDevice } from './deviceKind';

export interface DiagramPlace {
  pageId: string;
  nodeId: string;
  data: DeviceNodeData;
  /** The link drawn on the asked port of it, or null when none is (or no
   *  port was asked about). */
  edgeId: string | null;
}

const fold = (s: string | null | undefined) => (s ?? '').trim().toLowerCase();

/** Two port names for one port: `GigabitEthernet1/0/1` is `Gi1/0/1`. A
 *  label may name more than one port (a bundle and its members), so any of
 *  its words will do. */
export function samePort(label: string | null | undefined, port: string): boolean {
  const want = fold(shortPortLabel(port));
  if (!want) return false;
  const words = fold(shortPortLabel(label ?? '')).split(/[\s,;()[\]]+/);
  return words.includes(want);
}

/** The link drawn on a port of a device on its page, or null when none is. */
export function edgeOnPort(page: Pick<ProjectPage, 'edges'>, nodeId: string, port: string | null | undefined): string | null {
  if (!port || !port.trim()) return null;
  const edge = page.edges.find((e) => {
    const d = (e.data ?? {}) as Partial<LinkData>;
    return (e.source === nodeId && samePort(d.sourcePortLabel, port)) || (e.target === nodeId && samePort(d.targetPortLabel, port));
  });
  return edge?.id ?? null;
}

const pageOfCache = new WeakMap<readonly ProjectPage[], Map<string, string>>();

/**
 * The page each drawn device is on, by the device's id. Built once for a
 * list of pages and kept while that list is the document's, so a table of
 * thousands of rows asks for a row's page without walking the pages again.
 */
export function pageOfNode(pages: readonly ProjectPage[]): Map<string, string> {
  let map = pageOfCache.get(pages);
  if (!map) {
    map = new Map();
    for (const page of pages) for (const n of page.nodes) if (n.type === 'device' && !map.has(n.id)) map.set(n.id, page.id);
    pageOfCache.set(pages, map);
  }
  return map;
}

/** The drawn device a result is about, and the link on its port. */
export function findOnDiagram(
  pages: readonly ProjectPage[],
  activePageId: string,
  who: { name?: string | null; address?: string | null },
  port?: string | null,
): DiagramPlace | null {
  const name = fold(who.name);
  const address = fold(who.address);
  if (!name && !address) return null;
  const ordered = [...pages].sort((a, b) => Number(b.id === activePageId) - Number(a.id === activePageId));
  for (const page of ordered) {
    const node = page.nodes.find((n) => {
      if (!standsForDevice(n)) return false;
      const d = n.data as DeviceNodeData;
      if (name && (fold(d.hostname) === name || fold(d.label) === name)) return true;
      return !!address && (d.addresses ?? []).some((a) => fold(a.address) === address);
    });
    if (!node) continue;
    return { pageId: page.id, nodeId: node.id, data: node.data as DeviceNodeData, edgeId: edgeOnPort(page, node.id, port) };
  }
  return null;
}
