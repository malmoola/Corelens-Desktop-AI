/**
 * Diagnose network, the page's side: what the panel shows of a run as its
 * events arrive, how a report's plan steps stand against the change
 * record, and the arguments each Diagnose button starts a run with.
 *
 * Rust runs the sweep, judges it and proposes the fixes; this only keeps
 * count and words it.
 */
import { t } from '../i18n';
import type { ApiChangeStatus, Change, DiagnoseArgs, DiagnoseFinding, DiagnoseGap, DiagnosePlanStep, DiagnoseProgress, DiagnoseReport, DiagnoseSeverity } from './ipc';

export type DeviceState = 'waiting' | 'running' | 'done' | 'unreachable' | 'stopped';

/** A run as the panel draws it while it goes on. */
export interface LiveRun {
  runId: string;
  scope: string;
  devices: Record<string, { state: DeviceState; done: number; total: number; command: string; error: string }>;
  order: string[];
  finished: boolean;
  error: string | null;
  summary: string[];
  /** Stop was pressed: the run ends once what it is doing lets it. */
  stopping: boolean;
}

/** `scope`: what the form asked for, which stands until the run says the
 *  same itself: working out a path's devices comes before that. */
export function startRun(runId: string, scope = ''): LiveRun {
  return { runId, scope, devices: {}, order: [], finished: false, error: null, summary: [], stopping: false };
}

/** What a run is doing now: working out which devices it is about, reading
 *  them, or judging what they said. Between the last device read and the
 *  report there is work to be seen by nobody: it is named, so that a full
 *  bar does not look like a run that hangs. */
export function phaseOf(run: LiveRun): 'starting' | 'reading' | 'judging' {
  const all = run.order.map((d) => run.devices[d]?.state);
  if (all.length === 0) return 'starting';
  return all.every((s) => s === 'done' || s === 'unreachable' || s === 'stopped') ? 'judging' : 'reading';
}

/** Whether Stop came too late to leave anything out of this report. */
export function stoppedLate(run: LiveRun | null, report: Pick<DiagnoseReport, 'id' | 'cancelled'>): boolean {
  return !!run && run.stopping && run.runId === report.id && !report.cancelled;
}

/** What a run is asked about, in the words its report will use. */
export function askedWords(a: DiagnoseArgs): string {
  switch (a.scope) {
    case 'project':
      return t('diagnose.about.project');
    case 'site':
      return t('diagnose.about.site', { site: a.site ?? '' });
    case 'devices': {
      const names = a.targets ?? [];
      return names.length === 1 ? names[0]! : t('diagnose.about.devices', { count: names.length, names: names.join(', ') });
    }
    case 'path':
      return t('diagnose.about.path', { src: a.src?.trim() ?? '', dst: a.dst?.trim() ?? '' });
  }
}

/** The most likely cause of what a report found wrong; none where all it
 *  has to say is a risk, such as changes that are not saved. */
export function topCause(report: Pick<DiagnoseReport, 'causes'>): DiagnoseReport['causes'][number] | undefined {
  const first = report.causes[0];
  return first?.risk ? undefined : first;
}

/** The run after one event; events of other runs leave it as it was. */
export function applyProgress(run: LiveRun, p: DiagnoseProgress): LiveRun {
  if (p.runId !== run.runId) return run;
  switch (p.kind) {
    case 'started': {
      const devices: LiveRun['devices'] = {};
      for (const d of p.devices) devices[d] = { state: 'waiting', done: 0, total: 0, command: '', error: '' };
      return { ...run, scope: p.scope, devices, order: [...p.devices] };
    }
    case 'device': {
      const was = run.devices[p.device] ?? { state: 'waiting', done: 0, total: 0, command: '', error: '' };
      const state = (p.state || was.state) as DeviceState;
      const next = { state, done: p.total ? p.done : was.done, total: p.total || was.total, command: p.command || was.command, error: p.error || was.error };
      return { ...run, devices: { ...run.devices, [p.device]: next }, order: run.order.includes(p.device) ? run.order : [...run.order, p.device] };
    }
    case 'finished':
      return { ...run, finished: true, summary: p.summary };
    case 'failed':
      return { ...run, finished: true, error: p.error };
    default:
      return run;
  }
}

/** How far the run has got, 0 to 1: finished devices count whole,
 *  running ones by their commands. */
export function fraction(run: LiveRun): number {
  const all = run.order.map((d) => run.devices[d]).filter((d): d is NonNullable<typeof d> => !!d);
  if (all.length === 0) return run.finished ? 1 : 0;
  const parts = all.map((d) => (d.state === 'done' || d.state === 'unreachable' || d.state === 'stopped' ? 1 : d.total ? d.done / d.total : 0));
  return parts.reduce((a, b) => a + b, 0) / all.length;
}

