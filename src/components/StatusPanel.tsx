import type { HandedTarget } from '../lib/backupTargets';
import { followPointer } from '../lib/pointerDrag';
import { Fragment, memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useReactFlow } from '@xyflow/react';
import { matchNodes } from '../lib/findNodes';
import { dockOwnerWindow } from '../lib/dockWindow';
import { healthRuleName } from '../lib/healthRuleName';
import { ErrorBoundary } from './ErrorBoundary';
import { t } from '../i18n';

import { useRuntimeSlowly, useStore, type DockTab, type TopoEdge, type TopoNode } from '../state/store';
import { monitoredEdges, monitoredNodes } from '../state/chromeSelectors';
import { countedByHealth } from '../lib/deviceKind';
import { JobsBar } from './JobsBar';
import { DockTabsMore } from './DockTabsMore';
import { EmptyState } from './EmptyState';
import { useRovingTabindex } from './useRovingTabindex';
import { eventsToCsv } from '../lib/csv';
import { saveExport, slug } from '../lib/exports';
import { DiscoverPanel } from './DiscoverPanel';
import { CrawlPanel } from './CrawlPanel';
import { BackupPanel } from './BackupPanel';
import { PathCheckPanel } from './PathCheckPanel';
import { PathTracePanel } from './PathTracePanel';
import { TracertPanel } from './TracertPanel';
import { WhereIsPanel } from './WhereIsPanel';
import { SshPanel } from './SshPanel';
import { STATUS_COLOR } from './edges/LiveEdge';
import { DEVICE_LABEL } from './icons';
import { decidingProbe, linkStatus } from '../health/evaluate';
import { resultOf } from '../lib/probeWords';
import { formatTime } from '../lib/timeFormat';
import { countsSaid, useLastChecks } from './useLastChecks';
import { ChromeIcon, IconButton } from './chromeIcons';
import { dockSideFor, dockWidthClass } from '../lib/dockPlacement';
import { attachDock, detachDock } from './DockHost';
import { StatusShowInFolder } from './ShowInFolder';
import type { DeviceNodeData, HealthStatus, LinkData, ProbeRuntime } from '../types/domain';
import { STATUS_GLYPH, STATUS_LABEL } from '../types/domain';
import { activePage, pageNodeById } from '../lib/pages';
import { roleOf } from '../lib/clusters';
import { buildTree, flattenTree, LEAF_WINDOW, leafWindow, openForFit, type LeafWindow, type TreeBranch, type TreeLeafRow } from '../lib/objectTree';
import { dockRowMatches, parseDockQuery } from '../lib/dockQuery';
import { ComparePanel } from './ComparePanel';
import { matchesQuery, plainText } from '../lib/queryGrammar';

/*
 * The dock's tabs, each drawn again only for what it reads itself. The dock
 * round them is drawn again for a status message, for an event, and once a
 * second while checks run, and without this the open tab (a terminal, the
 * discovery form) was drawn again with it each time.
 */
const CompareTab = memo(ComparePanel);
const DiscoverTab = memo(DiscoverPanel);
const CrawlTab = memo(CrawlPanel);
const BackupTab = memo(BackupPanel);
const PathCheckTab = memo(PathCheckPanel);
const PathTraceTab = memo(PathTracePanel);
const TracertTab = memo(TracertPanel);
const WhereIsTab = memo(WhereIsPanel);
const SshTab = memo(SshPanel);

const NO_NODES: TopoNode[] = [];

/** How many links end at each device of a page, counted once per list. */
const linkEnds = new WeakMap<readonly TopoEdge[], Map<string, number>>();
function linksAt(edges: readonly TopoEdge[]): Map<string, number> {
  let counts = linkEnds.get(edges);
  if (!counts) {
    counts = new Map();
    for (const e of edges) {
      counts.set(e.source, (counts.get(e.source) ?? 0) + 1);
      if (e.target !== e.source) counts.set(e.target, (counts.get(e.target) ?? 0) + 1);
    }
    linkEnds.set(edges, counts);
  }
  return counts;
}

type Row = TreeLeafRow & {
  name: string;
  /** What `type:` finds; `typeName` is what the column says. */
  type: string;
  typeName: string;
  target: string;
  status: HealthStatus;
  detail: string;
  /** How long ago the check behind `status` actually ran. */
  checked: string | null;
  rtt: number | null;
  tags: string[];
};
const NO_ROWS: Row[] = [];

/**
 * What to say while a device has stopped answering but has not yet missed
 * enough checks to be called down.
 *
 * Repeating the last successful reply here reads as a current result, which
 * for the fifteen seconds the default thresholds take is the table asserting
 * something it has not confirmed.
 */
/**
 * How long ago the last check actually ran.
 *
 * A green row looks identical whether it was confirmed a second ago or has
 * not been re-checked since the session was paused. Saying so is the
 * difference between a status and a claim.
 */
function checkedAgo(live: ProbeRuntime | undefined, now: number): string | null {
  const last = Math.max(live?.lastSuccessMs ?? 0, live?.lastFailureMs ?? 0);
  if (!last) return null;
  const seconds = Math.max(0, Math.round((now - last) / 1000));
  if (seconds < 2) return 'just now';
  if (seconds < 60) return `${seconds}s ago`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  return `${Math.round(minutes / 60)}h ago`;
}

/** The monitored objects' rows. Memoised: a drag re-renders the
 *  panel, and two thousand rows need not follow when none of them changed. */
const ObjectRows = memo(function ObjectRows({
  rows,
  select,
  depth = 0,
  selectedId = null,
}: {
  rows: Row[];
  select: (nodeId: string | null, edgeId: string | null) => void;
  /** How far under a branch the rows sit. */
  depth?: number;
  /** The row selected on the canvas, marked so the table follows it. */
  selectedId?: string | null;
}) {
  return (
    <>
      {rows.map((r) => {
        const pick = () => (r.kind === 'node' ? select(r.id, null) : select(null, r.id));
        return (
          <tr
            key={r.id}
            className={`is-${r.status}${depth ? ` is-depth-${depth}` : ''}${r.id === selectedId ? ' is-selected' : ''}`}
            data-id={r.id}
            tabIndex={0}
            onClick={pick}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                pick();
              }
            }}
          >
            <td>
              {/* A dot and a word; the word in the status colour only when
                  there is something wrong. The glyph stays for the screen
                  reader, so colour is never the only carrier. */}
              <span className={`cv-status-chip is-${r.status}`}>
                <span className="cv-count-dot" aria-hidden="true" />
                <span className="cv-sr">{STATUS_GLYPH[r.status]} </span>
                {r.status === 'unknown' ? t('dock.notChecked') : STATUS_LABEL[r.status]}
              </span>
            </td>
            <td className="cv-kind">{r.kind}</td>
            <td className="cv-name">{r.name}</td>
            <td>{r.typeName}</td>
            <td className="cv-mono">{r.target || <span className="cv-dash">—</span>}</td>
            <td className="cv-num">{r.rtt != null ? r.rtt.toFixed(0) : <span className="cv-dash">—</span>}</td>
            <td className="cv-num cv-stale">{r.checked ?? <span className="cv-dash">—</span>}</td>
            <td className="cv-ellipsis">{r.detail || <span className="cv-dash">—</span>}</td>
          </tr>
        );
      })}
    </>
  );
});

