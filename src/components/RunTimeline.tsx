/**
 * The runs of a project as a timeline, newest first: when each was taken, what
 * the engineer marked it (working, kept), and how much changed against the run
 * before it. Any two runs can be ticked and compared, and "what changed since
 * it last worked" compares the chosen run with the newest earlier run marked
 * working, cited to the command on each side. It never infers a baseline: with
 * no run marked, it says so.
 *
 * It is the Collect tab's one run picker: `selected` and `onSelect(runId)`
 * are the whole contract, and the intent checks and the what-if act on the
 * run in focus here. A run that planned its commands only, reached no
 * device or is still running can be chosen, for its plan and log, and says
 * why it cannot be checked. `reloadKey` makes it reload after a collection.
 *
 * "Ask AI about this" holds what IntentPanel's "Write it in English" holds:
 * it is offered only with the chat on, a provider ready and the person
 * agreed, and never for a remote provider while local only is on (read when
 * a comparison is shown and again when it is pressed). It writes the facts
 * as a question in the chat for the person to send, whole, so the chat's
 * redaction reads every word of it on the way out.
 *
 * Each row also says which of the project's assertions changed verdict
 * against the run before it that can be checked, each with a button that
 * opens the intent checks on that run with the change in focus. Verdicts
 * are not kept, so they are judged on demand from the runs as kept, through
 * the intent checks' own read-only call, one run at a time, and each
 * assertion's change is remembered while the app runs, so only an
 * assertion not judged before is sent; no device is asked.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { chatReady } from '../lib/aiSettings';
import { assertionLabel, emptySet, readSet, type AssertionSet } from '../lib/assertions';
import { changeKey, comparisonFor, rowFromChanges, rowFromJudged, type RowChange, type RowIntents, type VerdictWord } from '../lib/intentTransitions';
import { ipc, type RunTimeline as Timeline, type SourcedDiff, type TimelineRun } from '../lib/ipc';
import { whyNotCheckable } from '../lib/runChoice';
import { askContext, citeLabel, knownGoodBefore, newestComparable } from '../lib/runTimeline';
import { useStore } from '../state/store';

export interface RunTimelineProps {
  projectId: string;
  /** The run in focus; the "since it last worked" button acts on it (the newest run when none). */
  selected: string | null;
  /** Called with the run id when a row is chosen. */
  onSelect: (runId: string) => void;
  /** Change it to reload the timeline, for example after a collection ends. */
  reloadKey?: string | number;
  /** Opens the intent checks on a run with one assertion's change in focus. */
  onOpenIntent?: (runId: string, assertionId: string) => void;
  /** Two runs to compare at once, ticked and shown as the plain comparison:
   *  what "Collect again" opens when its run finishes. A new `seq` asks again. */
  compare?: { before: string; after: string; seq: number } | null;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

function changeSummary(r: TimelineRun): string {
  if (!r.changes) return t('timeline.noBaseline');
  const n = r.changes.counts.reduce((s, c) => s + c.new + c.lost + c.changed, 0);
  const facts = Object.entries(r.changes.facts).reduce((s, [, v]) => s + (v ?? 0), 0);
  return n + facts === 0 ? t('timeline.unchanged') : t('timeline.changes', { changes: n, facts });
}

/**
 * What each assertion came to in each comparison judged, kept while the app
 * runs: the runs compared are kept as they were, so coming back to the tab
 * or taking an assertion out judges nothing again. A missing key is not yet
 * judged; null is judged and unchanged.
 */
const knownChanges = new Map<string, RowChange | null>();

