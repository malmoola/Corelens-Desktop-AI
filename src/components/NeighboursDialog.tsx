/**
 * A device's LLDP and CDP neighbours, to tick and add to the diagram.
 *
 * Opened on one device. It lists what the newest finished collection run
 * holds for that device, and Read now asks the device itself over its
 * saved login: its catalog's neighbour commands and nothing else, and no
 * neighbour is contacted. Each row is one cable, with where the project
 * already has the device at its far end. The ticked rows are drawn round
 * the device by the functions a crawl's review uses, as one undo step.
 */
import { timesNow } from './useTimes';
import { useEffect, useMemo, useState } from 'react';
import { create } from 'zustand';

import { t } from '../i18n';
import { addressOf, neighbourRows, planNeighbours, withKnownBundles, type NeighbourRow } from '../lib/deviceNeighbours';
import { reasonFor } from '../lib/discoverRun';
import { ipc, isDesktop, type DeviceNeighbours } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { planSsh } from '../lib/sshLaunch';
import { useStore } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { DrawnDevice } from './ShowOnDiagram';

interface Ask {
  nodeId: string;
  pageId: string;
}

const useNeighbours = create<{ ask: Ask | null; close: () => void }>((set) => ({
  ask: null,
  close: () => set({ ask: null }),
}));

/** Opens the neighbours of a device on the page in front. */
export function openNeighbours(nodeId: string) {
  const doc = useStore.getState().doc;
  const page = doc.pages.find((p) => p.id === doc.activePageId) ?? doc.pages[0];
  if (!page?.nodes.some((n) => n.id === nodeId && n.type === 'device')) return;
  useNeighbours.setState({ ask: { nodeId, pageId: page.id } });
}

export function NeighboursDialog() {
  const ask = useNeighbours((s) => s.ask);
  if (!ask) return null;
  return <Flow key={`${ask.pageId}:${ask.nodeId}`} ask={ask} />;
}

// Read when it is drawn: the Times setting is the application's, changed
// only on the start screen, never while this is on the screen.
const when = (ms: number | null) => (ms ? timesNow().when(ms, false) : '');

function placeText(r: NeighbourRow): string {
  // The name it is drawn under, where that is not the name it gave.
  const as = r.drawnAs && r.drawnAs.trim().toLowerCase() !== r.name.trim().toLowerCase() ? r.drawnAs : '';
  if (r.place === 'thisPage') {
    if (r.linked) return as ? t('neighbours.place.linkedAs', { name: as }) : t('neighbours.place.linked');
    return as ? t('neighbours.place.thisPageAs', { name: as }) : t('neighbours.place.thisPage');
  }
  if (r.place === 'otherPage') {
    return as ? t('neighbours.place.otherPageAs', { page: r.pageName ?? '', name: as }) : t('neighbours.place.otherPage', { page: r.pageName ?? '' });
  }
  return t('neighbours.place.nowhere');
}

