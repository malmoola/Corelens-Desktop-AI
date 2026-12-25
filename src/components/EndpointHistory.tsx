/**
 * Endpoint history over the project's kept collection runs, beside "Where
 * is this?": where one MAC was seen run after run, every MAC with what is
 * new, moved or gone since the run before, the access ports that learned
 * nothing in run after run, and the project's list of known devices that
 * every MAC is checked against.
 *
 * Every answer is read from runs already kept (`endpoint_history`,
 * `unused_ports`), a page at a time. Nothing is sent to a device, and
 * nothing here changes a port.
 */
import { timesNow } from './useTimes';
import { useEffect, useState } from 'react';

import { t } from '../i18n';
import type { MessageKey } from '../i18n';
import { ipc } from '../lib/ipc';
import type { EndpointFilter, EndpointPage, EndpointSighting, EndpointStatus, EndpointTrack, PortPage } from '../lib/ipc';
import { formatKnown, knownListText, parseKnownList, readKnownEndpoints, saveKnownEndpoints } from '../lib/knownEndpoints';

/** How many runs a history reads, as the page offers it. */
const RUN_CHOICES = [5, 10, 20, 30];
/** How many runs in a row a port must be unused in to be listed. */
const UNUSED_CHOICES = [2, 3, 5, 10];
const PAGE = 50;
/** How long typing must pause before the history is asked. */
const ASK_AFTER_MS = 250;

const STATUS_KEY: Record<EndpointStatus, MessageKey> = {
  new: 'endpoints.statusNew',
  moved: 'endpoints.statusMoved',
  gone: 'endpoints.statusGone',
  notRecollected: 'endpoints.statusNotRecollected',
  firstRead: 'endpoints.statusFirstRead',
  steady: 'endpoints.statusSteady',
};
const FILTERS: EndpointFilter[] = ['all', 'new', 'moved', 'gone', 'notRecollected', 'firstRead', 'steady', 'unknown'];
const FILTER_KEY: Record<EndpointFilter, MessageKey> = {
  all: 'endpoints.filterAll',
  new: 'endpoints.filterNew',
  moved: 'endpoints.filterMoved',
  gone: 'endpoints.filterGone',
  notRecollected: 'endpoints.filterNotRecollected',
  firstRead: 'endpoints.filterFirstRead',
  steady: 'endpoints.filterSteady',
  unknown: 'endpoints.filterUnknown',
};

// Read when it is drawn: the Times setting is the application's, changed
// only on the start screen, never while this is on the screen.
const when = (ms: number) => timesNow().when(ms, false);
const fail = (e: unknown) => (e instanceof Error ? e.message : String(e));

function StatusPill({ status }: { status: EndpointStatus }) {
  return <span className={`cv-endpoint-status is-${status}`}>{t(STATUS_KEY[status])}</span>;
}

/** Where a sighting was, as one line: the device and port, and how it was seen. */
function place(s: EndpointSighting): string {
  return `${s.device}${s.port ? ` ${s.port}` : ''}`;
}

function seenWord(s: EndpointSighting): string {
  if (s.seen === 'recorded') return t(s.wireless ? 'endpoints.seenWireless' : 'endpoints.seenRecorded');
  return t(s.seen === 'edge' ? 'endpoints.seenEdge' : 'endpoints.seenOnward');
}

/** The access ports a MAC was placed on, newest run first, each change once. */
function trail(track: EndpointTrack): string {
  const out: string[] = [];
  for (const s of track.sightings) {
    if (s.seen !== 'edge') continue;
    const p = place(s);
    if (out[out.length - 1] !== p) out.push(p);
  }
  return out.join(' ← ');
}

function Pager({ offset, shown, total, onMove }: { offset: number; shown: number; total: number; onMove: (offset: number) => void }) {
  if (total <= shown && offset === 0) return null;
  return (
    <div className="cv-whereis-pager" data-region="whereis-pager">
      <span className="cv-muted">{t('endpoints.showing', { from: total === 0 ? 0 : offset + 1, to: offset + shown, total })}</span>
      <button type="button" className="cv-btn cv-btn-small" disabled={offset === 0} onClick={() => onMove(Math.max(0, offset - PAGE))}>
        {t('endpoints.previous')}
      </button>
      <button type="button" className="cv-btn cv-btn-small" disabled={offset + shown >= total} onClick={() => onMove(offset + PAGE)}>
        {t('endpoints.next')}
      </button>
    </div>
  );
}

