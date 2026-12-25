/**
 * What the start screen works out for itself: the name a mapped network's
 * project is born with, a sample's thumbnail drawn from its own nodes, and
 * how projects are searched and grouped under their workspaces.
 */
import type { ProjectDocument } from '../state/store';
import type { ProjectMeta } from '../types/domain';
import { DEVICE_FAMILY, type DeviceFamily } from '../theme';
import { workspaceOf, type Workspace, type WorkspaceSettings, type WorkspaceTree } from './workspaces';

const IPV4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;

/**
 * The name a project started from a seed is given: the seed's /24 when it
 * is an IPv4 address (the subnet a first crawl is usually about), the name
 * itself when it is a hostname, and the date either way — so a second map
 * of the same network the next week is a different project at a glance.
 */
export function mapProjectName(seed: string, when: Date): string {
  const first = seed.split(/[\s,;]+/).find(Boolean) ?? '';
  const m = IPV4.exec(first);
  const where = m && m.slice(1).every((o) => Number(o) <= 255) ? `${m[1]}.${m[2]}.${m[3]}.0/24` : first;
  // Fixed on purpose, whatever the Times setting: this is part of a name the
  // project keeps, not a time shown, and a name that changed its form with a
  // display setting would file two maps of one week under different patterns.
  const date = when.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' });
  return where ? `${where} — ${date}` : `New network — ${date}`;
}

/** A seed worth starting from: an address or a name, nothing else. */
export function isSeed(text: string): boolean {
  const first = text.trim();
  if (!first || /\s/.test(first)) return false;
  const m = IPV4.exec(first);
  if (m) return m.slice(1).every((o) => Number(o) <= 255);
  return /^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$/.test(first);
}

export interface Thumb {
  width: number;
  height: number;
  dots: { x: number; y: number; family: DeviceFamily }[];
  lines: { x1: number; y1: number; x2: number; y2: number }[];
}

/**
 * A sample's picture, from the sample itself: each device a dot in its
 * family's colour where it sits, each link a line between two of them,
 * scaled into the card. No artwork — the shape of the network is the
 * picture.
 */
export function sampleThumb(doc: ProjectDocument, width = 280, height = 120, pad = 10): Thumb {
  const page = doc.pages.find((p) => p.id === doc.activePageId) ?? doc.pages[0];
  if (!page) return { width, height, dots: [], lines: [] };
  const devices = page.nodes.filter((n) => n.type === 'device' && (n.data as { deviceType?: string }).deviceType !== 'text' && (n.data as { deviceType?: string }).deviceType !== 'zone');
  if (devices.length === 0) return { width, height, dots: [], lines: [] };
  const centre = (n: (typeof devices)[number]) => ({
    x: n.position.x + (n.width ?? 76) / 2,
    y: n.position.y + (n.height ?? 76) / 2,
  });
  const at = new Map(devices.map((n) => [n.id, centre(n)]));
  const xs = [...at.values()].map((p) => p.x);
  const ys = [...at.values()].map((p) => p.y);
  const minX = Math.min(...xs);
  const minY = Math.min(...ys);
  const spanX = Math.max(1, Math.max(...xs) - minX);
  const spanY = Math.max(1, Math.max(...ys) - minY);
  const k = Math.min((width - pad * 2) / spanX, (height - pad * 2) / spanY);
  // Centred in the card at the one scale both directions allow.
  const ox = (width - spanX * k) / 2;
  const oy = (height - spanY * k) / 2;
  const place = (p: { x: number; y: number }) => ({ x: Math.round((ox + (p.x - minX) * k) * 10) / 10, y: Math.round((oy + (p.y - minY) * k) * 10) / 10 });
  const dots = devices.map((n) => ({ ...place(at.get(n.id)!), family: DEVICE_FAMILY[(n.data as { deviceType: string }).deviceType] ?? 'physical' }));
  const lines = page.edges
    .filter((e) => at.has(e.source) && at.has(e.target))
    .map((e) => {
      const a = place(at.get(e.source)!);
      const b = place(at.get(e.target)!);
      return { x1: a.x, y1: a.y, x2: b.x, y2: b.y };
    });
  return { width, height, dots, lines };
}

/**
 * Whether a project answers a search: by its name, customer, site or
 * ticket, or by the name of the workspace it is in. `needle` is already
 * trimmed and lower-cased; an empty one matches everything.
 */
export function matchesSearch(p: Pick<ProjectMeta, 'name' | 'customer' | 'site' | 'ticket'>, workspaceName: string, needle: string): boolean {
  if (!needle) return true;
  return [p.name, p.customer, p.site, p.ticket, workspaceName].some((v) => (v ?? '').toLowerCase().includes(needle));
}