/** One branch of the tree: a site or a role, with how many it holds and
 *  the worst of them. Click or Enter opens and closes it. */
function BranchRow({ branch, open, onToggle }: { branch: TreeBranch<Row>; open: boolean; onToggle: () => void }) {
  const problems = [
    branch.down ? t('dock.branchDown', { count: branch.down }) : '',
    branch.warning ? t('dock.branchWarning', { count: branch.warning }) : '',
  ].filter(Boolean);
  return (
    <tr
      className={`cv-tree-branch is-depth-${branch.depth} is-${branch.worst}${open ? ' is-open' : ''}`}
      data-branch={branch.key}
      tabIndex={0}
      aria-expanded={open}
      onClick={onToggle}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          onToggle();
        }
      }}
    >
      <td colSpan={8}>
        <span className="cv-tree-line">
        <span className="cv-tree-toggle" aria-hidden="true">
          <ChromeIcon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
        </span>
        {/* Spaces between the parts, so the row reads "HQ 20 2 down" to a
            screen reader rather than as one word. */}
        <span className="cv-tree-label">{branch.label}</span>{' '}
        <span className="cv-tree-count">{branch.count}</span>{' '}
        {problems.length > 0 && <span className={`cv-status-chip is-${branch.worst}`}><span className="cv-count-dot" aria-hidden="true" />{problems.join(' · ')}</span>}
        </span>
      </td>
    </tr>
  );
}

/** The row in place of a branch's rows that are not drawn: how many, and
 *  a button that draws the next of them. */
function MoreRow({ count, depth, label, onShow }: { count: number; depth: number; label: string; onShow: (focused: boolean) => void }) {
  return (
    <tr className={`cv-tree-more is-depth-${depth}`}>
      <td colSpan={8}>
        <button type="button" className="cv-link-btn" onClick={(e) => onShow(e.currentTarget.ownerDocument.activeElement === e.currentTarget)}>{label}</button>
        {' '}<span className="cv-tree-count">{t('dock.notShown', { count })}</span>
      </td>
    </tr>
  );
}

/** The dock's tabs by what they answer. Every tab is here once. */
const DOCK_GROUPS: { key: 'monitor' | 'discover' | 'paths' | 'ops'; tabs: DockTab[] }[] = [
  // Comparing two runs is watching what changed, so it is Monitor's.
  { key: 'monitor', tabs: ['objects', 'events', 'compare'] },
  // Collect is Discover devices ▸ Advanced now; the tab id stays so
  // whatever asks for it still lands there.
  { key: 'discover', tabs: ['crawl', 'discover'] },
  { key: 'paths', tabs: ['trace', 'path', 'tracert', 'whereis'] },
  // A serial console is its own tab: it is found and opened differently
  // from an SSH session, and its controls would crowd the shells.
  { key: 'ops', tabs: ['backup', 'ssh', 'console'] },
];

/** No query, nothing lit: one array, so a page that changes under an empty
 *  filter (every edit, every monitoring result) does not touch the canvas's
 *  highlight. */
const NOTHING_LIT: string[] = [];

function missedNote(live: ProbeRuntime | undefined): string | null {
  if (!live || live.consecutiveFailures < 1) return null;
  // Only while the count still means something. Past the threshold the device
  // is down and has been reported as such; carrying on counting produces
  // "10 of 3 missed", which reads as a bug because it is one.
  if (live.consecutiveFailures >= live.failureThreshold) return null;
  return `No answer — ${live.consecutiveFailures} of ${live.failureThreshold} missed`;
}

