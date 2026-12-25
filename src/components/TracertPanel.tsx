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
 *
 * A device's right-click menu asks here too: Traceroute opens this tab
 * with the device's checked address as the destination and runs the trace
 * from this machine.
 */
import { useEffect, useMemo, useState } from 'react';
import { onProjectLeft } from '../lib/projectLeft';

import { t } from '../i18n';
import { applicationPageName, buildApplicationPage, type Application } from '../lib/appPath';
import { saveExport, slug } from '../lib/exports';
import { offeredPort as portOffered, portForDevices, sshPortFor } from '../lib/devicePort';
import { ipc, type CrawlResult, type TracerouteHopDto } from '../lib/ipc';
import { tracertCsv } from '../lib/resultsCsv';
import type { Hop, TraceResult } from '../lib/pathTrace';
import { changedHops, comparedUpTo, type Trace } from '../lib/tracerouteDiff';
import { traceVerdict } from '../lib/traceVerdict';
import { drawnTypes } from '../lib/stepTypes';
import { activePage } from '../lib/pages';
import { kept, useKept } from '../lib/keptState';
import { monitoredNodes } from '../state/chromeSelectors';
import { useStore, type TracertRun } from '../state/store';
import { SavedCredentialSelect, useOfferedLogin } from './CredentialPicker';
import { useVaultRefusal } from './VaultGate';
import { ShowInFolder, useWrittenPath } from './ShowInFolder';

/** The last run per source and target, this session only. */
const lastRun = new Map<string, Trace>();
// One project's hops are not the next project's "last time".
onProjectLeft(() => lastRun.clear());

/** Where the trace is run from, and the login it asks a device with: kept
 *  with the hops they gave, which are still shown when the tab is opened
 *  again. The login is a saved one, by its id; `undefined` is not chosen,
 *  `null` is chosen to be none. */
const tracertFrom = kept(() => 'machine');
const tracertLogin = kept<string | null | undefined>(() => undefined);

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
  /** The address a target that is a name was traced to, where known. */
  address: string | null = null,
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
  if (last && addressOfHop(last) === (address ?? target).trim()) return { kind: 'delivered', paths: [path] };
  const at = path.length ? path[path.length - 1]!.device : 'the source';
  return { kind: 'unreachable', paths: [path], at, reason: `The trace stopped at ${at} without reaching ${target}.` };
}

