/**
 * What if, over a collection run: a device or link failure, or a proposed
 * change's lines. The model is the run's collected rows; no device is asked
 * and nothing is changed. What the sweep does not do, and for a change how
 * many of its lines were modelled, are shown before any result, and a result
 * that is short or empty is never worded as "nothing breaks" while a line
 * was not modelled. Every prefix and hop cites device, command and time.
 *
 * The run is chosen from a plain picker for now; `renderRunPicker` is the
 * seam a run timeline can fill later.
 *
 * "Ask the assistant" only fills the chat's input with a request to run the
 * same what-if through its own tool, and only where a provider is ready and
 * agreed to; the engineer reads and sends it, and nothing from the answer
 * leaves from here.
 */
import { useEffect, useMemo, useState, type ReactNode } from 'react';

import { t } from '../i18n';
import { saveExport } from '../lib/exports';
import { ipc, type CollectionRunSummary, type WhatIfAnswer } from '../lib/ipc';
import { changeLines, citeText, flowEndings, parseFlows, parseLinks, resultLabel, splitNames, whatIfMarkdown } from '../lib/whatif';
import { useStore } from '../state/store';

type Mode = 'failure' | 'change';

/** What a run picker is given and what it reports back. */
export type RunPickerProps = { runs: CollectionRunSummary[]; value: string; onChange: (runId: string) => void };

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The runs a what-if can be made over, newest first. */
export function modellableRuns(runs: CollectionRunSummary[]): CollectionRunSummary[] {
  return runs.filter((r) => !r.planOnly && r.devices > 0 && r.status !== 'running').sort((a, b) => b.startedMs - a.startedMs);
}

function PlainRunPicker({ runs, value, onChange }: RunPickerProps) {
  return (
    <label className="cv-field cv-field-narrow">
      <span>{t('whatif.runField')}</span>
      <select className="cv-input" data-field="whatif-run" value={value} onChange={(e) => onChange(e.target.value)}>
        {runs.length === 0 && <option value="">{t('whatif.runNone')}</option>}
        {runs.map((r) => <option key={r.id} value={r.id}>{t('whatif.runLabel', { id: r.id, when: new Date(r.startedMs).toLocaleString(), source: t(r.source === 'import' ? 'whatif.source.import' : 'whatif.source.live') })}</option>)}
      </select>
    </label>
  );
}

