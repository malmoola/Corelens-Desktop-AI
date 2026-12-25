/**
 * The runs of a project as a timeline, newest first: when each was taken, what
 * the engineer marked it (working, kept), and how much changed against the run
 * before it. Any two runs can be ticked and compared: devices, links,
 * neighbours, routes and overlays with a count per kind, every table fact
 * by device, and the whole of it as Markdown or CSV. "What changed since
 * it last worked" compares the run in focus with the newest earlier run marked
 * working, cited to the command on each side. That button is here and nowhere
 * else on the tab. The backend picks the run it compares with and names it in
 * its answer; the page never does, and with no run marked the answer is that
 * there is none. An answer is about the run that was in focus when it was
 * asked, and goes when the focus moves.
 *
 * It is the Collect tab's one run picker: `selected` and `onSelect(runId)`
 * are the whole contract, and the intent checks and the what-if act on the
 * run in focus here. A run that planned its commands only, reached no
 * device or is still running can be chosen, for its plan and log, and says
 * why it cannot be checked. `listed` is the project's runs as the cheap list
 * reads them: they are rows, and can be chosen, before the timeline has
 * counted its changes or when it could not, and a reload that fails keeps
 * the rows it had. `reloadKey` makes it reload after a collection.
 * `actions` are more buttons for the run in focus, drawn beside the
 * timeline's own, and `note` what the last of them came to: the Collect tab
 * puts "Collect again" there.
 *
 * "Ask AI about this" holds what IntentPanel's "Write it in English" holds:
 * it is offered only with the chat on, a provider ready and the person
 * agreed, and never for a remote provider while local only is on (read when
 * a comparison is shown and again when it is pressed). It writes the facts
 * of whichever comparison is shown as a question in the chat for the person
 * to send, whole, so the chat's redaction reads every word of it on the way
 * out.
 *
 * Each row also says which of the project's assertions changed verdict
 * against the run before it that can be checked, each with a button that
 * opens the intent checks on that run with the change in focus. Verdicts
 * are not kept, so they are judged on demand from the runs as kept, through
 * the intent checks' own read-only call, one run at a time, and each
 * assertion's change is remembered while the app runs, so only an
 * assertion not judged before is sent; no device is asked.
 */
import { useTimes } from './useTimes';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { t, type MessageKey } from '../i18n';
import { en } from '../i18n/en';
import { chatReady } from '../lib/aiSettings';
import { assertionLabel, emptySet, readSet, type AssertionSet } from '../lib/assertions';
import { changeKey, comparisonFor, rowFromChanges, rowFromJudged, type RowChange, type RowIntents, type VerdictWord } from '../lib/intentTransitions';
import { ipc, type CollectionRunSummary, type RunTimeline as Timeline, type SourcedDiff, type TimelineRun, type WhatChanged } from '../lib/ipc';
import { runForCheck, whyNotCheckable } from '../lib/runChoice';
import { askContext, changeSummary, countedPast, runCounts, tick, timelineRows, withCounted, type TimelineRow } from '../lib/runTimeline';
import { whatChangedQuestion } from '../lib/whatChanged';
import { useStore } from '../state/store';
import { RunComparison } from './RunComparison';
import { WhatChangedAnswer } from './WhatChangedAnswer';

