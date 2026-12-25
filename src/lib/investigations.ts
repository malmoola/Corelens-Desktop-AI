/**
 * The window's rules for investigations, out of the components: which
 * proposal the approval dialog shows, how an event changes what the window
 * holds, how a countdown reads, and what a live session may be started with.
 *
 * Rust decides what an assistant may do; this only keeps the window's
 * picture of it honest between two reads of `investigation_list`.
 */
import { t } from '../i18n';
import { dollars, tokens } from './aiChat';
import type { Investigation, InvestigationChatCost, InvestigationsChanged, InvestigationState, InvestigationsView } from './ipc';
import { isDevice } from './deviceKind';

/** How long a live session lasts unless the engineer says otherwise, and
 *  the bounds Rust holds it to. */
export const LIVE_DEFAULT_MINUTES = 60;
export const LIVE_MIN_MINUTES = 1;
export const LIVE_MAX_MINUTES = 480;
/** How long an approved investigation may go unused before Rust expires it. */
export const IDLE_MINUTES = 30;

/** A count of milliseconds as minutes and seconds, `mm:ss`, rounded up so
 *  a countdown shows its full length when it starts and `00:00` only when
 *  it has run out. Minutes are not folded into hours: 90 minutes is 90:00. */
export function clock(msLeft: number): string {
  const total = Math.max(0, Math.ceil(msLeft / 1000));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
}

/** The proposal waiting longest for a decision, which the dialog shows
 *  first: still proposed, and still waited on by the assistant. */
export function nextWaiting(view: InvestigationsView): Investigation | null {
  const waiting = new Set(view.waiting);
  return view.items.filter((i) => i.state === 'proposed' && waiting.has(i.id)).sort((a, b) => a.createdMs - b.createdMs)[0] ?? null;
}

/** The view after an event about one investigation: the investigation
 *  replaced or added (newest first), and waited on exactly while it is
 *  proposed. */
export function applyInvestigation(view: InvestigationsView, inv: Investigation): InvestigationsView {
  const others = view.items.filter((i) => i.id !== inv.id);
  const items = [...others, inv].sort((a, b) => b.createdMs - a.createdMs);
  const waiting = view.waiting.filter((id) => id !== inv.id);
  if (inv.state === 'proposed') waiting.push(inv.id);
  return { ...view, items, waiting };
}

/** The view after an event: the investigation it is about replaced or
 *  added, the live session started or ended. An event about another
 *  project (the clock expires investigations in any) leaves it alone. */
export function applyChange(view: InvestigationsView, c: InvestigationsChanged, projectId: string | null): InvestigationsView {
  if (!projectId || c.projectId !== projectId) return view;
  let next = c.investigation ? applyInvestigation(view, c.investigation) : view;
  if (c.what === 'liveStarted' && c.live) next = { ...next, live: c.live };
  if ((c.what === 'liveStopped' || c.what === 'liveEnded') && next.live && (!c.live || c.live.startedMs === next.live.startedMs)) next = { ...next, live: null };
  return next;
}

/** The chat's answers and what they cost, in words: tokens, the cache's
 *  part, and the cost as far as it is known, never more. */
export function chatCostText(c: InvestigationChatCost): string {
  const cache = c.cacheReadTokens || c.cacheWriteTokens ? t('investigations.cache', { read: tokens(c.cacheReadTokens), written: tokens(c.cacheWriteTokens) }) : '';
  const cost =
    c.known === 'known'
      ? dollars(c.costMicros)
      : c.known === 'partly'
        ? t('investigations.costPartly', { cost: dollars(c.costMicros), count: c.answers - c.priced })
        : t('investigations.costUnknown');
  return t('investigations.chatCost', { answers: t('investigations.answers', { count: c.answers }), input: tokens(c.inputTokens), output: tokens(c.outputTokens), cache, cost });
}

/** Whether an investigation can still contact a device, and so be closed. */
export function isOpen(state: InvestigationState): boolean {
  // `opened` is Ask AI's own record of its reads, which nobody approved.
  return state === 'approved' || state === 'opened';
}

/** The minutes field read as Rust takes it: a whole number from 1 to 480,
 *  or null when what is typed is not one. */
export function liveMinutes(typed: string): number | null {
  const text = typed.trim();
  if (!/^\d+$/.test(text)) return null;
  const n = Number(text);
  return n >= LIVE_MIN_MINUTES && n <= LIVE_MAX_MINUTES ? n : null;
}

/** The device names a live session can be given: every device on every
 *  page, once each, in the order they are drawn; unnamed ones left out,
 *  since Rust resolves the scope by name. */
export function deviceNames(pages: readonly { nodes: readonly { type?: string; data?: unknown }[] }[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const page of pages) {
    for (const n of page.nodes) {
      if (!isDevice(n)) continue;
      const label = String((n.data as { label?: unknown } | undefined)?.label ?? '').trim();
      if (!label || seen.has(label.toLowerCase())) continue;
      seen.add(label.toLowerCase());
      out.push(label);
    }
  }
  return out;
}