export function WhatIfPanel({ runs, renderRunPicker }: { runs: CollectionRunSummary[]; renderRunPicker?: (p: RunPickerProps) => ReactNode }) {
  const meta = useStore((s) => s.meta);
  const choices = useMemo(() => modellableRuns(runs), [runs]);
  const [run, setRun] = useState('');
  const [mode, setMode] = useState<Mode>('failure');
  const [devices, setDevices] = useState('');
  const [links, setLinks] = useState('');
  const [device, setDevice] = useState('');
  const [lines, setLines] = useState('');
  const [flows, setFlows] = useState('');
  const [answer, setAnswer] = useState<WhatIfAnswer | null>(null);
  const [asked, setAsked] = useState<{ mode: Mode; what: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [aiReady, setAiReady] = useState(false);
  const projectId = meta?.id ?? '';
  const chosen = run && choices.some((r) => r.id === run) ? run : (choices[0]?.id ?? '');

  useEffect(() => {
    void ipc
      .aiSettings()
      .then((s) => setAiReady(!!s && s.chatEnabled && s.agreed === true && (s.provider === 'ollama' || s.keys[s.provider] === true)))
      .catch(() => setAiReady(false));
  }, [projectId]);

  if (!meta) return null;

  const go = async () => {
    setProblem(null);
    setNote(null);
    const f = parseFlows(flows);
    if (f.bad.length) return setProblem(t('whatif.badFlows', { lines: f.bad.join('; ') }));
    const flowArg = f.flows.length ? f.flows : undefined;
    try {
      if (mode === 'failure') {
        const l = parseLinks(links);
        if (l.bad.length) return setProblem(t('whatif.badLinks', { lines: l.bad.join('; ') }));
        const names = splitNames(devices);
        if (names.length === 0 && l.links.length === 0) return setProblem(t('whatif.nothingDown'));
        setBusy(true);
        setAnswer(await ipc.whatIfFailure(names, l.links, chosen || undefined, flowArg));
        setAsked({ mode, what: [...names, ...l.links.map((x) => `${x.device} ${x.interface}`)].join(', ') });
      } else {
        const body = changeLines(lines);
        if (!device.trim() || body.length === 0) return setProblem(t('whatif.needDevice'));
        setBusy(true);
        setAnswer(await ipc.whatIfChange(device.trim(), body, chosen || undefined, flowArg));
        setAsked({ mode, what: device.trim() });
      }
    } catch (e) {
      setAnswer(null);
      setProblem(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const exportMd = async () => {
    if (!answer || !asked) return;
    try {
      const md = whatIfMarkdown(answer, t('whatif.exportTitle', { what: asked.what }));
      const path = await saveExport(t('whatif.exportName', { run: answer.run.id }), md, 'text/markdown');
      if (path) setNote(t('whatif.exported', { path }));
    } catch (e) {
      setProblem(errorText(e));
    }
  };

  const ask = () => {
    const request = mode === 'failure'
      ? t('whatif.ask.failure', { devices: splitNames(devices).join(', ') || '-', links: parseLinks(links).links.map((x) => `${x.device} ${x.interface}`).join(', ') || '-' })
      : t('whatif.ask.change', { device: device.trim(), lines: changeLines(lines).join('\n') });
    useStore.getState().askAi(null, request);
  };

  const change = answer?.change;
  const partial = !!change && change.modelled < change.lines;
  const picker = (renderRunPicker ?? ((p: RunPickerProps) => <PlainRunPicker {...p} />))({ runs: choices, value: chosen, onChange: setRun });

  return (
    <section data-region="whatif">
      <h3>{t('whatif.heading')}</h3>
      <p className="cv-help">{t('whatif.help')}</p>
      <div className="cv-discover-form" data-region="whatif-form">
        {picker}
        <label className="cv-field cv-field-narrow">
          <select className="cv-input" data-field="whatif-mode" value={mode} onChange={(e) => { setMode(e.target.value as Mode); setAnswer(null); setProblem(null); }}>
            <option value="failure">{t('whatif.mode.failure')}</option>
            <option value="change">{t('whatif.mode.change')}</option>
          </select>
        </label>
        {mode === 'failure' ? (
          <>
            <label className="cv-field"><span>{t('whatif.downDevices')}</span><input className="cv-input cv-mono" data-field="whatif-devices" value={devices} onChange={(e) => setDevices(e.target.value)} /></label>
            <label className="cv-field"><span>{t('whatif.downLinks')}</span><textarea className="cv-input cv-mono" data-field="whatif-links" rows={2} value={links} onChange={(e) => setLinks(e.target.value)} /></label>
          </>
        ) : (
          <>
            <label className="cv-field cv-field-narrow"><span>{t('whatif.changeDevice')}</span><input className="cv-input cv-mono" data-field="whatif-device" value={device} onChange={(e) => setDevice(e.target.value)} /></label>
            <label className="cv-field"><span>{t('whatif.changeLines')}</span><textarea className="cv-input cv-mono" data-field="whatif-lines" rows={4} value={lines} onChange={(e) => setLines(e.target.value)} /></label>
          </>
        )}
        <label className="cv-field"><span>{t('whatif.flows')}</span><textarea className="cv-input cv-mono" data-field="whatif-flows" rows={2} value={flows} onChange={(e) => setFlows(e.target.value)} /></label>
        <button type="button" className="cv-btn" data-action="whatif-go" disabled={!chosen || busy} onClick={() => void go()}>{busy ? t('whatif.going') : t('whatif.go')}</button>
      </div>
      {mode === 'change' && <p className="cv-help" data-hint="whatif-firewall">{t('whatif.firewallNotModelled')}</p>}
      {problem && <p className="cv-problem" data-hint="whatif-problem">{problem}</p>}
      {note && <p className="cv-help" data-hint="whatif-note">{note}</p>}

      {answer && (
        <div data-region="whatif-answer" data-op={answer.op}>
          <div className="cv-help is-warning" data-region="whatif-limits">
            <strong>{t('whatif.limits')}</strong>
            <ul>{answer.limits.map((l, i) => <li key={i}>{l}</li>)}</ul>
          </div>
          {change && (
            <div data-region="whatif-change">
              <h4>{t('whatif.change.heading', { device: change.device })}</h4>
              <p data-field="whatif-summary"><strong>{change.summary}</strong></p>
              {partial && <p className="cv-help is-warning" data-hint="whatif-partial">{t('whatif.change.notAll')}</p>}
              <ul data-region="whatif-lines">
                {change.edits.map((e, i) => (
                  <li key={i} data-modelled={e.modelled ? 'yes' : 'no'}>
                    <code className="cv-mono">{e.line.trim()}</code> {e.modelled ? t('whatif.line.modelled') : t('whatif.line.notModelled')}
                    {e.note ? ` (${e.note})` : ''}
                    {e.edits.filter((x) => x.kind === 'unknown').map((x, j) => <span key={j} className="cv-help"> {x.kind === 'unknown' ? x.reason : ''}</span>)}
                  </li>
                ))}
              </ul>
              {change.routes.length > 0 && (
                <>
                  <h4>{t('whatif.change.routes')}</h4>
                  <ul data-region="whatif-routes">
                    {change.routes.map((r, i) => <li key={i}>{`${t(`whatif.route.${r.change}`)} ${r.prefix} (${r.vrf}): `}<code className="cv-mono">{r.line.trim()}</code> {r.cites.map((c) => (c.proposed ? t('whatif.proposedCite') : citeText(c))).join('; ')}</li>)}
                  </ul>
                </>
              )}
            </div>
          )}
          {!change && (
            <p className="cv-help" data-region="whatif-down">{t('whatif.down.heading')}: {[...answer.down.devices, ...answer.down.links.map((l) => `${l.device} ${l.interface}`)].join(', ')}</p>
          )}
          <p className="cv-help" data-hint="whatif-times">{t('whatif.run', { id: answer.run.id })} {t('whatif.times', { times: answer.run.times })}</p>

          <h4>{t('whatif.prefixes.heading')}</h4>
          {answer.prefixes.length === 0 ? (
            <p className="cv-help" data-hint="whatif-prefixes-none">{partial ? t('whatif.change.notAll') : t('whatif.prefixes.none')}</p>
          ) : (
            <table className="cv-tr-table" data-region="whatif-prefixes">
              <thead><tr><th>{t('whatif.prefix.device')}</th><th>{t('whatif.prefix.vrf')}</th><th>{t('whatif.prefix.prefix')}</th><th>{t('whatif.prefix.loss')}</th><th>{t('whatif.prefix.cited')}</th></tr></thead>
              <tbody>
                {answer.prefixes.map((p, i) => (
                  <tr key={i}>
                    <td>{p.device}</td><td>{p.vrf}</td><td className="cv-mono">{p.prefix}{p.vlan ? ` (VLAN ${p.vlan})` : ''}</td><td>{t(`whatif.loss.${p.loss}`)}</td>
                    <td className="cv-mono" data-field="cites">{p.cites.map(citeText).join('; ')}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}

          <h4>{t('whatif.flows.heading')}</h4>
          {answer.flows.length === 0 ? (
            <p className="cv-help" data-hint="whatif-flows-none">{partial ? t('whatif.change.notAll') : t('whatif.flows.none')}</p>
          ) : (
            <table className="cv-tr-table" data-region="whatif-flows">
              <thead><tr><th>{t('whatif.flow.from')}</th><th>{t('whatif.flow.to')}</th><th>{t('whatif.flow.result')}</th><th>{t('whatif.flow.before')}</th><th>{t('whatif.flow.after')}</th><th>{t('whatif.flow.cited')}</th></tr></thead>
              <tbody>
                {answer.flows.map((f, i) => {
                  const e = flowEndings(f);
                  const cites = [...new Set([...f.before, ...f.after].flatMap((p) => p.hops.flatMap((h) => h.cites)).map(citeText))];
                  return (
                    <tr key={i} data-result={f.result.kind} className={f.result.kind === 'unchanged' ? '' : 'is-warning'}>
                      <td className="cv-mono">{f.from}</td><td className="cv-mono">{f.to}</td><td>{resultLabel(f)}</td><td>{e.before}</td><td>{e.after}</td>
                      <td className="cv-mono" data-field="cites">{cites.join('; ')}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
          {answer.withheld.length > 0 && (
            <div className="cv-help is-warning" data-region="whatif-withheld"><strong>{t('whatif.withheld')}</strong><ul>{answer.withheld.map((w, i) => <li key={i}>{w}</li>)}</ul></div>
          )}
          <button type="button" className="cv-btn" data-action="whatif-export" onClick={() => void exportMd()}>{t('whatif.export')}</button>
        </div>
      )}

      {aiReady && (
        <div className="cv-intent-english" data-region="whatif-ask">
          <h4>{t('whatif.ask.heading')}</h4>
          <p className="cv-help">{t('whatif.ask.help')}</p>
          <button type="button" className="cv-btn" data-action="whatif-ask" disabled={mode === 'failure' ? splitNames(devices).length + parseLinks(links).links.length === 0 : !device.trim() || changeLines(lines).length === 0} onClick={ask}>{t('whatif.ask.send')}</button>
        </div>
      )}
    </section>
  );
}
