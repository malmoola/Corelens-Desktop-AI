/**
 * Intent checks over collection runs. The engineer says how the network
 * should be, one typed assertion at a time, kept in the project document
 * under `assertions`; Corelens judges them over a run in Rust from what the
 * run collected, with no device asked and no model used, and every verdict
 * cites the device, command and time of the rows it rests on. A table the
 * run did not fill is "not judged" with why, never a pass.
 *
 * The run is chosen from a plain list for now; a timeline of runs can take
 * its place. When a collection or an import finishes, the new run is
 * checked against the one before it and what passed there and fails now is
 * said at the top.
 *
 * "Write it in English" hands the engineer's words to the chat, which can
 * only offer a draft inside an investigation the engineer approved. A draft
 * is shown as Corelens renders the typed assertion, never in the
 * assistant's words, and joins the document only when Add is pressed.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import {
  KINDS,
  asCite,
  citesOf,
  draftRequest,
  emptySet,
  newlyFailing,
  readSet,
  renderAssertion,
  withAssertion,
  withoutAssertion,
  type AssertionKind,
  type Check,
  type Compare,
  type Endpoint,
  type Evaluated,
  type IntentCite,
  type IntentDraft,
  type Judged,
  type Match,
} from '../lib/assertions';
import { citeLabel, coverageLabel, handleChip, resolvedLabel } from '../lib/cite';
import { ipc, type CiteResolved, type CollectionRunSummary } from '../lib/ipc';
import { useStore } from '../state/store';

type EndKind = 'device' | 'address' | 'prefix' | 'vlan';
const END_KINDS: EndKind[] = ['device', 'address', 'prefix', 'vlan'];
const MATCHES: Match[] = ['eq', 'ne', 'contains', 'present', 'absent'];
const COMPARES: Compare[] = ['eq', 'ne', 'lt', 'le', 'gt', 'ge'];

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The runs a check can be made over, newest first. */
export function judgeableRuns(runs: CollectionRunSummary[]): CollectionRunSummary[] {
  return runs.filter((r) => !r.planOnly && r.devices > 0 && r.status !== 'running').sort((a, b) => b.startedMs - a.startedMs);
}

function endpoint(kind: EndKind, text: string): Endpoint | null {
  const v = text.trim();
  if (!v) return null;
  if (kind === 'vlan') {
    const n = Number(v);
    return Number.isInteger(n) && n >= 1 && n <= 4094 ? { vlan: n } : null;
  }
  return { [kind]: v } as Endpoint;
}

/** The builder's fields as a typed assertion, or null while one is missing. */
function built(f: Fields): (Check & { name?: string }) | null {
  const devices = f.devices.split(',').map((d) => d.trim()).filter(Boolean);
  const scope = devices.length ? { devices } : {};
  const name = f.name.trim() ? { name: f.name.trim() } : {};
  switch (f.kind) {
    case 'fact': {
      const n = Number(f.n);
      if (!f.table.trim() || !Number.isInteger(n) || n < 0) return null;
      const needsValue = f.matchOp !== 'present' && f.matchOp !== 'absent';
      const where = f.column.trim() ? [{ column: f.column.trim(), op: f.matchOp, ...(needsValue ? { value: f.value } : {}) }] : [];
      return { kind: 'fact', table: f.table.trim(), ...scope, ...(where.length ? { where } : {}), count: { op: f.countOp, n }, ...name };
    }
    case 'reachable':
    case 'isolated':
    case 'only_through': {
      const from = endpoint(f.fromKind, f.from);
      const to = endpoint(f.toKind, f.to);
      if (!from || !to) return null;
      const port = f.port.trim() ? Number(f.port) : undefined;
      if (port !== undefined && (!Number.isInteger(port) || port < 0 || port > 65535)) return null;
      const flow = { from, to, ...(f.vrf.trim() ? { vrf: f.vrf.trim() } : {}), ...(f.protocol.trim() ? { protocol: f.protocol.trim() } : {}), ...(port !== undefined ? { port } : {}) };
      if (f.kind !== 'only_through') return { kind: f.kind, ...flow, ...name };
      if (!f.via.trim()) return null;
      return { kind: 'only_through', ...flow, via: f.viaKind === 'device' ? { device: f.via.trim() } : { zone: f.via.trim() }, ...name };
    }
    default:
      return { kind: f.kind, ...scope, ...name };
  }
}