/** Where a plan step stands, from its proposal in the change record.
 *  `queued` waits for the step before it on the same device; `ready` is
 *  having its device read for the proposal; `left` is ready with nothing
 *  proposing it (the app was closed before its turn came). */
export type StepState =
  | 'manual' | 'ready' | 'queued' | 'left' | 'suggested' | 'notProposed' | 'pending' | 'running' | 'done' | 'failed' | 'apiProposed'
  // How a proposal ended without being carried out, each as it was.
  | 'denied' | 'timedOut' | 'withdrawn' | 'interrupted'
  // Carried out, and taken off the device again since.
  | 'rolledBack'
  // A step through a vendor's API, by what its change came to.
  | `api_${ApiChangeStatus}`;

/** `queue`: where the report's ready steps stand in the plan the app is
 *  proposing now, and `api` what became of each step proposed through a
 *  vendor's API, both as they came with the report. */
export function stepState(step: DiagnosePlanStep, changes: Record<string, Change>, queue: DiagnoseReport['queue'] = undefined, api: DiagnoseReport['api'] = undefined): StepState {
  if (step.status === 'manual') return 'manual';
  // A diagnosis an AI set to diagnose only asked for: nothing was proposed.
  if (step.status === 'suggested') return 'suggested';
  // Its proposal could not be made, so nothing waits: the note says why.
  if (step.status === 'notProposed') return 'notProposed';
  const c = step.proposalId ? changes[step.proposalId] : undefined;
  if (!c) {
    // A step through a vendor's API is proposed on the API change path.
    if (step.kind === 'api' && step.apiProposalId) {
      const now = api?.[step.seq];
      return now ? `api_${now}` : 'apiProposed';
    }
    if (step.status === 'proposed') return 'pending';
    if (step.kind === 'api') return 'ready';
    const at = queue?.[step.seq];
    return !at ? 'left' : at.state === 'waits' ? 'queued' : 'ready';
  }
  switch (c.status) {
    case 'pending':
      return 'pending';
    case 'running':
      return 'running';
    case 'done':
      return (c.targets as Change['targets'] | undefined)?.some((x) => x.status === 'rolledBack') ? 'rolledBack' : 'done';
    case 'failed':
      return 'failed';
    case 'timedOut':
    case 'withdrawn':
    case 'interrupted':
      return c.status;
    default:
      return 'denied';
  }
}

/** Why nothing is proposing a ready step: the number of the step before it
 *  on its device that ended without a decision, which lets nothing follow
 *  it. The steps between them were let go with it, and those to be done by
 *  hand are passed over. Null for a step left for any other reason. */
export function leftBy(step: DiagnosePlanStep, plan: readonly DiagnosePlanStep[], changes: Record<string, Change>): number | null {
  const before = plan
    .filter((s) => s.seq < step.seq && s.device.toLowerCase() === step.device.toLowerCase() && s.status !== 'manual' && s.status !== 'ready')
    .sort((a, b) => b.seq - a.seq)[0];
  const ended = before?.proposalId ? changes[before.proposalId]?.status : undefined;
  return before && (ended === 'timedOut' || ended === 'withdrawn') ? before.seq : null;
}

/** The step a queued step waits for, by its number in the plan. */
export function waitsFor(step: DiagnosePlanStep, queue: DiagnoseReport['queue']): number | null {
  const at = queue?.[step.seq];
  return at?.state === 'waits' ? at.after : null;
}

/** The proposals of a report's plan, in the plan's order. */
export function planOrder(report: DiagnoseReport): string[] {
  return [...report.plan]
    .sort((a, b) => a.seq - b.seq)
    .map((s) => s.proposalId)
    .filter((id): id is string => !!id);
}

/** The proposals of a report still waiting, in the plan's order: what
 *  "Review fix plan" opens, first to last. */
export function waitingProposals(report: DiagnoseReport, changes: Record<string, Change>): string[] {
  return planOrder(report).filter((id) => changes[id]?.status === 'pending');
}

/** Whether a step can be proposed again from the report. */
/** Whether a step's fix can be kept as a pattern: its change finished and
 *  every device it touched was verified (or saved). */
export function canKeepAsPattern(step: DiagnosePlanStep, changes: Record<string, Change>, hadComplaint: boolean): boolean {
  if (!hadComplaint || !step.proposalId) return false;
  const c = changes[step.proposalId];
  return !!c && c.status === 'done' && c.targets.length > 0 && c.targets.every((t) => t.status === 'verified' || t.status === 'saved');
}

export function canProposeAgain(state: StepState): boolean {
  return state === 'denied' || state === 'timedOut' || state === 'withdrawn' || state === 'interrupted' || state === 'failed' || state === 'suggested' || state === 'notProposed' || state === 'left';
}