function RunsChoice({ runs, onChange }: { runs: number; onChange: (n: number) => void }) {
  return (
    <label className="cv-field cv-field-narrow">
      <span>{t('endpoints.runs')}</span>
      <select className="cv-input" value={runs} data-field="endpoint-runs" onChange={(e) => onChange(Number(e.target.value))}>
        {RUN_CHOICES.map((n) => (
          <option key={n} value={n}>{t('endpoints.runsChoice', { count: n })}</option>
        ))}
      </select>
    </label>
  );
}

/** That stopped runs were left out of what was read, where any was. */
function PassedOver({ count }: { count: number | undefined }) {
  return count ? <p className="cv-muted" data-region="whereis-passed-over">{t('endpoints.passedOver', { count })}</p> : null;
}

/**
 * Where one MAC was seen in each kept run, under the answer for the
 * newest. Shown when what was asked is a MAC.
 */
export function MacHistory({ projectId, mac }: { projectId: string; mac: string }) {
  const [page, setPage] = useState<EndpointPage | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    const timer = window.setTimeout(() => {
      void ipc
        .endpointHistory(projectId, { text: mac, runs: 10 })
        .then((p) => { if (live) { setPage(p); setProblem(null); } })
        .catch((e: unknown) => { if (live) { setPage(null); setProblem(fail(e)); } });
    }, ASK_AFTER_MS);
    return () => { live = false; window.clearTimeout(timer); };
  }, [projectId, mac]);

  if (problem) return <p className="cv-problem">{problem}</p>;
  if (!page) return null;
  const track = page.endpoints[0];
  return (
    <section className="cv-whereis-history" data-region="whereis-mac-history">
      <h4>{t('endpoints.macHistoryTitle', { count: page.runs.length })}</h4>
      {!track ? (
        <p className="cv-muted">{t('endpoints.macHistoryNone', { count: page.runs.length })}</p>
      ) : (
        <>
          <p className="cv-muted">
            <StatusPill status={track.status} />{' '}
            {t('endpoints.seenIn', { seen: track.runsSeen, count: page.runs.length })}
            {page.knownList > 0 && (
              <span className={track.known ? 'cv-endpoint-known' : 'cv-endpoint-unknown'}>
                {track.known ? t('endpoints.onKnownList', { entry: formatKnown(track.known) }) : t('endpoints.notOnKnownList')}
              </span>
            )}
          </p>
          <table className="cv-table">
            <thead>
              <tr>
                <th>{t('endpoints.colRun')}</th>
                <th>{t('whereis.colDevice')}</th>
                <th>{t('whereis.colPort')}</th>
                <th>{t('whereis.colVlan')}</th>
                <th>{t('whereis.colAddress')}</th>
                <th>{t('endpoints.colHow')}</th>
              </tr>
            </thead>
            <tbody>
              {page.runs.map((r) => {
                const here = track.sightings.filter((s) => s.run === r.id);
                if (here.length === 0) {
                  return (
                    <tr key={r.id} className="is-absent">
                      <td>{when(r.startedMs)}</td>
                      <td colSpan={5} className="cv-muted">{t('endpoints.notSeenInRun')}</td>
                    </tr>
                  );
                }
                return here.map((s, i) => (
                  <tr key={`${r.id}-${i}`}>
                    <td>{i === 0 ? when(r.startedMs) : ''}</td>
                    <td>{s.device}</td>
                    <td className="cv-mono">{s.port || '—'}</td>
                    <td className="cv-mono">{s.vlan || '—'}</td>
                    <td className="cv-mono">{s.ip || '—'}</td>
                    <td>{seenWord(s)}</td>
                  </tr>
                ));
              })}
            </tbody>
          </table>
        </>
      )}
      <PassedOver count={page.passedOver} />
    </section>
  );
}

