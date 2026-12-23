/**
 * Tracert: a measured path, hop by hop, from this machine or from a
 * device — and a page drawn from it, the way Path-Trace draws a calculated
 * one.
 *
 * Path-Trace answers "where would it go" from routing tables already
 * collected and sends nothing. This answers "where did it go": a traceroute
 * run now, from this machine or by the device itself over SSH with a
 * saved login. Each answering hop is named by the crawled device
 * that holds its address, where one does; what changed since the last run
 * to the same target is marked. Nothing here is inferred: a hop
 * that did not answer is drawn as one that did not answer.
 */
import { useEffect, useMemo, useState } from 'react';
import { onProjectLeft } from '../lib/projectLeft';

import { t } from '../i18n';
import { applicationPageName, buildApplicationPage, type Application } from '../lib/appPath';
import { saveExport, slug } from '../lib/exports';
import { ipc, type CrawlResult, type TracerouteHopDto } from '../lib/ipc';
import { tracertCsv } from '../lib/resultsCsv';
import type { Hop, TraceResult } from '../lib/pathTrace';
import { changedHops } from '../lib/tracerouteDiff';
import { useStore, type TracertRun } from '../state/store';
import { SavedCredentialSelect } from './CredentialPicker';
import { TraceHopRow } from './TraceroutePanel';

/** The last run per source and target, this session only. */
const lastRun = new Map<string, TracerouteHopDto[]>();
// One project's hops are not the next project's "last time".
onProjectLeft(() => lastRun.clear());

/** A device's own traceroute in the shape this machine's is reported in. */
export function hopsFromDevice(hops: { ttl: number; address: string | null; rttsMs: number[] }[]): TracerouteHopDto[] {
  return hops.map((h) => ({
    hop: h.ttl,
    probes: h.address ? h.rttsMs.map((rttMs) => ({ host: h.address, rttMs })) : [{ host: null, rttMs: null }],
  }));
}

/**
 * The measured hops as a path the page builder draws: one step per hop,
 * named by the crawled device that answered where one is known, silent hops
 * kept as silent. Delivered when the last hop answered from the target;
 * otherwise the trace stopped, and the page says where.
 */
/**
 * The address in what traceroute printed for a hop.
 *
 * A trace run from this machine keeps each hop as the tool printed it:
 * `_gateway (192.168.77.1)`, an address with no name as
 * `10.40.50.9 (10.40.50.9)`, and on Windows `name [192.168.1.1]`. A crawled
 * device is known by its bare address, so the whole string never matched
 * one. What is in the last brackets is the address; with none, the text is.
 */
export function addressOfHop(host: string): string {
  const printed = host.trim();
  const m = /[([]\s*([0-9a-fA-F:.]+)\s*[)\]]$/.exec(printed);
  return m ? m[1]! : printed;
}

export function measuredPath(
  hops: readonly TracerouteHopDto[],
  target: string,
  nameOf: (address: string) => string | null,
): TraceResult {
  const first = (from: readonly TracerouteHopDto[]) =>
    from.flatMap((n) => n.probes.map((p) => p.host)).find((host): host is string => !!host) ?? null;
  const path: Hop[] = hops.map((h, i) => {
    const printed = first([h]);
    const answered = printed ? addressOfHop(printed) : null;
    const rtts = h.probes.filter((p) => p.rttMs !== null).map((p) => p.rttMs as number);
    const after = first(hops.slice(i + 1));
    const next = after ? addressOfHop(after) : null;
    const name = answered ? nameOf(answered) : null;
    return {
      device: answered ? (name ?? printed!) : `* (hop ${h.hop})`,
      prefix: answered ?? '*',
      protocol: 'measured',
      nextHop: next,
      outInterface: null,
      distance: null,
      metric: null,
      why: answered
        ? `Hop ${h.hop} answered from ${answered}${name ? ` (${name})` : ''}${rtts.length ? ` in ${rtts.map((r) => `${r} ms`).join(', ')}` : ''}.`
        : `Hop ${h.hop} did not answer.`,
      via: [],
    };
  });
  const last = first([...hops].reverse());
  if (last && addressOfHop(last) === target.trim()) return { kind: 'delivered', paths: [path] };
  const at = path.length ? path[path.length - 1]!.device : 'the source';
  return { kind: 'unreachable', paths: [path], at, reason: `The trace stopped at ${at} without reaching ${target}.` };
}