type Fields = {
  kind: AssertionKind;
  name: string;
  devices: string;
  table: string;
  column: string;
  matchOp: Match;
  value: string;
  countOp: Compare;
  n: string;
  fromKind: EndKind;
  from: string;
  toKind: EndKind;
  to: string;
  viaKind: 'device' | 'zone';
  via: string;
  protocol: string;
  port: string;
  vrf: string;
};

const START: Fields = { kind: 'trunk_ends_agree', name: '', devices: '', table: '', column: '', matchOp: 'eq', value: '', countOp: 'eq', n: '0', fromKind: 'vlan', from: '', toKind: 'address', to: '', viaKind: 'device', via: '', protocol: '', port: '', vrf: '' };

/** Cites as chips that say where each fact came from when opened. */
function CiteChips({ cites, projectId }: { cites: IntentCite[]; projectId: string }) {
  const [open, setOpen] = useState<{ handle: string; resolved: CiteResolved | null; error: string | null } | null>(null);
  const toggle = async (handle: string) => {
    if (open?.handle === handle) return setOpen(null);
    setOpen({ handle, resolved: null, error: null });
    try {
      const resolved = await ipc.citeResolve(projectId, handle);
      setOpen((o) => (o?.handle === handle ? { handle, resolved, error: null } : o));
    } catch (e) {
      setOpen((o) => (o?.handle === handle ? { handle, resolved: null, error: errorText(e) } : o));
    }
  };
  const shown = cites.slice(0, 30);
  return (
    <div className="cv-intent-cites">
      {shown.map((c, i) =>
        c.handle ? (
          <button key={i} type="button" className={`cv-cite-chip${open?.handle === c.handle ? ' is-open' : ''}`} data-action="cite-open" data-handle={c.handle} title={citeLabel(asCite(c))} aria-expanded={open?.handle === c.handle} onClick={() => void toggle(c.handle as string)}>
            {handleChip(c.handle)}
          </button>
        ) : (
          <span key={i} className="cv-cite-chip" data-hint="cite-unhandled">{citeLabel(asCite(c))}</span>
        ),
      )}
      {open && (
        <div className="cv-cite-detail" data-region="cite-detail" data-handle={open.handle}>
          <code className="cv-mono">{open.handle}</code>
          {open.error !== null ? <p className="cv-help is-error">{open.error}</p> : open.resolved === null ? <p className="cv-help">{t('cite.opening')}</p> : <p data-hint="cite-label">{resolvedLabel(open.resolved)}</p>}
        </div>
      )}
    </div>
  );
}

/** One verdict: what it came to, each failure or gap, and its cites. */
function Verdict({ e, projectId }: { e: Evaluated; projectId: string }) {
  if (e.withheld) return <p className="cv-help is-warning" data-verdict="withheld">{t('intents.withheld')}</p>;
  return (
    <div className="cv-intent-verdict" data-verdict={e.verdict}>
      <strong className={e.verdict === 'fail' ? 'is-warning' : undefined}>{t(`intents.verdict.${e.verdict}`)}</strong>
      {e.verdict === 'pass' && <span> — {e.says}</span>}
      {e.verdict === 'unjudged' && <span data-field="reason"> — {e.reason}</span>}
      {e.verdict === 'fail' && (
        <>
          <span> — {t('intents.failures', { count: e.failures.length })}</span>
          <ul data-region="intent-failures">{e.failures.map((f, i) => <li key={i}>{f.says}</li>)}</ul>
        </>
      )}
      {e.verdict === 'unjudged' && e.gaps.length > 0 && <ul data-region="intent-gaps">{e.gaps.map((g, i) => <li key={i}>{`${g.name} ${g.table}: ${coverageLabel(g.coverage)}`}</li>)}</ul>}
      {e.notJudged && e.notJudged.length > 0 && <p className="cv-help" data-field="not-judged">{t('intents.notJudged', { gaps: e.notJudged.map((g) => `${g.name} ${g.table} (${coverageLabel(g.coverage)})`).join('; ') })}</p>}
      {e.representatives && e.representatives.length > 0 && <p className="cv-help" data-field="representatives">{t('intents.passedFor', { targets: e.representatives.map((r) => r.target).join(', ') })}</p>}
      {e.notes?.map((n, i) => <p key={i} className="cv-help">{n}</p>)}
      <CiteChips cites={citesOf(e)} projectId={projectId} />
    </div>
  );
}

