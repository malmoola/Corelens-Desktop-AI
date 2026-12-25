/**
 * Path check: is one device reachable from another, on a protocol and
 * port — tested for real, and shown along the path the diagram draws between
 * them with each hop's live status, so a failure points somewhere.
 */
import { useMemo, useState } from 'react';

import { saveExport, slug } from '../lib/exports';
import { drawnDevicePort } from '../lib/devicePort';
import { ipc } from '../lib/ipc';
import { pathCheckCsv } from '../lib/resultsCsv';
import { newProbe } from '../lib/probes';
import { drawnPath, judgePath } from '../lib/pathCheck';
import { targetOf } from '../lib/probeTemplates';
import { pageEdgesAsDrawn, pageNodesAsDrawn } from '../state/chromeSelectors';
import { useRuntimeSlowly, useStore } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { SavedCredentialSelect } from './CredentialPicker';
import { useVaultRefusal } from './VaultGate';
import { t } from '../i18n';
import { ShowInFolder, useWrittenPath } from './ShowInFolder';
import { isDevice } from '../lib/deviceKind';

const THIS_MACHINE = '';

export function PathCheckPanel() {
  // What the open page's devices and links are and say, not where each
  // stands or whether it is selected: a click or a drop on the canvas
  // leaves these lists as they were.
  const nodes = useStore(pageNodesAsDrawn);
  const edges = useStore(pageEdgesAsDrawn);
  const meta = useStore((s) => s.meta);
  const nodeStatus = useStore((s) => s.nodeStatus);
  const linkStatus = useStore((s) => s.linkStatus);
  useRuntimeSlowly();
  const devices = useMemo(
    () =>
      nodes
        .filter((n) => isDevice(n) && targetOf(n.data as DeviceNodeData))
        .map((n) => ({ id: n.id, label: (n.data as DeviceNodeData).label, address: targetOf(n.data as DeviceNodeData) }))
        .sort((a, b) => a.label.localeCompare(b.label)),
    [nodes],
  );
  const [from, setFrom] = useState(THIS_MACHINE);
  // The destination, protocol and port are the shared question's.
  // Here the destination is a drawn device, named by its address.
  const question = useStore((s) => s.pathQuestion);
  const setQuestion = useStore((s) => s.setPathQuestion);
  const to = devices.find((d) => d.address === question.to.trim())?.id ?? '';
  const setTo = (id: string) => setQuestion({ to: devices.find((d) => d.id === id)?.address ?? '' });
  const protocol: 'icmp' | 'tcp' | 'udp' = question.protocol === 'tcp' || question.protocol === 'udp' ? question.protocol : 'icmp';
  const setProtocol = (v: 'icmp' | 'tcp' | 'udp') => setQuestion({ protocol: v });
  const port = Number(question.port) || 443;
  const setPort = (n: number) => setQuestion({ port: String(n) });
  const [credentialId, setCredentialId] = useState<string | undefined>();
  const [running, setRunning] = useState(false);
  // Three ways it can end: a reply, no reply, and a check that was never
  // made. The last is a problem with the form or the login, not a verdict on
  // the destination, and was worded as one: "Not reachable. Choose a saved
  // SSH credential…".
  const [result, setResult] = useState<{ ok: boolean | null; text: string } | null>(null);
  useVaultRefusal(result?.ok === null ? result.text : null, () => setResult(null));

  const source = devices.find((d) => d.id === from);
  const target = devices.find((d) => d.id === to);
  const path = source && target ? drawnPath(nodes, edges, source.id, target.id) : null;
  const verdict = path ? judgePath(path, nodeStatus, linkStatus) : null;
  const labelOf = (id: string) => (nodes.find((n) => n.id === id)?.data as DeviceNodeData | undefined)?.label ?? id;
  const [saved, setSaved] = useState<string | null>(null);
  const [written, keepWritten] = useWrittenPath(saved);

  /** The check, its verdict and the drawn path, through the save dialog. */
  const saveResult = () => {
    if (!result || !target) return;
    const csv = pathCheckCsv({
      from: source ? `${source.label} (${source.address})` : t('pathCheckPanel.thisMachine'),
      to: `${target.label} (${target.address})`,
      protocol: source ? 'icmp' : protocol,
      port: source || protocol === 'icmp' ? null : port,
      ok: result.ok,
      detail: result.text,
      hops: path ? path.nodeIds.map((id, i) => ({ device: labelOf(id), status: nodeStatus(id), linkAfter: path.edgeIds[i] ? linkStatus(path.edgeIds[i]!) : null })) : [],
    });
    const project = meta?.name ?? 'project';
    void saveExport(`${slug(project)}-path-check-${slug(target.label)}.csv`, csv, 'text/csv', useStore.getState().settings.exportFolder)
      .then((where) => {
        const line = where ? t('pathCheck.saved', { path: where }) : null;
        if (line && where) keepWritten(line, where);
        setSaved(line);
      })
      .catch((e: unknown) => setSaved(e instanceof Error ? e.message : String(e)));
  };

  const run = async () => {
    if (!target || !meta) return;
    setRunning(true);
    setResult(null);
    setSaved(null);
    try {
      if (source) {
        if (!credentialId) throw new Error(`Choose a saved SSH credential to log into ${source.label} with.`);
        // Logged in to on its own SSH port, else the one a run last logged in to it on, as a session to it is.
        const drawn = useStore.getState().doc.pages.flatMap((p) => p.nodes);
        const sshPort = await drawnDevicePort(meta.id, drawn, source.id, source.address);
        const r = await ipc.pingFromDevice(source.address, credentialId, target.address, 3, sshPort);
        setResult({
          ok: r.received > 0,
          text: `${source.label} pinged ${target.label} (${target.address}): ${r.received} of ${r.sent} replies${r.avgMs !== null ? `, ${r.avgMs} ms average` : ''}.`,
        });
      } else {
        const probe = { ...newProbe('node', target.id, meta.id, target.address, 'Path check'), kind: protocol, tcpPort: protocol === 'icmp' ? null : port };
        const r = await ipc.testProbeNow(probe);
        setResult({ ok: r.outcome === 'success', text: `From this machine to ${target.label} (${target.address}${protocol === 'icmp' ? '' : ` ${protocol.toUpperCase()} ${port}`}): ${r.summary}` });
      }
    } catch (e) {
      setResult({ ok: null, text: e instanceof Error ? e.message : String(e) });
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="cv-path-check">
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>{t('pathCheckPanel.from')}</span>
          <select className="cv-input" value={from} onChange={(e) => { setFrom(e.target.value); setResult(null); }}>
            <option value={THIS_MACHINE}>{t('pathCheckPanel.thisMachine')}</option>
            {devices.map((d) => <option key={d.id} value={d.id}>{d.label} ({d.address})</option>)}
          </select>
        </label>
        <label className="cv-field cv-field-narrow">
          <span>To</span>
          <select className="cv-input" value={to} onChange={(e) => { setTo(e.target.value); setResult(null); }}>
            <option value="">{t('pathCheckPanel.chooseADevice')}</option>
            {devices.filter((d) => d.id !== from).map((d) => <option key={d.id} value={d.id}>{d.label} ({d.address})</option>)}
          </select>
        </label>
        {source ? (
          <label className="cv-field cv-field-narrow">
            <span>{t('pathCheckPanel.logInWith')}</span>
            <SavedCredentialSelect kind="ssh" triesAll label="Saved SSH credential for the source device" value={credentialId} onChange={setCredentialId} />
          </label>
        ) : (
          <>
            <label className="cv-field cv-field-narrow">
              <span>{t('pathCheckPanel.protocol')}</span>
              <select className="cv-input" value={protocol} onChange={(e) => setProtocol(e.target.value as typeof protocol)}>
                <option value="icmp">{t('pathCheckPanel.icmpPing')}</option>
                <option value="tcp">{t('pathCheckPanel.tcpPort')}</option>
                <option value="udp">{t('pathCheckPanel.udpPort')}</option>
              </select>
            </label>
            {protocol !== 'icmp' && (
              <label className="cv-field cv-field-narrow">
                <span>{t('pathCheckPanel.port')}</span>
                <input className="cv-input" type="number" min={1} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value) || 1)} />
              </label>
            )}
          </>
        )}
        <button type="button" className="cv-btn cv-btn-small cv-btn-start" disabled={!target || running} onClick={() => void run()}>
          {running ? 'Checking…' : 'Check'}
        </button>
      </div>
      {source && <p className="cv-help">{t('pathCheckPanel.fromADeviceThe')}</p>}

      {source && target && (
        <div className="cv-path-drawn" aria-label={t('pathCheckPanel.theDrawnPath')}>
          {!path ? (
            <p className="cv-help">Nothing on the diagram links {source.label} to {target.label}.</p>
          ) : (
            <>
              <ol className="cv-path-hops">
                {path.nodeIds.map((id, i) => (
                  <li key={id}>
                    <span className={`cv-path-hop is-${nodeStatus(id)}`}>{labelOf(id)}</span>
                    {path.edgeIds[i] && <span className={`cv-path-link is-${linkStatus(path.edgeIds[i]!)}`} aria-label={`link ${linkStatus(path.edgeIds[i]!)}`}>→</span>}
                  </li>
                ))}
              </ol>
              <p className="cv-help">
                {verdict?.firstDown
                  ? `Down on the drawing at ${verdict.firstDown.kind === 'device' ? labelOf(verdict.firstDown.id) : 'the link after ' + labelOf(path.nodeIds[path.edgeIds.indexOf(verdict.firstDown.id)]!)}.`
                  : `${t('plural.link', { count: path.edgeIds.length })} on the drawing, none down${verdict?.unchecked ? `; ${verdict.unchecked} device${verdict.unchecked === 1 ? ' is' : 's are'} not being checked` : ''}.`}
              </p>
            </>
          )}
        </div>
      )}
      {result && (
        <p className={`cv-path-result ${result.ok === null ? 'is-unchecked' : result.ok ? 'is-ok' : 'is-bad'}`} role="status">
          {result.ok === null ? t('pathCheck.notChecked') : result.ok ? 'Reachable. ' : 'Not reachable. '}{result.text}
        </p>
      )}
      {result && (
        <div className="cv-path-save">
          <button type="button" className="cv-btn cv-btn-small" data-action="path-check-csv" onClick={saveResult}>{t('pathCheck.saveCsv')}</button>
          {saved && <span className="cv-help" role="status">{saved}</span>}
          <ShowInFolder path={saved ? written : null} />
        </div>
      )}
    </div>
  );
}
