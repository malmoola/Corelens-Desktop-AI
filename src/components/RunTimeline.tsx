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
 */
import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { chatReady } from '../lib/aiSettings';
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
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

function changeSummary(r: TimelineRun): string {
  if (!r.changes) return t('timeline.noBaseline');
  const n = r.changes.counts.reduce((s, c) => s + c.new + c.lost + c.changed, 0);
  const facts = Object.entries(r.changes.facts).reduce((s, [, v]) => s + (v ?? 0), 0);
  return n + facts === 0 ? t('timeline.unchanged') : t('timeline.changes', { changes: n, facts });
}

export function RunTimeline({ projectId, selected, onSelect, reloadKey }: RunTimelineProps) {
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

  const runs = timeline?.runs ?? [];
  const show = (before: string, after: string) => {
    setProblem(null);
    setRefusal(null);
    void readAi().then(setAiReady);
    void ipc.runDiff(before, after).then(setDiff).catch((e: unknown) => { setDiff(null); setProblem(message(e)); });
  };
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