export interface WorkspaceGroup {
  workspace: Workspace;
  projects: ProjectMeta[];
}

/**
 * The projects under their workspaces, in the workspaces' own order
 * (Unassigned first, then by name) and each group in the order the
 * projects came. A workspace with none of these projects is left out
 * unless `keep` says to show it anyway, as the one chosen in the rail or
 * one whose own name was searched for.
 */
export function groupByWorkspace(projects: ProjectMeta[], tree: WorkspaceTree, keep: (w: Workspace) => boolean = () => false): WorkspaceGroup[] {
  const by = new Map<string, ProjectMeta[]>();
  for (const p of projects) {
    const id = workspaceOf(tree, p.id);
    by.set(id, [...(by.get(id) ?? []), p]);
  }
  return tree.workspaces
    .map((workspace) => ({ workspace, projects: by.get(workspace.id) ?? [] }))
    .filter((g) => g.projects.length > 0 || keep(g.workspace));
}

/** What stands under a workspace's heading where no project of it is listed. */
export type EmptyGroup = 'empty' | 'allArchived' | 'inFolders' | 'elsewhere' | 'noneArchived';

/**
 * Which of them is true. `held` is how many projects the workspace has that
 * are not archived, wherever they are filed; `below`, how many of those are
 * in folders under the one open; `shelved`, how many it has archived. Said as "no project yet", a workspace whose
 * projects had all been filed looked empty beside a rail that counted them.
 * A search that finds nothing says so itself.
 */
export function emptyGroupSays(at: { held: number; below: number; shelved: number; archived: boolean; searching: boolean }): EmptyGroup | null {
  const none = at.shelved > 0 ? 'allArchived' : 'empty';
  if (at.searching) return at.held === 0 && !at.archived ? none : null;
  if (at.archived) return 'noneArchived';
  if (at.held === 0) return none;
  return at.below > 0 ? 'inFolders' : 'elsewhere';
}

/** How many projects each workspace holds. */
export function workspaceCounts(projects: Pick<ProjectMeta, 'id'>[], tree: WorkspaceTree): Record<string, number> {
  const out: Record<string, number> = Object.fromEntries(tree.workspaces.map((w) => [w.id, 0]));
  for (const p of projects) {
    const id = workspaceOf(tree, p.id);
    out[id] = (out[id] ?? 0) + 1;
  }
  return out;
}

/**
 * What moving a project from one workspace to another changes, for the
 * question asked before it moves:
 *
 * - `leavesLogins`: the logins kept for every project of the workspace it
 *   leaves are no longer reachable from it, said only where it keeps some;
 * - `sharedLogins`: those of the workspace it joins are, said only where
 *   it keeps some (Unassigned keeps none). A count that could not be read
 *   (`null`) says neither: nothing is claimed that is not known;
 * - `bridgeAllowed`: an assistant connected through the bridge may use the
 *   workspace it joins;
 * - `notLocalOnly`: the workspace it joins is not local only and nothing
 *   else keeps the chat on this computer; `leavesLocalOnly` as well when
 *   the one it leaves was;
 * - `appLocalOnly`: the workspace it joins is not local only, but this
 *   computer's switch still is;
 * - `settingsUnknown`: the joined workspace's settings could not be read,
 *   so none of the above about them can be said.
 */
export type MoveNote = 'leavesLogins' | 'sharedLogins' | 'bridgeAllowed' | 'notLocalOnly' | 'leavesLocalOnly' | 'appLocalOnly' | 'settingsUnknown';

export function moveNotes(args: {
  from: Workspace;
  to: Workspace;
  fromSettings: WorkspaceSettings | null;
  toSettings: WorkspaceSettings | null;
  /** How many logins each keeps for all its projects; null when unread. */
  fromLogins: number | null;
  toLogins: number | null;
  appLocalOnly: boolean;
}): MoveNote[] {
  const { from, to, fromSettings, toSettings, fromLogins, toLogins, appLocalOnly } = args;
  const notes: MoveNote[] = [];
  if (!from.unassigned && (fromLogins ?? 0) > 0) notes.push('leavesLogins');
  if (!to.unassigned && (toLogins ?? 0) > 0) notes.push('sharedLogins');
  if (!toSettings) {
    notes.push('settingsUnknown');
    return notes;
  }
  if (toSettings.mcpAllowed === '1') notes.push('bridgeAllowed');
  if (toSettings.aiLocalOnly !== '1') {
    if (appLocalOnly) notes.push('appLocalOnly');
    else {
      notes.push('notLocalOnly');
      if (fromSettings?.aiLocalOnly === '1') notes.push('leavesLocalOnly');
    }
  }
  return notes;
}
