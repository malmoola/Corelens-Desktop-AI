/**
 * Settings → Audit: the ledger at three scopes, the application's chain,
 * a workspace (its projects' chains and the application's records that
 * name them), and a project's chain. Its records filtered by kind, device
 * and time; the chains verified against a key; the ledger exported as
 * JSON lines for `--verify-audit`, the records as CSV, and a project's
 * change record. Inside a project, its ledger forwarded to a syslog server. What verifying proves, and what it cannot, is said first.
 */
import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type AuditFilter, type AuditListing, type AuditScope, type LedgerRecord } from '../lib/ipc';
import { saveExport, slug } from '../lib/exports';
import { UNASSIGNED, workspaceOf } from '../lib/workspaces';
import { useStore } from '../state/store';
import { AuditVerify } from './AuditVerify';
import { SyslogForwarding } from './SyslogForwarding';
import { workspaceLabel } from './Workspaces';
import { useSettingsSection } from './settingsSection';

type Kind = AuditScope['kind'];

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** A `datetime-local` field's value as milliseconds, or none. */
function msOf(value: string): number | null {
  if (!value) return null;
  const ms = new Date(value).getTime();
  return Number.isFinite(ms) ? ms : null;
}

/** A record's body as it is shown when opened. */
function bodyText(r: LedgerRecord): string {
  if (r.erased) return t('audit.erasedBody', { why: r.erased });
  if (r.body === null || r.body === undefined) return t('audit.noBody');
  return JSON.stringify(r.body, null, 2);
}