/** Each row's intent transitions, judged one run at a time, only for the assertions not judged before. */
function useIntentRows(projectId: string, runs: TimelineRun[], set: AssertionSet): Record<string, RowIntents> {
  const [rows, setRows] = useState<Record<string, RowIntents>>({});
  useEffect(() => {
    if (set.assertions.length === 0) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
      setRows({});
      return;
    }
    let stopped = false;
    const keyOf = (id: string, against: string, a: AssertionSet['assertions'][number]) => changeKey(projectId, id, against, set, a);
    const known = (id: string, against: string): RowIntents | null =>
      set.assertions.every((a) => knownChanges.has(keyOf(id, against, a))) ? rowFromChanges(against, set.assertions.map((a) => knownChanges.get(keyOf(id, against, a)))) : null;
    const plan = runs.map((r) => ({ id: r.id, c: comparisonFor(runs, r.id) }));
    const first: Record<string, RowIntents> = {};
    for (const { id, c } of plan) {
      first[id] = c.state === 'compare' ? (known(id, c.against) ?? { state: 'checking', against: c.against }) : c;
    }
    setRows(first);
    void (async () => {
      for (const { id, c } of plan) {
        if (stopped) return;
        if (c.state !== 'compare') continue;
        const missing = set.assertions.filter((a) => !knownChanges.has(keyOf(id, c.against, a)));
        if (missing.length === 0) continue;
        let row: RowIntents;
        try {
          const judged = rowFromJudged(await ipc.intentEvaluate(projectId, id, { ...set, assertions: missing }, c.against), id, c.against);
          if (judged.state === 'done') {
            for (const a of missing) knownChanges.set(keyOf(id, c.against, a), judged.changes.find((ch) => ch.id === a.id) ?? null);
          }
          row = judged.state === 'done' ? (known(id, c.against) ?? judged) : judged;
        } catch (e) {
          row = { state: 'failed', against: c.against, problem: message(e) };
        }
        if (stopped) return;
        setRows((p) => ({ ...p, [id]: row }));
      }
    })();
    return () => {
      stopped = true;
    };
  }, [projectId, runs, set]);
  return rows;
}