function Flow({ ask }: { ask: Ask }) {
  const close = useNeighbours((s) => s.close);
  const doc = useStore((s) => s.doc);
  const meta = useStore((s) => s.meta);
  const viewOnly = useStore((s) => s.viewOnly);
  const node = doc.pages.find((p) => p.id === ask.pageId)?.nodes.find((n) => n.id === ask.nodeId && n.type === 'device');
  const data = node?.data as DeviceNodeData | undefined;
  const name = String(data?.label ?? '');

  const [reading, setReading] = useState<DeviceNeighbours | null>(null);
  const [busy, setBusy] = useState<'stored' | 'live' | null>(isDesktop ? 'stored' : null);
  const [problem, setProblem] = useState<string | null>(isDesktop ? null : t('neighbours.desktopOnly'));
  const [note, setNote] = useState<string | null>(null);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      close();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [close]);

  // What the newest run holds, once, when the dialog opens.
  useEffect(() => {
    if (!isDesktop || !meta || !data) return;
    let live = true;
    ipc.deviceNeighbours(meta.id, addressOf(data), name)
      .then((r) => { if (live) setReading(r); })
      .catch((e: unknown) => { if (live) setProblem(e instanceof Error ? e.message : String(e)); })
      .finally(() => { if (live) setBusy(null); });
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const rows = useMemo(
    () => (reading ? neighbourRows(doc, ask.pageId, ask.nodeId, reading) : []),
    [doc, ask.pageId, ask.nodeId, reading],
  );
  const open = rows.filter((r) => !r.linked);
  const chosen = open.filter((r) => ticked.has(r.key));

  // The login a session to it would use: its own, or the project's.
  const login = data ? planSsh(data, doc.credentialDefaults?.ssh) : ({ ok: false, reason: 'noAddress' } as const);
  const noLogin = login.ok ? null : t(login.reason === 'noAddress' ? 'ssh.noAddress' : 'ssh.noCredential');

  const readNow = async () => {
    if (!meta || !data || !login.ok) return;
    setNote(null);
    if (viewOnly) {
      useStore.getState().refuseViewOnly();
      setProblem(t('licence.viewOnly.refused'));
      return;
    }
    setBusy('live');
    setProblem(null);
    try {
      const r = await ipc.deviceNeighboursLive({ projectId: meta.id, address: login.address.trim().split('/')[0]!.trim(), credentialId: login.credentialId, ...(login.port ? { port: login.port } : {}) });
      if (r.state === 'failed') {
        // What was listed before stays: a refused login is no reading.
        setProblem(t('neighbours.failed', { name, why: reasonFor(r.failure ?? '') }));
      } else {
        // Its bundles are the newest run's: the device was sent its neighbour commands alone.
        setReading(withKnownBundles(r, reading));
        setTicked(new Set());
      }
    } catch (e) {
      setProblem(t('neighbours.failed', { name, why: (e instanceof Error ? e.message : String(e)).replace(/\.$/, '') }));
    } finally {
      setBusy(null);
    }
  };

  const add = () => {
    if (!meta || !reading) return;
    setProblem(null);
    setNote(null);
    const store = useStore.getState();
    if (store.refuseViewOnly()) {
      setProblem(t('licence.viewOnly.refused'));
      return;
    }
    const plan = planNeighbours({ doc: store.doc, pageId: ask.pageId, nodeId: ask.nodeId, reading, ticked, projectId: meta.id });
    if (plan.changes.length === 0) {
      setNote(t('neighbours.nothingToAdd'));
      return;
    }
    // To the page this was opened on, which something else may have taken
    // from the front since (an assistant's edit is carried out whatever is
    // open). That page is brought in front first, so the undo step goes
    // back to it; and what is said is what was written, not what was planned.
    if (store.doc.activePageId !== ask.pageId) store.setActivePage(ask.pageId);
    const written = store.applyCrawlChanges(plan.changes, t('neighbours.undo'), ask.pageId);
    const said = t('neighbours.added', {
      devices: t('neighbours.devices', { count: written.added.length }),
      links: t('neighbours.links', { count: written.links }),
      name,
    });
    setNote(said);
    store.setStatusMessage(said);
    setTicked(new Set());
  };

  const toggle = (key: string) => {
    const next = new Set(ticked);
    if (!next.delete(key)) next.add(key);
    setTicked(next);
  };
  const all = open.length > 0 && chosen.length === open.length;

  const source = !reading
    ? null
    : reading.state === 'run'
      ? t('neighbours.fromRun', { when: when(reading.readMs) })
      : reading.state === 'live'
        ? t('neighbours.fromLive', { when: when(reading.readMs), commands: reading.commands.map((c) => c.command).join(', ') })
        : reading.state === 'noRun'
          ? t('neighbours.noRun')
          : reading.state === 'notInRun'
            ? t('neighbours.notInRun')
            : null;
  const listed = reading?.state === 'run' || reading?.state === 'live';

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-neighbours" role="dialog" aria-modal="true"
        aria-label={t('neighbours.title', { name })} data-region="neighbours">
        <h2>{t('neighbours.title', { name })}</h2>
        {!data && <p className="cv-help cv-update-problem" role="alert">{t('neighbours.gone')}</p>}
        <div className="cv-neighbours-source">
          <p className="cv-help" data-field="neighbours-source" role="status">
            {busy === 'stored' ? t('neighbours.loading') : busy === 'live' ? t('neighbours.reading', { name }) : source}
          </p>
          {isDesktop && data && (
            <button type="button" className="cv-btn cv-btn-small" data-action="neighbours-read-now" title={t('neighbours.readNowHint')}
              disabled={busy !== null || !login.ok} onClick={() => void readNow()}>
              {t('neighbours.readNow')}
            </button>
          )}
        </div>
        {isDesktop && data && noLogin && <p className="cv-help" data-field="neighbours-no-login">{noLogin}</p>}
        {problem && <p className="cv-help cv-update-problem" role="alert" data-field="neighbours-problem">{problem}</p>}
        {listed && rows.length === 0 && busy === null && <p className="cv-help" data-field="neighbours-none">{t('neighbours.none')}</p>}
        {rows.length > 0 && (
          <div className="cv-neighbours-rows">
            <table className="cv-table cv-neighbours-table">
              <thead>
                <tr>
                  <th className="cv-neighbours-pick">
                    <input type="checkbox" data-action="neighbours-pick-all" aria-label={t('neighbours.pickAll')} title={t('neighbours.pickAll')}
                      checked={all} disabled={open.length === 0}
                      onChange={() => setTicked(all ? new Set() : new Set(open.map((r) => r.key)))} />
                  </th>
                  <th>{t('neighbours.col.localPort')}</th>
                  <th>{t('neighbours.col.name')}</th>
                  <th>{t('neighbours.col.remotePort')}</th>
                  <th>{t('neighbours.col.address')}</th>
                  <th>{t('neighbours.col.platform')}</th>
                  <th>{t('neighbours.col.heardBy')}</th>
                  <th>{t('neighbours.col.place')}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((r) => (
                  <tr key={r.key} data-neighbour={r.key} data-place={r.linked ? 'linked' : r.place}>
                    <td className="cv-neighbours-pick">
                      <input type="checkbox" aria-label={t('neighbours.pick', { name: r.name, port: r.localPort })}
                        checked={!r.linked && ticked.has(r.key)} disabled={r.linked} onChange={() => toggle(r.key)} />
                    </td>
                    <td className="cv-mono">{r.localPort}</td>
                    <td>{r.name}</td>
                    <td className="cv-mono">{r.remotePort}</td>
                    <td className="cv-mono">{r.address}</td>
                    <td>{r.platform}</td>
                    <td>{r.protocol === 'cdp' ? 'CDP' : 'LLDP'}</td>
                    <td data-field="neighbour-place">
                      {/* Where it is drawn, as the way there: the dialog closes as the view moves. */}
                      <DrawnDevice nodeId={r.nodeId} name={r.drawnAs || r.name} onGo={close}>{placeText(r)}</DrawnDevice>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {note && <p className="cv-help" role="status" data-field="neighbours-note">{note}</p>}
        <div className="cv-modal-actions">
          {rows.length > 0 && <span className="cv-help cv-neighbours-count" data-field="neighbours-ticked">{t('neighbours.ticked', { count: chosen.length })}</span>}
          <button type="button" className="cv-btn" data-action="neighbours-close" onClick={close}>
            {t('neighbours.close')}
          </button>
          <button type="button" className="cv-btn cv-btn-primary" data-action="neighbours-add" title={t('neighbours.addHint')}
            disabled={chosen.length === 0 || busy !== null || !data} onClick={add}>
            {t('neighbours.add')}
          </button>
        </div>
      </div>
    </div>
  );
}
