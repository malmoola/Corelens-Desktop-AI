import { useStore } from '../state/store';
import { useEffect, useState } from 'react';

import { ipc, isDesktop, type CredentialSummary, type CredentialUse, type VaultStatus } from '../lib/ipc';
import { useTimes } from './useTimes';
import { fileStamp, saveExport, slug } from '../lib/exports';
import { SavedTo } from './ShowInFolder';
import { t } from '../i18n';
import { confirmInApp } from '../lib/ask';
import { UNASSIGNED, workspaceOf } from '../lib/workspaces';
import { problemText } from '../lib/problem';
import { vaultWaitingFor } from '../lib/vaultPassphrase';
import { useSectionShown } from './settingsSection';

/** The parts of the page something can go wrong in. */
type Part = 'page' | 'add' | 'file' | 'log';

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
  const times = useTimes();
  const inProject = scope === 'project';
  const [status, setStatus] = useState<VaultStatus | null>(null);
  const [credentials, setCredentials] = useState<CredentialSummary[]>([]);
  const [passphrase, setPassphrase] = useState('');
  const [confirmPassphrase, setConfirmPassphrase] = useState('');
  // What went wrong and where it was asked for: said there, inside the form
  // or under the field it is about. Under the list of logins it was below
  // the window's edge in a project with a few of them, and the form looked
  // as if nothing had happened.
  const [problem, setWrong] = useState<{ at: Part; field?: string; text: string } | null>(null);
  const setProblem = (text: string | null, at: Part = 'page', field?: string) => setWrong(text === null ? null : { at, field, text });
  const said = (at: Part, field?: string) =>
    problem?.at === at && problem.field === field ? <p className="cv-problem cv-vault-said" role="alert">{problem.text}</p> : null;
  /** Typing in a field takes away what was said of it. */
  const typing = () => { if (problem) setWrong(null); };
  const [message, setMessage] = useState<string | null>(null);
  // The saved login whose Delete was pressed and not yet answered.
  // The use log, for one credential or all of them: the open project's,
  // or its workspace's (every use of the workspace's logins, from any of
  // its projects or from none).
  const [usage, setUsage] = useState<CredentialUse[] | null>(null);
  const [usageFor, setUsageFor] = useState('');
  const [usageOf, setUsageOf] = useState<'project' | 'workspace'>('project');
  const loadUsage = (id: string, of: 'project' | 'workspace' = usageOf) => {
    setUsageFor(id);
    setUsageOf(of);
    void ipc.listCredentialUse(id || undefined, 500, of === 'workspace').then(setUsage).catch((e: unknown) => setProblem(problemText(e), 'log'));
  };
  // The whole log of the open project, or of its workspace, for a program
  // or a spreadsheet.
  const projectName = useStore((st) => st.meta?.name ?? 'project');
  const exportFolder = useStore((st) => st.settings.exportFolder);
  const [written, setWritten] = useState<string | null>(null);
  const exportUsage = async (format: 'csv' | 'json') => {
    setProblem(null);
    setWritten(null);
    try {
      const ofWorkspace = usageOf === 'workspace' && !!workspace;
      const text = await ipc.exportCredentialUse(format, ofWorkspace);
      const name = ofWorkspace ? `${slug(workspace.name)}-workspace` : slug(projectName);
      // The workspace's log is of more projects than this one: asked for.
      setWritten(await saveExport(`${name}-credential-use-${fileStamp()}.${format}`, text, format === 'csv' ? 'text/csv' : 'application/json', ofWorkspace ? null : exportFolder));
    } catch (e) {
      setProblem(problemText(e), 'log');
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
  const [kind, setKind] = useState<'ssh' | 'windows' | 'snmp' | 'meraki' | 'api' | 'panos_api'>('ssh');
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
    setProblem(null);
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
      setProblem(t('vaultSettings.passphrasesDiffer'), 'file', 'again');
      return;
    }
    setFileBusy(true);
    try {
      // The passphrase before the place: a mistyped one is said under its
      // field, and no file has been chosen for nothing.
      try {
        await ipc.checkVaultPassphrase(vaultPassphraseAgain);
      } catch (e) {
        setProblem(problemText(e), 'file', 'vault');
        return;
      }
      // Where first: a cancelled dialog seals and exports nothing. Rust
      // then seals the logins and writes the file itself.
      const target = await ipc.pickExportTarget(`${slug(workspace?.name ?? 'workspace')}-logins.json`);
      if (target) {
        const count = await ipc.exportWorkspaceVault(vaultPassphraseAgain, filePassphrase, target.token);
        setMessage(t('vaultSettings.workspaceExported', { count }));
        closeWorkspaceFile();
      }
    } catch (e) {
      setProblem(problemText(e), 'file');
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
      setProblem(problemText(e), 'file');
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
      const name = workspace?.name ?? '';
      const differ = got.differ ?? [];
      const beside = got.beside ?? [];
      setMessage([
        got.count > 0 ? t('vaultSettings.workspaceImported', { count: got.count, name }) : t('vaultSettings.workspaceNothingNew'),
        got.already ? t('vaultSettings.workspaceAlready', { count: got.already, name }) : '',
        beside.length ? t('vaultSettings.workspaceBeside', { count: beside.length, names: beside.join(', '), name }) : '',
        differ.length ? t('vaultSettings.workspaceDiffer', { count: differ.length, names: differ.join(', '), name }) : '',
      ].filter(Boolean).join(' '));
      closeWorkspaceFile();
    } catch (e) {
      setProblem(problemText(e), 'file');
    } finally {
      setFileBusy(false);
    }
  };

  const refresh = () => {
    void ipc.vaultStatus().then(setStatus).catch(() => setStatus(null));
    if (inProject) void ipc.listCredentials().then(setCredentials).catch(() => setCredentials([]));
  };

  // Again whenever a login is saved or deleted anywhere in the project, and
  // each time the section is shown.
  const vaultRevision = useStore((st) => st.vaultRevision);
  const shown = useSectionShown(inProject ? 'credentials' : 'vault');
  useEffect(() => {
    if (!shown) return;
    void ipc.vaultStatus().then(setStatus).catch(() => setStatus(null));
    if (inProject) void ipc.listCredentials().then(setCredentials).catch(() => setCredentials([]));
  }, [inProject, vaultRevision, shown]);
  // The use log, once it has been opened: a login tried in the section
  // beside this one is a use of it.
  useEffect(() => {
    if (!shown || !usage) return;
    void ipc.listCredentialUse(usageFor || undefined, 500, usageOf === 'workspace').then(setUsage).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps -- read again when the section is shown, not when the log itself changes
  }, [shown]);

  const act = (p: Promise<unknown>, done: string, at: Part = 'page') => {
    setProblem(null);
    void p
      .then(() => {
        setMessage(done);
        setPassphrase('');
        setConfirmPassphrase('');
        // Every view of the vault reads it again: it was made, opened,
        // locked or discarded, or a login in it changed.
        useStore.getState().bumpVault();
        refresh();
      })
      .catch((e: unknown) => setProblem(problemText(e), at));
  };

  // Each of these takes away what cannot be had back, so each asks first.
  const deleteLogin = async (c: CredentialSummary) => {
    setMessage(null);
    if (!(await confirmInApp(t('vaultSettings.deleteAsk', { name: c.label }), { yes: t('vaultSettings.deleteIt'), no: t('vaultSettings.keepIt'), danger: true }))) return;
    act(ipc.deleteCredential(c.id), 'Deleted.');
  };
  const clearUseLog = async (count: number, ofWorkspace: boolean) => {
    if (!(await confirmInApp(t('vaultSettings.clearLogAsk', { count }), { yes: t('vaultSettings.clearLogYes'), no: t('ask.keep'), danger: true }))) return;
    act(ipc.clearCredentialUse(ofWorkspace).then(() => setUsage([])), 'The use log is cleared.', 'log');
  };
  const deleteUnowned = async (count: number) => {
    if (!(await confirmInApp(t('vaultSettings.unownedAsk', { count }), { yes: t('vaultSettings.deleteUnowned'), no: t('vaultSettings.keepThem'), danger: true }))) return;
    act(ipc.deleteUnownedCredentials(), t('vaultSettings.unownedGone'));
  };
  const discard = async (now: VaultStatus) => {
    setMessage(null);
    // The Meraki key is kept as a login is, and is named apart from them.
    const count = (now.allCredentials ?? now.credentials) - (now.merakiKey ? 1 : 0);
    const connections = now.managerConnections ? t('vaultSettings.discardAlsoConnections', { count: now.managerConnections }) : '';
    const meraki = now.merakiKey ? t('vaultSettings.discardAlsoMeraki') : '';
    const what = connections && meraki ? t('vaultSettings.discardAlsoBoth', { one: connections, two: meraki }) : connections || meraki;
    // With the vault open its logins can still be read and used: what is
    // lost is them, not something already lost with the passphrase.
    const asks = count === 0 ? t('vaultSettings.discardAskNone') : now.unlocked ? t('vaultSettings.discardAskOpen', { count }) : t('vaultSettings.discardAsk', { count });
    if (!(await confirmInApp(what ? `${asks} ${t('vaultSettings.discardAlso', { what })}` : asks, { yes: t(count === 0 && !what ? 'vaultSettings.discardVault' : 'vaultSettings.discardEverything'), no: t('vaultSettings.keepVault'), danger: true }))) return;
    act(ipc.discardVault(), 'Vault discarded.');
  };

  // What the last thing done was is old once a new passphrase is typed.
  const typePassphrase = (value: string) => {
    typing();
    setMessage(null);
    setPassphrase(value);
  };
  const waitingFor = vaultWaitingFor({ exists: status?.exists ?? false, minimum: status?.minimumPassphrase ?? 12, passphrase, again: confirmPassphrase });
  const create = () => {
    if (waitingFor === null) act(ipc.createVault(passphrase), 'Vault created and unlocked for this session.');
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
      'add',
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
                onChange={(e) => typePassphrase(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') create(); }} />
            </label>
            <label className="cv-field">
              <span>{t('vaultSettings.again')}</span>
              <input className="cv-input" type="password" value={confirmPassphrase}
                autoComplete="new-password" onChange={(e) => { typing(); setConfirmPassphrase(e.target.value); }}
                onKeyDown={(e) => { if (e.key === 'Enter') create(); }} />
            </label>
            <button type="button" className="cv-btn cv-btn-start" onClick={create}
              disabled={waitingFor !== null} title={waitingFor ?? undefined}>
              {t('vaultSettings.createVault')}
            </button>
          </div>
          {waitingFor && <p className="cv-help cv-vault-waiting" data-hint="vault-waiting">{waitingFor}</p>}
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
                onChange={(e) => typePassphrase(e.target.value)}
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
                  onChange={(e) => setKind(e.target.value as typeof kind)}>
                  <option value="ssh">{t('vaultSettings.ssh')}</option>
                  {/* Offered to Windows servers only: no discovery or
                      backup tries it on a network device. */}
                  <option value="windows">{t('vaultSettings.windows')}</option>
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
                  <span>{kind === 'snmp' ? 'v3 user (blank for v2c)' : kind === 'api' ? t('vaultSettings.apiUser') : kind === 'windows' ? t('vaultSettings.windowsUser') : 'Username'}</span>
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
              {(kind === 'ssh' || kind === 'snmp') && (
                <label className="cv-field cv-field-narrow">
                  <span>{kind === 'snmp' ? 'Privacy password' : 'Enable password'}</span>
                  <input className="cv-input" type="password" value={secondSecret} autoComplete="off"
                    onChange={(e) => setSecondSecret(e.target.value)} />
                </label>
              )}
              {said('add')}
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
                  data-field="export-vault-passphrase" aria-invalid={problem?.field === 'vault' || undefined}
                  onChange={(e) => { typing(); setVaultPassphraseAgain(e.target.value); }} />
              </label>
              {said('file', 'vault')}
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.exportPassphrase', { count: status.minimumPassphrase })}</span>
                <input className="cv-input" type="password" value={filePassphrase} autoComplete="new-password"
                  data-field="export-passphrase" onChange={(e) => setFilePassphrase(e.target.value)} />
              </label>
              <label className="cv-field cv-field-narrow">
                <span>{t('vaultSettings.again')}</span>
                <input className="cv-input" type="password" value={filePassphraseAgain} autoComplete="new-password"
                  data-field="export-passphrase-again" aria-invalid={problem?.field === 'again' || undefined}
                  onChange={(e) => { typing(); setFilePassphraseAgain(e.target.value); }} />
              </label>
              {said('file', 'again')}
              {said('file')}
              {filePassphrase !== '' && filePassphrase.length < status.minimumPassphrase && (
                <p className="cv-help cv-vault-waiting">{vaultWaitingFor({ exists: false, minimum: status.minimumPassphrase, passphrase: filePassphrase, again: '' })}</p>
              )}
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
                  data-field="import-passphrase" onChange={(e) => { typing(); setFilePassphrase(e.target.value); }}
                  onKeyDown={(e) => e.key === 'Enter' && importing && filePassphrase && !fileBusy && void importWorkspaceLogins()} />
              </label>
              {said('file')}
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

          {inProject && said('page')}
          {inProject && message && !problem && <p className="cv-help cv-hostkey-message" role="status">{message}</p>}
          {inProject && credentials.length > 0 && (
            <table className="cv-table cv-vault-table">
              <thead>
                <tr>
                  <th>{t('vaultSettings.name')}</th>
                  <th>{t('vaultSettings.for')}</th>
                  <th>{t('vaultSettings.user')}</th>
                  {workspace && <th>{t('vaultSettings.keptFor')}</th>}
                  <th title={t('vaultSettings.onlyWhereChosenHint')}>{t('vaultSettings.onlyWhereChosen')}</th>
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
                      {c.kind === 'ssh' && (
                        <input type="checkbox" data-field="only-where-chosen" aria-label={t('vaultSettings.onlyWhereChosenFor', { name: c.label })}
                          title={t('vaultSettings.onlyWhereChosenHint')} checked={!!c.onlyWhereChosen}
                          onChange={(e) => void ipc.credentialOnlyWhereChosen(c.id, e.target.checked).catch((err: unknown) => setProblem(problemText(err))).finally(refresh)} />
                      )}
                    </td>
                    <td>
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
                      <button type="button" className="cv-btn cv-btn-small" data-action="delete-credential"
                        onClick={() => void deleteLogin(c)}>
                        {t('vaultSettings.delete')}
                      </button>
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
              onClick={() => void clearUseLog(usage?.length ?? 0, usageOf === 'workspace' && !!workspace)}>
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
          {said('log')}
          <SavedTo path={written} />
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
                    <td className="cv-mono">{times.when(u.lastMs, false)}</td>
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
            onClick={() => void deleteUnowned(status.unownedCredentials ?? 0)}>
            {t('vaultSettings.deleteUnowned')}
          </button>
        </div>
      )}

      {!inProject && status.exists && (
        <div className="cv-hostkey-actions">
          <button type="button" className="cv-btn cv-btn-small" data-action="vault-discard"
            onClick={() => void discard(status)}>
            {t('vaultSettings.forgotThePassphraseStart')}
          </button>
        </div>
      )}

      {!(inProject && status.unlocked) && said('page')}
      {!(inProject && status.unlocked) && message && !problem && <p className="cv-help cv-hostkey-message" role="status">{message}</p>}
    </section>
  );
}
