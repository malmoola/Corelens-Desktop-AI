/**
 * Settings → Audit, inside a project: forwarding the project's ledger to
 * the person's own syslog server. Off until turned on; the server, port,
 * transport and an optional CA certificate are set here, and the form is
 * locked while forwarding is on, so records queued for one server are
 * never sent to another. Local only turns forwarding off; the page says
 * so when that is why it is off. Rust checks everything again.
 */
import { useTimes } from './useTimes';
import { useCallback, useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { useSectionShown } from './settingsSection';
import { ipc, isDesktop, type ForwardStatus, type ForwardTransport } from '../lib/ipc';

const TRANSPORTS: ForwardTransport[] = ['tls', 'tcp', 'udp'];
const DEFAULT_PORT: Record<ForwardTransport, number> = { tls: 6514, tcp: 514, udp: 514 };

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function SyslogForwarding({ projectId }: { projectId: string | null }) {
  const times = useTimes();
  const [status, setStatus] = useState<ForwardStatus | null>(null);
  const [host, setHost] = useState('');
  const [port, setPort] = useState('');
  const [transport, setTransport] = useState<ForwardTransport>('tls');
  const [caPem, setCaPem] = useState('');
  const [busy, setBusy] = useState(false);
  const policy = useAdminPolicy()?.auditSyslog;
  const managed = !!policy;
  const [problem, setProblem] = useState<string | null>(null);

  const visible = useSectionShown('audit');
  // The form is filled from what is kept once; read again, what is being
  // typed in it stays.
  const filled = useRef(false);
  const shown = useCallback((s: ForwardStatus, fill: boolean) => {
    setStatus(s);
    if (fill && s.configured) {
      setHost(s.host);
      setPort(String(s.port));
      setTransport(s.transport);
      setCaPem(s.caPem ?? '');
    }
  }, []);

  useEffect(() => {
    if (!isDesktop || !projectId || !visible) return;
    let live = true;
    ipc
      .forwardStatus(projectId)
      .then((s) => {
        if (!live) return;
        shown(s, !filled.current);
        filled.current = true;
      })
      .catch((e: unknown) => live && setProblem(said(e)));
    return () => {
      live = false;
    };
  }, [projectId, shown, visible]);

  // While it is on, what has been sent and what waits moves on its own.
  const on = status?.enabled ?? false;
  useEffect(() => {
    if (!on || !projectId) return;
    const timer = window.setInterval(() => {
      ipc.forwardStatus(projectId).then((s) => shown(s, false)).catch(() => {});
    }, 3000);
    return () => window.clearInterval(timer);
  }, [on, projectId, shown]);

  const turn = async (enabled: boolean) => {
    if (!projectId) return;
    setProblem(null);
    setBusy(true);
    try {
      const typed = port.trim();
      const s = await ipc.forwardSet(
        projectId,
        enabled,
        enabled ? { host: host.trim(), port: typed ? Number(typed) : null, transport, caPem: transport === 'tls' && caPem.trim() ? caPem : null } : null,
      );
      shown(s, true);
    } catch (e) {
      setProblem(said(e));
    } finally {
      setBusy(false);
    }
  };

  if (!projectId) return null;
  return (
    <div className="cv-ai-part" data-region="audit-forward" data-on={on ? 'true' : 'false'}>
      <h3>{t('forward.title')}</h3>
      <p className="cv-help">{policy ? t('forward.leadPolicy', { host: policy.host }) : t('forward.lead')}</p>
      <p className="cv-help" data-hint="forward-content">{t('forward.content')}</p>
      <div className="cv-row">
        <label className="cv-field">
          <span className="cv-field-label">{t('forward.host')}</span>
          <input className="cv-input cv-mono cv-input-url" data-field="forward-host" value={host} disabled={on || busy} spellCheck={false} autoComplete="off"
            placeholder={t('forward.hostPlaceholder')} onChange={(e) => { setProblem(null); setHost(e.target.value); }} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span className="cv-field-label">{t('forward.transport')}</span>
          <select className="cv-input" data-field="forward-transport" value={transport} disabled={on || busy}
            onChange={(e) => setTransport(e.target.value as ForwardTransport)}>
            {TRANSPORTS.map((x) => (
              <option key={x} value={x}>{t(`forward.transport.${x}`)}</option>
            ))}
          </select>
        </label>
        <label className="cv-field cv-field-narrow">
          <span className="cv-field-label">{t('forward.port')}</span>
          <input className="cv-input cv-mono" data-field="forward-port" inputMode="numeric" value={port} disabled={on || busy}
            placeholder={String(DEFAULT_PORT[transport])} onChange={(e) => { setProblem(null); setPort(e.target.value.replace(/[^0-9]/g, '')); }} />
        </label>
      </div>
      {transport === 'tls' ? (
        <label className="cv-field">
          <span className="cv-field-label">{t('forward.caCertificate')}</span>
          <textarea className="cv-input cv-mono" data-field="forward-ca" rows={3} value={caPem} disabled={on || busy} spellCheck={false}
            placeholder="-----BEGIN CERTIFICATE-----" onChange={(e) => setCaPem(e.target.value)} />
          <span className="cv-help">{t('forward.caHint')}</span>
        </label>
      ) : (
        <p className="cv-help cv-update-problem" data-hint="forward-plain" role="note">
          {t('forward.plainWarning')}
          {transport === 'udp' && <> {t('forward.udpWarning')}</>}
        </p>
      )}
      {transport !== 'udp' && <p className="cv-help" data-hint="forward-delivery">{t('forward.streamNote')}</p>}
      <div className="cv-row">
        {on ? (
          <button type="button" className="cv-btn cv-btn-small" data-action="forward-off" disabled={busy || managed} onClick={() => void turn(false)}>{t('forward.turnOff')}</button>
        ) : (
          <button type="button" className="cv-btn cv-btn-small" data-action="forward-on" disabled={busy || !host.trim() || !isDesktop || managed} onClick={() => void turn(true)}>{t('forward.turnOn')}</button>
        )}
        <ManagedNote policyKey="auditSyslog" />
      </div>
      {/* Right under the button pressed: at the foot of the page it was out
          of sight, and the button looked as if it had done nothing. */}
      {problem && <p className="cv-help cv-update-problem" role="alert" data-hint="forward-refused">{problem}</p>}
      {status && (
        <div role="status" data-region="forward-status">
          <p className="cv-help" data-hint="forward-state">
            {status.enabled ? t('forward.on', { host: status.host, port: status.port, transport: t(`forward.transport.${status.transport}`) }) : t('forward.off')}
          </p>
          {status.enabled && (
            <p className="cv-help" data-hint="forward-queue">
              {status.pending > 0 ? t('forward.queue', { count: status.pending }) : t('forward.upToDate', { seq: status.sentSeq })}
              {status.lastSentMs !== null && <> {t('forward.lastSent', { when: times.when(status.lastSentMs) })}</>}
            </p>
          )}
          {!status.enabled && status.offReason === 'localOnly' && (
            <p className="cv-help cv-update-problem" data-hint="forward-local-only-off" role="note">
              {/* eslint-disable-next-line react-hooks/purity -- stands in for an error time that was not recorded */}
              {t('forward.offLocalOnly', { when: times.when(status.lastErrorMs ?? Date.now()) })}
            </p>
          )}
          {status.enabled && status.lastError && (
            <p className="cv-help cv-update-problem" data-hint="forward-error">
              {/* eslint-disable-next-line react-hooks/purity -- stands in for an error time that was not recorded */}
              {t('forward.problem', { when: times.when(status.lastErrorMs ?? Date.now()), why: status.lastError })}
            </p>
          )}
          {status.enabled && !managed && <p className="cv-help" data-hint="forward-change">{t('forward.changeWhileOn')}</p>}
        </div>
      )}
      {!managed && <p className="cv-help" data-hint="forward-off-stops">{t('forward.offStops')}</p>}
      {!managed && <p className="cv-help" data-hint="forward-local-only">{t('forward.localOnly')}</p>}
      <p className="cv-help" data-hint="forward-licence">{t('forward.licence')}</p>
    </div>
  );
}
