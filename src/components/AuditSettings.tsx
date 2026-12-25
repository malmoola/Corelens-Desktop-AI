/**
 * Settings → Audit: the ledger at three scopes, the application's chain,
 * a workspace (its projects' chains and the application's records that
 * name them), and a project's chain. Its records filtered by kind, device
 * and time; the chains verified against a key; the ledger exported as
 * JSON lines for `--verify-audit`, the records as CSV, and a project's
 * change record. Inside a project, its ledger forwarded to a syslog server. What verifying proves, and what it cannot, is said first.
 */
import { useTimes } from './useTimes';
import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type AuditFilter, type AuditListing, type AuditScope, type LedgerRecord } from '../lib/ipc';
import { fileStamp, saveExport, slug } from '../lib/exports';
import { SavedTo } from './ShowInFolder';
import { recordKind } from '../lib/recordKinds';
import { UNASSIGNED, workspaceOf } from '../lib/workspaces';
import { useStore } from '../state/store';
import { AuditVerify } from './AuditVerify';
import { SyslogForwarding } from './SyslogForwarding';
import { workspaceLabel } from './Workspaces';
import { useSectionShown, useSettingsSection } from './settingsSection';
import { problemText } from '../lib/problem';

type Kind = AuditScope['kind'];

const said = (e: unknown) => (problemText(e));

/** A `datetime-local` field's value as milliseconds, or none. */
function msOf(value: string): number | null {
  if (!value) return null;
  const ms = new Date(value).getTime();
  return Number.isFinite(ms) ? ms : null;
}

/**
 * A day and a time a list can be limited by, empty for no limit. WebKitGTK
 * writes this moment, in grey, into an empty one, which read as the list
 * being cut there: left empty it says "Any time", and filled in only in part
 * it says that it limits nothing yet.
 */
function AnyTimeField({ label, field, value, onChange }: { label: string; field: string; value: string; onChange: (value: string) => void }) {
  const [inIt, setInIt] = useState(false);
  // Some of it was filled in and not all: it has no value, and is not empty.
  const [part, setPart] = useState(false);
  const any = value === '' && !inIt && !part;
  return (
    <label className="cv-field cv-field-narrow cv-any-time">
      <span className="cv-field-label">{label}</span>
      <input className={`cv-input${any ? ' is-any' : ''}`} type="datetime-local" data-field={field} value={value}
        onChange={(e) => onChange(e.target.value)}
        onFocus={() => setInIt(true)}
        onBlur={(e) => { setInIt(false); setPart(e.target.validity.badInput); }} />
      {any && <span className="cv-any-time-said" data-hint={`${field}-any`}>{t('audit.anyTime')}</span>}
      {value === '' && !any && <span className="cv-help" data-hint={`${field}-part`}>{t('audit.timeNotWhole')}</span>}
    </label>
  );
}

/** A record's body as it is shown when opened. */
function bodyText(r: LedgerRecord): string {
  if (r.erased) return t('audit.erasedBody', { why: r.erased });
  if (r.body === null || r.body === undefined) return t('audit.noBody');
  return JSON.stringify(r.body, null, 2);
}

export function AuditSettings({ where }: { where: 'app' | 'project' }) {
  const times = useTimes();
  const section = useSettingsSection();
  const shown = useSectionShown('audit');
  // Counted up by a verifying or a signing: the list beside it is then as
  // new as what was verified.
  const [again, setAgain] = useState(0);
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
    if (!isDesktop || !shown) return;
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
  }, [scope, asked, shown, again]);

  const filtered = !!(asked.kind || asked.device || asked.fromMs || asked.toMs);
  const base = kind === 'app' ? 'corelens' : kind === 'workspace' ? `${slug(workspace?.name ?? 'workspace')}-workspace` : slug(projectName);
  // The project's own records go where its exports go. What a workspace or
  // the application holds is of more projects than this one, and is asked
  // for: one customer's records never land in another's folder unseen.
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const save = async (make: () => Promise<string>, name: string, type: string, ofProject: boolean) => {
    setProblem(null);
    setSaved(null);
    try {
      setSaved(await saveExport(name, await make(), type, ofProject ? exportFolder : null));
    } catch (e) {
      setProblem(said(e));
    }
  };
  const exportLedger = () =>
    save(
      () => (kind === 'app' ? ipc.auditExport(null, 'app') : kind === 'workspace' ? ipc.auditExportWorkspace(workspaceId) : ipc.auditExport()),
      `${base}-ledger-${fileStamp()}.jsonl`,
      'application/x-ndjson',
      kind === 'project',
    );
  const exportCsv = () => save(() => ipc.auditRecordsCsv(scope, asked), `${base}-ledger-records-${fileStamp()}.csv`, 'text/csv', kind === 'project');
  const exportChanges = () => save(() => ipc.changeExport('md'), `${slug(projectName)}-config-changes-${fileStamp()}.md`, 'text/markdown', true);

  const scopes: Kind[] = where === 'project' ? ['project', 'workspace', 'app'] : ['app', 'workspace'];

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
        {/* What and where on one line, when on the next: two dates side by side. */}
        <div className="cv-audit-filters" data-region="audit-filters">
          <div className="cv-row">
            <label className="cv-field cv-field-narrow">
              <span className="cv-field-label">{t('audit.kind')}</span>
              <select className="cv-input" data-field="audit-kind" value={filter.kind} onChange={(e) => setFilter({ ...filter, kind: e.target.value })}>
                <option value="">{t('audit.allKinds')}</option>
                {(listing?.kinds ?? []).map((k) => (
                  <option key={k} value={k}>{recordKind(k)}</option>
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
          </div>
          <div className="cv-row">
            <AnyTimeField label={t('audit.from')} field="audit-from" value={filter.from} onChange={(from) => setFilter((f) => ({ ...f, from }))} />
            <AnyTimeField label={t('audit.to')} field="audit-to" value={filter.to} onChange={(to) => setFilter((f) => ({ ...f, to }))} />
            {filtered && (
              <button type="button" className="cv-btn cv-btn-small" data-action="audit-clear-filter" onClick={() => setFilter({ kind: '', device: '', from: '', to: '' })}>
                {t('audit.clearFilter')}
              </button>
            )}
          </div>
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
                    <span className="cv-mono">{times.when(r.atMs)}</span> <strong title={r.kind}>{recordKind(r.kind)}</strong>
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

      <AuditVerify scope={scope} names={names} onRead={() => setAgain((n) => n + 1)} />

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
        </div>
        <SavedTo path={saved} />
        {kind !== 'project' && <p className="cv-help" data-hint="audit-changes-where">{t('audit.changesWhere')}</p>}
      </div>
      {where === 'project' && <SyslogForwarding projectId={projectId} />}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </section>
  );
}
