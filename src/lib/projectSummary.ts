/**
 * What a project card says about a project without opening it: how many
 * devices and pages it has, as of the last time it was open or saved on
 * this machine, and how its checks stood when they last ran here, with when
 * that was. Kept beside the other view preferences in localStorage, never
 * in the project, which is what travels; so an older project not opened
 * since has no line yet.
 *
 * Stopped checks say nothing: every device reads as unknown from then on,
 * and a card that counted that said "0 down" of a network with devices
 * down. So what the checks last said is kept, with its time, until they say
 * something else.
 */
import { checkedIds, countedByHealth, isDevice } from './deviceKind';
import type { HealthStatus } from '../types/domain';

export type ProjectSummary = {
  devices: number;
  links: number;
  pages: number;
  healthy: number;
  warning: number;
  down: number;
  /** Counted, and with no result of its own: not checked, or not yet
   *  answered, or taken out of the checks. */
  unknown: number;
  /** When the devices and pages were counted, ms since the epoch. */
  at: number;
  /** When the checks stood as counted here; null when none has said. */
  checkedAt: number | null;
  /** Which devices each count is about, by `markOf`, so that what was said
   *  of one deleted since goes with it. Not in a line from before this. */
  by?: Marks;
};

type Answer = 'healthy' | 'warning' | 'down';
const ANSWERS: readonly Answer[] = ['healthy', 'warning', 'down'];
type Marks = Partial<Record<Answer | 'unknown', string[]>>;

/** A device's id in a few characters: a line is kept for every project, in
 *  storage shared by them all, and an id is five times as long. */
function markOf(id: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 0x01000193);
  return (h >>> 0).toString(36);
}

const KEY = (id: string) => `corelens.summary.${id}`;

type Page = { nodes: { id: string; type?: string; data?: unknown }[]; edges: unknown[] };

/** Counts a document's pages, devices and links, and each device's status.
 *  A section, a boundary and a plain shape are no device; one a check was
 *  put on is counted by that check. */
export function summarise(
  doc: { pages?: Page[]; nodes?: Page['nodes']; edges?: unknown[]; probes?: readonly { objectId: string }[] },
  statusOf: (nodeId: string) => HealthStatus,
  at = Date.now(),
): ProjectSummary {
  const by: Record<Answer | 'unknown', string[]> = { healthy: [], warning: [], down: [], unknown: [] };
  const pages: Page[] = doc.pages ?? [{ nodes: doc.nodes ?? [], edges: doc.edges ?? [] }];
  const out: ProjectSummary = { devices: 0, links: 0, pages: pages.length, healthy: 0, warning: 0, down: 0, unknown: 0, at, checkedAt: null, by };
  const checked = checkedIds(doc.probes ?? []);
  for (const page of pages) {
    out.links += page.edges.length;
    for (const n of page.nodes) {
      if (!countedByHealth(n, checked)) continue;
      if (isDevice(n)) out.devices += 1;
      const status = statusOf(n.id);
      const s = status === 'healthy' || status === 'warning' || status === 'down' ? status : 'unknown';
      out[s] += 1;
      by[s].push(markOf(n.id));
    }
  }
  if (answered(out) > 0) out.checkedAt = at;
  return out;
}

/** How many of a summary's devices a check had an answer about. */
const answered = (s: Pick<ProjectSummary, 'healthy' | 'warning' | 'down'>): number => s.healthy + s.warning + s.down;

/** A summary with no check's answer in it, given the one before's: what is
 *  last known of each device that is still there holds. A line that does not
 *  say which devices it is about holds as a whole, while the project has as
 *  many as it counted. */
function withLastKnown(now: ProjectSummary, before: ProjectSummary | null): ProjectSummary {
  if (now.checkedAt !== null || !before || before.checkedAt === null) return now;
  if (before.by && now.by) {
    const last = new Map(ANSWERS.flatMap((a) => (before.by?.[a] ?? []).map((m) => [m, a] as const)));
    const by: Record<Answer | 'unknown', string[]> = { healthy: [], warning: [], down: [], unknown: [] };
    for (const m of now.by.unknown ?? []) by[last.get(m) ?? 'unknown'].push(m);
    const counts = { healthy: by.healthy.length, warning: by.warning.length, down: by.down.length, unknown: by.unknown.length };
    return { ...now, ...counts, by, checkedAt: answered(counts) > 0 ? before.checkedAt : null };
  }
  const counted = answered(now) + now.unknown;
  if (answered(before) > counted) return now;
  const { healthy, warning, down, checkedAt } = before;
  return { ...now, healthy, warning, down, unknown: counted - answered(before), checkedAt, by: undefined };
}

/** Keeps the line; one taken while no check says anything keeps what the
 *  checks last said. */
export function rememberSummary(id: string, summary: ProjectSummary): void {
  try {
    const { by, ...line } = withLastKnown(summary, readSummary(id));
    // Only those with an answer: the rest are the ones not named.
    const named = by && line.checkedAt !== null ? { healthy: by.healthy, warning: by.warning, down: by.down } : undefined;
    localStorage.setItem(KEY(id), JSON.stringify({ ...line, by: named }));
  } catch {
    /* private mode, or storage disabled — the card shows no line */
  }
  for (const l of [...listeners]) l();
}

const listeners = new Set<() => void>();
/** Tells when a project's line is written, for what is on screen of it. */
export function subscribeSummaries(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** What the checks last said of one device, by the line; null for one they
 *  said nothing of, or a line that does not say which devices it is about. */
export function lastSaidOf(summary: ProjectSummary | null, nodeId: string): 'healthy' | 'warning' | 'down' | null {
  if (!summary?.by || summary.checkedAt === null) return null;
  const mark = markOf(nodeId);
  return ANSWERS.find((a) => summary.by?.[a]?.includes(mark)) ?? null;
}

/** The line of a project as it is made, brought in or opened: its devices
 *  and pages, and nothing new said about its checks. */
export function rememberUnchecked(id: string, doc: Parameters<typeof summarise>[0], at = Date.now()): void {
  rememberSummary(id, summarise(doc, () => 'unknown', at));
}

/** The line last read, and the text it was read from: read again unchanged,
 *  it is the same object. */
let lastRead: { raw: string; summary: ProjectSummary | null } | null = null;

export function readSummary(id: string): ProjectSummary | null {
  let raw: string | null;
  try {
    raw = localStorage.getItem(KEY(id));
  } catch {
    return null;
  }
  if (!raw) return null;
  if (lastRead?.raw !== raw) lastRead = { raw, summary: parsed(raw) };
  return lastRead.summary;
}

function parsed(raw: string): ProjectSummary | null {
  try {
    const s = JSON.parse(raw) as Partial<ProjectSummary>;
    if (typeof s.devices !== 'number' || typeof s.at !== 'number') return null;
    const counts = { healthy: s.healthy ?? 0, warning: s.warning ?? 0, down: s.down ?? 0 };
    // A line from before the time of the checks was kept was taken as a
    // whole: what it says of them, if anything, is of that moment.
    const checkedAt = answered(counts) === 0 ? null : (s.checkedAt ?? s.at);
    return { devices: s.devices, links: s.links ?? 0, pages: s.pages ?? 1, ...counts, unknown: s.unknown ?? 0, at: s.at, checkedAt, ...(s.by ? { by: s.by } : {}) };
  } catch {
    return null;
  }
}

export function forgetSummary(id: string): void {
  try {
    localStorage.removeItem(KEY(id));
  } catch {
    /* nothing to forget */
  }
}
