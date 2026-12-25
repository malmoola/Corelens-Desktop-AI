/**
 * Path-Trace: which routing decision each device makes, and where a
 * packet actually ends up.
 *
 * The Path check tab beside this one asks "can A reach B" and finds out by
 * sending something. This asks a different question and sends nothing: given
 * the routing tables already collected, *which way would it go, and why*.
 *
 * The routing data comes from a saved crawl run — the same runs the Compare
 * screen reads — so tracing does not touch the network and works on a
 * `.corelens` file opened on a train. What the engine will not do is guess:
 * a device whose table was never collected, a named VRF, or anything VXLAN
 * stops with "insufficient", named and explained.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { t } from '../i18n';
import {
  applicationPageName,
  applicationReport,
  buildApplicationPage,
  type Application,
} from '../lib/appPath';
import { asTraceResult, collectionRunOf, devicesIn, legLabel, linksIn } from '../lib/collectedPath';
import { offeredPort, portForDevices } from '../lib/devicePort';
import { nodeIdsByName } from '../lib/diagnosisOverlay';
import { collectedLegs, litBy, tracedLegs, type PathLeg } from '../lib/litPath';
import { drawnTypes } from '../lib/stepTypes';
import { saveExport, slug } from '../lib/exports';
import { ipc, type CollectionRunSummary, type CrawlResult, type MeasuredLeg, type MeasuredTrace, type PathOutcome, type PathRequest } from '../lib/ipc';
import { activePage } from '../lib/pages';
import { asPathDevices } from '../lib/pathDevices';
import { devicesOnPath, tracePath, type TraceResult } from '../lib/pathTrace';
import { kept, useKept } from '../lib/keptState';
import { crawlRunNamed, withRunNames } from '../lib/runName';
import { useStore } from '../state/store';
import { CollectedPathDetail } from './CollectedPathDetail';
import { SavedCredentialSelect, useOfferedLogin } from './CredentialPicker';
import { useTimes } from './useTimes';
import { useVaultRefusal } from './VaultGate';

/** An interface marked down for the what-if, as the builder takes it. */
type DownLink = NonNullable<PathRequest['downLinks']>[number];

const sameLink = (a: DownLink, b: DownLink) => a.device === b.device && a.interface === b.interface;

/**
 * The question and its answer, kept while the tab is not on the screen, as
 * the measured path beside them is: a look at the diagram is not a new
 * question. The answer carries the question it is of, and is shown under
 * that question alone.
 */
interface PathAnswer {
  /** The question, as `thisQuestion` writes it. */
  question: string;
  /** The question with what was marked down for it: which path this is. */
  path: string;
  /** Its ends, to name it by while the form asks something else. */
  from: string;
  to: string;
  traced: TraceResult;
  /** What the Rust builder answered, for a run built from a collection. */
  outcome: PathOutcome | null;
}
const pathAnswer = kept<PathAnswer | null>(() => null);
/** The question being worked out, and which asking of it this is. */
const pathWorking = kept<{ path: string; n: number } | null>(() => null);
/** The run chosen, and the newest there was when it was: once a newer one
 *  has ended, the tab opens on that. */
const pathRun = kept<{ id: string; newest: string } | null>(() => null);
const pathFrom = kept(() => '');
const pathFromAddress = kept(() => '');
const pathDown = kept<Set<string>>(() => new Set());
const pathCandidates = kept<string[]>(() => []);
const pathDownLinks = kept<DownLink[]>(() => []);
const pathLinkCandidates = kept<DownLink[]>(() => []);
const pathLegs = kept<Record<string, MeasuredLeg | string>>(() => ({}));
/** The saved login's id; `undefined` is not chosen, `null` chosen to be none. */
const pathLogin = kept<string | null | undefined>(() => undefined);
let askings = 0;
/** Whether the path a device was asked about is still the one here: the
 *  one shown, or the one being worked out again. A device takes seconds to
 *  answer, and by then another path, or another project, can be. */
const stillPath = (path: string) => (pathWorking.get()?.path ?? pathAnswer.get()?.path) === path;