export const SEVERITY_ORDER: DiagnoseSeverity[] = ['critical', 'warning', 'info'];

/** Findings grouped by severity, worst first, each group in device order. */
export function bySeverity(report: DiagnoseReport): { severity: DiagnoseSeverity; findings: DiagnoseReport['findings'] }[] {
  return SEVERITY_ORDER.map((severity) => ({ severity, findings: report.findings.filter((f) => f.severity === severity).sort((a, b) => a.device.localeCompare(b.device)) })).filter((g) => g.findings.length > 0);
}

/** The devices a hypothesis was not settled on, each reason once with
 *  every device it holds for, in the order first given: a large scope
 *  leaves the same reason on many devices. */
export function byReason(gaps: DiagnoseGap[] | undefined): { why: string; devices: string[] }[] {
  const out: { why: string; devices: string[] }[] = [];
  for (const g of gaps ?? []) {
    const same = out.find((x) => x.why === g.why);
    if (same) same.devices.push(g.device);
    else out.push({ why: g.why, devices: [g.device] });
  }
  return out;
}

/** What could not be checked, each thing once: the devices not read at all
 *  with why, then each check and reason with every device it holds for. */
export function uncheckedOnce(list: DiagnoseReport['notChecked']): { title: string; devices: string[]; why: string }[] {
  const out: { title: string; devices: string[]; why: string }[] = [];
  for (const n of [...list.filter((x) => x.check === '*'), ...list.filter((x) => x.check !== '*')]) {
    // A report from before checks were named here has only the check's id.
    const title = n.check === '*' ? '' : n.title || n.check;
    const same = out.find((x) => x.title === title && x.why === n.why);
    if (!same) out.push({ title, devices: [n.device], why: n.why });
    else if (!same.devices.includes(n.device)) same.devices.push(n.device);
  }
  return out;
}

/** What each leg of a path after the first breaks at, by its number in the
 *  report: the panel lists the first leg's hops. */
export function otherBreaks(path: DiagnoseReport['path']): { leg: number; device: string; why: string }[] {
  return (path?.legs ?? []).flatMap((l, i) => {
    const hop = i > 0 && l.firstBreak !== null ? l.hops[l.firstBreak] : undefined;
    return hop ? [{ leg: i + 1, device: hop.device, why: hop.checks.find((c) => !c.ok)?.detail ?? '' }] : [];
  });
}

/** The arguments of each Diagnose button. */
export const diagnoseArgs = {
  project: (): DiagnoseArgs => ({ scope: 'project' }),
  site: (site: string): DiagnoseArgs => ({ scope: 'site', site }),
  devices: (targets: string[]): DiagnoseArgs => ({ scope: 'devices', targets }),
  /** A link: both of its ends. */
  link: (a: string, b: string): DiagnoseArgs => ({ scope: 'devices', targets: a === b ? [a] : [a, b] }),
  path: (src: string, dst: string, port?: number | null): DiagnoseArgs => ({ scope: 'path', src, dst, port: port ?? null }),
};

/** What a report is about, in a few words. */
export function scopeWords(report: DiagnoseReport): string {
  const s = report.scope;
  switch (s.kind) {
    case 'project':
      return 'the whole project';
    case 'site':
      return `site ${s.site ?? ''}`;
    case 'devices':
      return (s.devices ?? []).join(', ');
    case 'path':
      return `${s.src ?? ''} → ${s.dst ?? ''}`;
  }
}

/** The question the chat is asked about a report. */
export function explainPrompt(report: DiagnoseReport): string {
  const top = topCause(report);
  return `Explain diagnosis ${report.id} of ${scopeWords(report)}${top ? `: is "${top.title}" the cause, and what would confirm it?` : ' and what, if anything, needs attention.'}`;
}

/** One answer a finding stands on, as the panel lists it. */
export interface FindingSource {
  device: string;
  command: string;
  /** Milliseconds since the epoch; 0 when not known. */
  atMs: number;
  /** Answered in the run before this one, not in it. */
  earlierRun: boolean;
  /** Answered in the collection run a path was modeled over. */
  collected?: true;
}

/** The answers a finding was read from: its own list where it has one,
 *  else the single command it names, else nothing. */
export function findingSources(f: DiagnoseFinding): FindingSource[] {
  if (f.cites && f.cites.length > 0) {
    return f.cites.map((c) => ({ device: c.device, command: c.command, atMs: c.atMs, earlierRun: !!c.run && !c.collected, ...(c.collected ? { collected: true as const } : {}) }));
  }
  return f.command ? [{ device: f.device, command: f.command, atMs: f.askedMs ?? 0, earlierRun: false }] : [];
}
