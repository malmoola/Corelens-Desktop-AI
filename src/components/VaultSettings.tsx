import { useStore } from '../state/store';
import { useEffect, useState } from 'react';

import { ipc, isDesktop, type CredentialSummary, type CredentialUse, type VaultStatus } from '../lib/ipc';
import { dtg } from '../lib/dtg';
import { saveExport, slug } from '../lib/exports';
import { t } from '../i18n';
import { UNASSIGNED, workspaceOf } from '../lib/workspaces';

/**
 * Saved credentials, and the passphrase that protects them.
 *
 * Credentials are encrypted with a key derived from a passphrase that is never
 * stored, so forgetting it means re-entering them — there is no recovery path,
 * because a recovery path is a second way in.
 *
 * A stored secret is never shown again — not here, not anywhere. It is
 * visible while it is typed; after that the only things to do with it are use
 * it and replace it.
 *
 * `scope` is where this is drawn. On the start screen (`machine`) it is the
 * vault alone: its passphrase, its lock, whether this computer opens it. No
 * login is listed there, because a login belongs to a project. Inside a
 * project (`project`) it is that project's logins and no other's.
 */
export function VaultSettings({ scope }: { scope: 'machine' | 'project' }) {
  const inProject = scope === 'project';
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [credentials, setCredentials] = useState<CredentialSummary[]>([]);
  const [passphrase, setPassphrase] = useState('');
  const [confirmPassphrase, setConfirmPassphrase] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  // The saved login whose Delete was pressed and not yet answered.
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  // The use log, for one credential or all of them: the open project's,
  // or its workspace's (every use of the workspace's logins, from any of
  // its projects or from none).
  const [usage, setUsage] = useState<CredentialUse[] | null>(null);
  const [usageFor, setUsageFor] = useState('');
  const [usageOf, setUsageOf] = useState<'project' | 'workspace'>('project');
  const loadUsage = (id: string, of: 'project' | 'workspace' = usageOf) => {
    setUsageFor(id);
    setUsageOf(of);
    void ipc.listCredentialUse(id || undefined, 500, of === 'workspace').then(setUsage).catch((e: unknown) => setProblem(String(e)));
  };
  // The whole log of the open project, or of its workspace, for a program
  // or a spreadsheet.
  const projectName = useStore((st) => st.meta?.name ?? 'project');
  const exportUsage = async (format: 'csv' | 'json') => {
    setProblem(null);
    try {
      const ofWorkspace = usageOf === 'workspace' && !!workspace;
      const text = await ipc.exportCredentialUse(format, ofWorkspace);
      const name = ofWorkspace ? `${slug(workspace.name)}-workspace` : slug(projectName);
      await saveExport(`${name}-credential-use.${format}`, text, format === 'csv' ? 'text/csv' : 'application/json');
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  // The workspace the open project is in. A login can be kept for every
  // project of a customer's workspace, never for Unassigned, which is no
  // customer's.
  const projectId = useStore((st) => st.meta?.id ?? '');
  const [workspace, setWorkspace] = useState<{ id: string; name: string } | null>(null);
  useEffect(() => {
    if (!inProject || !projectId) return;
    let live = true;
    void ipc.listWorkspaces().then((tree) => {
      if (!live) return;
      const id = workspaceOf(tree, projectId);
      const w = tree.workspaces.find((x) => x.id === id);
      setWorkspace(w && !w.unassigned && w.id !== UNASSIGNED ? { id: w.id, name: w.name } : null);
    }).catch(() => live && setWorkspace(null));
    return () => { live = false; };
  }, [inProject, projectId]);
  // Whose a login is saved as: this project's, or its workspace's.
  const [owner, setOwner] = useState<'project' | 'workspace'>('project');
  // The login being replaced, when the form was opened from a row.
  const [editing, setEditing] = useState<CredentialSummary | null>(null);

  // Adding a credential.
  const [adding, setAdding] = useState(false);
  const [label, setLabel] = useState('');
  const [kind, setKind] = useState<'ssh' | 'snmp' | 'meraki' | 'api' | 'panos_api'>('ssh');
  // A device's API login of either kind: a port, no second secret.
  const isApi = kind === 'api' || kind === 'panos_api';
  const [username, setUsername] = useState('');
  const [secret, setSecret] = useState('');
  const [secondSecret, setSecondSecret] = useState('');
  // An API login's HTTPS port, kept as its `detail`; blank is 443.
  const [apiPort, setApiPort] = useState('');

  // The logins the workspace keeps for all its projects, moved as a file
  // sealed under a passphrase of its own. Sealing and opening are done in
  // Rust; the page sees the passphrase it was typed and the sealed text.
  const [workspaceFile, setWorkspaceFile] = useState<'export' | 'import' | null>(null);
  const [filePassphrase, setFilePassphrase] = useState('');
  const [filePassphraseAgain, setFilePassphraseAgain] = useState('');
  // This vault's own passphrase, which the export asks for again: an open
  // vault, perhaps opened from the keychain, is not enough.
  const [vaultPassphraseAgain, setVaultPassphraseAgain] = useState('');
  const [importing, setImporting] = useState<{ name: string; contents: string } | null>(null);
  const [fileBusy, setFileBusy] = useState(false);
  const closeWorkspaceFile = () => {
    setWorkspaceFile(null);
    setFilePassphrase('');
    setFilePassphraseAgain('');
    setVaultPassphraseAgain('');
    setImporting(null);
  };
  const exportWorkspaceLogins = async () => {
    setProblem(null);
    setMessage(null);
    if (filePassphrase !== filePassphraseAgain) {
      setProblem(t('vaultSettings.passphrasesDiffer'));
      return;
    }
    setFileBusy(true);
    try {
      // Where first: a cancelled dialog seals and exports nothing. Rust
      // then seals the logins and writes the file itself.
      const target = await ipc.pickExportTarget(`${slug(workspace?.name ?? 'workspace')}-logins.json`);
      if (target) {
        const count = await ipc.exportWorkspaceVault(vaultPassphraseAgain, filePassphrase, target.token);
        setMessage(t('vaultSettings.workspaceExported', { count }));
        closeWorkspaceFile();
      }
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setFileBusy(false);
    }
  };
  const chooseWorkspaceLogins = async () => {
    setProblem(null);
    try {
      const path = await ipc.pickWorkspaceLoginsFile();
      if (!path) return;
      setImporting({ name: path.split(/[\\/]/).pop() ?? path, contents: await ipc.readImport(path) });
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };
  const importWorkspaceLogins = async () => {
    if (!importing) return;
    setProblem(null);
    setMessage(null);
    setFileBusy(true);
    try {
      const got = await ipc.importWorkspaceVault(importing.contents, filePassphrase);
      useStore.getState().bumpVault();
      setMessage(t('vaultSettings.workspaceImported', { count: got.count, name: workspace?.name ?? '' }));
      closeWorkspaceFile();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setFileBusy(false);
    }
  };

  const refresh = () => {
    void ipc.vaultStatus().then(setStatus).catch(() => setStatus(null));
    if (inProject) void ipc.listCredentials().then(setCredentials).catch(() => setCredentials([]));
  };

  // Again whenever a login is saved or deleted anywhere in the project.
  const vaultRevision = useStore((st) => st.vaultRevision);
  useEffect(() => {
    void ipc.vaultStatus().then(setStatus).catch(() => setStatus(null));
    if (inProject) void ipc.listCredentials().then(setCredentials).catch(() => setCredentials([]));
  }, [inProject, vaultRevision]);

  const act = (p: Promise<unknown>, done: string) => {
    setProblem(null);
    void p
      .then(() => {
        setMessage(done);
        setPassphrase('');
        setConfirmPassphrase('');
        refresh();
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  const create = () => {
    if (passphrase !== confirmPassphrase) {
      setProblem('The two passphrases do not match.');
      return;
    }
    act(ipc.createVault(passphrase), 'Vault created and unlocked for this session.');
  };

  const save = () => {
    act(
      ipc
        .saveCredential({
          label: label.trim(),
          kind,
          // Only what the kind shows — a Meraki key has no user, and
          // an API login no second secret.
          username: kind === 'meraki' || kind === 'panos_api' ? '' : username.trim(),
          secret,
          secondSecret: kind === 'ssh' || kind === 'snmp' ? secondSecret || undefined : undefined,
          detail: isApi && apiPort.trim() ? apiPort.trim() : undefined,
          // Said only where the person could choose: a replaced login
          // keeps its owner unless the choice is changed, and Unassigned
          // has no workspace to share with.
          ...(editing ? { id: editing.id } : {}),
          ...(workspace ? { forWorkspace: owner === 'workspace' } : {}),
        })
        .then(() => {
          useStore.getState().bumpVault();
          setAdding(false);
          setEditing(null);
          setOwner('project');
          setLabel('');
          setUsername('');
          setSecret('');
          setSecondSecret('');
          setApiPort('');
        }),
      editing ? t('vaultSettings.replaced') : 'Saved.',
    );
  };

  if (!isDesktop || !status) return null;

  return (
    <section className="cv-vault">
      <h2>{t('vaultSettings.savedCredentials')}</h2>

      {!status.exists ? (
        <>
          <p className="cv-help">
            Typing credentials for each run is the default and needs nothing set up. A vault is
            for the other case — backing up ninety devices without sitting through it, or not
            retyping the same enable password all day.
          </p>
          <p className="cv-help">
            Credentials are encrypted with a key derived from a passphrase that is never stored. Forget it and you re-enter the credentials; there is no recovery, because a recovery path is a second way in.
          </p>
          <div className="cv-discover-form">
            <label className="cv-field">
              <span>Passphrase (at least {status.minimumPassphrase} characters)</span>
              <input className="cv-input" type="password" value={passphrase} autoComplete="new-password"
                onChange={(e) => setPassphrase(e.target.value)} />
            </label>
            <label className="cv-field">
              <span>{t('vaultSettings.again')}</span>
              <input className="cv-input" type="password" value={confirmPassphrase}
                autoComplete="new-password" onChange={(e) => setConfirmPassphrase(e.target.value)} />
            </label>
            <button type="button" className="cv-btn cv-btn-start" onClick={create}
              disabled={passphrase.length < status.minimumPassphrase}>
              {t('vaultSettings.createVault')}
            </button>
          </div>
        </>
      ) : !status.unlocked ? (
        <>
          <p className="cv-help">
            {inProject ? t('vaultSettings.lockedWith', { count: status.credentials }) : t('vaultSettings.locked')}
          </p>
          <div className="cv-discover-form">
            <label className="cv-field">
              <span>{t('vaultSettings.passphrase')}</span>
              <input className="cv-input" type="password" value={passphrase} autoComplete="current-password"
                onChange={(e) => setPassphrase(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && act(ipc.unlockVault(passphrase), 'Unlocked.')} />
            </label>
            <button type="button" className="cv-btn cv-btn-start"
              onClick={() => act(ipc.unlockVault(passphrase), 'Unlocked.')} disabled={!passphrase}>
              Unlock
            </button>
          </div>
        </>
      ) : (
        <>
          <div className="cv-vault-bar">
            <span className="cv-help">
              {inProject ? t('vaultSettings.unlockedWith', { count: credentials.length }) : t('vaultSettings.unlocked')}
            </span>
            <button type="button" className="cv-btn cv-btn-small"
              onClick={() => act(ipc.lockVault(), 'Locked.')}>
              Lock
            </button>
            {/* Opt-in, per machine. */}
            <label className="cv-check cv-check-inline" title={t('vaultSettings.theKeyThatOpens')}>
              <input type="checkbox" checked={Boolean(status.keptInKeychain)}
                onChange={(e) => act(e.target.checked ? ipc.rememberVaultKey() : ipc.forgetVaultKey(),
                  e.target.checked ? 'The vault will open by itself on this computer.' : 'The key is no longer kept; the passphrase is needed again.')} />
              {t('vaultSettings.openByItselfOn')}
            </label>
            {inProject && (
              <button type="button" className="cv-btn cv-btn-small" data-action="add-credential" onClick={() => { setEditing(null); setOwner('project'); setAdding((a) => !a); }}>
                {adding ? 'Cancel' : 'Add credential'}
              </button>
            )}
          </div>
          {!inProject && <p className="cv-help" data-region="logins-live-in-projects">{t('vaultSettings.inProjects')}</p>}

          {inProject && adding && (
            <div className="cv-discover-form cv-vault-add">
              {workspace && (
                <label className="cv-field cv-field-narrow">
                  <span>{t('vaultSettings.keptFor')}</span>
                  <select className="cv-input" value={owner} data-field="login-owner"
                    onChange={(e) => setOwner(e.target.value as 'project' | 'workspace')}>
                    <option value="project">{t('vaultSettings.thisProject')}</option>
                    <option value="workspace">{t('vaultSettings.everyProjectOf', { name: workspace.name })}</option>
                  </select>
                </label>
              )}
              {editing?.forWorkspace && owner === 'project' && (
                <p className="cv-help" data-region="moves-out-of-workspace">
                  {t('vaultSettings.movesOut', { name: editing.label, workspace: workspace?.name ?? '' })}
                </p>
              )}
              {owner === 'workspace' && workspace && (
                <p className="cv-help" data-region="shared-with-workspace">
                  {t('vaultSettings.sharedWith', { workspace: workspace.name })}
                </p>
              )}
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.name')}</span>
                <input className="cv-input" value={label} placeholder={t('vaultSettings.coreSwitches')}
                  onChange={(e) => setLabel(e.target.value)} />
              </label>
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.for')}</span>
                <select className="cv-input" value={kind}
                  onChange={(e) => setKind(e.target.value as 'ssh' | 'snmp' | 'meraki' | 'api' | 'panos_api')}>
                  <option value="ssh">{t('vaultSettings.ssh')}</option>
                  <option value="snmp">{t('vaultSettings.snmp')}</option>
                  {/* A Dashboard API key is a secret like any other,
                      so it is sealed by the same vault rather than getting a
                      store of its own. */}
                  <option value="meraki">{t('vaultSettings.merakiApiKey')}</option>
                  {/* A device's or an FMC's REST login — a username and
                      password, or a token alone with the username blank. */}
                  <option value="api">{t('vaultSettings.apiLogin')}</option>
                  {/* A Palo Alto's XML API key, sent to Palo Alto firewalls
                      only, as a REST login is never sent to them. */}
                  <option value="panos_api">{t('vaultSettings.panosApiKey')}</option>
                </select>
              </label>
              {kind !== 'meraki' && kind !== 'panos_api' && (
                <label className="cv-field cv-field-narrow">
                  <span>{kind === 'snmp' ? 'v3 user (blank for v2c)' : kind === 'api' ? t('vaultSettings.apiUser') : 'Username'}</span>
                  <input className="cv-input" value={username} autoComplete="off"
                    onChange={(e) => setUsername(e.target.value)} />
                </label>
              )}
              <label className="cv-field cv-field-narrow">
                <span>{kind === 'snmp' ? 'Community or auth password' : kind === 'meraki' ? 'API key' : kind === 'panos_api' ? t('vaultSettings.panosApiKeySecret') : kind === 'api' ? t('vaultSettings.apiSecret') : 'Password'}</span>
                <input className="cv-input" type="password" value={secret} autoComplete="off"
                  onChange={(e) => setSecret(e.target.value)} />
              </label>
              {isApi && (
                <label className="cv-field cv-field-narrow">
                  <span>{t('vaultSettings.apiPort')}</span>
                  <input className="cv-input" inputMode="numeric" value={apiPort} placeholder="443" autoComplete="off"
                    data-field="api-port" onChange={(e) => setApiPort(e.target.value.replace(/[^0-9]/g, '').slice(0, 5))} />
                </label>
              )}
              {kind !== 'meraki' && !isApi && (
                <label className="cv-field cv-field-narrow">
                  <span>{kind === 'snmp' ? 'Privacy password' : 'Enable password'}</span>
                  <input className="cv-input" type="password" value={secondSecret} autoComplete="off"
                    onChange={(e) => setSecondSecret(e.target.value)} />
                </label>
              )}
              <button type="button" className="cv-btn cv-btn-start" onClick={save}
                disabled={!label.trim() || !secret || (isApi && apiPort !== '' && (Number(apiPort) < 1 || Number(apiPort) > 65535))}>
                Save
              </button>
            </div>
          )}

          {inProject && workspace && (
            <div className="cv-hostkey-actions" data-region="workspace-vault-export">
              {credentials.some((c) => c.forWorkspace) && (
                <button type="button" className="cv-btn cv-btn-small" data-action="workspace-vault-export"
                  aria-expanded={workspaceFile === 'export'}
                  onClick={() => { setMessage(null); if (workspaceFile === 'export') closeWorkspaceFile(); else { closeWorkspaceFile(); setWorkspaceFile('export'); } }}>
                  {t('vaultSettings.exportWorkspace', { name: workspace.name })}
                </button>
              )}
              <button type="button" className="cv-btn cv-btn-small" data-action="workspace-vault-import"
                aria-expanded={workspaceFile === 'import'}
                onClick={() => { setMessage(null); if (workspaceFile === 'import') closeWorkspaceFile(); else { closeWorkspaceFile(); setWorkspaceFile('import'); } }}>
                {t('vaultSettings.importWorkspace', { name: workspace.name })}
              </button>
            </div>
          )}

          {inProject && workspace && workspaceFile === 'export' && (
            <div className="cv-discover-form cv-vault-add" data-region="workspace-vault-export-form">
              <p className="cv-help" data-region="workspace-export-note">{t('vaultSettings.exportWorkspaceNote', { name: workspace.name })}</p>
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.exportVaultPassphrase')}</span>
                <input className="cv-input" type="password" value={vaultPassphraseAgain} autoComplete="current-password"
                  data-field="export-vault-passphrase" onChange={(e) => setVaultPassphraseAgain(e.target.value)} />
              </label>
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.exportPassphrase', { count: status.minimumPassphrase })}</span>
                <input className="cv-input" type="password" value={filePassphrase} autoComplete="new-password"
                  data-field="export-passphrase" onChange={(e) => setFilePassphrase(e.target.value)} />
              </label>
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.again')}</span>
                <input className="cv-input" type="password" value={filePassphraseAgain} autoComplete="new-password"
                  data-field="export-passphrase-again" onChange={(e) => setFilePassphraseAgain(e.target.value)} />
              </label>
              <button type="button" className="cv-btn cv-btn-start" data-action="workspace-vault-export-save"
                disabled={fileBusy || !vaultPassphraseAgain || filePassphrase.length < status.minimumPassphrase || !filePassphraseAgain}
                onClick={() => void exportWorkspaceLogins()}>
                {t('vaultSettings.exportIt')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" onClick={closeWorkspaceFile}>
                {t('vaultSettings.cancel')}
              </button>
            </div>
          )}

          {inProject && workspace && workspaceFile === 'import' && (
            <div className="cv-discover-form cv-vault-add" data-region="workspace-vault-import-form">
              <p className="cv-help">{t('vaultSettings.importWorkspaceNote', { name: workspace.name })}</p>
              <button type="button" className="cv-btn cv-btn-small" data-action="workspace-vault-choose"
                onClick={() => void chooseWorkspaceLogins()}>
                {t('vaultSettings.chooseFile')}
              </button>
              {importing && <span className="cv-help" data-region="workspace-vault-file">{t('vaultSettings.chosenFile', { name: importing.name })}</span>}
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.importPassphrase')}</span>
                <input className="cv-input" type="password" value={filePassphrase} autoComplete="off"
                  data-field="import-passphrase" onChange={(e) => setFilePassphrase(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && importing && filePassphrase && !fileBusy && void importWorkspaceLogins()} />
              </label>
              <button type="button" className="cv-btn cv-btn-start" data-action="workspace-vault-import-save"
                disabled={fileBusy || !importing || !filePassphrase}
                onClick={() => void importWorkspaceLogins()}>
                {t('vaultSettings.importIt')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" onClick={closeWorkspaceFile}>
                {t('vaultSettings.cancel')}
              </button>
            </div>
          )}

          {inProject && credentials.length > 0 && (
            <table className="cv-table cv-vault-table">
              <thead>
                <tr>
                  <th>{t('vaultSettings.name')}</th>
                  <th>{t('vaultSettings.for')}</th>
                  <th>{t('vaultSettings.user')}</th>
                  {workspace && <th>{t('vaultSettings.keptFor')}</th>}
                  <th />
                </tr>
              </thead>
              <tbody>
                {credentials.map((c) => (
                  <tr key={c.id}>
                    <td>{c.label}</td>
                    <td>{c.kind === 'panos_api' ? t('vaultSettings.panosApiKind') : c.kind.toUpperCase()}</td>
                    <td className="cv-mono">{c.username || '—'}</td>
                    {workspace && (
                      <td data-owner={c.forWorkspace ? 'workspace' : 'project'}>
                        {c.forWorkspace ? t('vaultSettings.everyProjectOf', { name: workspace.name }) : t('vaultSettings.thisProject')}
                      </td>
                    )}
                    <td>
                      {/* Asked first, as discarding the vault is: one click
                          used to take the login out of the vault, and what
                          is deleted there cannot be had back. */}
                      {confirmDelete === c.id ? (
                        <>
                          <span className="cv-help">{t('vaultSettings.deleteAsk', { name: c.label })} </span>
                          <button type="button" className="cv-btn cv-btn-small" onClick={() => setConfirmDelete(null)}>
                            {t('vaultSettings.keepIt')}
                          </button>{' '}
                          <button type="button" className="cv-btn cv-btn-small cv-btn-danger"
                            onClick={() => { setConfirmDelete(null); act(ipc.deleteCredential(c.id).then(() => useStore.getState().bumpVault()), 'Deleted.'); }}>
                            {t('vaultSettings.deleteIt')}
                          </button>
                        </>
                      ) : (
                        <>
                          <button type="button" className="cv-btn cv-btn-small" data-action="replace-credential"
                            onClick={() => {
                              setMessage(null);
                              setEditing(c);
                              setLabel(c.label);
                              setKind(c.kind as typeof kind);
                              setUsername(c.username);
                              setSecret('');
                              setSecondSecret('');
                              setApiPort(c.detail);
                              setOwner(c.forWorkspace ? 'workspace' : 'project');
                              setAdding(true);
                            }}>
                            {t('vaultSettings.replace')}
                          </button>{' '}
                          <button type="button" className="cv-btn cv-btn-small"
                            onClick={() => { setMessage(null); setConfirmDelete(c.id); }}>
                            Delete
                          </button>
                        </>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </>
      )}

      {inProject && credentials.length > 0 && (
        <details className="cv-credential-use" onToggle={(e) => { if ((e.currentTarget as HTMLDetailsElement).open && !usage) loadUsage(''); }}>
          <summary>{t('vaultSettings.whereTheyWereUsed')}</summary>
          <p className="cv-help">
            {t('vaultSettings.everyTimeASaved')}
          </p>
          {workspace && (
            <p className="cv-help" data-region="use-log-scope" data-of={usageOf}>
              {t(usageOf === 'workspace' ? 'vaultSettings.useLogWorkspace' : 'vaultSettings.useLogScope', { name: workspace.name })}
            </p>
          )}
          <div className="cv-discover-actions">
            {workspace && (
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.useLogOf')}</span>
                <select className="cv-input" data-field="use-log-of" value={usageOf}
                  onChange={(e) => loadUsage('', e.target.value === 'workspace' ? 'workspace' : 'project')}>
                  <option value="project">{t('vaultSettings.useLogOfProject')}</option>
                  <option value="workspace">{t('vaultSettings.useLogOfWorkspace', { name: workspace.name })}</option>
                </select>
              </label>
            )}
            <label className="cv-field cv-field-narrow">
              <span>{t('vaultSettings.credential')}</span>
              <select className="cv-input" data-field="use-log-credential" value={usageFor} onChange={(e) => loadUsage(e.target.value)}>
                <option value="">{t('vaultSettings.all')}</option>
                {credentials.filter((c) => usageOf !== 'workspace' || c.forWorkspace).map((c) => <option key={c.id} value={c.id}>{c.label}</option>)}
              </select>
            </label>
            <button type="button" className="cv-btn cv-btn-small" data-action="credential-use-clear" disabled={!usage?.length}
              onClick={() => act(ipc.clearCredentialUse(usageOf === 'workspace' && !!workspace).then(() => setUsage([])), 'The use log is cleared.')}>
              {t('vaultSettings.clearTheLog')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" data-action="credential-use-export-csv" disabled={!usage?.length}
              onClick={() => void exportUsage('csv')}>
              {t('vaultSettings.exportCsv')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" data-action="credential-use-export-json" disabled={!usage?.length}
              onClick={() => void exportUsage('json')}>
              {t('vaultSettings.exportJson')}
            </button>
          </div>
          {usage && usage.length === 0 && <p className="cv-help">{t('vaultSettings.nothingYet')}</p>}
          {usage && usage.length > 0 && (
            <table className="cv-table cv-vault-table">
              <thead>
                <tr><th>{t('vaultSettings.credential')}</th><th>{t('vaultSettings.for')}</th><th>{t('vaultSettings.device')}</th><th>{t('vaultSettings.lastUsed')}</th><th>{t('vaultSettings.times')}</th></tr>
              </thead>
              <tbody>
                {usage.map((u, i) => (
                  <tr key={`${u.credentialId}-${u.lastMs}-${i}`}>
                    <td>{credentials.find((c) => c.id === u.credentialId)?.label ?? (u.label ? `${u.label} (deleted)` : 'Deleted credential')}</td>
                    <td>{u.purpose}</td>
                    <td className="cv-mono">{u.target}</td>
                    <td className="cv-mono">{dtg(u.lastMs)}</td>
                    <td>{u.uses}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </details>
      )}

      {!inProject && (status.unownedCredentials ?? 0) > 0 && (
        <div className="cv-hostkey-actions" data-region="unowned-logins">
          <span className="cv-help">{t('vaultSettings.unowned', { count: status.unownedCredentials ?? 0 })}</span>
          <button type="button" className="cv-btn cv-btn-small cv-btn-danger" data-action="delete-unowned"
            onClick={() => act(ipc.deleteUnownedCredentials(), t('vaultSettings.unownedGone'))}>
            {t('vaultSettings.deleteUnowned')}
          </button>
        </div>
      )}

      {!inProject && status.exists && (
        <div className="cv-hostkey-actions">
          {confirmDiscard ? (
            <>
              <span className="cv-help">
                Discard the vault and all {t('plural.credential', { count: status.allCredentials ?? status.credentials })} — every project's? Without the passphrase they cannot be read,
                so there is nothing to keep. This cannot be undone.
              </span>
              <button type="button" className="cv-btn cv-btn-small" onClick={() => setConfirmDiscard(false)}>
                {t('vaultSettings.keepThem')}
              </button>
              <button type="button" className="cv-btn cv-btn-small cv-btn-danger"
                onClick={() => { setConfirmDiscard(false); act(ipc.discardVault(), 'Vault discarded.'); }}>
                {t('vaultSettings.discardEverything')}
              </button>
            </>
          ) : (
            <button type="button" className="cv-btn cv-btn-small"
              onClick={() => { setMessage(null); setConfirmDiscard(true); }}>
              {t('vaultSettings.forgotThePassphraseStart')}
            </button>
          )}
        </div>
      )}

      {problem && <p className="cv-discover-problem cv-hostkey-message">{problem}</p>}
      {message && !problem && <p className="cv-help cv-hostkey-message">{message}</p>}
    </section>
  );
}
