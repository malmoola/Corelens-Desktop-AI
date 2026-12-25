/**
 * Known advisories for one device or many: the built-in list, and the
 * online sources once the person has approved exactly what they would be
 * sent. The approval lists the devices, the sources and, per host, every
 * platform, model and version string a request would carry; nothing
 * online happens without it. The results show each device's advisories
 * by severity, with the exploited mark, the fixed release, the source and
 * the vendor's link, and why a device or a source could not be checked.
 */
import { useEffect, useMemo, useState } from 'react';
import { create } from 'zustand';

import { t, type MessageKey } from '../i18n';
import { openOutside } from '../lib/externalLink';
import { ipc, isDesktop, type AdvisoryDevice, type AdvisoryDeviceResult, type AdvisoryPlanOut, type AdvisoryRequest, type AdvisorySource, type AdvisoryUnchecked } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import type { DeviceNodeData } from '../types/domain';
import { ChromeIcon } from './chromeIcons';

type Mode = 'check' | 'diagnose';

interface Ask {
  devices: AdvisoryDevice[];
  mode: Mode;
  /** For a diagnosis: the approval id, null to run without the online
   *  sources, undefined when the person cancelled. */
  resolve?: (approval: string | null | undefined) => void;
}

interface AdvisoryCheckState {
  ask: Ask | null;
  close: () => void;
}

const useAdvisoryCheck = create<AdvisoryCheckState>((set) => ({
  ask: null,
  close: () => set({ ask: null }),
}));

/** A device on the diagram as a check reads it: the label stays here, the
 *  rest is what the platform, model and version are read from. */
export function advisoryDeviceOf(nodeId: string, d: Pick<DeviceNodeData, 'label' | 'vendor' | 'model' | 'osVersion'>): AdvisoryDevice {
  return { key: nodeId, label: String(d.label ?? ''), vendor: d.vendor ?? '', model: d.model ?? '', software: d.osVersion ?? '' };
}

/** Opens the check for these devices. */
export function checkAdvisories(devices: AdvisoryDevice[]) {
  if (!devices.length) return;
  useAdvisoryCheck.setState({ ask: { devices, mode: 'check' } });
}

/** Asks the person to approve the online sources for a diagnosis of these
 *  devices: the approval id, null to go on without them, undefined to stop. */
export function approveAdvisoriesForDiagnosis(devices: AdvisoryDevice[]): Promise<string | null | undefined> {
  return new Promise((resolve) => {
    useAdvisoryCheck.setState({ ask: { devices, mode: 'diagnose', resolve } });
  });
}

const SOURCE_KEY: Record<AdvisorySource, MessageKey> = {
  builtin: 'advisories.source.builtin',
  ciscoPsirt: 'advisories.source.ciscoPsirt',
  nvd: 'advisories.source.nvd',
  cisaKev: 'advisories.source.cisaKev',
  paloAlto: 'advisories.source.paloAlto',
};
const sourceName = (s: AdvisorySource | null) => (s ? t(SOURCE_KEY[s]) : t('advisories.device'));

/** The requests, grouped by the host they go to. */
function byHost(requests: AdvisoryRequest[]) {
  const out = new Map<string, AdvisoryRequest[]>();
  for (const r of requests) out.set(r.host, [...(out.get(r.host) ?? []), r]);
  return [...out.entries()].sort(([a], [b]) => a.localeCompare(b));
}

function whyNot(u: AdvisoryUnchecked) {
  return `${sourceName(u.source)}: ${t(`advisories.reason.${u.reason}` as MessageKey)}${u.reason === 'failed' ? ` (${u.detail})` : ''}`;
}

export function AdvisoryCheck() {
  const ask = useAdvisoryCheck((s) => s.ask);
  if (!ask) return null;
  return <Flow key={ask.devices.map((d) => d.key).join(',') + ask.mode} ask={ask} />;
}

