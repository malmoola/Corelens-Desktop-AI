/**
 * "Where is this?" — one search over what Corelens already collected.
 *
 * The routing panel asks where a packet would go; this asks where a *thing*
 * is. Where the project has a collection run, the question goes to the
 * newest one (`query_run` locate): each answer says where the run saw the
 * thing, on which switch and port, with the command and the time behind
 * it, the likeliest port first, and the run's age beside it, since a MAC
 * table goes stale. A device whose tables hold nothing to search says why.
 *
 * Without a collection run it reads a saved crawl run and looks through
 * what every device learned on every port, as before; a crawl can still be
 * chosen where both exist.
 *
 * Beside it, over the project's kept collection runs: where a MAC was
 * seen in each run, every MAC with what is new, moved or gone since the
 * run before, the access ports unused in run after run, and the project's
 * list of known devices (`EndpointHistory.tsx`).
 *
 * Nothing is sent to the network: all of it is queries over what was
 * collected. Each answer can be shown on the diagram, where the device
 * that holds it is drawn, and a session opened to that device from it;
 * the answers save as CSV.
 */
import { useEffect, useMemo, useRef, useState } from 'react';

import { ipc } from '../lib/ipc';
import type { CollectionRunSummary, CrawlResult, QueryAnswer } from '../lib/ipc';
import { citeLabel, coverageLabel, handleChip } from '../lib/cite';
import { formatTime } from '../lib/timeFormat';
import { t } from '../i18n';
import { useStore } from '../state/store';
import { askableRun, runAge, whereIs } from '../lib/whereIs';
import { macKey } from '../lib/topology';
import { saveExport, slug } from '../lib/exports';
import { findOnDiagram } from '../lib/onDiagram';
import { locateCsv, whereIsCsv } from '../lib/resultsCsv';
import { EndpointHistoryView, KnownDevicesView, MacHistory, UnusedPortsView } from './EndpointHistory';
import { openSsh } from './sshActions';

/** Writes the answer through the save dialog, or the chosen export
 *  folder, and says where it went. */
function saveCsv(what: string, csv: string, said: (line: string | null) => void) {
  const project = useStore.getState().meta?.name ?? 'project';
  void saveExport(`${slug(project)}-whereis-${slug(what)}.csv`, csv, 'text/csv', useStore.getState().settings.exportFolder)
    .then((path) => said(path ? t('whereis.saved', { path }) : null))
    .catch((e: unknown) => said(e instanceof Error ? e.message : String(e)));
}

/**
 * The two things to do with one answer: see the device that holds it on
 * the diagram, and open a session to it. Each says why it cannot when the
 * device is not drawn, rather than doing something else.
 *
 * `name` and `address` are the device that holds the answer (the switch a
 * MAC was learned on, or the device itself when the answer is a device);
 * `port` the port it was seen on, whose link is selected with it.
 */
function ResultActions({ name, address, port }: { name: string; address: string | null; port: string | null }) {
  const pages = useStore((s) => s.doc.pages);
  const activePageId = useStore((s) => s.doc.activePageId);
  const place = useMemo(() => findOnDiagram(pages, activePageId, { name, address }, port), [pages, activePageId, name, address, port]);
  const showTitle = !place
    ? t('whereis.notDrawn', { name })
    : port && !place.edgeId
      ? t('whereis.showPortNotDrawn', { name, port })
      : port
        ? t('whereis.showPortHint', { name, port })
        : t('whereis.showHint', { name });
  const sshTitle = place
    ? t('whereis.sshHint', { name })
    : address
      ? t('whereis.sshAddressHint', { name, address })
      : t('whereis.sshNoAddress', { name });
  return (
    <span className="cv-whereis-actions">
      <button type="button" className="cv-btn cv-btn-small" data-action="whereis-show" disabled={!place} title={showTitle} aria-label={`${t('whereis.show')}: ${showTitle}`}
        onClick={() => {
          if (!place) return;
          useStore.getState().revealOnCanvas(place.pageId, place.nodeId, place.edgeId);
          if (port && !place.edgeId) useStore.getState().setStatusMessage(showTitle);
        }}>
        {t('whereis.show')}
      </button>
      <button type="button" className="cv-btn cv-btn-small" data-action="whereis-ssh" disabled={!place && !address} title={sshTitle} aria-label={`${t('whereis.ssh')}: ${sshTitle}`}
        onClick={() => {
          if (place) void openSsh(place.nodeId, place.data);
          else if (address) useStore.getState().requestTerminalConnect({ address, label: name });
        }}>
        {t('whereis.ssh')}
      </button>
    </span>
  );
}