export function StatusPanel() {
  const open = useStore((s) => s.panelOpen);
  // A tab asked for from the command palette.
  const panelRequest = useStore((s) => s.panelRequest);
  const dockFilterRequest = useStore((s) => s.dockFilterRequest);
  const setOpen = useStore((s) => s.setPanelOpen);
  // What the table shows of the devices and links (names, types, what each
  // says), and the probes: not the pages. The lists are the same ones while
  // only positions and the selection change, so a click on the diagram and a
  // device let go draw nothing here.
  const nodes = useStore(monitoredNodes);
  const edges = useStore(monitoredEdges);
  const probes = useStore((s) => s.doc.probes);
  const runtime = useRuntimeSlowly();
  const events = useStore((s) => s.events);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const session = useStore((s) => s.session);
  const statusMessage = useStore((s) => s.statusMessage);
  // With nothing being checked, what the checks said when they last ran is
  // said as that, with when it was.
  const lastChecks = useLastChecks();
  const nodeStatusOf = useStore((s) => s.nodeStatus);
  const select = useStore((s) => s.select);

  // Compare, Racks and the two imports left for a screen of their own.
  // What is here is what reports on the diagram while it is being worked on.
  // The tab lives in the store, so the rail can open and name it.
  const tab = useStore((s) => s.dockTab);
  const setTab = useStore((s) => s.setDockTab);
  const dockPlacements = useStore((s) => s.dockPlacements);
  const dockBelowForRoom = useStore((s) => s.dockBelowForRoom);
  const sshSessions = useStore((s) => s.sshSessions);
  useEffect(() => {
    if (!panelRequest) return;
    // The register moved to a screen of its own. Anything that still
    // asks for its old tabs opens that instead of selecting a tab that is no
    // longer here.
    if (panelRequest === 'ipam' || panelRequest === 'lab') {
      useStore.getState().setRegisterOpen(true);
    } else if (panelRequest === 'racks' || panelRequest === 'csv' || panelRequest === 'visio') {
      // Racks is a screen and the imports a dialog. Anything still asking
      // for the old tab gets where it lives now.
      useStore.getState().setToolsOpen(true, panelRequest);
    } else if (panelRequest === 'collect') {
      // The engine's own view is under Discover devices ▸ Advanced.
      setTab('crawl');
      useStore.getState().setDiscoverAdvanced(true);
    } else {
      setTab(panelRequest as typeof tab);
    }
    useStore.getState().requestPanelTab(null);
  }, [panelRequest, setTab]);
  const [query, setQuery] = useState('');
  /** All, problems (warning and down), or down only. */
  const [problems, setProblems] = useState<'all' | 'problems' | 'down'>('all');
  // A health count in the top bar sets the list's filter and opens it.
  useEffect(() => {
    if (!dockFilterRequest) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setProblems(dockFilterRequest);
    setQuery('');
    setTab('objects');
    useStore.getState().requestDockFilter(null);
  }, [dockFilterRequest, setTab]);
  // Devices handed over from a crawl, so a discovery can go straight to a
  // backup without being drawn first.
  const [handedOver, setHandedOver] = useState<HandedTarget[]>([]);
  // And from the inspector's Backup button, the same way.
  const backupHandover = useStore((s) => s.backupHandover);
  useEffect(() => {
    if (!backupHandover) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setHandedOver(backupHandover);
    setTab('backup');
    useStore.getState().requestBackup(null);
  }, [backupHandover, setTab]);
  // How many shells are open, on the tab itself.
  const sshCount = useStore((s) => s.sshSessions.filter((x) => !x.console).length);
  const consoleCount = useStore((s) => s.sshSessions.filter((x) => x.console).length);
  const rf = useReactFlow();
  // The active page only: jumpToFirst below centres the viewport on
  // it, which only works for a node React Flow actually has rendered.
  // Followed only while there are words to match them against.
  const asking = query.trim() !== '';
  const docNodes = useStore((s) => (asking ? activePage(s.doc).nodes : NO_NODES));
  const setHighlight = useStore((s) => s.setCanvasHighlight);
  /** Enter goes to the first match: centred, selected, zoom left alone. */
  const jumpToFirst = () => {
    const first = lit[0] ? { id: lit[0] } : undefined;
    if (!first) return;
    const node = pageNodeById(activePage(useStore.getState().doc), first.id);
    if (!node) return;
    rf.setCenter(
      node.position.x + (node.width ?? node.measured?.width ?? 120) / 2,
      node.position.y + (node.height ?? node.measured?.height ?? 60) / 2,
      { duration: 300, zoom: Math.max(rf.getZoom(), 0.9) },
    );
    useStore.getState().select(first.id, null);
  };
  const problemsOnly = problems !== 'all';
  const dockMaxRaw = useStore((s) => s.dockMax);
  const detached = useStore((s) => s.dockDetached);
  // The dock's height, dragged on its grip and remembered on this machine.
  const [dockHeight, setDockHeight] = useState<number | null>(() => {
    try {
      const v = Number(localStorage.getItem('corelens.view.dockHeight'));
      return Number.isFinite(v) && v >= 120 ? v : null;
    } catch {
      return null;
    }
  });
  const keepHeight = (h: number | null) => {
    setDockHeight(h);
    try {
      if (h) localStorage.setItem('corelens.view.dockHeight', String(Math.round(h)));
      else localStorage.removeItem('corelens.view.dockHeight');
    } catch {
      /* no storage here */
    }
  };
  const panelRef = useRef<HTMLDivElement>(null);
  const grabGrip = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const el = panelRef.current;
    if (!el) return;
    const startY = e.clientY;
    const startH = el.getBoundingClientRect().height;
    // As tall as the body, less what the diagram keeps (lib/diagramRoom).
    const kept = parseFloat(el.parentElement?.style.getPropertyValue('--main-least') ?? '') || 120;
    const room = (el.parentElement?.getBoundingClientRect().height ?? window.innerHeight) - kept;
    e.currentTarget.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => setDockHeight(Math.max(120, Math.min(room, startH + (startY - ev.clientY))));
    const up = (ev: PointerEvent) => keepHeight(Math.max(120, Math.min(room, startH + (startY - ev.clientY))));
    // Cancelled, the panel goes back to the height it had.
    followPointer(window, move, up, () => setDockHeight(startH));
  };
  /** Double-click on the grip: a third of the body, or six tenths of it. */
  const toggleHeight = () => {
    const room = panelRef.current?.parentElement?.getBoundingClientRect().height ?? window.innerHeight;
    const small = Math.round(room * 0.3);
    keepHeight(dockHeight && dockHeight > small + 20 ? small : Math.round(room * 0.6));
  };

  // Ages have to move on their own, or "3s ago" sits there saying 3s
  // forever. Only while a session is running: with nothing being checked
  // there is nothing to age, and a timer that re-renders the table once a
  // second for no reason is worse than no timer.
  // And only while the table that shows the ages is on the screen: the
  // clock used to tick, and every row to be built again, with the dock
  // folded or on another tab.
  const showsTable = tab === 'objects' && (open || detached);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (session.state !== 'running' || !showsTable) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the clock is read again as the table comes back into sight
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [session.state, showsTable]);

  // Each object's health, counted: what the folded dock, the tab's label
  // and the strip that says something is down read, on every tab. Worked
  // out without the rows, and not again for the clock.
  const health = useMemo(() => {
    // Each object's probes, in the project's order, read once: searching
    // every probe for every device and link took longer than drawing the
    // canvas.
    const probesOf = new Map<string, typeof probes>();
    for (const p of probes) {
      const list = probesOf.get(p.objectId);
      if (list) list.push(p);
      else probesOf.set(p.objectId, [p]);
    }
    const counts: Record<string, number> = {};
    const checked = new Set(probesOf.keys());
    // In the order the rows are built in: the devices, then the links.
    const ofNodes: HealthStatus[] = [];
    const ofEdges: HealthStatus[] = [];
    for (const n of nodes) {
      // A section, a boundary or a box nobody checks is not a thing that
      // was not checked: it is neither counted nor a row.
      if (!countedByHealth(n, checked)) continue;
      const status = nodeStatusOf(n.id);
      ofNodes.push(status);
      counts[status] = (counts[status] ?? 0) + 1;
    }
    for (const e of edges) {
      const d = e.data as LinkData;
      const status = linkStatus({
        link: { enabled: d.enabled, maintenance: d.maintenance, healthRule: d.healthRule },
        sourceStatus: nodeStatusOf(e.source),
        targetStatus: nodeStatusOf(e.target),
        linkProbes: probesOf.get(e.id) ?? [],
        allProbes: probes,
        runtime,
        sessionRunning: session.state === 'running',
      });
      ofEdges.push(status);
      counts[status] = (counts[status] ?? 0) + 1;
    }
    return { probesOf, checked, counts, ofNodes, ofEdges, total: ofNodes.length + ofEdges.length };
  }, [nodes, edges, probes, runtime, session.state, nodeStatusOf]);

  // The rows are built for the table, and for a filter that lights the
  // diagram from them; with neither there is nothing to build them for.
  const wantsRows = showsTable || asking;
  const rows = useMemo<Row[]>(() => {
    if (!wantsRows) return NO_ROWS;
    const out: Row[] = [];
    // Every page: monitoring is project-wide regardless of which
    // page a device or link is drawn on.
    const labelOf = new Map(nodes.map((n) => [n.id, (n.data as DeviceNodeData | undefined)?.label]));
    const siteOf = new Map(nodes.map((n) => [n.id, ((n.data as DeviceNodeData | undefined)?.site ?? '').trim()]));
    const { probesOf, checked } = health;
    let at = 0;
    for (const n of nodes) {
      if (!countedByHealth(n, checked)) continue;
      const d = n.data as DeviceNodeData;
      const own = probesOf.get(n.id) ?? [];
      // The check the state is read from, so that what the row says and
      // what it is coloured by are one check's.
      const deciding = decidingProbe(own, runtime);
      const live = deciding ? runtime.get(deciding.id) : undefined;
      out.push({
        id: n.id,
        kind: 'node',
        site: siteOf.get(n.id) ?? '',
        role: roleOf(d),
        name: d.label,
        type: d.deviceType,
        typeName: DEVICE_LABEL[d.deviceType] ?? d.deviceType,
        target: deciding?.target ?? '',
        status: health.ofNodes[at++]!,
        detail: resultOf(deciding, own, missedNote(live) ?? live?.lastSummary ?? ''),
        checked: checkedAgo(live, now),
        rtt: live?.lastRttMs ?? null,
        tags: d.tags ?? [],
      });
    }
    at = 0;
    for (const e of edges) {
      const d = e.data as LinkData;
      const nameOf = (id: string) => labelOf.get(id) ?? id;
      const linkProbes = probesOf.get(e.id) ?? [];
      const live = linkProbes[0] ? runtime.get(linkProbes[0].id) : undefined;
      out.push({
        id: e.id,
        kind: 'link',
        site: siteOf.get(e.source) ?? '',
        role: 'links',
        name: `${nameOf(e.source)} ↔ ${nameOf(e.target)}`,
        type: d.healthRule?.type ?? 'manual',
        typeName: healthRuleName(d.healthRule?.type),
        target: linkProbes[0]?.target ?? '',
        status: health.ofEdges[at++]!,
        detail: missedNote(live) ?? live?.lastSummary ?? '',
        checked: checkedAgo(live, now),
        rtt: live?.lastRttMs ?? null,
        tags: [],
      });
    }
    return out;
  }, [wantsRows, nodes, edges, health, runtime, now]);

  // The shared grammar: words, `status:down`, `type:router`, `-tag:lab`.
  const terms = useMemo(() => parseDockQuery(query), [query]);
  const filtered = useMemo(
    () =>
      rows.filter((r) => {
        if (problems === 'problems' && r.status !== 'down' && r.status !== 'warning') return false;
        if (problems === 'down' && r.status !== 'down') return false;
        return dockRowMatches(r, terms);
      }),
    [rows, problems, terms],
  );

  // The same query that filters the table lights up the canvas, so the list
  // and the drawing answer the question together. Plain words search every
  // device on the page, as they always did; a field or an exclusion
  // (`status:down`, `-tag:lab`) means the devices the table kept.
  // eslint-disable-next-line react-hooks/preserve-manual-memoization -- reports only on React Compiler output; this app is not built with the compiler
  const lit = useMemo(() => {
    if (!query.trim()) return NOTHING_LIT;
    const plain = terms.every((term) => term.field === null && !term.negated);
    if (plain) return matchNodes(docNodes, plainText(terms)).map((h) => h.id);
    const onPage = new Set(docNodes.map((n) => n.id));
    return filtered.filter((r) => r.kind === 'node' && onPage.has(r.id)).map((r) => r.id);
  }, [query, terms, docNodes, filtered]);
  // Typing (or choosing which rows) takes the highlight from whatever holds
  // it. The matches changing under the same words, on a page switch or an
  // edit, only bring the filter's own up to date: they take nothing, so a
  // diagnosis or a traced path put on the map since keeps it.
  const asked = useRef<string | null>(null);
  useEffect(() => {
    if (!query.trim()) {
      asked.current = null;
      setHighlight(null);
      return;
    }
    const now = `${query}\u0000${problems}`;
    const refresh = asked.current === now;
    asked.current = now;
    setHighlight(new Set(lit), 'filter', { refresh });
    return () => setHighlight(null);
  }, [query, problems, lit, setHighlight]);

  // The table as a tree — site › role › device — once there is something
  // to fold. The branches that will not fit the panel fold first; the one
  // holding what is selected on the canvas is always open; what somebody
  // opened or closed by hand stays as they left it.
  // What is selected is followed while the table that marks it is shown.
  const selectedId = useStore((s) => (showsTable ? (s.selectedNodeId ?? s.selectedEdgeId) : null));
  const tree = useMemo(() => buildTree(filtered, (site) => site || t('dock.noSite')), [filtered]);
  const [manualOpen, setManualOpen] = useState<Map<string, boolean>>(() => new Map());
  const bodyRef = useRef<HTMLDivElement>(null);
  const tabsRef = useRef<HTMLDivElement>(null);
  // How many rows the panel's body shows without scrolling.
  const [fits, setFits] = useState(40);
  useEffect(() => {
    const el = bodyRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const measure = () => {
      const rowPx = parseFloat(getComputedStyle(document.documentElement).fontSize) * 2.30769231 || 30;
      // Less the header row.
      setFits(Math.max(3, Math.floor(el.getBoundingClientRect().height / rowPx) - 1));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [tab]);
  const openKeys = useMemo(() => openForFit(tree, fits, selectedId, manualOpen), [tree, fits, selectedId, manualOpen]);
  const drawn = useMemo(() => flattenTree(tree, openKeys), [tree, openKeys]);
  // An open branch draws a window of its rows, around what is selected, and
  // a row above and below for the rest: a selection that opens a branch of
  // five hundred devices lays out a hundred rows, not five hundred.
  // What was chosen with "show more" or "show earlier" belongs to the filter
  // it was chosen under: a new filter or problems toggle leaves different
  // rows in the branch, drawn again from its first match.
  const filterKey = `${problems}\u0000${query}`;
  const [chosen, setChosen] = useState<{ filter: string; windows: Map<string, LeafWindow> }>(() => ({ filter: filterKey, windows: new Map() }));
  // Forgotten as the filter changes, so going back to an earlier filter
  // does not bring back what was chosen under it.
  if (chosen.filter !== filterKey) setChosen({ filter: filterKey, windows: new Map() });
  const chosenWindow = useMemo(() => (chosen.filter === filterKey ? chosen.windows : new Map<string, LeafWindow>()), [chosen, filterKey]);
  const windows = useMemo(() => {
    const out = new Map<string, { window: LeafWindow; rows: Row[] }>();
    for (const d of drawn) {
      if (d.kind !== 'branch' || !d.open || d.branch.leaves.length === 0) continue;
      const leaves = d.branch.leaves;
      const selectedIndex = selectedId ? leaves.findIndex((l) => l.id === selectedId) : -1;
      const w = leafWindow(leaves.length, selectedIndex, chosenWindow.get(d.branch.key));
      out.set(d.branch.key, { window: w, rows: w.start === 0 && w.end === leaves.length ? leaves : leaves.slice(w.start, w.end) });
    }
    return out;
  }, [drawn, selectedId, chosenWindow]);
  // A "show" button that draws the last of a branch's rows goes with them;
  // when it held the focus, the focus moves to the first row it drew, where
  // the button was, rather than falling out of the dock.
  const focusAfterShow = useRef<string | null>(null);
  const showRows = (key: string, w: LeafWindow, focusId?: string) => {
    focusAfterShow.current = focusId ?? null;
    setChosen({ filter: filterKey, windows: new Map(chosenWindow).set(key, w) });
  };
  useLayoutEffect(() => {
    const id = focusAfterShow.current;
    if (!id) return;
    focusAfterShow.current = null;
    bodyRef.current?.querySelector<HTMLElement>(`tr[data-id="${CSS.escape(id)}"]`)?.focus();
  }, [windows]);
  const toggleBranch = (key: string) => setManualOpen((was) => new Map(was).set(key, !openKeys.has(key)));
  // The table follows the canvas: the selected row is brought into view.
  // Once the frame that selected it is drawn: scrolling asks for the page's
  // layout there and then, and in the frame that selects a device (a click,
  // or the start of a drag) that was the whole page laid out twice.
  // The frame is asked of the window the panel is drawn in: in the dock's
  // own window, the main one may be minimised and draw no frames at all.
  useEffect(() => {
    if (!selectedId || tab !== 'objects') return;
    const win = bodyRef.current?.ownerDocument.defaultView ?? window;
    let timer: number | undefined;
    const frame = win.requestAnimationFrame(() => {
      timer = win.setTimeout(() => {
        const row = bodyRef.current?.querySelector<HTMLElement>(`tr[data-id="${CSS.escape(selectedId)}"]`);
        row?.scrollIntoView({ block: 'nearest' });
      });
    });
    return () => {
      win.cancelAnimationFrame(frame);
      win.clearTimeout(timer);
    };
  }, [selectedId, tab, drawn]);

  // Tick events, then copy or save exactly those. The table
  // is one tab stop and the arrows walk it.
  const [pickedEvents, setPickedEvents] = useState<Set<string>>(new Set());
  const eventsRef = useRef<HTMLTableElement>(null);
  useRovingTabindex(eventsRef, [events.length, query, problemsOnly]);
  const meta = useStore((s) => s.meta);
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const filteredEvents = events.filter((e) => {
    if (problems === 'problems' && e.currentStatus !== 'down' && e.currentStatus !== 'warning') return false;
    if (problems === 'down' && e.currentStatus !== 'down') return false;
    return matchesQuery(terms, {
      text: `${e.objectName} ${e.target ?? ''} ${e.message}`,
      values: (field) => (field === 'name' ? [e.objectName] : field === 'target' ? [e.target ?? ''] : field === 'status' ? [e.currentStatus ?? ''] : []),
      exact: (field) => field === 'status',
    });
  });

  const counts = health.counts;
  // What a crawl hands to the Backups tab, and that tab saying it has taken
  // it: the same two functions at every draw, so the tabs they are given to
  // are not drawn again with the dock.
  const handOver = useCallback((targets: HandedTarget[]) => {
    setHandedOver(targets);
    setTab('backup');
  }, [setTab]);
  const handedOverTaken = useCallback(() => setHandedOver([]), []);

  const label = (id: DockTab): string => {
    switch (id) {
      case 'objects': return `Monitored objects (${health.total})`;
      case 'events': return `Event timeline (${events.length})`;
      case 'compare': return t('dock.compare');
      case 'discover': return 'Ping sweep';
      case 'crawl': return 'Discover devices';
      case 'collect': return 'Collect';
      case 'backup': return 'Backups';
      case 'path': return 'Path check';
      // Where a packet would go, beside Path check, which asks whether it gets there.
      case 'trace': return 'Path-Trace';
      // Where it actually went, beside where it would go.
      case 'tracert': return 'Tracert';
      // Where a thing is, from what the crawl already found.
      case 'whereis': return t('whereis.find');
      // Open shells — the diagram's own devices, so the dock keeps a tab.
      case 'ssh': return sshCount ? t('ssh.tab', { count: sshCount }) : t('ssh.title');
      case 'console': return consoleCount ? t('console.tabCount', { count: consoleCount }) : t('console.title');
    }
  };

  if (!open && !detached) {
    return (
      <div className="cv-panel is-collapsed">
        <button type="button" className="cv-btn" onClick={() => setOpen(true)}>
          Show status and events
        </button>
        <span className="cv-panel-summary">
          {(['healthy', 'warning', 'down', 'unknown'] as HealthStatus[]).map((s) => (
            <span key={s} style={{ color: STATUS_COLOR[s] }}>
              {STATUS_GLYPH[s]} {counts[s] ?? 0}
            </span>
          ))}
        </span>
        {/* What was last reported, on the folded dock too: it was drawn
            only inside the open one, and with the dock folded a button
            that could not do what it was asked looked as if it had done
            nothing at all. One line, cut where the room ends; the whole
            of it is in its title and in the open dock. */}
        {statusMessage && (
          <span className="cv-panel-message is-inline" role="status" aria-live="polite" title={statusMessage}>{statusMessage}</span>
        )}
        {/* Beside a path that was just written: the way to its folder. */}
        {statusMessage && <StatusShowInFolder />}
        {statusMessage && <StatusAway />}
        {/* The strip stays in sight with the dock folded away. */}
        <DockStrip compact />
      </div>
    );
  }

  const tall = tab === 'crawl' || tab === 'collect' || tab === 'discover' || tab === 'backup' || tab === 'ssh' || tab === 'console' || tab === 'trace' || tab === 'tracert' || tab === 'whereis';
  const listTab = tab === 'objects' || tab === 'events';
  // In a window of its own the dock is the whole window: no side, no grip.
  // Down the right unless the window has no room for it beside the diagram.
  const dockSide = detached ? 'window' : dockBelowForRoom ? 'bottom' : dockSideFor(tab, dockPlacements);
  const hasSession = tab === 'console' ? sshSessions.some((x) => x.console) : sshSessions.some((x) => !x.console);
  const dockMax = dockMaxRaw && dockSide === 'bottom';
  const shown = tab === 'objects' ? filtered.length : filteredEvents.length;
  const total = tab === 'objects' ? health.total : events.length;
  const down = counts.down ?? 0;
  // No session has ever run and nothing has a live result: the table is a
  // list of targets, not of results, and says so.
  const neverChecked = session.state === 'stopped' && runtime.size === 0 && health.total > 0;
  const warning = counts.warning ?? 0;

  return (
    <div
      ref={panelRef}
      className={`cv-panel${tall ? ' is-tall' : ''}${dockMax ? ' is-max' : ''}${dockSide === 'right' ? ` is-dock-right ${dockWidthClass(tab, hasSession)}` : ''}${detached ? ' is-detached' : ''}`}
      style={dockSide === 'bottom' && !dockMax && dockHeight ? { height: `${dockHeight}px` } : undefined}
    >
      {/* The grip: drag to resize, double-click for a third or six tenths. */}
      {dockSide === 'bottom' && !dockMax && (
        <div className="cv-dock-grip" role="separator" aria-orientation="horizontal" aria-label={t('dock.gripHint')} title={t('dock.gripHint')}
          onPointerDown={grabGrip} onDoubleClick={toggleHeight} />
      )}
      <div className="cv-panel-tabs">
        <div
          ref={tabsRef}
          className="cv-tabs"
          role="tablist"
          aria-label="Panels"
          // Arrow keys move along every tab, in the groups' own order, Home
          // and End to the ends; the group that holds the chosen tab is the
          // one drawn first.
          onKeyDown={(e) => {
            if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) return;
            const order = DOCK_GROUPS.flatMap((g) => g.tabs);
            const at = order.indexOf(tab);
            const next = e.key === 'Home' ? 0 : e.key === 'End' ? order.length - 1 : (at + (e.key === 'ArrowRight' ? 1 : -1) + order.length) % order.length;
            e.preventDefault();
            const id = order[next]!;
            // Every tab is in the row already, so the next one can take
            // focus now; the state follows and keeps it there.
            e.currentTarget.querySelector<HTMLButtonElement>(`button[role="tab"][data-tab="${id}"]`)?.focus();
            setTab(id);
          }}
        >
          {/* The same tabs, grouped by what they answer. The group the rail
              has chosen comes first and in full; the rest follow a rule,
              smaller, so every tab is still one click away. The group names
              are read, not seen. */}
          {DOCK_GROUPS.map((g) => {
            const current = g.tabs.includes(tab);
            return (
              <span key={g.key} className={`cv-tab-group${current ? ' is-current' : ''}`} data-group={g.key} role="group" aria-label={t(`dock.group.${g.key}`)}>
                <span className="cv-tab-group-name cv-sr">{t(`dock.group.${g.key}`)}</span>
                {g.tabs.map((id) => (
                  <button
                    key={id}
                    type="button"
                    role="tab"
                    data-tab={id}
                    aria-selected={tab === id}
                    tabIndex={tab === id ? 0 : -1}
                    className={tab === id ? 'is-active' : ''}
                    onClick={() => setTab(id)}
                  >
                    {label(id)}
                  </button>
                ))}
              </span>
            );
          })}
        </div>
        <DockTabsMore row={tabsRef} tab={tab} onChoose={setTab}
          labels={Object.fromEntries(DOCK_GROUPS.flatMap((g) => g.tabs).map((id) => [id, label(id)]))} />
        <span className="cv-panel-tools">
          {/* The dock taking the canvas's room, down the right for a wide table, and away. */}
          {dockSide === 'bottom' && (
            <IconButton icon="maximise" label={dockMax ? t('dock.restore') : t('dock.maximise')} pressed={dockMax} region="dock-max"
              onClick={() => useStore.getState().setDockMax(!dockMax)} />
          )}
          {!detached && (
            <button
              type="button"
              className="cv-icon-btn"
              data-action="dock-side"
              title={dockSide === 'right' ? t('dock.dockBelowHint') : t('dock.dockRightHint')}
              onClick={() => useStore.getState().setDockPlacement(tab, dockSide === 'right' ? 'bottom' : 'right')}
            >
              <ChromeIcon name="pop-out" />
              <span className="cv-sr">{dockSide === 'right' ? t('dock.dockBelow') : t('dock.dockRight')}</span>
            </button>
          )}
          {/* Out into a window of its own, and back. */}
          <button
            type="button"
            className="cv-icon-btn"
            data-action="dock-window"
            aria-pressed={detached}
            title={detached ? t('dock.attachHint') : t('dock.detachHint')}
            onClick={() => (detached ? attachDock() : detachDock())}
          >
            <ChromeIcon name="window" />
            <span className="cv-sr">{detached ? t('dock.attach') : t('dock.detach')}</span>
          </button>
          {!detached && <IconButton icon="hide" label={t('dock.hide')} region="dock-hide" onClick={() => setOpen(false)} />}
        </span>
      </div>

      {listTab && (
        <div className="cv-panel-head">
          <input
            className="cv-input cv-panel-search"
            aria-label="Filter the list"
            placeholder={t('dock.filterPlaceholder')}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                jumpToFirst();
              }
            }}
          />
          <div className="cv-seg cv-seg-small cv-panel-seg" role="group" aria-label={t('dock.filterLabel')}>
            {(['all', 'problems', 'down'] as const).map((p) => (
              <button key={p} type="button" className={problems === p ? 'is-on' : ''} aria-pressed={problems === p} onClick={() => setProblems(p)}>
                {t(`dock.filter.${p}`)}
              </button>
            ))}
          </div>
          <span className="cv-panel-count">{t('dock.ofCount', { shown, total })}</span>
        </div>
      )}

      {/* When anything is down, a strip says so on every tab, and leads to it. */}
      {down > 0 && !(tab === 'objects' && problemsOnly) && (
        <div className="cv-dock-problem" role="status">
          <ChromeIcon name="alert" />
          <span>{warning > 0 ? t('dock.problemsBoth', { down, warning }) : t('dock.problemsDown', { down })}</span>
          <button type="button" className="cv-link-btn" onClick={() => { setTab('objects'); setProblems('problems'); }}>{t('dock.show')}</button>
        </div>
      )}

      {/* What was last said. It goes by itself (see statusLifetime), and
          at once by its button. */}
      {statusMessage && (
        <div className="cv-panel-message" role="status" aria-live="polite">
          <span>{statusMessage}</span>
          <StatusShowInFolder />
          <StatusAway />
        </div>
      )}

      <div className="cv-panel-body" ref={bodyRef}>
        {/* A boundary of the tab's own, so one that fails leaves the strip
            and every other tab working; choosing another tab clears it.
            Tabs that are one panel in two guises share a key, and so keep
            what was typed when moving between them. */}
        <ErrorBoundary key={tab === 'collect' ? 'crawl' : tab === 'console' ? 'ssh' : tab} what={t('dock.thisTab')}>
        {tab === 'compare' ? (
          <CompareTab />
        ) : tab === 'discover' ? (
          <DiscoverTab />
        ) : tab === 'crawl' || tab === 'collect' ? (
          <CrawlTab onBackup={handOver} />
        ) : tab === 'backup' ? (
          <BackupTab fromCrawl={handedOver} onConsumed={handedOverTaken} />
        ) : tab === 'path' ? (
          <PathCheckTab />
        ) : tab === 'trace' ? (
          <PathTraceTab />
        ) : tab === 'tracert' ? (
          <TracertTab />
        ) : tab === 'whereis' ? (
          <WhereIsTab />
        ) : tab === 'ssh' || tab === 'console' ? (
          <SshTab kind={tab} />
        ) : tab === 'objects' ? (
          <table className="cv-table cv-targets">
            {/* The column contract: what is counted is right-aligned and
                tabular, what could be pasted into a terminal is mono, and
                the last result takes what is left. */}
            <colgroup>
              <col className="col-status" /><col className="col-kind" /><col className="col-name" /><col className="col-type" />
              <col className="col-target" /><col className="col-num" /><col className="col-num" /><col />
            </colgroup>
            <thead>
              <tr>
                <th>Status</th>
                <th>Kind</th>
                <th className="cv-name-head">Name</th>
                <th>Type / rule</th>
                <th>Target</th>
                <th className="cv-num">RTT ms</th>
                <th className="cv-num">Checked</th>
                <th>Last result</th>
              </tr>
            </thead>
            <tbody>
              {neverChecked && (
                <tr className="cv-nocheck-row">
                  <td colSpan={8}>
                    <span className="cv-nocheck">
                      <ChromeIcon name="alert" />
                      {lastChecks ? t('dock.lastChecked', { when: formatTime(lastChecks.checkedAt, timeFormat, false), counts: countsSaid(lastChecks) }) : t('dock.neverChecked')}
                      <button type="button" className="cv-link-btn" data-region="banner-start-checks"
                        onClick={() => void useStore.getState().startValidation()}>{t('topbar.startChecks')}</button>
                    </span>
                  </td>
                </tr>
              )}
              {tree.length === 0 ? (
                <ObjectRows rows={filtered} select={select} selectedId={selectedId} />
              ) : (
                drawn.map((d) =>
                  d.kind === 'branch' ? (
                    <BranchRow key={d.branch.key} branch={d.branch} open={d.open} onToggle={() => toggleBranch(d.branch.key)} />
                  ) : null,
                ).map((el, i) => {
                  // Leaves are drawn by branch, so a branch's rows stay one memoised run.
                  const d = drawn[i]!;
                  const shown = d.kind === 'branch' && d.open ? windows.get(d.branch.key) : undefined;
                  if (d.kind !== 'branch' || !shown) return el;
                  const { window: w, rows: part } = shown;
                  const total = d.branch.leaves.length;
                  const depth = d.branch.depth + 1;
                  return (
                    <Fragment key={d.branch.key}>
                      {el}
                      {w.start > 0 && (
                        <MoreRow count={w.start} depth={depth} label={t('dock.showEarlier', { count: Math.min(LEAF_WINDOW, w.start) })}
                          onShow={(focused) => {
                            const start = Math.max(0, w.start - LEAF_WINDOW);
                            showRows(d.branch.key, { start, end: w.end }, focused && start === 0 ? d.branch.leaves[0]?.id : undefined);
                          }} />
                      )}
                      <ObjectRows rows={part} select={select} depth={depth} selectedId={selectedId} />
                      {w.end < total && (
                        <MoreRow count={total - w.end} depth={depth} label={t('dock.showMore', { count: Math.min(LEAF_WINDOW, total - w.end) })}
                          onShow={(focused) => {
                            const end = Math.min(total, w.end + LEAF_WINDOW);
                            showRows(d.branch.key, { start: w.start, end }, focused && end === total ? d.branch.leaves[w.end]?.id : undefined);
                          }} />
                      )}
                    </Fragment>
                  );
                })
              )}
              {/* Nothing listed: because nothing is drawn, or because the
                  filter leaves nothing. One cell across every column. */}
              {filtered.length === 0 && (
                <tr>
                  <td colSpan={8}>
                    {health.total === 0
                      ? <EmptyState icon="note" title={t('empty.objects.what')} line={t('empty.objects.why')} />
                      : <EmptyState icon="filter" title={t('empty.events.filtered')} />}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        ) : (
          <>
          {pickedEvents.size > 0 && (
            <div className="cv-select-bar" role="toolbar" aria-label={t('select.bar')}>
              <span>{t('select.count', { count: pickedEvents.size })}</span>
              <button type="button" className="cv-btn cv-btn-small"
                onClick={() => { if (!useStore.getState().refuseViewOnly()) void dockOwnerWindow().navigator.clipboard.writeText(eventsToCsv(events.filter((e) => pickedEvents.has(e.id)))); }}>
                {t('select.copyCsv')}
              </button>
              <button type="button" className="cv-btn cv-btn-small"
                onClick={() => void saveExport(`${slug(meta?.name ?? 'events')}-events-selected.csv`, eventsToCsv(events.filter((e) => pickedEvents.has(e.id))), 'text/csv', exportFolder)
                  .then((path) => { if (path) useStore.getState().setStatusMessage(t('select.exported', { path }), path); })
                  .catch(() => undefined)}>
                {t('select.exportCsv')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" onClick={() => setPickedEvents(new Set())}>{t('select.clear')}</button>
            </div>
          )}
          <table className="cv-table" ref={eventsRef}>
            <thead>
              <tr>
                <th className="cv-pick-col">
                  <input type="checkbox" aria-label={t('select.all')}
                    checked={filteredEvents.length > 0 && filteredEvents.every((e) => pickedEvents.has(e.id))}
                    onChange={(ev) => setPickedEvents(ev.target.checked ? new Set(filteredEvents.map((e) => e.id)) : new Set())} />
                </th>
                <th>Time</th>
                <th>Object</th>
                <th>Name</th>
                <th>Transition</th>
                <th>Probe</th>
                <th>Target</th>
                <th>RTT</th>
                <th>Details</th>
              </tr>
            </thead>
            <tbody>
              {filteredEvents.map((e) => (
                <tr
                  key={e.id}
                  data-picked={pickedEvents.has(e.id) ? 'yes' : undefined}
                  onDoubleClick={() =>
                    !useStore.getState().refuseViewOnly() && void dockOwnerWindow().navigator.clipboard.writeText(
                      `${formatTime(e.timestampMs, timeFormat)} ${e.objectType} ${e.objectName} ${
                        e.previousStatus
                      } → ${e.currentStatus} ${e.target ?? ''} ${e.message}`,
                    )
                  }
                  title="Double-click to copy this event"
                >
                  <td className="cv-pick-col">
                    <input type="checkbox" aria-label={t('select.row')} checked={pickedEvents.has(e.id)}
                      onClick={(ev) => ev.stopPropagation()}
                      onChange={(ev) => setPickedEvents((prev) => {
                        const next = new Set(prev);
                        if (ev.target.checked) next.add(e.id); else next.delete(e.id);
                        return next;
                      })} />
                  </td>
                  {/* A DTG, not a bare clock time — a log line has to
                      say which day and which zone to be worth keeping. */}
                  <td className="cv-mono" title={new Date(e.timestampMs).toISOString()}>
                    {formatTime(e.timestampMs, timeFormat)}
                  </td>
                  <td>{e.objectType}</td>
                  <td>{e.objectName}</td>
                  <td>
                    <span style={{ color: STATUS_COLOR[e.previousStatus ?? 'unknown'] }}>
                      {STATUS_LABEL[e.previousStatus ?? 'unknown']}
                    </span>
                    {' → '}
                    <span style={{ color: STATUS_COLOR[e.currentStatus ?? 'unknown'] }}>
                      {STATUS_LABEL[e.currentStatus ?? 'unknown']}
                    </span>
                  </td>
                  <td className="cv-mono">{e.probeType ?? '—'}</td>
                  <td className="cv-mono">{e.target ?? '—'}</td>
                  <td className="cv-mono">{e.rttMs != null ? `${e.rttMs.toFixed(0)} ms` : '—'}</td>
                  <td className="cv-ellipsis">{e.message}</td>
                </tr>
              ))}
              {filteredEvents.length === 0 && (
                <tr>
                  <td colSpan={9}>
                    {events.length === 0
                      ? <EmptyState icon="note" title={t('empty.events.what')} line={t('empty.events.why')} />
                      : <EmptyState icon="filter" title={t('empty.events.filtered')} />}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
          </>
        )}
        </ErrorBoundary>
      </div>

      {/* Every running job, whichever tab started it, along
          the dock's bottom, with the clock in the format Settings chose. */}
      <DockStrip />
    </div>
  );
}

/** Puts what the status line says away. */
export function StatusAway() {
  return (
    <IconButton icon="x" label={t('status.dismiss')} region="status-away" className="cv-status-away"
      onClick={() => useStore.getState().setStatusMessage(null)} />
  );
}

/**
 * The strip along the dock's bottom: the jobs that are running,
 * one line each, and the clock — which is where the Times setting shows.
 * The clock ticks once a second; nothing else here re-renders for it.
 */
const DockStrip = memo(function DockStrip({ compact = false }: { compact?: boolean }) {
  // The clock moved to the top bar, where it is in sight on every screen;
  // the strip is the status line: what is selected, and the jobs. The
  // selected device and how many links it has, not the page they are on.
  const node = useStore((s) => (!compact && s.selectedNodeId ? pageNodeById(activePage(s.doc), s.selectedNodeId) : undefined));
  const links = useStore((s) => (!compact && s.selectedNodeId ? linksAt(activePage(s.doc).edges).get(s.selectedNodeId) ?? 0 : 0));
  const address = node && node.type === 'device' ? (node.data as { addresses?: { address: string; isPrimary?: boolean }[] }).addresses?.find((a) => a.isPrimary)?.address ?? (node.data as { addresses?: { address: string }[] }).addresses?.[0]?.address : undefined;
  return (
    <div className={`cv-dock-strip${compact ? ' is-compact' : ''}`} data-region="dock-strip">
      {!compact && node && (
        <span className="cv-strip-selection" data-region="strip-selection">
          <span className="cv-strip-name">{(node.data as { label?: string; title?: string }).label ?? (node.data as { title?: string }).title ?? ''}</span>
          {address && <span className="cv-mono cv-strip-addr">{address}</span>}
          <span className="cv-strip-links">{t('plural.link', { count: links })}</span>
        </span>
      )}
      <JobsBar compact />
    </div>
  );
});