export function PathTracePanel() {
  const page = useStore((s) => activePage(s.doc));
  // The project by its id: its details are a new object after every save.
  const projectId = useStore((s) => s.meta?.id);
  const runsEnded = useStore((s) => s.runsEnded);
  const setHighlight = useStore((s) => s.setCanvasHighlight);
  const setCanvasPath = useStore((s) => s.setCanvasPath);

  // `seed` was fetched and dropped. With two runs a minute apart the
  // date alone cannot say which part of the network each one covered.
  const [runs, setRuns] = useState<{ id: string; takenAt: number; seed: string; devices: number }[]>([]);
  const [runId, setRunId] = useState('');
  const [result, setResult] = useState<CrawlResult | null>(null);
  const [from, setFrom] = useKept(pathFrom);
  // The question is the store's, shared with Tracert, Path check and Where is.
  const question = useStore((s) => s.pathQuestion);
  const setQuestion = useStore((s) => s.setPathQuestion);
  const to = question.to;
  const setTo = (v: string) => setQuestion({ to: v });
  const vrf = question.vrf;
  const setVrf = (v: string) => setQuestion({ vrf: v });
  // What the flow is, for the generated page and the report.
  const appName = question.app;
  const setAppName = (v: string) => setQuestion({ app: v });
  const protocol = question.protocol;
  const setProtocol = (v: string) => setQuestion({ protocol: v });
  const port = question.port;
  const setPort = (v: string) => setQuestion({ port: v });
  const [note, setNote] = useState<string | null>(null);
  const [down, setDown] = useKept(pathDown);
  // Everything any trace has gone through since the last fresh one. It only
  // ever grows, for two reasons: a list rebuilt from the current path loses
  // the very checkbox that was just ticked, so it could never be unticked;
  // and once an alternate path appears, that alternate is the next thing
  // somebody wants to take out.
  const [candidates, setCandidates] = useKept(pathCandidates);
  // The interfaces marked down, and every link a trace over a collection
  // has gone through since the last fresh one, kept growing for the same
  // reasons as the devices.
  const [downLinks, setDownLinks] = useKept(pathDownLinks);
  const [linkCandidates, setLinkCandidates] = useKept(pathLinkCandidates);
  const [answer, setAnswer] = useKept(pathAnswer);
  const [working, setWorking] = useKept(pathWorking);
  const [problem, setProblem] = useState<string | null>(null);
  useVaultRefusal(problem, () => setProblem(null));
  // The measured path, from the source device's own traceroute;
  // The legs devices said they hash this flow onto, per hop.
  const [chosenLogin, setChosenLogin] = useKept(pathLogin);
  const offeredLogin = useOfferedLogin();
  const credentialId = chosenLogin === undefined ? offeredLogin : (chosenLogin ?? undefined);
  // Kept in the store, as Tracert's run is: a measurement that takes
  // minutes is not lost by a look at another tab, and is shown again for
  // the question it answered.
  const kept = useStore((s) => s.pathMeasure);
  const measuring = kept.busy;
  const measured = kept.measured && kept.from === from.trim() && kept.to === to.trim() ? kept.measured : null;
  const setMeasured = (m: MeasuredTrace | null) => useStore.getState().setPathMeasure({ measured: m });
  const measureJob = useStore((s) => s.jobs.find((j) => j.kind === 'traceroute'));
  const [legs, setLegs] = useKept(pathLegs);
  // A run built from a collection is traced by the Rust builder,
  // which also takes an endpoint's address as the source.
  const [fromAddress, setFromAddress] = useKept(pathFromAddress);
  const collectionRun = collectionRunOf(runs.find((r) => r.id === runId)?.seed);
  const times = useTimes();
  // The collection runs the kept ones were built from, for their names.
  const [collections, setCollections] = useState<CollectionRunSummary[]>([]);

  // The runs this project has. Newest first is what `listCrawlRuns` gives.
  // Listed again when a run ends, so one that ends while this is in front
  // can be chosen; the run already chosen stays chosen.
  useEffect(() => {
    if (!projectId) return;
    let live = true;
    void Promise.all([ipc.listCrawlRuns(projectId), ipc.listCollectionRuns(projectId).catch(() => [])])
      .then(([all, collected]) => {
        if (!live) return;
        setRuns(all);
        setCollections(Array.isArray(collected) ? collected : []);
        const newest = all[0]?.id ?? '';
        const before = pathRun.get();
        const stays = before && before.newest === newest && all.some((r) => r.id === before.id) ? before.id : newest;
        setRunId((was) => {
          const id = was || stays;
          pathRun.set({ id, newest });
          return id;
        });
      })
      .catch((e: unknown) => { if (live) setProblem(e instanceof Error ? e.message : String(e)); });
    return () => {
      live = false;
    };
  }, [projectId, runsEnded]);

  useEffect(() => {
    if (!runId) return;
    void ipc
      .crawlRunResult(runId)
      .then((r) => {
        setResult(r);
        // A source kept from another run is one only where this run has it.
        setFrom((was) => (!was || asPathDevices(r).some((d) => d.hostname === was || d.addresses.some((a) => a.ip === was)) ? was : ''));
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  }, [runId, setFrom]);

  // The SSH port the chosen run's devices are reached on, for what is asked
  // of a device itself: its own traceroute, and the leg it hashes a flow
  // onto. Both log in to the device: on its own port where it is drawn with
  // one, else the port its run reached it on.
  const [runPort, setRunPort] = useState<ReturnType<typeof portForDevices>>(null);
  const runSeed = runs.find((r) => r.id === runId)?.seed;
  useEffect(() => {
    if (!projectId || !runId) return;
    let live = true;
    void Promise.all([ipc.listCollectionRuns(projectId).catch(() => []), ipc.getSettings().then((st) => st.scanPort, () => undefined)])
      .then(([listed, formPort]) => {
        if (!live) return;
        setRunPort(portForDevices(runId, listed, formPort, runSeed));
      });
    return () => {
      live = false;
    };
  }, [projectId, runId, runSeed, runsEnded]);

  const devices = useMemo(() => asPathDevices(result), [result]);
  const withRoutes = devices.filter((d) => d.routes !== undefined).length;
  // Two devices of one name are two choices: each by the address it holds,
  // where the name alone always chose the first of them.
  const sources = useMemo(() => {
    const named = new Map<string, number>();
    for (const d of devices) named.set(d.hostname.trim().toLowerCase(), (named.get(d.hostname.trim().toLowerCase()) ?? 0) + 1);
    return devices.map((d, i) => {
      const at = d.addresses[0]?.ip.trim() ?? '';
      const shared = (named.get(d.hostname.trim().toLowerCase()) ?? 0) > 1 && at !== '';
      return { key: `${i}|${d.hostname}`, value: shared ? at : d.hostname, label: shared ? `${d.hostname} (${at})` : d.hostname };
    });
  }, [devices]);

  /** The devices named, as drawn on this page and in the order the path
   *  meets them, so a path can be lit up on it. */
  const pathIdsFor = (names: string[]) => {
    const idsOf = nodeIdsByName(page.nodes);
    const ids: string[] = [];
    for (const name of names) {
      const id = idsOf(name)[0];
      if (id && !ids.includes(id)) ids.push(id);
    }
    return ids;
  };
  const light = (names: string[], legs: PathLeg[], fresh: boolean) => {
    const idsOf = nodeIdsByName(page.nodes);
    const crossed = litBy(legs, (device) => idsOf(device)[0], page.edges);
    const ids = [...new Set([...pathIdsFor(names), ...crossed.nodes])];
    // A traced path takes the highlight, and with it a diagnosis off the map.
    setHighlight(ids.length > 0 ? new Set(ids) : null, 'path');
    setCanvasPath(crossed.links);
    // A path just traced is looked at whole; coming back to the tab moves nothing.
    if (fresh) useStore.getState().lookAt(ids);
  };
  const unlight = useCallback(() => {
    setHighlight(null, 'path');
    setCanvasPath(null);
  }, [setHighlight, setCanvasPath]);

  /** What the Rust builder is asked. */
  const pathRequest = (without: string[] = [], traceroute?: (string | null)[], links: DownLink[] = downLinks): PathRequest => ({
    from: (fromAddress.trim() || from).trim(),
    to: to.trim(),
    vrf: vrf.trim() || null,
    protocol: protocol || null,
    port: port.trim() ? Number(port) : null,
    downDevices: without,
    downLinks: links,
    traceroute: traceroute ?? null,
  });

  /** The question the form asks, in one word: the run, the ends, and what
   *  decides a path between them. What is marked down is not part of it. */
  const thisQuestion = JSON.stringify([runId, (collectionRun ? fromAddress.trim() : '') || from.trim(), to.trim(), vrf.trim(), protocol, port.trim()]);
  const asked = { question: thisQuestion, from: (collectionRun ? fromAddress.trim() : '') || from.trim(), to: to.trim() };

  const pathOf = (without: string[], links: DownLink[]) => JSON.stringify([thisQuestion, [...without].sort(), links.map((l) => `${l.device} ${l.interface}`).sort()]);

  const traceCollected = (runOfCollection: string, without: string[], links: DownLink[]) => {
    setProblem(null);
    const n = ++askings;
    const path = pathOf(without, links);
    setWorking({ path, n });
    // Only the newest asking is answered, and only in the project it was
    // asked in: leaving a project lets go of what was being worked out.
    const mine = () => pathWorking.get()?.n === n;
    void ipc
      .collectionPath(runOfCollection, pathRequest(without, undefined, links))
      .then((out) => {
        if (!mine()) return;
        setAnswer({ ...asked, path, traced: asTraceResult(out.forward), outcome: out });
        const names = devicesIn(out);
        setCandidates((was) => [...new Set([...was, ...names])]);
        setLinkCandidates((was) => [...was, ...linksIn(out).filter((l) => !was.some((w) => sameLink(w, l)))]);
      })
      .catch((e: unknown) => {
        if (!mine()) return;
        // The path of the asking before is no answer to this one.
        setAnswer(null);
        setProblem(e instanceof Error ? e.message : String(e));
      })
      .finally(() => { if (mine()) setWorking(null); });
  };

  const trace = (without: string[] = [], links: DownLink[] = downLinks) => {
    // What a device said of the leg it takes is of the path it was asked on.
    setLegs({});
    if (collectionRun) {
      traceCollected(collectionRun, without, links);
      return;
    }
    setProblem(null);
    const out = tracePath({
      devices,
      from,
      to,
      vrf,
      port: port.trim() ? Number(port) : undefined,
      without: { devices: without },
    });
    setAnswer({ ...asked, path: pathOf(without, links), traced: out, outcome: null });
    setCandidates((was) => [...new Set([...was, ...devicesOnPath(out)])]);
  };

  // An answer is shown under the question it is of. While a question is
  // being worked out there is none: not the last one's under the new ends,
  // nor the path from before a device was marked down.
  const mine = answer && answer.question === thisQuestion ? answer : null;
  const isWorking = working !== null;
  const traced = mine && !isWorking ? mine.traced : null;
  const outcome = mine && !isWorking ? mine.outcome : null;
  // The path shown is the path lit on the diagram, and none is lit without
  // one: for a new answer, on coming back to the tab, and when it goes. Only
  // a new answer takes the diagram from what is lit there by then: a
  // diagnosis or a filter is not put out by a look at this tab.
  const names = traced ? (outcome ? devicesIn(outcome) : devicesOnPath(traced)) : null;
  const crossedLegs = traced ? (outcome ? collectedLegs(outcome) : tracedLegs(traced)) : [];
  const seen = useRef(answer?.traced ?? null);
  useEffect(() => {
    if (!names) {
      unlight();
      return;
    }
    const fresh = traced !== seen.current;
    seen.current = traced;
    const { highlightOwner, diagnosis } = useStore.getState();
    if (fresh || (!diagnosis && (highlightOwner === null || highlightOwner === 'path'))) light(names, crossedLegs, fresh);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once for each path shown, on the page as it is then; not again for every change of the page
  }, [traced]);

  const clear = () => {
    setAnswer(null);
    setWorking(null);
    setDown(new Set());
    setCandidates([]);
    setDownLinks([]);
    setLinkCandidates([]);
    unlight();
    setMeasured(null);
    setLegs({});
  };

  /** Every address the crawl holds for a device, the one it was
   *  reached on marked as management, for the generated page. */
  const addressesOf = (hostname: string) => {
    const want = hostname.trim().toLowerCase();
    const d = (result?.devices ?? []).find((x) => x.hostname.trim().toLowerCase() === want);
    if (!d) return [];
    const reached = d.probeTarget || d.address;
    return [
      ...(reached ? [{ ip: reached, interface: null, isManagement: true }] : []),
      ...(d.addresses ?? []).map((a) => ({ ip: a.ip, interface: a.interface, isManagement: a.isManagement || a.ip === reached })),
    ];
  };

  /** The address the crawl reached a device on, by its hostname, or by the
   *  address one of two devices of a name was chosen by. */
  const addressOf = (hostname: string): string | null => {
    const want = hostname.trim().toLowerCase();
    const all = result?.devices ?? [];
    const d = all.find((x) => x.hostname.trim().toLowerCase() === want);
    if (d) return d.address ?? d.addresses?.[0]?.ip ?? null;
    const held = all.find((x) => x.address === hostname.trim() || (x.addresses ?? []).some((a) => a.ip === hostname.trim()));
    return held ? (held.address ?? hostname.trim()) : null;
  };
  /** The SSH port something is asked of a device on: its own where it is
   *  drawn with one, else the one the run logged in to it on. */
  const portOf = (hostname: string): number | undefined => {
    const address = addressOf(hostname);
    const d = (result?.devices ?? []).find((x) => x.address === address);
    const drawn = useStore.getState().doc.pages.flatMap((p) => p.nodes);
    return offeredPort(drawn, address ? { address, name: d?.hostname ?? hostname, sshPort: d?.sshPort } : null, runPort)?.port;
  };
  /** A device's own traceroute, and its answer for which equal-cost leg it
   *  would take, are asked in its global table: neither command is given a
   *  VRF. Held against a path worked out in a VRF they are another path's
   *  hops, so with a VRF named they are not asked. */
  const inVrf = !['', 'default', 'global', 'inet.0', 'main'].includes(vrf.trim().toLowerCase());
  /** The crawled device holding an address, if any. */
  const deviceHolding = (address: string): string | null =>
    devices.find((d) => d.addresses.some((a) => a.ip.trim() === address.trim()))?.hostname ?? null;
  const protocolNumber = protocol === 'tcp' ? 6 : protocol === 'udp' ? 17 : protocol === 'icmp' ? 1 : null;

  const measure = () => {
    const source = addressOf(from);
    if (inVrf) {
      setProblem(t('trace.measureNoVrf', { vrf: vrf.trim() }));
      return;
    }
    if (!credentialId) {
      setProblem(t('trace.needCredential', { device: from }));
      return;
    }
    if (!source) {
      setProblem(t('trace.noSourceAddress', { device: from }));
      return;
    }
    setProblem(null);
    const ends = { from: from.trim(), to: to.trim() };
    const path = answer?.path ?? '';
    // The measured path belongs to the project it was asked in: one that
    // ends after another project was opened is not written into that one.
    const project = useStore.getState().meta?.id ?? null;
    const still = () => useStore.getState().meta?.id === project;
    useStore.getState().setPathMeasure({ busy: true, ...ends, measured: null });
    void ipc
      .tracerouteFromDevice(source, credentialId, to.trim(), portOf(from))
      .then((m) => {
        if (!still()) return undefined;
        useStore.getState().setPathMeasure({ ...ends, measured: m });
        // The same traceroute held against the modeled path.
        if (collectionRun) {
          return ipc.collectionPath(collectionRun, pathRequest([...down], m.hops.map((h) => h.address ?? null))).then((o) => {
            if (still()) setAnswer((was) => (was && was.path === path ? { ...was, outcome: o } : was));
          });
        }
        return undefined;
      })
      .catch((e: unknown) => { if (still()) setProblem(e instanceof Error ? e.message : String(e)); })
      .finally(() => { if (still()) useStore.getState().setPathMeasure({ busy: false }); });
  };

  const askLeg = (key: string, device: string) => {
    const address = addressOf(device);
    const source = addressOf(from);
    if (inVrf) {
      setProblem(t('trace.measureNoVrf', { vrf: vrf.trim() }));
      return;
    }
    if (!credentialId || !address || !source) {
      setProblem(!credentialId ? t('trace.needCredential', { device }) : t('trace.noSourceAddress', { device: !address ? device : from }));
      return;
    }
    setProblem(null);
    const path = answer?.path ?? '';
    const said = (leg: MeasuredLeg | string) => { if (stillPath(path)) setLegs((was) => ({ ...was, [key]: leg })); };
    void ipc
      .ecmpLegFromDevice(address, credentialId, source, to.trim(), protocolNumber, null, port.trim() ? Number(port) : null, portOf(device))
      .then(said)
      .catch((e: unknown) => said(e instanceof Error ? e.message : String(e)));
  };

  // A path left lit on the diagram after the panel has gone is a diagram
  // nobody can read.
  useEffect(() => unlight, [unlight]);

  const hops = traced?.paths ?? [];

  /** What is being traced, as the page and the report describe it. */
  const application = (): Application => ({
    name: appName.trim() || undefined,
    // An address typed for the source is what was traced from.
    source: asked.from,
    destination: to.trim(),
    protocol: protocol.trim() || undefined,
    port: port.trim() ? Number(port) : null,
    vrf: vrf.trim() || undefined,
  });

  /**
   * The generated diagram, on a page of its own.
   *
   * The page the trace was calculated from is not read here and not written:
   * `buildApplicationPage` makes new nodes and edges from the trace, and
   * `addGeneratedPage` adds a page beside the others through the Pages
   * machinery that already exists. Generating a second application makes a
   * second page.
   */
  const createPage = () => {
    if (!traced) return;
    const app = application();
    const built = buildApplicationPage(traced, app, addressesOf, drawnTypes(page.nodes, result?.devices ?? []));
    if (built.nodes.length === 0) {
      setProblem(t('trace.nothingToDraw'));
      return;
    }
    useStore.getState().addGeneratedPage(applicationPageName(app), {
      nodes: built.nodes,
      edges: built.edges,
    });
    // The new page is now in front; a highlight belonging to the old one is
    // not about anything there.
    unlight();
    useStore.getState().requestFit();
    setNote(t('trace.pageMade', { name: applicationPageName(app) }));
  };

  /** The application report, beside the project's other exports. */
  const exportReport = () => {
    if (!traced || !projectId) return;
    const app = application();
    const body = applicationReport(traced, app, buildApplicationPage(traced, app, addressesOf));
    void saveExport(
      `${slug(applicationPageName(app))}.md`,
      body,
      'text/markdown',
      useStore.getState().settings.exportFolder,
    )
      .then((path) => setNote(path ? t('trace.exported', { path }) : null))
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  return (
    <div className="cv-pathtrace">
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>{t('trace.run')}</span>
          <select className="cv-input" value={runId} onChange={(e) => { setRunId(e.target.value); pathRun.set({ id: e.target.value, newest: runs[0]?.id ?? '' }); }}>
            {runs.length === 0 && <option value="">{t('trace.noRuns')}</option>}
            {runs.map((r) => {
              const { name, from: seed } = crawlRunNamed(r, collections);
              return <option key={r.id} value={r.id}>{t('trace.runOption', { when: name, count: r.devices, seed })}</option>;
            })}
          </select>
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('trace.from')}</span>
          {/* Chosen from the run, not typed — the engine needs a
              crawled device, and a suggestion list filtered by what was
              typed hid every other name once one was in the box. */}
          <select className="cv-input cv-mono" value={from} onChange={(e) => setFrom(e.target.value)}>
            <option value="">{devices.length ? t('trace.chooseSource') : t('trace.noRuns')}</option>
            {sources.map((d) => <option key={d.key} value={d.value}>{d.label}</option>)}
          </select>
        </label>
        {collectionRun && (
          <label className="cv-field cv-field-narrow cv-trace-from-address">
            <span>{t('cpath.fromAddress')}</span>
            <input className="cv-input cv-mono" value={fromAddress} spellCheck={false} placeholder="192.0.2.50"
              onChange={(e) => setFromAddress(e.target.value)} />
          </label>
        )}
        <label className="cv-field cv-field-narrow">
          <span>{t('trace.to')}</span>
          <input className="cv-input cv-mono" value={to} spellCheck={false} placeholder="10.40.50.9"
            onChange={(e) => setTo(e.target.value)} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('trace.app')}</span>
          <input className="cv-input" value={appName} placeholder="Customer Portal"
            onChange={(e) => setAppName(e.target.value)} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('trace.protocol')}</span>
          <select className="cv-input" value={protocol} onChange={(e) => setProtocol(e.target.value)}>
            <option value="tcp">TCP</option>
            <option value="udp">UDP</option>
            <option value="icmp">ICMP</option>
            <option value="">Any</option>
          </select>
        </label>
        <label className="cv-field cv-field-narrow cv-trace-port">
          <span>{t('trace.port')}</span>
          <input className="cv-input cv-mono" value={port} inputMode="numeric" placeholder="443"
            onChange={(e) => setPort(e.target.value.replace(/[^0-9]/g, ''))} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('trace.vrf')}</span>
          <input className="cv-input cv-mono" value={vrf} spellCheck={false} placeholder={t('trace.vrfDefault')}
            onChange={(e) => setVrf(e.target.value)} />
        </label>
        <button type="button" className="cv-btn cv-btn-start" data-action="path-trace" aria-busy={isWorking || undefined} disabled={isWorking || (!from.trim() && !(collectionRun && fromAddress.trim())) || !to.trim()}
          onClick={() => { setDown(new Set()); setCandidates([]); setDownLinks([]); setLinkCandidates([]); trace([], []); }}>
          {t(isWorking ? 'trace.working' : 'trace.go')}
        </button>
        {/* The same question, answered by measuring, or by the crawl's last sighting. */}
        <button type="button" className="cv-btn cv-btn-small" disabled={!to.trim()} title={t('trace.measureHint')}
          onClick={() => useStore.getState().requestPanelTab('tracert')}>
          {t('trace.measureLink')}
        </button>
        <button type="button" className="cv-btn cv-btn-small" disabled={!to.trim()} title={t('trace.whereIsHint')}
          onClick={() => useStore.getState().requestWhereIs(to.trim())}>
          {t('whereis.find')}
        </button>
        {traced && (
          <>
            <button type="button" className="cv-btn" onClick={createPage}>{t('trace.makePage')}</button>
            <button type="button" className="cv-btn cv-btn-small" onClick={exportReport}>{t('trace.export')}</button>
            <button type="button" className="cv-btn cv-btn-small" onClick={clear}>{t('trace.clear')}</button>
          </>
        )}
      </div>

      <p className="cv-help">
        {runs.length === 0
          ? t('trace.needCrawl')
          : collectionRun
            ? t('cpath.fromCollection', { run: crawlRunNamed(runs.find((r) => r.id === runId)!, collections).name, devices: t('plural.device', { count: devices.length }) })
            : t('trace.source', { devices: t('plural.device', { count: devices.length }), withRoutes })}
        {/* With no run to read, the way to the form that makes one. */}
        {runs.length === 0 && (
          <>
            {' '}
            <button type="button" className="cv-btn cv-btn-small" data-action="open-discover"
              onClick={() => useStore.getState().requestPanelTab('crawl')}>
              {t('discover.open')}
            </button>
          </>
        )}
      </p>
      {problem && <p className="cv-problem">{withRunNames(problem, collections, t('timeline.earlierRun'))}</p>}
      {!problem && note && <p className="cv-help cv-trace-made">{note}</p>}

      {isWorking && <p className="cv-help" role="status" data-hint="path-working">{t('trace.workingOut', { from: asked.from, to: asked.to })}</p>}
      {!isWorking && answer && !mine && <p className="cv-help" data-hint="path-other">{t('trace.otherQuestion', { from: answer.from, to: answer.to })}</p>}

      {traced && traced.kind === 'insufficient' && (
        <p className="cv-problem cv-trace-insufficient">
          <strong>{t('trace.insufficient')}</strong> {times.text(traced.reason)}
        </p>
      )}
      {traced && traced.kind === 'unreachable' && (
        <p className="cv-problem">
          <strong>{t('trace.unreachable', { at: traced.at })}</strong> {times.text(traced.reason)}
        </p>
      )}
      {traced && traced.kind === 'loop' && (
        <p className="cv-problem">{t('trace.loop', { at: traced.at })}</p>
      )}

      {hops.map((path, i) => (
        <div className="cv-trace-path" key={i} data-region="trace-path">
          {hops.length > 1 && <strong className="cv-trace-ecmp">{outcome ? legLabel(outcome.forward, i) : t('trace.ecmpLeg', { n: i + 1, of: hops.length })}</strong>}
          <table className="cv-table">
            <thead>
              <tr>
                <th>{t('trace.colHop')}</th>
                <th>{t('trace.colDevice')}</th>
                <th>{t('trace.colPrefix')}</th>
                <th>{t('trace.colProtocol')}</th>
                <th>{t('trace.colNextHop')}</th>
                <th>{t('trace.colOut')}</th>
                <th>{t('trace.colMetric')}</th>
                <th>{t('trace.colTable')}</th>
              </tr>
            </thead>
            <tbody>
              {path.map((hop, n) => (
                <tr key={`${hop.device}-${n}`}>
                  <td>{n + 1}</td>
                  <td>{hop.device}</td>
                  {/* A hop that matched no route, or one whose table names
                      no protocol, says so with the dash the other cells use. */}
                  <td className="cv-mono">{hop.prefix || '—'}</td>
                  <td>{hop.protocol || '—'}</td>
                  <td className="cv-mono">
                    {hop.nextHop ?? '—'}
                    {hop.ecmp && (
                      <div className="cv-trace-leg">
                        <span className="cv-help">{t('trace.ecmpOf', { count: hop.ecmp })}</span>{' '}
                        <button type="button" className="cv-btn cv-btn-small" onClick={() => askLeg(`${i}-${n}-${hop.device}`, hop.device)}>
                          {t('trace.askDevice', { device: hop.device })}
                        </button>
                        {legs[`${i}-${n}-${hop.device}`] !== undefined && (
                          <div className="cv-help cv-trace-leg-answer">
                            {typeof legs[`${i}-${n}-${hop.device}`] === 'string'
                              ? String(legs[`${i}-${n}-${hop.device}`])
                              : t('trace.deviceChose', {
                                  device: hop.device,
                                  nextHop: (legs[`${i}-${n}-${hop.device}`] as MeasuredLeg).nextHop,
                                  via: (legs[`${i}-${n}-${hop.device}`] as MeasuredLeg).interface ? ` via ${(legs[`${i}-${n}-${hop.device}`] as MeasuredLeg).interface}` : '',
                                  which: (legs[`${i}-${n}-${hop.device}`] as MeasuredLeg).nextHop === hop.nextHop ? t('trace.thisLeg') : t('trace.otherLeg'),
                                })}
                          </div>
                        )}
                      </div>
                    )}
                  </td>
                  <td className="cv-mono">{hop.outInterface ?? '—'}</td>
                  <td className="cv-mono">
                    {hop.distance ?? '—'}/{hop.metric ?? '—'}
                  </td>
                  {/* Which table answered — the forwarding table is what the device forwards by. */}
                  <td>{hop.table ? <span className={`cv-trace-table is-${hop.table}`} data-table={hop.table}>{t(`trace.table.${hop.table}`)}</span> : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>

          {/* "Why this path?" — the route selection, said in sentences. */}
          <details className="cv-trace-why" open={i === 0}>
            <summary>{t('trace.why')}</summary>
            <ol className="cv-trace-reasons">
              {path.map((hop, n) => (
                <li key={`${hop.device}-why-${n}`}>
                  <strong>{hop.device}</strong> {times.text(hop.why)}
                  {hop.notes?.map((note, k) => <div key={k} className="cv-help cv-trace-note">{times.text(note)}</div>)}
                  {hop.via.length > 0 && (
                    <div className="cv-help">
                      {t('trace.resolved', {
                        hop: hop.nextHop ?? '',
                        chain: hop.via.map((v) => `${v.prefix} (${v.protocol})`).join(' → '),
                      })}
                    </div>
                  )}
                </li>
              ))}
            </ol>
            {/* What no calculated path evaluates, said every time. */}
            <p className="cv-help cv-trace-caveat">{collectionRun ? t('cpath.caveat') : t('trace.caveat')}</p>
          </details>
        </div>
      ))}

      {outcome && collectionRun && (
        <CollectedPathDetail outcome={outcome} runId={collectionRun} request={pathRequest([...down])} credentialId={credentialId}
          ports={[...new Set((names ?? []).filter((n) => addressOf(n) !== null).map((n) => portOf(n) ?? 22))]} />
      )}

      {/* The measured path, beside the calculated one. */}
      {traced && (
        <div className="cv-trace-measure" data-region="measure">
          <label className="cv-field cv-field-narrow">
            <span>{t('pathCheckPanel.logInWith')}</span>
            <SavedCredentialSelect kind="ssh" triesAll label={from.trim() ? t('trace.credential', { device: from }) : t('pathCheckPanel.logInWith')} value={credentialId}
              onChange={(id) => { setChosenLogin(id ?? null); setProblem(null); }} />
          </label>
          {measuring ? (
            // The same job as Tracert's from a device: Stop ends it here too.
            <button type="button" className="cv-btn cv-btn-small cv-btn-stop" data-action="measure-stop" title={t('tracert.stopHint')}
              disabled={!measureJob || measureJob.state !== 'running'}
              onClick={() => { if (measureJob) void ipc.cancelJob(measureJob.id).catch(() => false); }}>
              {measureJob?.state === 'stopping' ? t('jobs.stopping') : t('trace.measuringStop')}
            </button>
          ) : (
            <button type="button" className="cv-btn cv-btn-small" disabled={!from.trim() || !to.trim()} onClick={measure}>
              {from.trim() ? t('trace.measure', { device: from }) : t('trace.measureFromDevice')}
            </button>
          )}
          {!measuring && !from.trim() && <span className="cv-help" data-hint="measure-needs-device">{t('trace.measureNeedsDevice')}</span>}
          {measured && (() => {
            const onPath = new Set(devicesOnPath(traced).map((n) => n.trim().toLowerCase()));
            const rows = measured.hops.map((h) => {
              const device = h.address ? deviceHolding(h.address) : null;
              const verdict = !h.address ? 'silent' : !device ? 'unknown' : onPath.has(device.trim().toLowerCase()) ? 'on' : 'off';
              return { ...h, device, verdict };
            });
            const answering = rows.filter((r) => r.address).length;
            const agreeing = rows.filter((r) => r.verdict === 'on').length;
            const off = rows.filter((r) => r.verdict === 'off');
            return (
              <div data-region="measured">
                <p className="cv-help">{t('trace.measured', { platform: measured.platform, command: measured.command })}</p>
                <table className="cv-table">
                  <thead>
                    <tr>
                      <th>{t('trace.colTtl')}</th>
                      <th>{t('trace.colAddress')}</th>
                      <th>{t('trace.colDevice')}</th>
                      <th>{t('trace.colRtt')}</th>
                      <th>{t('trace.colCalculated')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((r) => (
                      <tr key={r.ttl} data-verdict={r.verdict}>
                        <td>{r.ttl}</td>
                        <td className="cv-mono">{r.address ?? '*'}</td>
                        <td>{r.device ?? '—'}</td>
                        <td className="cv-mono">{r.rttsMs.map((v) => `${v} ms`).join(' ') || '—'}</td>
                        <td>
                          {r.verdict === 'on' && t('trace.onPath')}
                          {r.verdict === 'off' && <strong>{t('trace.offPath')}</strong>}
                          {r.verdict === 'unknown' && t('trace.unknownHop')}
                          {r.verdict === 'silent' && t('trace.silentHop')}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <p className={`cv-help${off.length ? ' cv-problem' : ''}`}>
                  {t('trace.measuredSummary', { onPath: agreeing, answering })}
                  {off.length > 0 && ` ${t('trace.disagree', { hops: off.map((r) => `${r.ttl} (${r.device})`).join(', ') })}`}
                </p>
              </div>
            );
          })()}
        </div>
      )}

      {/* Stays while a path is worked out again: its ticks are what asked. */}
      {mine && candidates.length > 0 && (
        <details className="cv-trace-simulate" data-region="simulate">
          <summary>{t('trace.simulate')}</summary>
          <p className="cv-help">{t('trace.simulateHint')}</p>
          <div className="cv-trace-targets">
            {candidates.map((name) => (
              <label key={name} className="cv-check cv-check-inline" data-down="device">
                <input type="checkbox" checked={down.has(name)}
                  onChange={(e) => {
                    const next = new Set(down);
                    if (e.target.checked) next.add(name);
                    else next.delete(name);
                    setDown(next);
                    trace([...next]);
                  }} />
                {name}
              </label>
            ))}
          </div>
          {collectionRun && linkCandidates.length > 0 && (
            <div data-region="simulate-links">
              <p className="cv-help">
                <strong>{t('trace.simulateLinks')}</strong> {t('trace.simulateLinksHint')}
              </p>
              <div className="cv-trace-targets">
                {linkCandidates.map((l) => (
                  <label key={`${l.device}|${l.interface}`} className="cv-check cv-check-inline" data-down="link">
                    <input type="checkbox" checked={downLinks.some((d) => sameLink(d, l))}
                      onChange={(e) => {
                        const next = e.target.checked ? [...downLinks, l] : downLinks.filter((d) => !sameLink(d, l));
                        setDownLinks(next);
                        trace([...down], next);
                      }} />
                    {t('trace.linkOn', { interface: l.interface, device: l.device })}
                  </label>
                ))}
              </div>
            </div>
          )}
          {(down.size > 0 || downLinks.length > 0) && (
            <p className="cv-help cv-trace-simulating">
              {t('trace.simulating', { names: [...down, ...downLinks.map((l) => t('trace.linkOn', { interface: l.interface, device: l.device }))].join(', ') })}
            </p>
          )}
        </details>
      )}
    </div>
  );
}