export interface RunTimelineProps {
  projectId: string;
  /** The run in focus; the "since it last worked" button acts on it (the newest run that can be checked when none). */
  selected: string | null;
  /** Called with the run id when a row is chosen. */
  onSelect: (runId: string) => void;
  /** The project's runs from the cheap list, drawn as rows until the timeline answers for them. */
  listed?: CollectionRunSummary[];
  /** Change it to reload the timeline, for example after a collection ends. */
  reloadKey?: string | number;
  /** Opens the intent checks on a run with one assertion's change in focus. */
  onOpenIntent?: (runId: string, assertionId: string) => void;
  /** Two runs to compare at once, ticked and shown as the plain comparison:
   *  what "Collect again" opens when its run finishes. A new `seq` asks again. */
  compare?: { before: string; after: string; seq: number } | null;
  /** More buttons that act on the run in focus, beside the timeline's own. */
  actions?: ReactNode;
  /** What those buttons last came to, under the row of buttons. */
  note?: ReactNode;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** How the backend's refusal begins when no earlier run is marked as working. */
const NO_BASELINE = 'No run is marked as working';

/** The one comparison shown: two ticked runs, or a run since it last worked,
 *  which is kept with the focus it was asked under. */
type Shown =
  | { kind: 'pair'; diff: SourcedDiff }
  | { kind: 'since'; focus: string | null; answer: WhatChanged };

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

/** A run's status as a word; one this version does not know, as it is kept. */
function statusWord(status: string): string {
  const key = `timeline.status.${status}`;
  return key in en ? t(key as MessageKey) : status;
}

function IntentChanges({ run, row, set, onOpen, label }: { run: string; row: RowIntents | undefined; set: AssertionSet; onOpen?: (runId: string, assertionId: string) => void; label: (runId: string) => string }) {
  if (!row) return null;
  const word = (v: VerdictWord) => t(`timeline.intents.word.${v}`);
  switch (row.state) {
    case 'notCheckable':
      return <span className="cv-help" data-field="intent-transitions" data-state="not-checkable">{t('timeline.intents.notCompared', { why: t(`runChoice.why.${row.why}`) })}</span>;
    case 'noEarlier':
      return <span className="cv-help" data-field="intent-transitions" data-state="no-earlier">{t('timeline.intents.noEarlier')}</span>;
    case 'checking':
      return <span className="cv-help" data-field="intent-transitions" data-state="checking">{t('timeline.intents.checking', { before: label(row.against) })}</span>;
    case 'failed':
      return <span className="cv-help is-warning" data-field="intent-transitions" data-state="failed">{t('timeline.intents.failed', { before: label(row.against), problem: row.problem })}</span>;
    case 'done':
      if (row.changes.length === 0) return <span className="cv-help" data-field="intent-transitions" data-state="same" data-against={row.against}>{t('timeline.intents.same', { before: label(row.against) })}</span>;
      return (
        <div className="cv-timeline-intents" data-field="intent-transitions" data-state="changed" data-against={row.against} data-count={row.changes.length}>
          <span className={row.changes.some((c) => c.kind === 'nowFails') ? 'is-warning' : undefined}>{t('timeline.intents.changed', { count: row.changes.length, before: label(row.against) })}</span>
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

export function RunTimeline({ projectId, selected, onSelect, listed, reloadKey, onOpenIntent, compare: compareRequest, actions, note }: RunTimelineProps) {
  const times = useTimes();
  // The last answer, with the project it is for: a reload that fails keeps it.
  const [answered, setAnswered] = useState<{ projectId: string; timeline: Timeline } | null>(null);
  const timeline = answered?.projectId === projectId ? answered.timeline : null;
  const [picked, setPicked] = useState<string[]>([]);
  // The run a third tick unticked, said beside the buttons until the next tick.
  const [dropped, setDropped] = useState<string | null>(null);
  const [shown, setShown] = useState<Shown | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [refusal, setRefusal] = useState<{ focus: string | null; text: string } | null>(null);
  // Which comparison is being made, by the button that asked for it.
  const [busy, setBusy] = useState<'since' | 'pair' | null>(null);
  const asked = useRef(0);
  const [aiReady, setAiReady] = useState(false);
  const readAi = useCallback(() => ipc.aiSettings().then(chatReady).catch(() => false), []);

  // A count is under way: the rows are there, and fill in from the newest.
  const [counting, setCounting] = useState(false);
  const loads = useRef(0);
  // Settled once what is told while it counts is heard: the rows come first
  // of all, and asked for before that they would be missed.
  const heard = useRef<Promise<void>>(Promise.resolve());
  const load = useCallback(() => {
    // The last reading asked for is the one kept: an earlier one that was
    // still counting has the marks as they were when it began.
    const mine = (loads.current += 1);
    setCounting(true);
    void heard.current.then(() => ipc.runTimeline(projectId))
      .then((tl) => { if (mine === loads.current) setAnswered({ projectId, timeline: tl }); })
      .catch((e: unknown) => { if (mine === loads.current) setProblem(message(e)); })
      .finally(() => { if (mine === loads.current) setCounting(false); });
  }, [projectId]);
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    heard.current = ipc.onRunTimeline((e) => {
      if (e.projectId !== projectId) return;
      if (e.timeline) setAnswered({ projectId, timeline: e.timeline });
      const { run } = e;
      if (run) setAnswered((a) => a && { ...a, timeline: withCounted(a.timeline, run) });
    }).then((f) => { if (gone) f(); else off = f; }).catch(() => undefined);
    return () => { gone = true; off?.(); };
  }, [projectId]);
  // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change
  useEffect(load, [load, reloadKey]);
  useEffect(() => {
    void readAi().then(setAiReady);
  }, [projectId, readAi]);

  const runs = useMemo(() => timelineRows(timeline?.runs ?? null, listed), [timeline, listed]);
  const stored = useStore((s) => s.doc.assertions);
  const set = useMemo(() => (stored ? readSet(stored) : emptySet()), [stored]);
  // Judged by what the runs are, not by how many of them are counted yet:
  // a row counted meanwhile starts no judging over again.
  const judgedAs = runs.map((r) => `${r.id} ${r.status} ${r.devices} ${r.planOnly}`).join('\n');
  // eslint-disable-next-line react-hooks/exhaustive-deps -- see above
  const judged = useMemo(() => runs, [judgedAs]);
  const intentRows = useIntentRows(projectId, judged, set);
  const uncounted = counting ? runs.filter((r) => r.known && !r.counted && whyNotCheckable(r) === null) : [];
  const show = useCallback((before: string, after: string) => {
    setProblem(null);
    setRefusal(null);
    setBusy('pair');
    void readAi().then(setAiReady);
    // Two comparisons asked for one after the other: the last is the one shown.
    const mine = (asked.current += 1);
    const last = () => mine === asked.current;
    void ipc.runDiff(before, after)
      .then((diff) => { if (last()) setShown({ kind: 'pair', diff }); })
      .catch((e: unknown) => { if (last()) { setShown(null); setProblem(message(e)); } })
      .finally(() => { if (last()) setBusy(null); });
  }, [readAi]);
  const diff = shown?.kind === 'pair' ? shown.diff : null;
  const answer = shown?.kind === 'since' && shown.focus === selected ? shown.answer : null;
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
  const ask = () => {
    const question = answer ? whatChangedQuestion(answer) : diff ? askContext(diff) : null;
    if (!question) return;
    void readAi().then((ready) => {
      setAiReady(ready);
      if (ready) useStore.getState().askAi(null, question);
    });
  };
  // The run "since it last worked" is asked about: the one in focus where it
  // collected something, the newest that did when none is in focus, and
  // none where the one in focus holds nothing to compare.
  const choice = useMemo(() => runForCheck(runs, selected), [runs, selected]);
  const sinceWorked = () => {
    const target = choice.run;
    if (!target) return;
    const focus = selected;
    setProblem(null);
    setRefusal(null);
    setBusy('since');
    void readAi().then(setAiReady);
    const mine = (asked.current += 1);
    const last = () => mine === asked.current;
    void ipc
      .whatChanged(projectId, target.id)
      .then((a) => { if (last()) setShown(a.after.run === target.id ? { kind: 'since', focus, answer: a } : null); })
      .catch((e: unknown) => {
        if (!last()) return;
        setShown(null);
        const m = message(e);
        if (m.startsWith(NO_BASELINE)) setRefusal({ focus, text: t('timeline.noKnownGood') });
        else setProblem(m);
      })
      .finally(() => { if (last()) setBusy(null); });
  };
  /** Every fact and change between the two runs an answer compared, which the answer may have cut short. */
  const inFull = (a: WhatChanged) => {
    setPicked([a.before.run, a.after.run]);
    show(a.before.run, a.after.run);
  };
  /** A run as the timeline, an answer and an export name it: by when it began. */
  const labelOf = (id: string) => {
    const r = runs.find((x) => x.id === id);
    return r ? times.when(r.startedMs) : t('timeline.earlierRun');
  };
  /** The run a row is counted against, by its time, where it is not the run before. */
  const pastOf = (r: TimelineRow) => {
    const past = countedPast(runs, r);
    return past ? times.when(past.startedMs) : null;
  };
  const compare = () => {
    const [first, second] = runs.filter((r) => picked.includes(r.id)).sort((a, b) => a.startedMs - b.startedMs);
    if (first && second) show(first.id, second.id);
  };
  const toggle = (id: string) => {
    const next = tick(picked, id);
    setPicked(next.picked);
    setDropped(next.dropped);
  };
  const mark = (r: TimelineRun, knownGood: boolean, pinned: boolean) => {
    setProblem(null);
    void ipc.runMarkSet(r.id, knownGood, pinned, r.mark?.note ?? '')
      .then((kept) => {
        // Said at once: the reading that follows may still have runs to count.
        setAnswered((a) => a && { ...a, timeline: { ...a.timeline, runs: a.timeline.runs.map((x) => (x.id === r.id ? { ...x, mark: kept ?? null } : x)) } });
        load();
      })
      .catch((e: unknown) => setProblem(message(e)));
  };

  return (
    <section data-region="run-timeline" className="cv-timeline">
      <h3>{t('timeline.heading')}</h3>
      <p className="cv-help">{t('timeline.help')}</p>
      {timeline && runs.length === 0 && <p className="cv-help">{t('collect.noRuns')}</p>}
      {timeline && runs.length > 0 && set.assertions.length > 0 && <p className="cv-help" data-hint="timeline-intents">{t('timeline.intents.help')}</p>}
      {timeline && <p className="cv-help" data-region="run-timeline-pins">{t('timeline.pins', { pinned: timeline.pinned, max: timeline.maxPinned, kept: timeline.keptRuns })}</p>}
      {uncounted.length > 0 && (
        <p className="cv-help" role="status" data-region="run-timeline-counting"><progress aria-label={t('timeline.countingRow')} /> {t('timeline.counting', { count: uncounted.length })}</p>
      )}
      <ul className="cv-timeline-list">
        {runs.map((r) => {
          const why = whyNotCheckable(r);
          return (
            <li key={r.id} data-run={r.id} data-checkable={why ? 'no' : 'yes'} className={`cv-timeline-row${r.id === selected ? ' is-selected' : ''}`}>
              <input type="checkbox" checked={picked.includes(r.id)} disabled={r.planOnly} onChange={() => toggle(r.id)} aria-label={t('timeline.pick', { run: times.when(r.startedMs) })} />
              <button type="button" className="cv-timeline-run" aria-pressed={r.id === selected} onClick={() => onSelect(r.id)}>
                <span className="cv-timeline-when">{times.when(r.startedMs)}</span>
                <span className="cv-help" data-field="run-counts">{t(r.source === 'import' ? 'runChoice.source.import' : 'runChoice.source.live')} · {statusWord(r.status)}{r.planOnly ? ` · ${t('timeline.plan')}` : ''} · {runCounts(r)}</span>
              </button>
              {why && <span className="cv-help" data-field="not-checkable" data-why={why}>{t('timeline.cannotCheck', { why: t(`runChoice.why.${why}`) })}</span>}
              {/* A run that cannot be checked is compared with nothing, and its line above says why. */}
              {!why && <span className="cv-help" data-field="changes">{r.id === uncounted[0]?.id ? t('timeline.countingRow') : changeSummary(r, pastOf(r))}</span>}
              <IntentChanges run={r.id} row={intentRows[r.id]} set={set} onOpen={onOpenIntent} label={labelOf} />
              {r.mark?.knownGood && <span className="cv-timeline-tag is-good" data-tag="known-good">{t('timeline.working')}</span>}
              {r.mark?.pinned && <span className="cv-timeline-tag" data-tag="pinned">{t('timeline.kept')}</span>}
              {r.mark?.note && <span className="cv-help">{r.mark.note}</span>}
              {/* Only a run that collected something can have been working;
                  one marked so already can still be unmarked. */}
              <button type="button" className="cv-btn cv-btn-small" data-action="mark-good" disabled={!r.known || (!!why && !r.mark?.knownGood)} title={why && !r.mark?.knownGood ? t('timeline.cannotCheck', { why: t(`runChoice.why.${why}`) }) : undefined} onClick={() => mark(r, !r.mark?.knownGood, !!r.mark?.pinned)}>
                {r.mark?.knownGood ? t('timeline.unmarkWorking') : t('timeline.markWorking')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" data-action="pin" disabled={!r.known} onClick={() => mark(r, !!r.mark?.knownGood, !r.mark?.pinned)}>
                {r.mark?.pinned ? t('timeline.unpin') : t('timeline.pin')}
              </button>
            </li>
          );
        })}
      </ul>
      <div className="cv-discover-form">
        <button
          type="button"
          className="cv-btn"
          data-action="since-worked"
          disabled={!choice.run || busy !== null}
          aria-busy={busy === 'since'}
          title={choice.refused ? t('runChoice.refused', { when: times.when(choice.refused.startedMs), why: t(`runChoice.why.${choice.refused.why}`) }) : undefined}
          onClick={sinceWorked}
        >
          {t(busy === 'since' ? 'timeline.comparing' : 'timeline.sinceWorked')}
        </button>
        <button type="button" className="cv-btn" data-action="compare-picked" disabled={picked.length !== 2 || busy !== null} aria-busy={busy === 'pair'} onClick={compare}>{t(busy === 'pair' ? 'timeline.comparing' : 'timeline.comparePicked')}</button>
        {actions}
        {(diff || answer) && aiReady && (
          <button type="button" className="cv-btn" data-action="ask-ai" onClick={ask}>{t('timeline.askAi')}</button>
        )}
      </div>
      {dropped && <p className="cv-help" data-hint="tick-dropped">{t('timeline.tickDropped', { run: labelOf(dropped) })}</p>}
      {note}
      {refusal && refusal.focus === selected && <p className="cv-help" data-region="run-timeline-refusal">{refusal.text}</p>}
      {problem && <p className="cv-problem">{problem}</p>}
      {answer && <WhatChangedAnswer answer={answer} label={labelOf} onInFull={() => inFull(answer)} />}
      {diff && <RunComparison key={`${diff.before.id} ${diff.after.id}`} diff={diff} label={labelOf} />}
    </section>
  );
}
