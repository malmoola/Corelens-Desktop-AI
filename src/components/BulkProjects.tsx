/**
 * The start screen's Export projects and Import projects: several projects
 * at once, in the three forms a project offers inside it and nothing else.
 */
import { useState } from 'react';

import { BULK_FORMS, exportProjects, importProjects, loginsNotOpened, type BulkForm, type ImportOutcome, type NotOpened, type ReadFile } from '../lib/bulkProjects';
import type { ImportTarget } from '../lib/ipc';
import { importOrigin, readStamp } from '../lib/workspaces';
import { useStore } from '../state/store';
import { t } from '../i18n';
import { useVaultState, VaultForImport } from './VaultGate';
import { ImportWorkspaceDialog } from './Workspaces';
import { problemText } from '../lib/problem';

const said = (e: unknown) => (problemText(e));

/** Ticks a project into or out of the export. */
const toggled = (set: ReadonlySet<string>, id: string, on: boolean) => {
  const next = new Set(set);
  if (on) next.add(id);
  else next.delete(id);
  return next;
};

/** Export projects: which, in which form, then one folder. */
export function BulkExport({ onClose }: { onClose: () => void }) {
  const projects = useStore((s) => s.projects);
  const [picked, setPicked] = useState<ReadonlySet<string>>(() => new Set(projects.filter((p) => !p.archived).map((p) => p.id)));
  const [form, setForm] = useState<BulkForm>('package');
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const ids = projects.filter((p) => picked.has(p.id)).map((p) => p.id);
  const run = () => {
    setBusy(true);
    setNote(null);
    setProblem(null);
    void exportProjects(ids, form, useStore.getState().settings.exportFolder || null)
      .then((done) => {
        if (done) setNote(t('bulk.exported', { count: done.written.length, folder: done.folder }));
      })
      .catch((e: unknown) => setProblem(said(e)))
      .finally(() => setBusy(false));
  };
  return (
    <section className="cv-welcome-section" data-region="bulk-export" aria-label={t('bulk.exportTitle')}>
      <h2>{t('bulk.exportTitle')}</h2>
      <fieldset className="cv-fieldset" data-field="bulk-form">
        <legend>{t('bulk.formLegend')}</legend>
        {BULK_FORMS.map((f) => (
          <label key={f} className="cv-check">
            <input type="radio" name="bulk-form" value={f} checked={form === f} onChange={() => setForm(f)} />
            {t(`bulk.form.${f}`)}
          </label>
        ))}
        <p className="cv-help" data-hint="bulk-form">{t(`bulk.formHint.${form}`)}</p>
      </fieldset>
      <div className="cv-bulk-list" data-region="bulk-projects">
        <label className="cv-check">
          <input type="checkbox" data-field="bulk-all" checked={projects.length > 0 && picked.size === projects.length}
            onChange={(e) => setPicked(e.target.checked ? new Set(projects.map((p) => p.id)) : new Set())} />
          {t('bulk.everyProject')}
        </label>
        {projects.map((p) => (
          <label key={p.id} className="cv-check" data-project={p.id}>
            <input type="checkbox" data-field="bulk-project" checked={picked.has(p.id)} onChange={(e) => setPicked(toggled(picked, p.id, e.target.checked))} />
            {p.name}{p.archived ? ` (${t('bulk.archived')})` : ''}
          </label>
        ))}
      </div>
      <div className="cv-welcome-actions">
        <button type="button" className="cv-btn cv-btn-start" data-action="bulk-export-run" disabled={busy || ids.length === 0} onClick={run}>
          {t('bulk.exportRun', { count: ids.length })}
        </button>
        <button type="button" className="cv-btn" onClick={onClose}>{t('bulk.close')}</button>
      </div>
      {note && <p className="cv-help" role="status" data-hint="bulk-exported">{note}</p>}
      {problem && <p className="cv-error" role="alert">{problem}</p>}
    </section>
  );
}

/** Import projects: several files already read, one passphrase for any
 *  logins, one workspace for them all, none of the projects opened. */