function Flow({ ask }: { ask: Ask }) {
  const close = useAdvisoryCheck((s) => s.close);
  const [plan, setPlan] = useState<AdvisoryPlanOut | null>(null);
  const [results, setResults] = useState<AdvisoryDeviceResult[] | null>(null);
  const [busy, setBusy] = useState(isDesktop);
  const [problem, setProblem] = useState<string | null>(isDesktop ? null : t('advisories.desktopOnly'));

  const run = async (approval: string | null) => {
    setBusy(true);
    setProblem(null);
    try {
      const out = await ipc.advisoriesCheck(ask.devices, approval);
      setResults(out.results);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    if (!isDesktop) return;
    let live = true;
    ipc.advisoriesPlan(ask.devices)
      .then((p) => {
        if (!live) return;
        setPlan(p);
        setBusy(false);
        // Nothing would be sent: the built-in list alone, with no question.
        if (!p.approval) {
          if (ask.mode === 'diagnose') {
            ask.resolve?.(null);
            close();
          } else void run(null);
        }
      })
      .catch((e: unknown) => {
        if (!live) return;
        setProblem(e instanceof Error ? e.message : String(e));
        setBusy(false);
      });
    return () => { live = false; };
    // The plan is made once per request.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const finish = (approval: string | null | undefined) => {
    if (approval !== plan?.approval && plan?.approval) void ipc.advisoriesDecline(plan.approval).catch(() => {});
    ask.resolve?.(approval);
    close();
  };

  const decide = (approve: boolean) => {
    const approval = approve ? plan?.approval ?? null : null;
    if (!approve && plan?.approval) void ipc.advisoriesDecline(plan.approval).catch(() => {});
    if (ask.mode === 'diagnose') {
      ask.resolve?.(approval);
      close();
      return;
    }
    void run(approval);
  };

  const showApproval = !results && plan?.approval;
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog cv-investigation-dialog cv-advisories" role="dialog" aria-modal="true"
        aria-label={t(showApproval ? 'advisories.approveTitle' : 'advisories.title')} data-region={showApproval ? 'advisories-approval' : 'advisories-results'}>
        <div className="cv-change-head">
          <h2>{t(showApproval ? 'advisories.approveTitle' : 'advisories.title')}</h2>
        </div>
        {busy && <p className="cv-help" role="status">{t(plan ? 'advisories.checking' : 'advisories.planning')}</p>}
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        {showApproval && plan && <Approval plan={plan} />}
        {results && <Results results={results} />}
        <div className="cv-modal-actions">
          {showApproval ? (
            <>
              <button type="button" className="cv-btn" data-action="advisories-cancel" data-escape disabled={busy} onClick={() => finish(undefined)}>
                {t('advisories.cancel')}
              </button>
              <button type="button" className="cv-btn" data-action="advisories-builtin-only" disabled={busy} onClick={() => decide(false)}>
                {t('advisories.builtinOnly')}
              </button>
              <button type="button" className="cv-btn cv-btn-primary" data-action="advisories-approve" disabled={busy} onClick={() => decide(true)}>
                {t('advisories.approve')}
              </button>
            </>
          ) : (
            <button type="button" className="cv-btn" data-action="advisories-close" data-escape onClick={() => finish(undefined)}>
              {t('advisories.close')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

function Approval({ plan }: { plan: AdvisoryPlanOut }) {
  const p = plan.plan;
  const hosts = useMemo(() => byHost(p.requests), [p.requests]);
  return (
    <>
      <p className="cv-help">{t('advisories.approveLead')}</p>
      <dl className="cv-investigation-facts">
        <dt>{t('advisories.devices')}</dt>
        <dd>
          <ul className="cv-advisories-devices" data-field="advisories-devices">
            {p.devices.map((d) => (
              <li key={d.key}>
                <strong>{d.label}</strong>{' '}
                <span className="cv-help">
                  {d.platformLabel && d.version ? `${d.platformLabel} ${d.version}` : d.unchecked.filter((u) => !u.source).map(whyNot).join('; ')}
                </span>
              </li>
            ))}
          </ul>
        </dd>
        <dt>{t('advisories.sources')}</dt>
        <dd data-field="advisories-sources">{plan.sources.map((s) => sourceName(s)).join(', ')}</dd>
      </dl>
      <h3>{t('advisories.whatIsSent')}</h3>
      <p className="cv-help"><ChromeIcon name="lock" size={12} /> {t('advisories.neverSent')}</p>
      {hosts.map(([host, reqs]) => (
        <section key={host} className="cv-advisories-host" data-host={host}>
          <h4 className="cv-mono">{host} <span className="cv-help">· {sourceName(reqs[0]?.source ?? null)}</span></h4>
          <table className="cv-table cv-compare-table">
            <thead>
              <tr><th>{t('advisories.col.platform')}</th><th>{t('advisories.col.model')}</th><th>{t('advisories.col.version')}</th><th>{t('advisories.col.request')}</th></tr>
            </thead>
            <tbody>
              {reqs.map((r) => (
                <tr key={r.sent}>
                  <td className="cv-mono">{r.platform}</td>
                  <td className="cv-mono">{r.model ?? t('advisories.notSent')}</td>
                  <td className="cv-mono">{r.version}</td>
                  <td className="cv-mono">{r.sent}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      ))}
      {p.requests.some((r) => r.source === 'ciscoPsirt') && (
        <p className="cv-help" data-host="id.cisco.com">{t('advisories.ciscoSignIn', { host: 'id.cisco.com' })}</p>
      )}
      {p.downloads.map((d) => (
        <p key={d.host} className="cv-help" data-host={d.host}>
          {t('advisories.download', { source: sourceName(d.source), host: d.host })} <code>{d.sent}</code>
        </p>
      ))}
      <p className="cv-help">{t('advisories.cacheAndLedger')}</p>
    </>
  );
}

const SEVERITY_CLASS: Record<string, string> = { Critical: 'is-critical', High: 'is-critical', Medium: 'is-warning', Low: '', Unknown: '' };

function Results({ results }: { results: AdvisoryDeviceResult[] }) {
  const affected = results.filter((r) => r.advisories.length > 0).length;
  return (
    <>
      <p className="cv-help" data-hint="advisories-summary">{t('advisories.summary', { count: results.length, affected })}</p>
      {results.map((r) => (
        <section key={r.key} className="cv-advisories-device" data-device={r.label}>
          <h3>
            {r.label}{' '}
            <span className="cv-help">{r.platformLabel && r.version ? `${r.platformLabel} ${r.version}` : ''}</span>
          </h3>
          {r.checked.length > 0 && (
            <p className="cv-help">{t('advisories.checkedBy', { sources: r.checked.map((s) => sourceName(s)).join(', ') })}</p>
          )}
          {r.advisories.length === 0 && r.checked.length > 0 && <p className="cv-help" data-hint="advisories-none">{t('advisories.none')}</p>}
          {r.advisories.length > 0 && (
            <ul className="cv-advisories-list">
              {r.advisories.map((a) => (
                <li key={`${a.source}:${a.id}`} data-advisory={a.id} data-severity={a.severity} data-exploited={a.exploited || undefined}>
                  <span className={`cv-severity ${SEVERITY_CLASS[a.severity] ?? ''}`}>{t(`advisories.severity.${a.severity}` as MessageKey)}{a.cvss != null ? ` ${a.cvss.toFixed(1)}` : ''}</span>{' '}
                  {a.exploited && <strong className="cv-advisories-exploited">{t('advisories.exploited')}</strong>}{' '}
                  <strong>{a.id}</strong>{a.cves.length > 0 && !(a.cves.length === 1 && a.cves[0] === a.id) ? ` (${a.cves.join(', ')})` : ''}: {a.title}
                  <div className="cv-help">
                    {a.fixed.length ? t('advisories.fixedIn', { releases: a.fixed.join(', ') }) : t('advisories.noFix')}
                    {a.condition ? ` · ${t('advisories.condition', { condition: a.condition })}` : ''}
                    {' · '}{sourceName(a.source)}
                    {' · '}<a href={a.url} onClick={openOutside} rel="noreferrer">{t('advisories.link')}</a>
                  </div>
                </li>
              ))}
            </ul>
          )}
          {r.unchecked.filter((u) => u.reason !== 'notCovered' || !u.source).length > 0 && (
            <ul className="cv-help cv-advisories-unchecked" data-region="advisories-unchecked">
              {r.unchecked.filter((u) => u.reason !== 'notCovered' || !u.source).map((u, i) => <li key={i} data-reason={u.reason}>{whyNot(u)}</li>)}
            </ul>
          )}
        </section>
      ))}
    </>
  );
}
