/**
 * Where a step that was undone or done again shows, when that is not the
 * diagram.
 *
 * Undo works over the whole project, the racks and the address register as
 * well as the pages. Pressed on the diagram after work in the racks it took
 * the steps back one by one with nothing on the screen changing, and nothing
 * said, as if the key were dead. The step itself shows on the screen it was
 * taken on; anywhere else it is said, with what it was about.
 */
import type { HistoryEntry, ProjectPage, TopoNode } from '../state/store';

export type StepPlace = 'racks' | 'register' | 'checks' | 'lifecycle';

export interface StepSeen {
  where: StepPlace;
  /** The names of what it changed, where it has any. */
  names: string[];
}

/** What of a device is only how it stands in a rack. */
const RACKED: ReadonlySet<string> = new Set([
  'rack', 'rackU', 'rackUnits', 'rackFace', 'rackDepth', 'rackSide', 'rackColour', 'airflow', 'powerW', 'weightKg', 'depthMm', 'powerFeeds',
]);
/** What of an object is only how it is being looked at. */
const VIEWED: ReadonlySet<string> = new Set(['selected', 'measured', 'dragging', 'resizing']);

function differs(a: object, b: object, ignored: ReadonlySet<string>): boolean {
  const x = a as Record<string, unknown>;
  const y = b as Record<string, unknown>;
  return [...new Set([...Object.keys(x), ...Object.keys(y)])].some((k) => x[k] !== y[k] && !ignored.has(k));
}

/** The devices of a page that changed only in their rack, or null when
 *  anything drawn on it changed. */
function rackedOnly(a: ProjectPage, b: ProjectPage | undefined): TopoNode[] | null {
  if (a === b) return [];
  if (!b || a.nodes.length !== b.nodes.length || a.edges.length !== b.edges.length) return null;
  if (differs(a, b, new Set(['nodes', 'edges', 'canvas']))) return null;
  if (differs(a.canvas, b.canvas, new Set(['sheetRect']))) return null;
  if (a.edges.some((e, i) => e !== b.edges[i] && differs(e, b.edges[i]!, VIEWED))) return null;
  const moved: TopoNode[] = [];
  for (const [i, n] of a.nodes.entries()) {
    const m = b.nodes[i]!;
    if (n === m || !differs(n, m, VIEWED)) continue;
    if (differs(n, m, new Set([...VIEWED, 'data'])) || differs(n.data, m.data, RACKED)) return null;
    moved.push(n);
  }
  return moved;
}

/** Where the difference between two states of a project shows, or null
 *  when it is on a page of the diagram, or there is none. */
export function stepShows(before: HistoryEntry, after: HistoryEntry): StepSeen | null {
  if (before.pages.length !== after.pages.length) return null;
  const there = new Map(after.pages.map((p) => [p.id, p]));
  const racked: TopoNode[] = [];
  for (const p of before.pages) {
    const only = rackedOnly(p, there.get(p.id));
    if (only === null) return null;
    racked.push(...only);
  }
  if (racked.length > 0 || before.racks !== after.racks || before.stacks !== after.stacks || before.deviceTemplates !== after.deviceTemplates) {
    const was = new Map((before.racks ?? []).map((r) => [r.id, r]));
    const now = new Map((after.racks ?? []).map((r) => [r.id, r]));
    const racks = [...new Set([...was.keys(), ...now.keys()])]
      .filter((id) => was.get(id) !== now.get(id))
      .map((id) => (now.get(id) ?? was.get(id))!.name);
    const names = racked.map((n) => String((n.data as { label?: unknown }).label ?? ''));
    return { where: 'racks', names: [...new Set([...names, ...racks])].filter(Boolean) };
  }
  if (before.ipam !== after.ipam) return { where: 'register', names: [] };
  if (before.lifecycle !== after.lifecycle) return { where: 'lifecycle', names: [] };
  if (before.probes !== after.probes || before.intentRules !== after.intentRules || before.assertions !== after.assertions) return { where: 'checks', names: [] };
  return null;
}

/** As many names as a line has room for, and how many more there are. */
export function namesSaid(names: readonly string[], more: (count: number) => string, most = 3): string {
  const shown = names.slice(0, most).join(', ');
  return names.length > most ? `${shown} ${more(names.length - most)}` : shown;
}