/** Every MAC the kept runs saw, filtered and a page at a time. */
export function EndpointHistoryView({ projectId }: { projectId: string }) {
  const [runs, setRuns] = useState(10);
  const [filter, setFilter] = useState<EndpointFilter>('all');
  const [text, setText] = useState('');
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<EndpointPage | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const timer = window.setTimeout(() => {
      void ipc
        .endpointHistory(projectId, { runs, filter, text: text.trim(), offset, limit: PAGE })
        .then((p) => { if (live) { setPage(p); setProblem(null); } })
        .catch((e: unknown) => { if (live) setProblem(fail(e)); });
    }, ASK_AFTER_MS);
    return () => { live = false; window.clearTimeout(timer); };
  }, [projectId, runs, filter, text, offset]);

  const count = (f: EndpointFilter) => page?.counts[f] ?? 0;
  return (
    <div data-region="whereis-endpoints">
      <div className="cv-discover-form">
        <RunsChoice runs={runs} onChange={(n) => { setRuns(n); setOffset(0); }} />
        <label className="cv-field cv-field-narrow">
          <span>{t('endpoints.show')}</span>
          <select className="cv-input" value={filter} data-field="endpoint-filter" onChange={(e) => { setFilter(e.target.value as EndpointFilter); setOffset(0); }}>
            {FILTERS.map((f) => (
              <option key={f} value={f} disabled={f === 'unknown' && page !== null && page.knownList === 0}>
                {t('endpoints.filterCount', { what: t(FILTER_KEY[f]), count: count(f) })}
              </option>
            ))}
          </select>
        </label>
        <label className="cv-field cv-field-wide">
          <span>{t('endpoints.narrow')}</span>
          <input className="cv-input cv-mono" value={text} spellCheck={false} autoComplete="off" data-field="endpoint-text"
            placeholder={t('endpoints.narrowPlaceholder')} onChange={(e) => { setText(e.target.value); setOffset(0); }} />
        </label>
      </div>
      {problem && <p className="cv-problem">{problem}</p>}
      {page && (
        <p className="cv-muted">
          {page.runs.length === 0
            ? t('endpoints.noRuns')
            : t('endpoints.readRuns', { count: page.runs.length, from: when(page.runs[page.runs.length - 1]!.startedMs), to: when(page.runs[0]!.startedMs) })}
          {page.runs.length === 1 && ` ${t('endpoints.oneRun')}`}
          {page.knownList === 0 && ` ${t('endpoints.noKnownList')}`}
        </p>
      )}
      <PassedOver count={page?.passedOver} />
      {page && page.endpoints.length === 0 && page.runs.length > 0 && <p className="cv-muted">{t('endpoints.nothing')}</p>}
      {page && page.endpoints.length > 0 && (
        <table className="cv-table cv-endpoint-table">
          <thead>
            <tr>
              <th>{t('whereis.colMac')}</th>
              <th>{t('endpoints.colStatus')}</th>
              <th>{t('endpoints.colLastSeen')}</th>
              <th>{t('whereis.colVlan')}</th>
              <th>{t('whereis.colAddress')}</th>
              <th>{t('endpoints.colRuns')}</th>
              <th>{t('endpoints.colHistory')}</th>
            </tr>
          </thead>
          <tbody>
            {page.endpoints.map((e) => {
              const last = e.sightings[0];
              return (
                <tr key={e.key} data-mac={e.key}>
                  <td className="cv-mono">
                    {e.mac}
                    {e.randomized && <>{' '}<span className="cv-pill" title={t('endpoints.randomizedTitle')}>{t('endpoints.randomized')}</span></>}
                    {page.knownList > 0 && !e.known && <span className="cv-endpoint-unknown">{t('endpoints.notOnKnownList')}</span>}
                  </td>
                  <td><StatusPill status={e.status} /></td>
                  <td>
                    {last ? place(last) : '—'}
                    <div className="cv-muted">{when(e.lastSeenMs)}</div>
                  </td>
                  <td className="cv-mono">{last?.vlan || '—'}</td>
                  <td className="cv-mono">{e.ips.join(', ') || '—'}</td>
                  <td>{t('endpoints.runsOf', { seen: e.runsSeen, count: page.runs.length })}</td>
                  <td className="cv-mono">{trail(e) || (last ? seenWord(last) : '—')}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      {page && <Pager offset={page.offset} shown={page.endpoints.length} total={page.total} onMove={setOffset} />}
    </div>
  );
}

/** Access ports unused in run after run. */
export function UnusedPortsView({ projectId }: { projectId: string }) {
  const [runs, setRuns] = useState(10);
  const [atLeast, setAtLeast] = useState(3);
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<PortPage | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    void ipc
      .unusedPorts(projectId, { runs, atLeast, offset, limit: PAGE })
      .then((p) => { if (live) { setPage(p); setProblem(null); } })
      .catch((e: unknown) => { if (live) setProblem(fail(e)); });
    return () => { live = false; };
  }, [projectId, runs, atLeast, offset]);

  return (
    <div data-region="whereis-unused-ports">
      <div className="cv-discover-form">
        <RunsChoice runs={runs} onChange={(n) => { setRuns(n); setOffset(0); }} />
        <label className="cv-field cv-field-narrow">
          <span>{t('endpoints.unusedIn')}</span>
          <select className="cv-input" value={atLeast} data-field="unused-at-least" onChange={(e) => { setAtLeast(Number(e.target.value)); setOffset(0); }}>
            {UNUSED_CHOICES.map((n) => (
              <option key={n} value={n}>{t('endpoints.unusedChoice', { count: n })}</option>
            ))}
          </select>
        </label>
      </div>
      <p className="cv-help">{t('endpoints.unusedHelp')}</p>
      {problem && <p className="cv-problem">{problem}</p>}
      {page && page.runs.length < page.atLeast && (
        <p className="cv-muted">{t('endpoints.tooFewRuns', { count: page.runs.length, wanted: t('plural.run', { count: page.atLeast }) })}</p>
      )}
      {page && page.runs.length >= page.atLeast && (
        <p className="cv-muted">{t('endpoints.unusedSummary', { count: page.total, read: page.portsRead, runs: page.atLeast })}</p>
      )}
      <PassedOver count={page?.passedOver} />
      {page && page.ports.length > 0 && (
        <table className="cv-table cv-unused-table">
          <thead>
            <tr>
              <th>{t('whereis.colDevice')}</th>
              <th>{t('endpoints.colPort')}</th>
              <th>{t('endpoints.colState')}</th>
              <th>{t('endpoints.colDescription')}</th>
              <th>{t('endpoints.colUnused')}</th>
              <th>{t('endpoints.colLastUsed')}</th>
            </tr>
          </thead>
          <tbody>
            {page.ports.map((p) => (
              <tr key={`${p.device}-${p.port}`}>
                <td>{p.device}</td>
                <td className="cv-mono">{p.port}</td>
                <td>{p.status || '—'}</td>
                <td>{p.description || '—'}</td>
                <td>
                  {t('endpoints.unusedRuns', { count: p.unusedRuns })}
                  {p.unusedSinceMs !== null && <div className="cv-muted">{t('endpoints.since', { when: when(p.unusedSinceMs) })}</div>}
                </td>
                <td>{p.lastUsedMs !== null ? when(p.lastUsedMs) : t('endpoints.notUsedInRuns')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {page && <Pager offset={page.offset} shown={page.ports.length} total={page.total} onMove={setOffset} />}
    </div>
  );
}

/** The project's list of known devices, one MAC or maker prefix a line. */
export function KnownDevicesView({ projectId }: { projectId: string }) {
  const [text, setText] = useState('');
  const [kept, setKept] = useState<number | null>(null);
  const [bad, setBad] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    void ipc
      .getSettings()
      .then((s) => {
        if (!live) return;
        const entries = readKnownEndpoints(s.knownEndpoints);
        setText(knownListText(entries));
        setKept(entries.length);
      })
      .catch((e: unknown) => { if (live) setProblem(fail(e)); });
    return () => { live = false; };
  }, [projectId]);

  const save = () => {
    const parsed = parseKnownList(text);
    setBad(parsed.bad);
    void saveKnownEndpoints(parsed.entries)
      .then(() => {
        setKept(parsed.entries.length);
        setProblem(null);
        // What was kept, written the one way: what the box shows is what is kept.
        if (parsed.bad.length === 0) setText(knownListText(parsed.entries));
      })
      .catch((e: unknown) => setProblem(fail(e)));
  };

  return (
    <div data-region="whereis-known">
      <p className="cv-help">{t('endpoints.knownHelp')}</p>
      <label className="cv-field">
        <span>{t('endpoints.knownList')}</span>
        <textarea className="cv-input cv-mono" rows={10} value={text} spellCheck={false} data-field="known-list"
          placeholder={t('endpoints.knownPlaceholder')} onChange={(e) => setText(e.target.value)} />
      </label>
      <div className="cv-discover-form">
        <button type="button" className="cv-btn cv-btn-small" onClick={save}>{t('endpoints.knownSave')}</button>
        {kept !== null && <span className="cv-muted" data-region="whereis-known-kept">{t('endpoints.knownKept', { count: kept })}</span>}
      </div>
      {bad.length > 0 && (
        <div className="cv-problem" data-region="whereis-known-bad">
          {t('endpoints.knownBad', { count: bad.length })}
          <ul>{bad.map((b) => <li key={b} className="cv-mono">{b}</li>)}</ul>
        </div>
      )}
      {problem && <p className="cv-problem">{problem}</p>}
    </div>
  );
}