/** What the panel shows: one search, or a view across the kept runs. */
type View = 'find' | 'history' | 'ports' | 'known';
const VIEWS: { id: View; label: 'whereis.viewFind' | 'whereis.viewHistory' | 'whereis.viewPorts' | 'whereis.viewKnown' }[] = [
  { id: 'find', label: 'whereis.viewFind' },
  { id: 'history', label: 'whereis.viewHistory' },
  { id: 'ports', label: 'whereis.viewPorts' },
  { id: 'known', label: 'whereis.viewKnown' },
];

/** The source chosen: a collection run is prefixed so it never collides with a crawl's id. */
const COLLECTED = 'collected:';

/** How long typing must pause before the run is asked. */
const ASK_AFTER_MS = 250;

export function WhereIsPanel() {
  // The project by its id: its details are a new object after every save.
  const projectId = useStore((s) => s.meta?.id);
  const runsEnded = useStore((s) => s.runsEnded);
  const [runs, setRuns] = useState<{ id: string; takenAt: number; seed: string; devices: number }[]>([]);
  const [collected, setCollected] = useState<CollectionRunSummary | null>(null);
  const [source, setSource] = useState('');
  const [result, setResult] = useState<CrawlResult | null>(null);
  const [query, setQuery] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [answer, setAnswer] = useState<QueryAnswer | null>(null);
  const [asking, setAsking] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const [view, setView] = useState<View>('find');
  // Only the newest question's answer is shown, however the replies arrive.
  const asked = useRef(0);
  // A question asked from the inspector's action row.
  const requested = useStore((s) => s.whereIsRequest);
  useEffect(() => {
    if (requested === null) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setQuery(requested);
    setView('find');
    useStore.getState().requestWhereIs(null);
  }, [requested]);

  // The runs there are to search: listed for the project, and again when
  // a run ends.
  useEffect(() => {
    if (!projectId) return;
    let live = true;
    void Promise.all([
      ipc.listCrawlRuns(projectId),
      // A project without collection runs, or a build that cannot list
      // them, searches its crawls as before.
      ipc.listCollectionRuns(projectId).catch(() => [] as CollectionRunSummary[]),
    ])
      .then(([crawls, collections]) => {
        if (!live) return;
        const run = askableRun(Array.isArray(collections) ? collections : []);
        setRuns(crawls);
        setCollected(run);
        setSource((was) => was || (run ? `${COLLECTED}${run.id}` : (crawls[0]?.id ?? '')));
      })
      .catch((e: unknown) => { if (live) setProblem(e instanceof Error ? e.message : String(e)); });
    return () => {
      live = false;
    };
  }, [projectId, runsEnded]);

  const onRun = collected !== null && source === `${COLLECTED}${collected.id}`;
  // The run that is asked, by its id: listing the runs again gives the
  // same run as another object, which is no reason to ask again.
  const collectedId = collected?.id;

  useEffect(() => {
    if (!source || source.startsWith(COLLECTED)) return;
    void ipc
      .crawlRunResult(source)
      .then(setResult)
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  }, [source]);

  useEffect(() => {
    const q = query.trim();
    const n = ++asked.current;
    if (!onRun || !projectId || !collectedId || q === '') {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
      setAnswer(null);
      setRefused(null);
      setAsking(false);
      return;
    }
    setAsking(true);
    const timer = window.setTimeout(() => {
      void ipc
        .queryRun(projectId, 'locate', { what: q }, collectedId)
        .then((a) => {
          if (n !== asked.current) return;
          setAnswer(a);
          setRefused(null);
        })
        .catch((e: unknown) => {
          if (n !== asked.current) return;
          setAnswer(null);
          setRefused(e instanceof Error ? e.message : String(e));
        })
        .finally(() => {
          if (n === asked.current) setAsking(false);
        });
    }, ASK_AFTER_MS);
    return () => window.clearTimeout(timer);
  }, [query, onRun, projectId, collectedId]);

  // Its own memo: a fresh [] each render would re-run every search below.
  const devices = useMemo(() => result?.devices ?? [], [result]);
  const hits = useMemo(() => (onRun ? [] : whereIs(query, devices)), [query, devices, onRun]);
  const learned = useMemo(
    () => devices.reduce((n, d) => n + d.attached.length, 0),
    [devices],
  );
  const nothingYet = runs.length === 0 && collected === null;
  const [saved, setSaved] = useState<string | null>(null);
  // The address a crawled device was reached at, for a session to one
  // that is not drawn.
  const addressOf = (hostname: string) => {
    const d = devices.find((x) => x.hostname === hostname);
    return d?.probeTarget || d?.address || d?.addresses?.[0]?.ip || null;
  };
  // The views across runs read collection runs; a project with crawls only has none.
  const shown: View = collected ? view : 'find';
  const askedMac = onRun ? macKey(query.trim()) : null;

  return (
    <div className="cv-whereis">
      {collected && projectId && (
        <div className="cv-seg cv-whereis-views" role="group" aria-label={t('whereis.views')} data-region="whereis-views">
          {VIEWS.map((v) => (
            <button key={v.id} type="button" data-view={v.id} className={shown === v.id ? 'is-on' : ''} aria-pressed={shown === v.id} onClick={() => setView(v.id)}>
              {t(v.label)}
            </button>
          ))}
        </div>
      )}
      {shown === 'history' && projectId && <EndpointHistoryView projectId={projectId} />}
      {shown === 'ports' && projectId && <UnusedPortsView projectId={projectId} />}
      {shown === 'known' && projectId && <KnownDevicesView projectId={projectId} />}
      {shown === 'find' && (
        <>
          <div className="cv-discover-form">
            <label className="cv-field cv-field-narrow">
              <span>{t('whereis.run')}</span>
              <select className="cv-input" value={source} onChange={(e) => setSource(e.target.value)}>
                {nothingYet && <option value="">{t('whereis.noRuns')}</option>}
                {collected && (
                  <option value={`${COLLECTED}${collected.id}`}>
                    {t('whereis.collectionRun', { run: collected.id, age: runAge(collected.startedMs) })}
                  </option>
                )}
                {runs.map((r) => (
                  <option key={r.id} value={r.id}>
                    {new Date(r.takenAt).toLocaleString()} — {t('whereis.runDevices', { count: r.devices })}
                  </option>
                ))}
              </select>
            </label>
            <label className="cv-field cv-field-wide">
              <span>{t('whereis.find')}</span>
              <input
                className="cv-input cv-mono"
                value={query}
                spellCheck={false}
                autoComplete="off"
                placeholder={t('whereis.placeholder')}
                onChange={(e) => { setQuery(e.target.value); setSaved(null); }}
              />
            </label>
          </div>

          {problem && <p className="cv-problem">{problem}</p>}

          {onRun && collected ? (
            <>
              <CollectedAnswer run={collected} query={query.trim()} answer={answer} asking={asking} refused={refused} saved={saved} onSaved={setSaved} />
              {askedMac && projectId && <MacHistory projectId={projectId} mac={askedMac} />}
            </>
          ) : (
            <>
              <p className="cv-muted">
                {runs.length === 0
                  ? t('whereis.needCrawl')
                  : t('whereis.source', { devices: devices.length, learned })}
              </p>

              {query.trim() !== '' && hits.length === 0 && (
                <p className="cv-muted">{t('whereis.nothing', { query: query.trim() })}</p>
              )}

              {hits.length > 0 && (
                <div className="cv-whereis-tools">
                  <button type="button" className="cv-btn cv-btn-small" data-action="whereis-csv"
                    onClick={() => saveCsv(query.trim(), whereIsCsv(hits), setSaved)}>
                    {t('whereis.saveCsv')}
                  </button>
                  {saved && <span className="cv-help" role="status">{saved}</span>}
                </div>
              )}
              {hits.length > 0 && (
                <table className="cv-table">
                  <thead>
                    <tr>
                      <th>{t('whereis.colWhat')}</th>
                      <th>{t('whereis.colAddress')}</th>
                      <th>{t('whereis.colMac')}</th>
                      <th>{t('whereis.colSeenBy')}</th>
                      <th>{t('whereis.colPort')}</th>
                      <th>{t('whereis.colVlan')}</th>
                      <th>{t('whereis.colMaker')}</th>
                      <th>{t('whereis.colActions')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {hits.map((h, i) => (
                      <tr key={`${h.seenBy}-${h.mac ?? h.address ?? i}-${i}`}>
                        <td>
                          {h.hostname ?? (h.isDevice ? h.seenBy : '—')}
                          {h.isDevice && <span className="cv-pill">{t('whereis.isDevice')}</span>}
                        </td>
                        <td className="cv-mono">{h.address ?? '—'}</td>
                        <td className="cv-mono">{h.mac ?? '—'}</td>
                        <td>{h.isDevice ? '—' : h.seenBy}</td>
                        <td className="cv-mono">
                          {h.port || '—'}
                          {/* A port with many addresses behind it leads to another
                              switch: saying which switch would be a guess. */}
                          {h.sharedPort && (
                            <span className="cv-pill" title={t('whereis.sharedTitle', { count: h.portPopulation })}>
                              {t('whereis.shared')}
                            </span>
                          )}
                        </td>
                        <td className="cv-mono">{h.vlan ?? '—'}</td>
                        <td>{h.vendor ?? '—'}</td>
                        <td>
                          <ResultActions name={h.seenBy} address={h.isDevice ? (h.address ?? addressOf(h.seenBy)) : addressOf(h.seenBy)}
                            port={h.isDevice ? null : h.port || null} />
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}

/** What a collection run said: each fact with the rows behind it, the
 *  likeliest port marked, and why a device held nothing to search. */
function CollectedAnswer({
  run,
  query,
  answer,
  asking,
  refused,
  saved,
  onSaved,
}: {
  run: CollectionRunSummary;
  query: string;
  answer: QueryAnswer | null;
  asking: boolean;
  refused: string | null;
  saved: string | null;
  onSaved: (line: string | null) => void;
}) {
  const time = formatTime(run.startedMs, 'local-24');
  const age = runAge(run.startedMs);
  const gapDevices = answer ? new Set(answer.coverage.map((g) => g.device)).size : 0;
  return (
    <>
      <p className="cv-muted cv-whereis-run">
        {t(run.source === 'import' ? 'whereis.importSource' : 'whereis.runSource', { run: run.id, age, time })}
      </p>
      {refused && <p className="cv-problem">{refused}</p>}
      {asking && answer === null && query !== '' && <p className="cv-muted">{t('whereis.asking')}</p>}
      {answer && answer.facts.length === 0 && (
        <p className="cv-muted">{t('whereis.runNothing', { run: answer.run, query })}</p>
      )}
      {answer && answer.facts.length > 0 && (
        <div className="cv-whereis-tools">
          <button type="button" className="cv-btn cv-btn-small" data-action="whereis-csv"
            onClick={() => saveCsv(query, locateCsv(answer, (c) => citeLabel(c)), onSaved)}>
            {t('whereis.saveCsv')}
          </button>
          {saved && <span className="cv-help" role="status">{saved}</span>}
        </div>
      )}
      {answer && answer.facts.length > 0 && (
        <table className="cv-table cv-whereis-facts">
          <thead>
            <tr>
              <th>{t('whereis.colDevice')}</th>
              <th>{t('whereis.colPort')}</th>
              <th>{t('whereis.colVlan')}</th>
              <th>{t('whereis.colSays')}</th>
              <th>{t('whereis.colEvidence')}</th>
              <th>{t('whereis.colActions')}</th>
            </tr>
          </thead>
          <tbody>
            {answer.facts.map((f, i) => (
              <tr key={`${f.device}-${f.cites[0]?.handle ?? i}-${i}`} className={f.likeliest ? 'is-likeliest' : undefined}>
                <td>
                  {f.device}
                  {f.likeliest && (
                    <span className="cv-pill" title={t('whereis.likeliestTitle')}>
                      {t('whereis.likeliest')}
                    </span>
                  )}
                </td>
                <td className="cv-mono">{f.fields.port ?? f.fields.interface ?? f.fields.localPort ?? '—'}</td>
                <td className="cv-mono">{f.fields.vlan ?? '—'}</td>
                <td>{f.says}</td>
                <td className="cv-whereis-cites">
                  {f.cites.map((c) => (
                    <span key={c.handle} className="cv-cite-chip" title={`${citeLabel(c)}\n${c.handle}`}>
                      {handleChip(c.handle)}
                    </span>
                  ))}
                  {f.cites[0] && <div className="cv-muted">{citeLabel(f.cites[0])}</div>}
                </td>
                <td>
                  <ResultActions name={f.device} address={null} port={f.fields.port ?? f.fields.interface ?? f.fields.localPort ?? null} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {answer?.more && <p className="cv-muted">{answer.more}</p>}
      {answer?.notes.map((n) => (
        <p key={n} className="cv-muted cv-whereis-note">
          {n}
        </p>
      ))}
      {answer && gapDevices > 0 && (
        <details className="cv-whereis-gaps">
          <summary>{t('whereis.gapsTitle', { count: gapDevices })}</summary>
          <ul>
            {answer.coverage.map((g) => (
              <li key={`${g.device}-${g.table}`}>
                {t('whereis.gap', { device: g.device, table: g.table, why: coverageLabel(g.coverage) })}
              </li>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}