function IntentChanges({ run, row, set, onOpen }: { run: string; row: RowIntents | undefined; set: AssertionSet; onOpen?: (runId: string, assertionId: string) => void }) {
  if (!row) return null;
  const word = (v: VerdictWord) => t(`timeline.intents.word.${v}`);
  switch (row.state) {
    case 'notCheckable':
      return <span className="cv-help" data-field="intent-transitions" data-state="not-checkable">{t('timeline.intents.notCompared', { why: t(`runChoice.why.${row.why}`) })}</span>;
    case 'noEarlier':
      return <span className="cv-help" data-field="intent-transitions" data-state="no-earlier">{t('timeline.intents.noEarlier')}</span>;
    case 'checking':
      return <span className="cv-help" data-field="intent-transitions" data-state="checking">{t('timeline.intents.checking', { before: row.against })}</span>;
    case 'failed':
      return <span className="cv-help is-warning" data-field="intent-transitions" data-state="failed">{t('timeline.intents.failed', { before: row.against, problem: row.problem })}</span>;
    case 'done':
      if (row.changes.length === 0) return <span className="cv-help" data-field="intent-transitions" data-state="same" data-against={row.against}>{t('timeline.intents.same', { before: row.against })}</span>;
      return (
        <div className="cv-timeline-intents" data-field="intent-transitions" data-state="changed" data-against={row.against} data-count={row.changes.length}>
          <span className={row.changes.some((c) => c.kind === 'nowFails') ? 'is-warning' : undefined}>{t('timeline.intents.changed', { count: row.changes.length, before: row.against })}</span>
          <ul>
            {row.changes.map((c) => (
              <li key={c.id} data-assertion={c.id} data-kind={c.kind} data-from={c.from} data-to={c.to}>
                <span>{t('timeline.intents.change', { name: assertionLabel(set, c.id), from: word(c.from), to: word(c.to) })}</span>
                {onOpen && (
                  <button type="button" className="cv-btn cv-btn-small" data-action="open-intent" onClick={() => onOpen(run, c.id)}>
                    {t('timeline.intents.open')}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </div>
      );
  }
}

export function RunTimeline({ projectId, selected, onSelect, reloadKey, onOpenIntent, compare: compareRequest }: RunTimelineProps) {
  const [timeline, setTimeline] = useState<Timeline | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [diff, setDiff] = useState<SourcedDiff | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [aiReady, setAiReady] = useState(false);
  const readAi = useCallback(() => ipc.aiSettings().then(chatReady).catch(() => false), []);

  const load = useCallback(() => {
    void ipc.runTimeline(projectId).then(setTimeline).catch((e: unknown) => { setTimeline(null); setProblem(message(e)); });
  }, [projectId]);
  useEffect(load, [load, reloadKey]);
  useEffect(() => {
    void readAi().then(setAiReady);
  }, [projectId, readAi]);

  const runs = useMemo(() => timeline?.runs ?? [], [timeline]);
  const stored = useStore((s) => s.doc.assertions);
  const set = useMemo(() => (stored ? readSet(stored) : emptySet()), [stored]);
  const intentRows = useIntentRows(projectId, runs, set);
  const show = useCallback((before: string, after: string) => {
    setProblem(null);
    setRefusal(null);
    void readAi().then(setAiReady);
    void ipc.runDiff(before, after).then(setDiff).catch((e: unknown) => { setDiff(null); setProblem(message(e)); });
  }, [readAi]);
  // A comparison asked for from outside: both runs ticked, the plain pairwise one shown.
  const requested = compareRequest?.seq;
  useEffect(() => {
    if (!compareRequest) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request and acts on it
    setPicked([compareRequest.before, compareRequest.after]);
    show(compareRequest.before, compareRequest.after);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- acts once per request, by its sequence number
  }, [requested, show]);
  // Read again on the press: a setting changed since the button was drawn
  // takes it away and hands nothing over.
  const ask = (d: SourcedDiff) => {
    void readAi().then((ready) => {
      setAiReady(ready);
      if (ready) useStore.getState().askAi(null, askContext(d));
    });
  };
  const sinceWorked = () => {
    const target = runs.find((r) => r.id === selected) ?? newestComparable(runs);
    if (!target) return;
    const base = knownGoodBefore(runs, target.id);
    if (!base) { setDiff(null); setProblem(null); setRefusal(t('timeline.noKnownGood')); return; }
    show(base.id, target.id);
  };
  const compare = () => {
    const [first, second] = runs.filter((r) => picked.includes(r.id)).sort((a, b) => a.startedMs - b.startedMs);
    if (first && second) show(first.id, second.id);
  };
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : p.length >= 2 ? [p[1] ?? id, id] : [...p, id]));
  const mark = (r: TimelineRun, knownGood: boolean, pinned: boolean) => {
    setProblem(null);
    void ipc.runMarkSet(r.id, knownGood, pinned, r.mark?.note ?? '').then(load).catch((e: unknown) => setProblem(message(e)));
  };

  return (
    <section data-region="run-timeline" className="cv-timeline">
      <h3>{t('timeline.heading')}</h3>
      <p className="cv-help">{t('timeline.help')}</p>
      {timeline && runs.length === 0 && <p className="cv-help">{t('collect.noRuns')}</p>}
      {timeline && runs.length > 0 && set.assertions.length > 0 && <p className="cv-help" data-hint="timeline-intents">{t('timeline.intents.help')}</p>}
      {timeline && <p className="cv-help" data-region="run-timeline-pins">{t('timeline.pins', { pinned: timeline.pinned, max: timeline.maxPinned, kept: timeline.keptRuns })}</p>}
      <ul className="cv-timeline-list">
        {runs.map((r) => {
          const why = whyNotCheckable(r);
          return (
            <li key={r.id} data-run={r.id} data-checkable={why ? 'no' : 'yes'} className={`cv-timeline-row${r.id === selected ? ' is-selected' : ''}`}>
              <input type="checkbox" checked={picked.includes(r.id)} disabled={r.planOnly} onChange={() => toggle(r.id)} aria-label={t('timeline.pick', { run: r.id })} />
              <button type="button" className="cv-timeline-run" aria-pressed={r.id === selected} onClick={() => onSelect(r.id)}>
                <span className="cv-timeline-when">{new Date(r.startedMs).toLocaleString()}</span>
                <span className="cv-help">{r.source} · {r.status}{r.planOnly ? ` · ${t('timeline.plan')}` : ''} · {t('timeline.devices', { count: r.devices })}</span>
              </button>
              {why && <span className="cv-help" data-field="not-checkable" data-why={why}>{t('timeline.cannotCheck', { why: t(`runChoice.why.${why}`) })}</span>}
              <span className="cv-help" data-field="changes">{changeSummary(r)}</span>
              <IntentChanges run={r.id} row={intentRows[r.id]} set={set} onOpen={onOpenIntent} />
              {r.mark?.knownGood && <span className="cv-timeline-tag is-good" data-tag="known-good">{t('timeline.working')}</span>}
              {r.mark?.pinned && <span className="cv-timeline-tag" data-tag="pinned">{t('timeline.kept')}</span>}
              {r.mark?.note && <span className="cv-help">{r.mark.note}</span>}
              <button type="button" className="cv-btn cv-btn-small" data-action="mark-good" disabled={r.planOnly} onClick={() => mark(r, !r.mark?.knownGood, !!r.mark?.pinned)}>
                {r.mark?.knownGood ? t('timeline.unmarkWorking') : t('timeline.markWorking')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" data-action="pin" onClick={() => mark(r, !!r.mark?.knownGood, !r.mark?.pinned)}>
                {r.mark?.pinned ? t('timeline.unpin') : t('timeline.pin')}
              </button>
            </li>
          );
        })}
      </ul>
      <div className="cv-discover-form">
        <button type="button" className="cv-btn" data-action="since-worked" disabled={runs.length === 0} onClick={sinceWorked}>{t('timeline.sinceWorked')}</button>
        <button type="button" className="cv-btn" data-action="compare-picked" disabled={picked.length !== 2} onClick={compare}>{t('timeline.comparePicked')}</button>
        {diff && aiReady && (
          <button type="button" className="cv-btn" data-action="ask-ai" onClick={() => ask(diff)}>{t('timeline.askAi')}</button>
        )}
      </div>
      {refusal && <p className="cv-help" data-region="run-timeline-refusal">{refusal}</p>}
      {problem && <p className="cv-problem">{problem}</p>}
      {diff && <TimelineDiff diff={diff} />}
    </section>
  );
}

function TimelineDiff({ diff }: { diff: SourcedDiff }) {
  const atKind = (side: 'before' | 'after') => diff[side].atKind;
  return (
    <div data-region="run-timeline-diff">
      <p className="cv-help">{t('timeline.diffHead', { before: diff.before.id, after: diff.after.id, facts: diff.facts.length })}</p>
      <p className="cv-help">{t('timeline.citedToCommand')}</p>
      {diff.notVisited.length > 0 && (
        <p className="cv-help" data-region="run-timeline-notvisited">{t('timeline.notVisited', { devices: [...new Set(diff.notVisited.map((n) => n.device))].join(', ') })}</p>
      )}
      {diff.facts.length === 0 ? <p className="cv-help">{t('collect.diff.same')}</p> : (
        <ul className="cv-timeline-facts">
          {diff.facts.map((f, i) => (
            <li key={i} data-device={f.device} data-table={f.table} data-change={f.change}>
              <b>{f.device}</b> {f.table} <span className="cv-mono">{f.key || '—'}</span> · {t(`timeline.fact.${f.change}`)}
              {f.columns.map((c) => <span key={c.column} className="cv-mono"> {c.column}: {c.before || '—'} → {c.after || '—'}</span>)}
              <div>
                {(['before', 'after'] as const).flatMap((side) =>
                  (side === 'before' ? f.beforeCite : f.afterCite).map((c, j) => {
                    const l = citeLabel(c, atKind(side));
                    return <span key={`${side}${j}`} className="cv-timeline-cite" data-cite={side} title={l.title}>{t(`timeline.side.${side}`)}: {l.text}</span>;
                  }),
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