export function TracertPanel() {
  // The project by its id: its details are a new object after every save.
  const projectId = useStore((s) => s.meta?.id);
  const runsEnded = useStore((s) => s.runsEnded);
  const setHighlight = useStore((s) => s.setCanvasHighlight);
  // The destination is the shared question's.
  const target = useStore((s) => s.pathQuestion.to);
  const setTarget = (v: string) => useStore.getState().setPathQuestion({ to: v });
  const [source, setSource] = useState('machine');
  const [credentialId, setCredentialId] = useState<string | undefined>();
  const [result, setResult] = useState<CrawlResult | null>(null);
  // The trace itself — running or done, and what it found — lives in
  // the store, so leaving the tab and coming back shows it still.
  const trace = useStore((s) => s.tracertRun);
  const patchRun = (p: Partial<TracertRun>) => useStore.getState().setTracertRun(p);
  const hops = trace.hops;
  const setHops = (h: TracerouteHopDto[] | null) => patchRun({ hops: h });
  const complete = trace.complete;
  const setComplete = (c: boolean) => patchRun({ complete: c });
  const changed = useMemo(() => new Set(trace.changed), [trace.changed]);
  const setChanged = (c: Set<number>) => patchRun({ changed: [...c] });
  const hadPrevious = trace.hadPrevious;
  const setHadPrevious = (h: boolean) => patchRun({ hadPrevious: h });
  const ran = trace.ran;
  const setRan = (r: string | null) => patchRun({ ran: r });
  const busy = trace.busy;
  const setBusy = (b: boolean) => patchRun({ busy: b, began: b ? Date.now() : trace.began });
  const fromDevice = trace.fromDevice;
  const setFromDevice = (f: boolean) => patchRun({ fromDevice: f });
  const problem = trace.problem;
  const setProblem = (p: string | null) => patchRun({ problem: p });
  // Seconds since the trace began, from the store's clock.
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    if (!busy || trace.began === null) return;
    const began = trace.began;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a ticking clock starts from the current time
    setElapsed(Math.floor((Date.now() - began) / 1000));
    const tick = window.setInterval(() => setElapsed(Math.floor((Date.now() - began) / 1000)), 1000);
    return () => window.clearInterval(tick);
  }, [busy, trace.began]);

  // A device's hops as it prints them.
  useEffect(() => {
    if (!busy || !fromDevice) return;
    // `listen` resolves after a dynamic import; a cleanup that runs
    // first must still remove the listener when it arrives.
    let off: (() => void) | undefined;
    let gone = false;
    void ipc.onTracertProgress((e) => {
      useStore.getState().setTracertRun({ hops: hopsFromDevice(e.hops), complete: true });
    }).then((f) => { if (gone) f(); else off = f; });
    return () => { gone = true; off?.(); };
  }, [busy, fromDevice]);
  const [note, setNote] = useState<string | null>(null);

  // The newest crawl run names the hops and offers the devices to run from.
  // Read when the project is another one or a run has ended, and at no
  // save: it is the whole result of a crawl.
  useEffect(() => {
    if (!projectId) return;
    let live = true;
    void ipc
      .listCrawlRuns(projectId)
      .then((runs) => (runs[0] ? ipc.crawlRunResult(runs[0].id) : null))
      .then((r) => { if (live) setResult(r); })
      .catch(() => { if (live) setResult(null); });
    return () => {
      live = false;
    };
  }, [projectId, runsEnded]);

  const devices = useMemo(() => (result?.devices ?? []).filter((d) => d.address || d.addresses?.length), [result]);
  // By the address in what was printed for the hop, not by the whole of it.
  const nameOf = (host: string): string | null => {
    const address = addressOfHop(host);
    return devices.find((d) => d.address === address || (d.addresses ?? []).some((a) => a.ip === address))?.hostname ?? null;
  };
  const addressOf = (hostname: string): string | null => {
    const d = devices.find((x) => x.hostname === hostname);
    return d?.address ?? d?.addresses?.[0]?.ip ?? null;
  };
  const addressesOf = (hostname: string) => {
    const d = devices.find((x) => x.hostname === hostname);
    if (!d) return [];
    const reached = d.probeTarget || d.address;
    return [
      ...(reached ? [{ ip: reached, interface: null, isManagement: true }] : []),
      ...(d.addresses ?? []).map((a) => ({ ip: a.ip, interface: a.interface, isManagement: a.isManagement || a.ip === reached })),
    ];
  };

  const run = () => {
    const to = target.trim();
    if (!to) return;
    setProblem(null);
    setNote(null);
    setFromDevice(source !== 'machine');
    if (source !== 'machine') setHops(null);
    setBusy(true);
    const key = `${source}|${to}`;
    const finish = (got: TracerouteHopDto[], done: boolean, what: string) => {
      const previous = lastRun.get(key) ?? null;
      setHadPrevious(previous !== null);
      setChanged(changedHops(previous, got));
      lastRun.set(key, got);
      setHops(got);
      setComplete(done);
      setRan(what);
    };
    const work =
      source === 'machine'
        ? ipc.traceroute(to).then((r) => finish(r.hops, r.complete, t('tracert.ranHere')))
        : (() => {
            const address = addressOf(source);
            if (!credentialId) return Promise.reject(new Error(t('trace.needCredential', { device: source })));
            if (!address) return Promise.reject(new Error(t('trace.noSourceAddress', { device: source })));
            return ipc.tracerouteFromDevice(address, credentialId, to).then((r) => finish(hopsFromDevice(r.hops), r.complete, t('trace.measured', { platform: r.platform, command: r.command })));
          })();
    void work
      .catch((e: unknown) => {
        setProblem(e instanceof Error ? e.message : String(e));
        // Hops a device had printed before it failed stay, marked cut
        // short; the previous run's summary does not describe them.
        if (source !== 'machine') {
          setComplete(false);
          setRan(null);
          setHadPrevious(false);
          setChanged(new Set());
        }
      })
      .finally(() => setBusy(false));
  };

  const application = (): Application => ({
    name: `Tracert ${target.trim()}`,
    source: source === 'machine' ? t('tracert.thisMachine') : source,
    destination: target.trim(),
    protocol: 'icmp',
  });

  const createPage = () => {
    if (!hops) return;
    const app = application();
    const built = buildApplicationPage(measuredPath(hops, app.destination, nameOf), app, addressesOf);
    if (built.nodes.length === 0) {
      setProblem(t('trace.nothingToDraw'));
      return;
    }
    useStore.getState().addGeneratedPage(applicationPageName(app), { nodes: built.nodes, edges: built.edges });
    setHighlight(null, 'path');
    useStore.getState().requestFit();
    setNote(t('trace.pageMade', { name: applicationPageName(app) }));
  };

  /** The hops as the table shows them, through the save dialog. */
  const saveHops = () => {
    if (!hops) return;
    const project = useStore.getState().meta?.name ?? 'project';
    void saveExport(`${slug(project)}-tracert-${slug(target.trim())}.csv`, tracertCsv(hops, nameOf, changed), 'text/csv', useStore.getState().settings.exportFolder)
      .then((path) => { if (path) setNote(t('tracert.saved', { path })); })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  return (
    <div className="cv-pathtrace cv-tracert" data-region="tracert">
      <p className="cv-help">{t('tracert.help')}</p>
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>{t('tracert.from')}</span>
          <select className="cv-input cv-mono" value={source} onChange={(e) => setSource(e.target.value)}>
            <option value="machine">{t('tracert.thisMachine')}</option>
            {devices.map((d) => <option key={d.hostname} value={d.hostname}>{d.hostname}</option>)}
          </select>
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('tracert.to')}</span>
          <input className="cv-input cv-mono" value={target} spellCheck={false} placeholder="10.40.50.9"
            onChange={(e) => setTarget(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') run(); }} />
        </label>
        {source !== 'machine' && (
          <SavedCredentialSelect kind="ssh" triesAll label={t('trace.credential', { device: source })} value={credentialId} onChange={setCredentialId} />
        )}
        <button type="button" className="cv-btn cv-btn-start" disabled={busy || !target.trim()} onClick={run}>
          {busy ? t('tracert.runningFor', { seconds: elapsed }) : t('tracert.run')}
        </button>
        {hops && (
          <button type="button" className="cv-btn" onClick={createPage}>{t('trace.makePage')}</button>
        )}
        {hops && hops.length > 0 && !busy && (
          <button type="button" className="cv-btn" data-action="tracert-csv" onClick={saveHops}>{t('tracert.saveCsv')}</button>
        )}
      </div>
      {problem && <p className="cv-problem">{problem}</p>}
      {!problem && note && <p className="cv-help cv-trace-made">{note}</p>}
      {busy && fromDevice && <p className="cv-help" data-region="tracert-live">{t('tracert.deviceSlow')}</p>}
      {hops && (
        <>
          {!busy && <p className="cv-help">
            {ran}
            {' '}
            {!hadPrevious
              ? t('tracert.first')
              : changed.size > 0
                ? t('tracert.changed', { count: changed.size })
                : t('tracert.same')}
          </p>}
          {!complete && <p className="cv-field-hint is-warning">{t('tracert.cutShort')}</p>}
          {hops.length === 0 && <p className="cv-help">{t('traceroutePanel.noHopsCameBack')}</p>}
          {hops.length > 0 && (
            <table className="cv-tr-table" data-region="tracert-hops">
              <thead>
                <tr>
                  <th>{t('traceroutePanel.hop')}</th>
                  <th>{t('traceroutePanel.router')}</th>
                  <th>{t('traceroutePanel.rtt')}</th>
                  <th>{t('tracert.device')}</th>
                </tr>
              </thead>
              <tbody>
                {hops.map((hop) => (
                  <TraceHopRow key={hop.hop} hop={hop} changed={changed.has(hop.hop)}
                    device={hop.probes.map((p) => p.host).find((h): h is string => !!h) ? (nameOf(hop.probes.map((p) => p.host).find((h): h is string => !!h)!) ?? '—') : '—'} />
                ))}
              </tbody>
            </table>
          )}
        </>
      )}
    </div>
  );
}
