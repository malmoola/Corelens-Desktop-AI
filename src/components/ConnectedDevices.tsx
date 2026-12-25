/**
 * Connected devices: everything plugged into the switches of the project's
 * newest collection run, one row each, with its name, what it most likely
 * is and why, its port, and whether it is new, moved or gone. Narrowed by
 * switch, VLAN, kind and words; exported as a workbook with a sheet per
 * VLAN, the port map and each port's readiness for 802.1X or MAB.
 *
 * The list is read from the run; the only thing asked of the network is a
 * name, by reverse DNS unless that is turned off here and over NetBIOS or
 * mDNS only where it is turned on. The engineer's word about a device is
 * kept with the project and wins over the profile.
 */
import { useEffect, useMemo, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { saveExport, slug } from '../lib/exports';
import { ipc, isDesktop } from '../lib/ipc';
import type { ConnectedDevice, ConnectedKind, ConnectedPage, ConnectedScope, DeviceNote } from '../lib/ipc';
import { formatTime } from '../lib/timeFormat';
import { useStore } from '../state/store';
import { ShowOnDiagram, type DrawnPlace } from './ShowOnDiagram';
import { findOnDiagram } from '../lib/onDiagram';

const XLSX = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet';
const KINDS: ConnectedKind[] = [
  'workstation', 'ip_phone', 'access_point', 'printer', 'camera', 'mobile', 'server', 'iot',
  'building_control', 'audio_visual', 'ups', 'network_device', 'powered_device', 'unknown',
];

const kindLabel = (k: string) => t(`connected.kind.${k}` as MessageKey);

function authText(d: ConnectedDevice): string {
  if (!d.auth || (!d.auth.method && !d.auth.status)) return '';
  return [d.auth.method, d.auth.status].filter(Boolean).join(' ');
}

export function ConnectedDevices({ projectId }: { projectId: string }) {
  const meta = useStore((s) => s.meta);
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [switchName, setSwitchName] = useState('');
  const [vlan, setVlan] = useState('');
  const [kind, setKind] = useState('');
  const [text, setText] = useState('');
  const [typed, setTyped] = useState('');
  const [needsReview, setNeedsReview] = useState(false);
  const [includeGone, setIncludeGone] = useState(false);
  const [page, setPage] = useState<ConnectedPage | null>(null);
  const [problem, setProblem] = useState<string | null>(isDesktop ? null : t('connected.desktopOnly'));
  const [busy, setBusy] = useState(false);
  const [picked, setPicked] = useState<string | null>(null);
  const [usernames, setUsernames] = useState(false);
  const [dnsNames, setDnsNames] = useState(true);
  const [localNames, setLocalNames] = useState(false);
  const [again, setAgain] = useState(0);

  // The words are read a moment after the typing stops.
  useEffect(() => {
    const id = window.setTimeout(() => setText(typed), 300);
    return () => window.clearTimeout(id);
  }, [typed]);

  useEffect(() => {
    if (!isDesktop) return;
    void ipc.getSettings().then((s) => {
      setDnsNames(s.connectedDnsNames !== '0');
      setLocalNames(s.connectedLocalNames === '1');
    }).catch(() => {});
  }, []);

  const scope: ConnectedScope = useMemo(() => ({
    switches: switchName ? [switchName] : [],
    vlans: vlan ? [vlan] : [],
    kinds: kind ? [kind] : [],
    text: text.trim(),
    needsReview,
    includeGone,
  }), [switchName, vlan, kind, text, needsReview, includeGone]);

  useEffect(() => {
    if (!isDesktop) return;
    let live = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; marking busy first is intended
    setBusy(true);
    ipc.connectedDevices(projectId, scope, 0, 5000)
      .then((p) => { if (live) { setPage(p); setProblem(null); } })
      .catch((e: unknown) => { if (live) setProblem(e instanceof Error ? e.message : String(e)); })
      .finally(() => { if (live) setBusy(false); });
    return () => { live = false; };
  }, [projectId, scope, again]);

  const lookups = async (key: 'connectedDnsNames' | 'connectedLocalNames', on: boolean) => {
    if (key === 'connectedDnsNames') setDnsNames(on);
    else setLocalNames(on);
    // DNS is on unless turned off; NetBIOS/mDNS is off unless turned on.
    await ipc.setSetting(key, key === 'connectedDnsNames' ? (on ? null : '0') : (on ? '1' : null)).catch(() => {});
    setAgain((n) => n + 1);
  };

  const exportBook = () => {
    setProblem(null);
    void ipc.connectedDevicesWorkbook(projectId, scope, usernames)
      .then((bytes) => saveExport(`${slug(meta?.name ?? 'project')}-connected-devices.xlsx`, bytes, XLSX, exportFolder))
      .then((path) => { if (path) useStore.getState().setStatusMessage(t('connected.exported', { path }), path); })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  const chosen = page?.devices.find((d) => d.mac === picked) ?? null;

  // Where each switch the rows name is drawn, found once a switch and not
  // once a row: a row leads to its switch, and to the link on its port.
  const pages = useStore((s) => s.doc.pages);
  const activePageId = useStore((s) => s.doc.activePageId);
  const drawn = useMemo(() => {
    const out = new Map<string, DrawnPlace | null>();
    for (const d of page?.devices ?? []) {
      if (out.has(d.switch)) continue;
      const at = findOnDiagram(pages, activePageId, { name: d.switch, address: d.switchAddress });
      out.set(d.switch, at ? { pageId: at.pageId, nodeId: at.nodeId } : null);
    }
    return out;
  }, [page, pages, activePageId]);

  return (
    <div className="cv-connected" data-region="connected-devices">
      <p className="cv-help">{t('connected.help')}</p>
      <div className="cv-discover-actions cv-inventory-bar">
        <select className="cv-input" aria-label={t('connected.switch')} value={switchName} onChange={(e) => setSwitchName(e.target.value)} data-field="connected-switch">
          <option value="">{t('connected.allSwitches')}</option>
          {(page?.switches ?? []).map((s) => <option key={s} value={s}>{s}</option>)}
        </select>
        <select className="cv-input" aria-label={t('connected.vlan')} value={vlan} onChange={(e) => setVlan(e.target.value)} data-field="connected-vlan">
          <option value="">{t('connected.allVlans')}</option>
          {(page?.vlans ?? []).map((v) => <option key={v} value={v}>{t('connected.vlanN', { vlan: v })}</option>)}
        </select>
        <select className="cv-input" aria-label={t('connected.kindFilter')} value={kind} onChange={(e) => setKind(e.target.value)} data-field="connected-kind">
          <option value="">{t('connected.allKinds')}</option>
          {(page?.kinds ?? []).map(([id, , n]) => <option key={id} value={id}>{`${kindLabel(id)} (${n})`}</option>)}
        </select>
        <input
          className="cv-input cv-inventory-filter"
          type="search"
          value={typed}
          autoComplete="off"
          spellCheck={false}
          aria-label={t('connected.filter')}
          placeholder={t('connected.filter')}
          onChange={(e) => setTyped(e.target.value)}
        />
        <label className="cv-check"><input type="checkbox" checked={needsReview} onChange={(e) => setNeedsReview(e.target.checked)} data-field="connected-review" /> {t('connected.needsReview')}</label>
        <label className="cv-check"><input type="checkbox" checked={includeGone} onChange={(e) => setIncludeGone(e.target.checked)} /> {t('connected.includeGone')}</label>
      </div>
      <div className="cv-discover-actions cv-inventory-bar">
        <label className="cv-check" title={t('connected.dnsTitle')}><input type="checkbox" checked={dnsNames} onChange={(e) => void lookups('connectedDnsNames', e.target.checked)} data-field="connected-dns" /> {t('connected.dns')}</label>
        <label className="cv-check" title={t('connected.localTitle')}><input type="checkbox" checked={localNames} onChange={(e) => void lookups('connectedLocalNames', e.target.checked)} data-field="connected-local" /> {t('connected.local')}</label>
        <span className="cv-spacer" />
        <label className="cv-check" title={t('connected.usernamesTitle')}><input type="checkbox" checked={usernames} onChange={(e) => setUsernames(e.target.checked)} data-field="connected-usernames" /> {t('connected.usernames')}</label>
        <button type="button" className="cv-btn cv-btn-small" disabled={!page || page.total === 0} title={t('connected.exportTitle')} onClick={exportBook} data-action="connected-export">{t('connected.export')}</button>
        <button type="button" className="cv-btn cv-btn-small" disabled={busy} onClick={() => setAgain((n) => n + 1)}>{t('connected.refresh')}</button>
      </div>
      {problem && <p className="cv-discover-problem" data-region="connected-problem">{problem}</p>}
      {page && (
        <p className="cv-help" data-region="connected-count">
          {t('connected.shown', { shown: page.shown, count: page.total })}{' '}
          {t('connected.fromRun', { when: formatTime(page.runFinishedMs ?? page.runStartedMs, timeFormat, false) })}{' '}
          {t('connected.ports', { count: page.ports, free: page.freePorts })}
          {page.unplaced > 0 && <> {t('connected.unplaced', { count: page.unplaced })}</>}
          {!page.history && <> {t('connected.noHistory')}</>}
        </p>
      )}
      {page && page.devices.length > 0 && (
        <div className="cv-table-scroll">
          <table className="cv-table cv-compare-table cv-inventory-table" data-region="connected-table">
            <thead>
              <tr>
                {(['name', 'ip', 'mac', 'maker', 'kind', 'switch', 'port', 'vlan', 'poe', 'access', 'change'] as const).map((c) => (
                  <th key={c}>{t(`connected.col.${c}` as MessageKey)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {page.devices.map((d) => (
                <tr
                  key={`${d.mac}-${d.switch}-${d.port}`}
                  data-mac={d.mac}
                  data-kind={d.profile.kind}
                  data-status={d.status}
                  className={picked === d.mac ? 'is-selected' : undefined}
                  tabIndex={0}
                  onClick={() => setPicked(picked === d.mac ? null : d.mac)}
                  onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); setPicked(picked === d.mac ? null : d.mac); } }}
                >
                  <td title={d.nameSource ? t('connected.nameFrom', { source: d.nameSource }) : undefined}>{d.name || <span className="cv-help">{t('connected.noName')}</span>}</td>
                  <td className="cv-mono">{d.ip ?? ''}</td>
                  <td className="cv-mono">{d.mac}{d.randomized && <span className="cv-inventory-drift" title={t('connected.privateTitle')}>{t('connected.private')}</span>}</td>
                  <td>{d.vendor ?? ''}</td>
                  <td data-confidence={d.profile.confidence}>{kindLabel(d.profile.kind)} <span className="cv-help">{t(`connected.conf.${d.profile.confidence}` as MessageKey)}</span></td>
                  <td><ShowOnDiagram place={drawn.get(d.switch)} name={d.switch} port={d.port} /></td>
                  <td className="cv-mono">{d.port || <span className="cv-help">{t('connected.portUnknown')}</span>}</td>
                  <td className="cv-mono">{d.vlan ?? ''}</td>
                  <td className="cv-mono">{d.power?.watts ? `${d.power.watts} W` : ''}</td>
                  <td>{authText(d)}</td>
                  <td>{d.status === 'same' || d.status === 'unknown' ? '' : t(`connected.status.${d.status}` as MessageKey)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {page && page.total === 0 && !problem && <p className="cv-help" data-region="connected-empty">{t('connected.none')}</p>}
      {chosen && (
        <DeviceDetails
          key={chosen.mac}
          projectId={projectId}
          device={chosen}
          timeFormat={timeFormat}
          onSaved={() => setAgain((n) => n + 1)}
        />
      )}
    </div>
  );
}

function DeviceDetails({ projectId, device, timeFormat, onSaved }: {
  projectId: string;
  device: ConnectedDevice;
  timeFormat: Parameters<typeof formatTime>[1];
  onSaved: () => void;
}) {
  const [note, setNote] = useState<DeviceNote>({
    kind: device.confirmedKind ?? '',
    owner: device.owner,
    location: device.location,
    notes: device.notes,
  });
  const [problem, setProblem] = useState<string | null>(null);
  const save = (n: DeviceNote) => {
    setProblem(null);
    void ipc.connectedDeviceNoteSet(projectId, device.mac, n)
      .then(onSaved)
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  const p = device.profile;
  const cfg = device.portConfig;
  return (
    <section className="cv-connected-details" aria-label={t('connected.details')} data-region="connected-details">
      <h3 className="cv-inventory-head">{device.name || device.mac}</h3>
      <dl className="cv-connected-facts">
        <dt>{t('connected.col.kind')}</dt>
        <dd>{kindLabel(p.kind)} ({t(`connected.conf.${p.confidence}` as MessageKey)}){p.os ? `, ${p.os}` : ''}</dd>
        <dt>{t('connected.evidence')}</dt>
        <dd>
          {p.evidence.length === 0 ? <span className="cv-help">{t('connected.noEvidence')}</span> : (
            <ul>{p.evidence.map((e, i) => <li key={i}>{e.reason}</li>)}</ul>
          )}
        </dd>
        {p.notes.length > 0 && (<><dt>{t('connected.profileNotes')}</dt><dd><ul>{p.notes.map((n, i) => <li key={i}>{n}</li>)}</ul></dd></>)}
        <dt>{t('connected.suggested')}</dt>
        <dd>{p.suggestedAuth}</dd>
        <dt>{t('connected.col.port')}</dt>
        <dd>
          {device.switch} {device.port}
          {cfg && [cfg.description, cfg.mode, cfg.voiceVlan ? t('connected.voiceVlan', { vlan: cfg.voiceVlan }) : '', cfg.dot1x ? '802.1X' : '', cfg.mab ? 'MAB' : '']
            .filter(Boolean).map((s) => `, ${s}`).join('')}
        </dd>
        {device.otherIps.length > 0 && (<><dt>{t('connected.otherIps')}</dt><dd className="cv-mono">{device.otherIps.join(', ')}</dd></>)}
        {device.firstSeen !== null && (<><dt>{t('connected.seen')}</dt><dd>{formatTime(device.firstSeen, timeFormat, false)} - {formatTime(device.lastSeen ?? device.firstSeen, timeFormat, false)}</dd></>)}
        {device.was && (<><dt>{t('connected.was')}</dt><dd>{device.was}</dd></>)}
      </dl>
      <div className="cv-connected-note">
        <label>
          {t('connected.confirmKind')}
          <select className="cv-input" value={note.kind} onChange={(e) => setNote({ ...note, kind: e.target.value })} data-field="connected-note-kind">
            <option value="">{t('connected.asProfiled')}</option>
            {KINDS.map((k) => <option key={k} value={k}>{kindLabel(k)}</option>)}
          </select>
        </label>
        <label>{t('connected.owner')}<input className="cv-input" value={note.owner} maxLength={200} onChange={(e) => setNote({ ...note, owner: e.target.value })} /></label>
        <label>{t('connected.location')}<input className="cv-input" value={note.location} maxLength={200} onChange={(e) => setNote({ ...note, location: e.target.value })} /></label>
        <label>{t('connected.notes')}<textarea className="cv-input" value={note.notes} maxLength={2000} rows={2} onChange={(e) => setNote({ ...note, notes: e.target.value })} /></label>
        <div className="cv-discover-actions">
          <button type="button" className="cv-btn cv-btn-small" onClick={() => save(note)} data-action="connected-note-save">{t('connected.save')}</button>
          <button type="button" className="cv-btn cv-btn-small" onClick={() => { const empty = { kind: '', owner: '', location: '', notes: '' }; setNote(empty); save(empty); }}>{t('connected.forget')}</button>
        </div>
        {problem && <p className="cv-discover-problem">{problem}</p>}
      </div>
    </section>
  );
}