export function IntentPanel({ runs }: { runs: CollectionRunSummary[] }) {
  const meta = useStore((s) => s.meta);
  const stored = useStore((s) => s.doc.assertions);
  const set = useMemo(() => (stored ? readSet(stored) : emptySet()), [stored]);
  const choices = useMemo(() => judgeableRuns(runs), [runs]);
  const [run, setRun] = useState('');
  const [fields, setFields] = useState<Fields>(START);
  const [judged, setJudged] = useState<Judged | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [drafts, setDrafts] = useState<IntentDraft[]>([]);
  const [english, setEnglish] = useState('');
  const [aiReady, setAiReady] = useState(false);
  const projectId = meta?.id ?? '';
  const chosen = run || choices[0]?.id || '';
  const field = <K extends keyof Fields>(k: K, v: Fields[K]) => setFields((f) => ({ ...f, [k]: v }));

  const check = useCallback(
    async (runId: string, against: string | null) => {
      if (!projectId || !runId) return;
      setBusy(true);
      setProblem(null);
      try {
        setJudged(await ipc.intentEvaluate(projectId, runId, useStore.getState().doc.assertions ? readSet(useStore.getState().doc.assertions) : emptySet(), against));
      } catch (e) {
        setProblem(errorText(e));
      } finally {
        setBusy(false);
      }
    },
    [projectId],
  );

  const refreshDrafts = useCallback(() => {
    if (!projectId) return;
    void ipc.intentDrafts(projectId).then((d) => setDrafts(Array.isArray(d) ? d : [])).catch(() => setDrafts([]));
  }, [projectId]);

  // Drafts offered, and a run that finished: checked against the one before.
  useEffect(() => {
    refreshDrafts();
    let stopped = false;
    const offs: (() => void)[] = [];
    void ipc.onIntentDraft((e) => { if (e.projectId === projectId) refreshDrafts(); }).then((off) => (stopped ? off() : offs.push(off)));
    void ipc
      .onIntentsRun((e) => {
        if (e.projectId !== projectId) return;
        setRun(e.runId);
        setNote(e.previous ? t('intents.newRun', { run: e.runId, before: e.previous }) : t('intents.newRunFirst', { run: e.runId }));
        if ((useStore.getState().doc.assertions ? readSet(useStore.getState().doc.assertions).assertions.length : 0) > 0) void check(e.runId, e.previous);
      })
      .then((off) => (stopped ? off() : offs.push(off)));
    return () => {
      stopped = true;
      offs.forEach((off) => off());
    };
  }, [projectId, refreshDrafts, check]);

  // "Write it in English" is offered only where the chat could send it.
  useEffect(() => {
    void ipc
      .aiSettings()
      .then((s) => setAiReady(!!s && s.chatEnabled && s.agreed === true && (s.provider === 'ollama' || s.keys[s.provider] === true)))
      .catch(() => setAiReady(false));
  }, [projectId]);

  if (!meta) return null;
  const draftCheck = built(fields);
  const add = () => {
    if (!draftCheck) return setProblem(t('intents.incomplete'));
    setProblem(null);
    useStore.getState().setAssertions(withAssertion(set, draftCheck));
    setFields({ ...START, kind: fields.kind });
  };
  const previousOf = (id: string) => {
    const at = choices.findIndex((r) => r.id === id);
    return at >= 0 ? (choices[at + 1]?.id ?? null) : null;
  };
  const resultOf = (id: string) => judged?.results.find((r) => r.id === id);
  const failing = newlyFailing(judged?.transitions);
  const nameOf = (id: string) => {
    const a = set.assertions.find((x) => x.id === id);
    return a ? (a.name ?? renderAssertion(a)) : id;
  };
  const isPath = fields.kind === 'reachable' || fields.kind === 'isolated' || fields.kind === 'only_through';

  return (
    <section data-region="intents">
      <h3>{t('intents.heading')}</h3>
      <p className="cv-help">{t('intents.help')}</p>
      {note && <p className="cv-help" data-hint="intents-new-run">{note}</p>}
      {failing.length > 0 && judged?.against && (
        <div className="cv-intent-transitions is-warning" data-region="intent-transitions">
          <strong>{t('intents.transitions', { count: failing.length, before: judged.against, after: judged.run })}</strong>
          <ul>{failing.map((tr) => <li key={tr.id} data-assertion={tr.id}>{t('intents.transitionOne', { name: nameOf(tr.id) })}</li>)}</ul>
        </div>
      )}

      {set.assertions.length === 0 ? (
        <p className="cv-help" data-hint="intents-none">{t('intents.none')}</p>
      ) : (
        <ul className="cv-intent-list" data-region="intent-list">
          {set.assertions.map((a) => {
            const r = resultOf(a.id);
            return (
              <li key={a.id} data-assertion={a.id}>
                <div className="cv-intent-row">
                  <span data-field="rendered">{renderAssertion(a)}</span>
                  {a.name && <em className="cv-help"> ({a.name})</em>}
                  <button type="button" className="cv-btn cv-btn-small" data-action="intent-remove" onClick={() => useStore.getState().setAssertions(withoutAssertion(set, a.id))}>{t('intents.remove')}</button>
                </div>
                {r && <Verdict e={r} projectId={projectId} />}
              </li>
            );
          })}
        </ul>
      )}

      <div className="cv-discover-form" data-region="intent-run">
        <label className="cv-field cv-field-narrow">
          <span>{t('intents.run')}</span>
          <select className="cv-input" value={chosen} onChange={(e) => { setRun(e.target.value); setJudged(null); }}>
            {choices.length === 0 && <option value="">{t('intents.runNone')}</option>}
            {choices.map((r) => <option key={r.id} value={r.id}>{t('intents.runLabel', { id: r.id, when: new Date(r.startedMs).toLocaleString(), source: t(r.source === 'import' ? 'intents.source.import' : 'intents.source.live') })}</option>)}
          </select>
        </label>
        <button type="button" className="cv-btn" data-action="intent-check" disabled={!chosen || busy || set.assertions.length === 0} onClick={() => void check(chosen, previousOf(chosen))}>{busy ? t('intents.checking') : t('intents.check')}</button>
      </div>
      {judged && (
        <p className="cv-help" data-hint="intent-times">
          {t('intents.times', { times: judged.times })} {judged.against ? t('intents.againstRun', { run: judged.against }) : ''} {useStore.getState().dirty ? t('intents.unsaved') : ''}
        </p>
      )}
      {problem && <p className="cv-problem">{problem}</p>}

      <div className="cv-intent-builder" data-region="intent-builder">
        <h4>{t('intents.add')}</h4>
        <div className="cv-discover-form">
          <label className="cv-field">
            <span>{t('intents.kind')}</span>
            <select className="cv-input" data-field="intent-kind" value={fields.kind} onChange={(e) => field('kind', e.target.value as AssertionKind)}>
              {KINDS.map((k) => <option key={k} value={k}>{t(`intents.kind.${k}`)}</option>)}
            </select>
          </label>
          {!isPath && <label className="cv-field"><span>{t('intents.devices')}</span><input className="cv-input cv-mono" data-field="intent-devices" value={fields.devices} onChange={(e) => field('devices', e.target.value)} /></label>}
          {fields.kind === 'fact' && (
            <>
              <label className="cv-field cv-field-narrow"><span>{t('intents.table')}</span><input className="cv-input cv-mono" data-field="intent-table" value={fields.table} onChange={(e) => field('table', e.target.value)} /></label>
              <label className="cv-field cv-field-narrow"><span>{t('intents.column')}</span><input className="cv-input cv-mono" data-field="intent-column" value={fields.column} onChange={(e) => field('column', e.target.value)} /></label>
              <label className="cv-field cv-field-narrow">
                <span>{t('intents.matchOp')}</span>
                <select className="cv-input" data-field="intent-match" value={fields.matchOp} onChange={(e) => field('matchOp', e.target.value as Match)}>
                  {MATCHES.map((m) => <option key={m} value={m}>{t(`intents.match.${m}`, { column: fields.column || '…', value: '…' })}</option>)}
                </select>
              </label>
              <label className="cv-field cv-field-narrow"><span>{t('intents.value')}</span><input className="cv-input cv-mono" data-field="intent-value" value={fields.value} onChange={(e) => field('value', e.target.value)} /></label>
              <label className="cv-field cv-field-narrow">
                <span>{t('intents.countOp')}</span>
                <select className="cv-input" data-field="intent-count" value={fields.countOp} onChange={(e) => field('countOp', e.target.value as Compare)}>
                  {COMPARES.map((c) => <option key={c} value={c}>{t(`intents.compare.${c}`, { n: 'n', count: 2 })}</option>)}
                </select>
              </label>
              <label className="cv-field cv-field-narrow"><span>{t('intents.n')}</span><input className="cv-input cv-mono" data-field="intent-n" inputMode="numeric" value={fields.n} onChange={(e) => field('n', e.target.value)} /></label>
            </>
          )}
          {isPath && (
            <>
              {(['from', 'to'] as const).map((end) => (
                <label key={end} className="cv-field">
                  <span>{t(`intents.${end}`)}</span>
                  <select className="cv-input" data-field={`intent-${end}-kind`} value={fields[`${end}Kind`]} onChange={(e) => field(`${end}Kind`, e.target.value as EndKind)}>
                    {END_KINDS.map((k) => <option key={k} value={k}>{t(`intents.endKind.${k}`)}</option>)}
                  </select>
                  <input className="cv-input cv-mono" data-field={`intent-${end}`} value={fields[end]} onChange={(e) => field(end, e.target.value)} />
                </label>
              ))}
              {fields.kind === 'only_through' && (
                <label className="cv-field">
                  <span>{t('intents.via')}</span>
                  <select className="cv-input" data-field="intent-via-kind" value={fields.viaKind} onChange={(e) => field('viaKind', e.target.value as 'device' | 'zone')}>
                    <option value="device">{t('intents.viaKind.device')}</option>
                    <option value="zone">{t('intents.viaKind.zone')}</option>
                  </select>
                  <input className="cv-input cv-mono" data-field="intent-via" value={fields.via} onChange={(e) => field('via', e.target.value)} />
                </label>
              )}
              <label className="cv-field cv-field-narrow"><span>{t('intents.protocolField')}</span><input className="cv-input cv-mono" data-field="intent-protocol" value={fields.protocol} onChange={(e) => field('protocol', e.target.value)} /></label>
              <label className="cv-field cv-field-narrow"><span>{t('intents.portField')}</span><input className="cv-input cv-mono" data-field="intent-port" inputMode="numeric" value={fields.port} onChange={(e) => field('port', e.target.value)} /></label>
              <label className="cv-field cv-field-narrow"><span>{t('intents.vrfField')}</span><input className="cv-input cv-mono" data-field="intent-vrf" value={fields.vrf} onChange={(e) => field('vrf', e.target.value)} /></label>
            </>
          )}
          <label className="cv-field"><span>{t('intents.name')}</span><input className="cv-input" data-field="intent-name" value={fields.name} onChange={(e) => field('name', e.target.value)} /></label>
        </div>
        {draftCheck && <p className="cv-help" data-hint="intent-preview">{renderAssertion(draftCheck)}</p>}
        <button type="button" className="cv-btn" data-action="intent-add" disabled={!draftCheck} onClick={add}>{t('intents.add')}</button>
      </div>

      {aiReady && (
        <div className="cv-intent-english" data-region="intent-english">
          <h4>{t('intents.english.heading')}</h4>
          <p className="cv-help">{t('intents.english.help')}</p>
          <textarea className="cv-input" data-field="intent-english" rows={2} placeholder={t('intents.english.placeholder')} value={english} onChange={(e) => setEnglish(e.target.value)} />
          <button type="button" className="cv-btn" data-action="intent-english" disabled={!english.trim()} onClick={() => { useStore.getState().askAi(null, draftRequest(english)); setEnglish(''); }}>{t('intents.english.send')}</button>
        </div>
      )}

      {drafts.length > 0 && (
        <div className="cv-intent-drafts" data-region="intent-drafts">
          <h4>{t('intents.drafts')}</h4>
          <ul>
            {drafts.map((d) => (
              <li key={d.id} data-draft={d.id}>
                <div data-field="rendered">{renderAssertion(d.assertion)}</div>
                <p className="cv-help">{t('intents.draftBy', { who: d.draftedBy, run: d.run })}</p>
                <Verdict e={d.evaluated} projectId={projectId} />
                <button
                  type="button"
                  className="cv-btn cv-btn-small cv-btn-start"
                  data-action="intent-draft-add"
                  onClick={() => {
                    const { id: _id, ...check } = d.assertion;
                    void _id;
                    useStore.getState().setAssertions(withAssertion(set, check as Check & { name?: string }));
                    setNote(t('intents.draftAdded'));
                    void ipc.intentDraftDiscard(projectId, d.id).finally(refreshDrafts);
                  }}
                >
                  {t('intents.draftAdd')}
                </button>
                <button type="button" className="cv-btn cv-btn-small" data-action="intent-draft-discard" onClick={() => void ipc.intentDraftDiscard(projectId, d.id).finally(refreshDrafts)}>{t('intents.draftDiscard')}</button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