export function BulkImport({ files, onClose, folderId }: { files: ReadFile[]; onClose: () => void; folderId: string | null }) {
  const [passphrase, setPassphrase] = useState('');
  const [placing, setPlacing] = useState(false);
  const [outcome, setOutcome] = useState<ImportOutcome[] | null>(null);
  // The logins the passphrase does not open, found before anything is made.
  const [notOpened, setNotOpened] = useState<NotOpened | null>(null);
  const [trying, setTrying] = useState(false);
  // This computer's own vault, which the logins go into. Shut, it refuses
  // every passphrase, so it is asked for before one is tried.
  const { vault, refresh } = useVaultState();
  const [vaultFirst, setVaultFirst] = useState(false);
  const readable = files.filter((f) => f.pkg);
  const withLogins = readable.filter((f) => f.pkg?.vault).length;
  const start = async () => {
    if (trying || readable.length === 0) return;
    setNotOpened(null);
    setVaultFirst(false);
    if (withLogins > 0 && passphrase) {
      setTrying(true);
      try {
        if (!(await refresh()).unlocked) {
          setVaultFirst(true);
          return;
        }
        const left = await loginsNotOpened(readable, passphrase);
        if (left) {
          setNotOpened(left);
          return;
        }
      } finally {
        setTrying(false);
      }
    }
    setPlacing(true);
  };
  const bring = async (target: ImportTarget) => {
    const done = await importProjects(files, target, passphrase, folderId);
    setPlacing(false);
    setPassphrase('');
    setOutcome(done);
    await useStore.getState().refreshProjects();
  };
  // Where they come from, said once for them all.
  const origin = importOrigin(readable.map((f) => readStamp(f.pkg?.workspace)));
  return (
    <section className="cv-welcome-section" data-region="bulk-import" aria-label={t('bulk.importTitle')}>
      <h2>{t('bulk.importTitle')}</h2>
      {!outcome && (
        <>
          <ul className="cv-bulk-files" data-region="bulk-files">
            {files.map((f) => (
              <li key={f.path} data-readable={f.pkg ? 'yes' : 'no'}>
                {f.pkg ? f.pkg.meta.name : f.path}{f.pkg?.vault ? `; ${t('bulk.carriesLogins')}` : ''}{f.problem ? `; ${t('bulk.notAProject', { why: f.problem })}` : ''}
              </li>
            ))}
          </ul>
          {withLogins > 0 && (
            <label className="cv-field">
              <span>{t('bulk.passphrase', { count: withLogins })}</span>
              <input className="cv-input" type="password" autoComplete="off" data-field="bulk-passphrase" value={passphrase} disabled={trying}
                onChange={(e) => { setPassphrase(e.target.value); setNotOpened(null); }}
                onKeyDown={(e) => { if (e.key === 'Enter') void start(); }} />
              <span className="cv-help">{t('bulk.passphraseHint')}</span>
            </label>
          )}
          {notOpened && <p className="cv-error" role="alert">{t('bulk.notOpened', { names: notOpened.names.join(', '), why: notOpened.why })}</p>}
          {vaultFirst && <VaultForImport vault={vault} onOpened={() => void start()} onCancel={() => setVaultFirst(false)} />}
          <div className="cv-welcome-actions">
            <button type="button" className="cv-btn cv-btn-start" data-action="bulk-import-run" disabled={readable.length === 0 || trying} onClick={() => void start()}>
              {t('bulk.importRun', { count: readable.length })}
            </button>
            {(notOpened || vaultFirst) && (
              <button type="button" className="cv-btn" data-action="bulk-import-without" onClick={() => { setNotOpened(null); setVaultFirst(false); setPlacing(true); }}>
                {t('bulk.importWithout')}
              </button>
            )}
            <button type="button" className="cv-btn" onClick={onClose}>{t('bulk.close')}</button>
          </div>
        </>
      )}
      {placing && (
        <ImportWorkspaceDialog projectName={t('bulk.projectsCount', { count: readable.length })} title={t('bulk.workspaceTitle', { count: readable.length })} stamp={origin.stamp}
          count={readable.length} mixed={origin.mixed} unstamped={origin.unstamped}
          onCancel={() => setPlacing(false)} bring={bring} />
      )}
      {outcome && (
        <>
          <ul className="cv-bulk-files" data-region="bulk-imported">
            {outcome.map((o, i) => (
              <li key={`${o.file}-${i}`} data-imported={o.name ? 'yes' : 'no'}>
                {o.name === null
                  ? t('bulk.notImported', { file: o.file, why: o.problem ?? t('problem.unexpectedWhy') })
                  : o.credentials > 0 ? t('bulk.importedWith', { name: o.name, count: o.credentials }) : t('bulk.imported', { name: o.name })}
                {o.name !== null && o.problem ? ` ${t('bulk.credentialsLeft', { why: o.problem })}` : ''}
              </li>
            ))}
          </ul>
          <div className="cv-welcome-actions">
            <button type="button" className="cv-btn" onClick={onClose}>{t('bulk.close')}</button>
          </div>
        </>
      )}
    </section>
  );
}