export function AuditSettings({ where }: { where: 'app' | 'project' }) {
  const section = useSettingsSection();
  const meta = useStore((s) => s.meta);
  const tree = useStore((s) => s.workspaceTree);
  const projects = useStore((s) => s.projects);
  const projectId = where === 'project' ? (meta?.id ?? null) : null;
  const projectName = meta?.name ?? 'project';
  const openWorkspace = projectId ? workspaceOf(tree, projectId) : null;

  const [kind, setKind] = useState<Kind>(where === 'project' ? 'project' : 'app');
  // On the start screen any workspace can be chosen; inside a project, its own.
  const [chosen, setChosen] = useState<string>(UNASSIGNED);
  const workspaceId = openWorkspace ?? (tree.workspaces.some((w) => w.id === chosen) ? chosen : (tree.workspaces[0]?.id ?? UNASSIGNED));
  const workspace = tree.workspaces.find((w) => w.id === workspaceId);
  const scope: AuditScope = useMemo(
    () => (kind === 'app' ? { kind } : kind === 'workspace' ? { kind, id: workspaceId } : { kind, id: projectId }),
    [kind, workspaceId, projectId],
  );
  // A workspace's project chains are named by their projects.
  const names = useMemo(() => {
    if (kind !== 'workspace') return {};
    return Object.fromEntries(projects.filter((p) => workspaceOf(tree, p.id) === workspaceId).map((p) => [`project:${p.id}`, p.name]));
  }, [kind, projects, tree, workspaceId]);

  const [filter, setFilter] = useState<{ kind: string; device: string; from: string; to: string }>({ kind: '', device: '', from: '', to: '' });
  const asked: AuditFilter = useMemo(
    () => ({ kind: filter.kind || null, device: filter.device.trim() || null, fromMs: msOf(filter.from), toMs: msOf(filter.to) }),
    [filter],
  );
  const [listing, setListing] = useState<AuditListing | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);

  useEffect(() => {
    if (!isDesktop) return;
    let live = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    setProblem(null);
    ipc
      .auditRecords(scope, asked)
      // Only a listing of the shape Rust sends is shown.
      .then((l) => live && setListing(Array.isArray(l?.records) && Array.isArray(l.kinds) && Array.isArray(l.devices) ? l : null))
      .catch((e: unknown) => {
        if (!live) return;
        setListing(null);
        setProblem(said(e));
      });
    return () => {
      live = false;
    };
  }, [scope, asked]);

  const base = kind === 'app' ? 'corelens' : kind === 'workspace' ? `${slug(workspace?.name ?? 'workspace')}-workspace` : slug(projectName);
  const save = async (what: string, make: () => Promise<string>, name: string, type: string) => {
    setProblem(null);
    setSaved(null);
    try {
      if (await saveExport(name, await make(), type)) setSaved(what);
    } catch (e) {
      setProblem(said(e));
    }
  };
  const exportLedger = () =>
    save(
      'ledger',
      () => (kind === 'app' ? ipc.auditExport(null, 'app') : kind === 'workspace' ? ipc.auditExportWorkspace(workspaceId) : ipc.auditExport()),
      `${base}-ledger.jsonl`,
      'application/x-ndjson',
    );
  const exportCsv = () => save('csv', () => ipc.auditRecordsCsv(scope, asked), `${base}-ledger-records.csv`, 'text/csv');
  const exportChanges = () => save('changes', () => ipc.changeExport('md'), `${slug(projectName)}-config-changes.md`, 'text/markdown');

  const scopes: Kind[] = where === 'project' ? ['project', 'workspace', 'app'] : ['app', 'workspace'];
  const filtered = !!(asked.kind || asked.device || asked.fromMs || asked.toMs);

  return (
    <section {...section('audit')} className="cv-settings-block" data-region="audit" data-scope={kind}>
      <h2>{t('settings.audit')}</h2>
      <p className="cv-help">{t('audit.lead')}</p>
      <div className="cv-audit-proves" data-hint="audit-proves" role="note">
        <p>{t('audit.proves')}</p>
        <p>{t('audit.provesNot')}</p>
      </div>
      <div className="cv-field">
        <span className="cv-field-label">{t('audit.scope')}</span>
        <div className="cv-seg" role="group" aria-label={t('audit.scope')} data-field="audit-scope">
          {scopes.map((s) => (
            <button key={s} type="button" data-scope={s} className={kind === s ? 'is-on' : ''} aria-pressed={kind === s} onClick={() => setKind(s)}>
              {t(`audit.scope.${s}`)}
            </button>
          ))}
        </div>
      </div>
      {kind === 'workspace' &&
        (openWorkspace ? (
          <p className="cv-help" data-hint="audit-workspace">{t('audit.workspaceOpen', { name: workspace ? workspaceLabel(workspace) : '' })}</p>
        ) : (
          <label className="cv-field cv-field-narrow">
            <span className="cv-field-label">{t('audit.workspace')}</span>
            <select className="cv-input" data-field="audit-workspace" value={workspaceId} onChange={(e) => setChosen(e.target.value)}>
              {tree.workspaces.map((w) => (
                <option key={w.id} value={w.id}>{workspaceLabel(w)}</option>
              ))}
            </select>
          </label>
        ))}
      <p className="cv-help" data-hint="audit-scope-hint">{t(`audit.scopeHint.${kind}`)}</p>

      <div className="cv-ai-part" data-region="audit-records-part">
        <h3>{t('audit.recordsTitle')}</h3>
        <div className="cv-row cv-audit-filters" data-region="audit-filters">
          <label className="cv-field cv-field-narrow">
            <span className="cv-field-label">{t('audit.kind')}</span>
            <select className="cv-input" data-field="audit-kind" value={filter.kind} onChange={(e) => setFilter({ ...filter, kind: e.target.value })}>
              <option value="">{t('audit.allKinds')}</option>
              {(listing?.kinds ?? []).map((k) => (
                <option key={k} value={k}>{k}</option>
              ))}
            </select>
          </label>
          <label className="cv-field cv-field-narrow">
            <span className="cv-field-label">{t('audit.device')}</span>
            <input className="cv-input cv-mono" data-field="audit-device" list="audit-devices" spellCheck={false} autoComplete="off" value={filter.device}
              placeholder={t('audit.devicePlaceholder')} onChange={(e) => setFilter({ ...filter, device: e.target.value })} />
            <datalist id="audit-devices">
              {(listing?.devices ?? []).map((d) => <option key={d} value={d} />)}
            </datalist>
          </label>
          <label className="cv-field cv-field-narrow">
            <span className="cv-field-label">{t('audit.from')}</span>
            <input className="cv-input" type="datetime-local" data-field="audit-from" value={filter.from} onChange={(e) => setFilter({ ...filter, from: e.target.value })} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span className="cv-field-label">{t('audit.to')}</span>
            <input className="cv-input" type="datetime-local" data-field="audit-to" value={filter.to} onChange={(e) => setFilter({ ...filter, to: e.target.value })} />
          </label>
          {filtered && (
            <button type="button" className="cv-btn cv-btn-small" data-action="audit-clear-filter" onClick={() => setFilter({ kind: '', device: '', from: '', to: '' })}>
              {t('audit.clearFilter')}
            </button>
          )}
        </div>
        {!isDesktop && <p className="cv-help">{t('audit.desktopOnly')}</p>}
        {listing && (
          <p className="cv-help" data-hint="audit-count" role="status">
            {listing.records.length < listing.matching
              ? t('audit.countLimited', { shown: listing.records.length, count: listing.matching, total: listing.total })
              : t('audit.count', { count: listing.matching, total: listing.total })}
          </p>
        )}
        {listing && listing.records.length > 0 && (
          <ul className="cv-ai-activity cv-audit-records" data-region="audit-records">
            {listing.records.map((r) => (
              <li key={`${r.chain}:${r.seq}`} data-chain={r.chain} data-seq={r.seq} data-kind={r.kind} data-redacted={r.redacted ? 'true' : undefined}>
                <details>
                  <summary>
                    <span className="cv-mono">{new Date(r.atMs).toLocaleString()}</span> <strong>{r.kind}</strong>
                    {' · '}
                    <span data-hint="audit-where">{r.chain === 'app' ? t('audit.chainApp') : (r.project ?? t('audit.chainGone'))}</span>
                    {' · '}
                    {t('audit.record', { seq: r.seq })}
                    {r.devices.length > 0 && <> · <span className="cv-mono" data-hint="audit-devices">{r.devices.join(', ')}</span></>}
                    {' · '}
                    {r.actor}
                    {r.redacted && <span className="cv-help" data-hint="audit-redacted"> · {t('audit.redacted')}</span>}
                    {r.erased && <span className="cv-help" data-hint="audit-erased"> · {t('audit.erased')}</span>}
                  </summary>
                  <pre className="cv-mono cv-ai-result">{bodyText(r)}</pre>
                </details>
              </li>
            ))}
          </ul>
        )}
      </div>

      <AuditVerify scope={scope} names={names} />

      <div className="cv-ai-part" data-region="audit-exports">
        <h3>{t('audit.exportsTitle')}</h3>
        <p className="cv-help">{t(`audit.exportsHint.${kind}`)}</p>
        <div className="cv-row">
          <button type="button" className="cv-btn cv-btn-small" data-action="ledger-export" onClick={() => void exportLedger()}>{t('audit.exportLedger')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="audit-export-csv" disabled={!listing || listing.matching === 0} onClick={() => void exportCsv()}>
            {t(filtered ? 'audit.exportCsvFiltered' : 'audit.exportCsv')}
          </button>
          {kind === 'project' && (
            <button type="button" className="cv-btn cv-btn-small" data-action="audit-export-changes" onClick={() => void exportChanges()}>{t('audit.exportChanges')}</button>
          )}
          {saved && <span className="cv-help" role="status" data-hint="audit-saved">{t('audit.saved')}</span>}
        </div>
        {kind !== 'project' && <p className="cv-help" data-hint="audit-changes-where">{t('audit.changesWhere')}</p>}
      </div>
      {where === 'project' && <SyslogForwarding projectId={projectId} />}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </section>
  );
}