export function TracertPanel() {
  // The project by its id: its details are a new object after every save.
  const projectId = useStore((s) => s.meta?.id);
  const runsEnded = useStore((s) => s.runsEnded);
  const setHighlight = useStore((s) => s.setCanvasHighlight);
  // The destination is the shared question's, unless a device's menu gave
  // this tab one of its own; typing in To goes back to the shared one.
  const shared = useStore((s) => s.pathQuestion.to);
  const ownTo = useStore((s) => s.tracertTo);
  const target = ownTo ?? shared;
  const setTarget = (v: string) => {
    const s = useStore.getState();
    s.setTracertTo(null);
    s.setPathQuestion({ to: v });
  };
  const [source, setSource] = useKept(tracertFrom);
  const [chosenLogin, setChosenLogin] = useKept(tracertLogin);
  const offeredLogin = useOfferedLogin();
  const credentialId = chosenLogin === undefined ? offeredLogin : (chosenLogin ?? undefined);
  const [result, setResult] = useState<CrawlResult | null>(null);
  // The SSH port the run whose devices are listed reached them on; a port
  // typed here is dialled instead.
  const [ofRun, setRunPort] = useState<ReturnType<typeof portForDevices>>(null);
  const [typedPort, setTypedPort] = useState('');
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
  useVaultRefusal(problem, () => setProblem(null));
  // A trace is a job, this machine's and a device's alike: Stop asks it to
  // end, and a device's command is ended with its session. The hops found
  // by then stay.
  const traceJob = useStore((s) => s.jobs.find((j) => j.kind === (fromDevice ? 'traceroute' : 'trace-here')));
  const stop = () => {
    if (!traceJob) return;
    void ipc.cancelJob(traceJob.id).catch(() => false);
  };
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
  const [written, keepWritten] = useWrittenPath(note);

  // The newest crawl run names the hops and offers the devices to run from.
  // Read when the project is another one or a run has ended, and at no
  // save: it is the whole result of a crawl.
  useEffect(() => {
    if (!projectId) return;
    let live = true;
    void ipc
      .listCrawlRuns(projectId)
      .then(async (runs) => {
        const newest = runs[0];
        const [r, port] = await Promise.all([
          newest ? ipc.crawlRunResult(newest.id) : Promise.resolve(null),
          newest
            ? Promise.all([ipc.listCollectionRuns(projectId).catch(() => []), ipc.getSettings().then((st) => st.scanPort, () => undefined)])
              .then(([cs, formPort]) => portForDevices(newest.id, cs, formPort, newest.seed))
            : Promise.resolve(null),
        ]);
        if (live) {
          setResult(r);
          setRunPort(port);
          // A source kept from an earlier run is one only where this one has it.
          setSource((was) => (was === 'machine' || r?.devices.some((d) => d.hostname === was) ? was : 'machine'));
        }
      })
      .catch(() => { if (live) { setResult(null); setRunPort(null); } });
    return () => {
      live = false;
    };
  }, [projectId, runsEnded, setSource]);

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
  // The port offered for a device: its own where it is drawn with one,
  // else the one the run logged in to it on.
  const drawn = useStore(monitoredNodes);
  const offeredFor = (hostname: string) => {
    const d = devices.find((x) => x.hostname === hostname);
    return portOffered(drawn, d ? { address: addressOf(hostname) ?? '', name: hostname, sshPort: d.sshPort } : null, ofRun);
  };
  const offeredPort = source === 'machine' ? null : offeredFor(source);
  const addressesOf = (hostname: string) => {
    const d = devices.find((x) => x.hostname === hostname);
    if (!d) return [];
    const reached = d.probeTarget || d.address;
    return [
      ...(reached ? [{ ip: reached, interface: null, isManagement: true }] : []),
      ...(d.addresses ?? []).map((a) => ({ ip: a.ip, interface: a.interface, isManagement: a.isManagement || a.ip === reached })),
    ];
  };

  /** Runs a trace to an address from this machine or from a device. */
  const start = (from: string, destination: string) => {
    const to = destination.trim();
    if (!to) return;
    setProblem(null);
    setNote(null);
    setFromDevice(from !== 'machine');
    // The hops of the trace before are not the answer to this one.
    setHops(null);
    setRan(null);
    patchRun({ cut: 'limit', from, to, address: null });
    setBusy(true);
    const key = `${from}|${to}`;
    // A trace that ends after another project was opened is that earlier
    // project's: it is not kept as this one's previous run, nor shown.
    const project = useStore.getState().meta?.id ?? null;
    const still = () => useStore.getState().meta?.id === project;
    const finish = (got: TracerouteHopDto[], ended: { complete: boolean; stopped?: boolean; address?: string | null }, what: string) => {
      if (!still()) return;
      const previous = lastRun.get(key) ?? null;
      const now: Trace = { hops: got, complete: ended.complete };
      setHadPrevious(previous !== null);
      setChanged(changedHops(previous, now));
      patchRun({ comparedUpTo: previous && comparedUpTo(previous, now) });
      // One ended before its first hop is nothing to hold the next against.
      if (got.length) lastRun.set(key, now);
      setHops(got);
      setComplete(ended.complete);
      patchRun({ cut: ended.stopped ? 'stopped' : 'limit', address: ended.address ?? null });
      setRan(what);
    };
    const work =
      from === 'machine'
        ? ipc.traceroute(to).then((r) => finish(r.hops, r, t('tracert.ranHere', { target: to })))
        : (() => {
            const address = addressOf(from);
            if (!credentialId) return Promise.reject(new Error(t('trace.needCredential', { device: from })));
            if (!address) return Promise.reject(new Error(t('trace.noSourceAddress', { device: from })));
            const port = sshPortFor(typedPort, offeredFor(from)?.port ?? null);
            if (port === 'bad') return Promise.reject(new Error(t('tracert.badPort')));
            return ipc.tracerouteFromDevice(address, credentialId, to, port ?? undefined).then((r) => finish(hopsFromDevice(r.hops), r, t('trace.measured', { platform: r.platform, command: r.command })));
          })();
    void work
      .catch((e: unknown) => {
        if (!still()) return;
        setProblem(e instanceof Error ? e.message : String(e));
        // Hops a device had printed before it failed stay, marked cut
        // short; the previous run's summary does not describe them.
        if (from !== 'machine') {
          setComplete(false);
          patchRun({ cut: 'failed' });
          setRan(null);
          setHadPrevious(false);
          setChanged(new Set());
        }
      })
      .finally(() => setBusy(false));
  };
  const run = () => start(source, target);

  // A trace asked for from a device's menu: taken once, and run from this
  // machine whatever From was set to, as that menu item always has. One
  // asked for while a trace is running waits, untouched, until that trace
  // ends, and the line under the form says so; the running trace's From,
  // To and hops are left as they are until then.
  const requested = useStore((s) => s.tracertRequest);
  useEffect(() => {
    // Read where it is kept: taken here, it is not there to be taken twice.
    const st = useStore.getState();
    const asked = st.tracertRequest;
    if (requested === null || asked === null || st.tracertRun.busy) return;
    st.requestTracert(null);
    st.setTracertTo(asked);
    /* eslint-disable react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it */
    setSource('machine');
    start('machine', asked);
    /* eslint-enable react-hooks/set-state-in-effect */
    // `start` reads the store when it runs; the request and the end of a
    // running trace alone decide when.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requested, busy]);

  const application = (): Application => ({
    name: `Tracert ${trace.to}`,
    source: trace.from === 'machine' ? t('tracert.thisMachine') : trace.from,
    destination: trace.to,
    protocol: 'icmp',
  });

  const createPage = () => {
    if (!hops) return;
    const app = application();
    const built = buildApplicationPage(measuredPath(hops, app.destination, nameOf, trace.address), app, addressesOf, drawnTypes(activePage(useStore.getState().doc).nodes, []));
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
    void saveExport(`${slug(project)}-tracert-${slug(trace.to)}.csv`, tracertCsv(hops, nameOf, changed), 'text/csv', useStore.getState().settings.exportFolder)
      .then((path) => {
        if (!path) return;
        const line = t('tracert.saved', { path });
        keepWritten(line, path);
        setNote(line);
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  // Said once the trace has ended by itself, or got there before it was cut.
  const came = hops && hops.length > 0 && !busy ? traceVerdict({ hops, target: trace.to, address: trace.address, complete }, addressOfHop) : null;
  const verdict = came && (complete || came.kind === 'reached') ? came : null;
  /** A hop by its device where one is known, and always by its address. */
  const named = (host: string) => {
    const device = nameOf(host);
    return device ? `${device} (${addressOfHop(host)})` : host;
  };

  return (
    <div className="cv-pathtrace cv-tracert" data-region="tracert">
      <p className="cv-help">{t('tracert.help')}</p>
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>{t('tracert.from')}</span>
          <select className="cv-input cv-mono" value={source} onChange={(e) => { setSource(e.target.value); setProblem(null); }}>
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
          <label className="cv-field cv-field-narrow" title={offeredPort ? t(offeredPort.from === 'device' ? 'tracert.portFromDevice' : offeredPort.from === 'run' ? 'tracert.portFromRun' : 'tracert.portFromForm', { port: offeredPort.port }) : t('tracert.portDefault')}>
            <span>{t('tracert.port')}</span>
            <input className="cv-input cv-mono" data-field="tracert-port" inputMode="numeric" value={typedPort} spellCheck={false}
              placeholder={String(offeredPort?.port ?? 22)} onChange={(e) => setTypedPort(e.target.value)} />
          </label>
        )}
        {source !== 'machine' && (
          <label className="cv-field cv-field-narrow">
            <span>{t('pathCheckPanel.logInWith')}</span>
            <SavedCredentialSelect kind="ssh" triesAll label={t('trace.credential', { device: source })} value={credentialId}
              onChange={(id) => { setChosenLogin(id ?? null); setProblem(null); }} />
          </label>
        )}
        {busy ? (
          <button type="button" className="cv-btn cv-btn-stop" data-action="tracert-stop" title={t(fromDevice ? 'tracert.stopHint' : 'tracert.stopHereHint')}
            disabled={!traceJob || traceJob.state !== 'running'} onClick={stop}>
            {traceJob?.state === 'stopping' ? t('jobs.stopping') : t('tracert.stop', { seconds: elapsed })}
          </button>
        ) : (
          <button type="button" className="cv-btn cv-btn-start" disabled={!target.trim()} onClick={run}>
            {t('tracert.run')}
          </button>
        )}
        {hops && (
          <button type="button" className="cv-btn" onClick={createPage}>{t('trace.makePage')}</button>
        )}
        {hops && hops.length > 0 && !busy && (
          <button type="button" className="cv-btn" data-action="tracert-csv" onClick={saveHops}>{t('tracert.saveCsv')}</button>
        )}
      </div>
      {problem && <p className="cv-problem">{problem}</p>}
      {!problem && note && <p className="cv-help cv-trace-made">{note}<ShowInFolder path={written} /></p>}
      {busy && fromDevice && <p className="cv-help" data-region="tracert-live">{t('tracert.deviceSlow')}</p>}
      {busy && !fromDevice && <p className="cv-help" data-region="tracert-here">{t('tracert.hereWaits', { target: trace.to })}</p>}
      {busy && requested !== null && <p className="cv-help" data-region="tracert-queued">{t('tracert.queued', { target: requested })}</p>}
      {hops && (
        <>
          {!busy && <p className="cv-help">
            {ran}
            {' '}
            {!hadPrevious
              ? t('tracert.first')
              : changed.size > 0
                ? t('tracert.changed', { count: changed.size })
                : trace.comparedUpTo
                  ? t('tracert.sameUpTo', { hop: trace.comparedUpTo.hop })
                  : t('tracert.same')}
            {hadPrevious && trace.comparedUpTo?.lastWasCut && ` ${t('tracert.lastCut', { hop: trace.comparedUpTo.hop })}`}
          </p>}
          {verdict && <p className={verdict.kind === 'reached' ? 'cv-help' : 'cv-field-hint is-warning'} data-hint="tracert-verdict" data-verdict={verdict.kind}>
            {verdict.kind === 'reached'
              ? t('tracert.reached', { target: trace.to, hop: verdict.hop })
              : verdict.kind === 'nothing'
                ? t('tracert.nothingAnswered', { target: trace.to })
                : verdict.kind === 'unknown'
                  ? t('tracert.lastAnswer', { target: trace.to, last: named(verdict.last.at), hop: verdict.last.hop })
                  : t(verdict.silent ? 'tracert.notReached' : 'tracert.notReachedAtAll', { target: trace.to, last: named(verdict.last.at), hop: verdict.last.hop, count: verdict.silent })}
          </p>}
          {!complete && <p className="cv-field-hint is-warning" data-hint="tracert-cut">{t(`tracert.cut.${trace.cut}`)} {t(came?.kind === 'nothing' || !hops.length ? 'tracert.cutSilent' : 'tracert.cutReal')}</p>}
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

/** One hop of a trace as table rows. */
function TraceHopRow({ hop, changed, device }: { hop: TracerouteHopDto; changed: boolean; device: string }) {
  // Consecutive probes from the same router are grouped onto one line, the
  // way the raw traceroute text does; a router that changes mid-hop (an
  // ECMP path) gets its own line, so a path that changed after a failover
  // is visible at a glance rather than flattened into one cell.
  const groups: { host: string | null; rtts: (number | null)[] }[] = [];
  for (const p of hop.probes) {
    const last = groups[groups.length - 1];
    if (last && last.host === p.host) {
      last.rtts.push(p.rttMs);
    } else {
      groups.push({ host: p.host, rtts: [p.rttMs] });
    }
  }
  return (
    <>
      {groups.map((g, i) => (
        <tr key={i} className={changed ? 'cv-tr-changed' : undefined}>
          {i === 0 && <td rowSpan={groups.length}>{hop.hop}</td>}
          <td className="cv-mono">{g.host ?? '*'}</td>
          <td className="cv-mono">
            {g.rtts.map((r) => (r == null ? '*' : `${r.toFixed(r < 10 ? 1 : 0)} ms`)).join('  ')}
          </td>
          {/* The crawled device the hop answered from, where known. */}
          {i === 0 && <td rowSpan={groups.length}>{device}</td>}
        </tr>
      ))}
    </>
  );
}
