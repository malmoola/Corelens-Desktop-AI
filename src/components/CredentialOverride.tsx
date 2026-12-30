import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import {
  looksLikeDomainAccount,
  sftpDraft,
  snmpDraft,
  snmpOverrideProblem,
  sshDraft,
  sshOverrideProblem,
  type SnmpOverride,
  type SshOverride,
} from '../lib/credentialOverride';
import { ipc, isDesktop, type CredentialSummary, type CredentialTestResult } from '../lib/ipc';
import { useStore } from '../state/store';
import { useVaultState, VaultPassphraseForm } from './VaultGate';
import { problemText } from '../lib/problem';
import { confirmInApp } from '../lib/ask';

/**
 * A username and password typed against one device, saved and cleared from the
 * device itself.
 *
 * The inspector could already point a device at a credential that was already
 * in the vault. That is the wrong half to have first: on a fresh install the
 * vault is empty, so the chooser offers nothing and the only way to give one
 * switch its own login is to leave the device, open Settings, and build a
 * credential by hand with no idea which device it was for.
 *
 * So this types it here. Save makes the vault if there is none, puts the
 * secret in it encrypted, and writes the **id** on the node — never the
 * password, which is why this survives closing the project, and why
 * the project file can be handed to somebody without handing over the login.
 * Clear takes it out of the vault and unsets the id.
 */
export function CredentialOverride({
  kind,
  device,
  testAddress,
  testPort,
  credentialId,
  onChange,
  disabled = false,
  scope = 'device',
}: {
  /** `sftp` is the server a device sends its configuration to under a
   *  backup over SNMP: a username and password, never offered to a device. */
  kind: 'ssh' | 'snmp' | 'sftp';
  /** What the device is called, which is what the saved credential is named after. */
  device: string;
  /** Where to try the login. A device knows its own; the project's
   *  settings do not, so it is typed there. */
  testAddress?: string;
  /** The device's own SSH port, for a try at its own address. */
  testPort?: number;
  credentialId: string | undefined;
  onChange: (id: string | undefined) => void;
  disabled?: boolean;
  /** What this login belongs to. The same form does both; only the
   *  words change, because "for this device" on the Settings screen would be
   *  saying the opposite of what it does. */
  scope?: 'device' | 'project';
}) {
  const { vault, refresh: refreshVault } = useVaultState();
  // Null until the list has been read, and when it could not be.
  const [saved, setSaved] = useState<CredentialSummary[] | null>(null);
  const [editing, setEditing] = useState(false);
  const [gate, setGate] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  // Does this login actually work? The address to try it against —
  // the device's own where there is one, and typed where there is not.
  const [testAt, setTestAt] = useState(testAddress ?? '');
  const [testing, setTesting] = useState(false);
  const [tested, setTested] = useState<CredentialTestResult | null>(null);

  const [ssh, setSsh] = useState<SshOverride>({ username: '', password: '', enable: '' });
  const [snmp, setSnmp] = useState<SnmpOverride>({
    version: 'v2c', community: '', user: '', auth: 'sha', authPassword: '', privacy: 'aes 256', privacyPassword: '',
  });

  const vaultRevision = useStore((s) => s.vaultRevision);
  const refresh = useCallback(
    () => ipc.listCredentials().then(setSaved).catch(() => setSaved(null)),
    [],
  );
  useEffect(() => {
    void refresh();
  }, [refresh, vaultRevision]);

  const held = credentialId ? saved?.find((c) => c.id === credentialId) : undefined;
  // Whether this is a Windows server's login is the person's to say. The
  // tick starts where the username points and is theirs once touched.
  const offersWindows = kind === 'ssh' && scope === 'device';
  const asWindows = offersWindows && (ssh.windows ?? looksLikeDomainAccount(ssh.username));
  const problemNow = kind === 'snmp' ? snmpOverrideProblem(snmp) : sshOverrideProblem(ssh);

  /** Put the secret in the vault under this device's name and keep its id. */
  const save = () => {
    if (problemNow) {
      setProblem(problemNow);
      return;
    }
    setBusy(true);
    setProblem(null);
    const draft = kind === 'ssh' ? sshDraft(device, { ...ssh, windows: asWindows }, scope === 'project') : kind === 'sftp' ? sftpDraft(device, ssh) : snmpDraft(device, snmp);
    // Replacing keeps the same record so anything else pointing at it follows;
    // a new one gets a new id.
    void ipc
      .saveCredential({ ...(held ? { id: held.id } : {}), ...draft })
      .then(async (id) => {
        await refresh();
        await refreshVault();
        useStore.getState().bumpVault();
        onChange(id);
        setEditing(false);
        setGate(false);
        setSsh({ username: '', password: '', enable: '' });
        setSnmp((s) => ({ ...s, community: '', authPassword: '', privacyPassword: '' }));
        setNote(t('cred.kept'));
      })
      .catch((e: unknown) => setProblem(problemText(e)))
      .finally(() => setBusy(false));
  };

  /** Open the vault first if it is shut, then save. */
  const saveOrGate = () => {
    if (problemNow) {
      setProblem(problemNow);
      return;
    }
    setNote(null);
    // Read the vault fresh: the rendered copy is a render behind, and the
    // other override on this same device may have just made the vault.
    void refreshVault().then((v) => {
      if (v.exists && v.unlocked) save();
      else setGate(true);
    });
  };

  /** Try it, and say which of the three things happened. */
  const test = () => {
    const at = testAt.trim();
    if (!at) {
      setProblem(t('cred.testNoAddress'));
      return;
    }
    setTesting(true);
    setProblem(null);
    setTested(null);
    void ipc
      .sshTestCredential(at, credentialId!, at === testAddress?.trim() ? testPort : undefined)
      .then(setTested)
      .catch((e: unknown) => setProblem(problemText(e)))
      .finally(() => setTesting(false));
  };

  // The password goes with it and cannot be had back, so it asks first,
  // in the window's own question as every other delete of a login does.
  const clear = async (label: string) => {
    setNote(null);
    setProblem(null);
    if (!(await confirmInApp(t('cred.clearConfirm', { label }), { yes: t('cred.clearYes'), no: t('cred.keep'), danger: true }))) return;
    setBusy(true);
    const id = credentialId!;
    await ipc
      .deleteCredential(id)
      .then(() => refresh())
      .then(() => {
        useStore.getState().bumpVault();
        onChange(undefined);
        setNote(t('cred.cleared'));
      })
      .catch((e: unknown) => setProblem(problemText(e)))
      .finally(() => setBusy(false));
  };

  if (!isDesktop) return <p className="cv-help">{t('cred.desktopOnly')}</p>;

  const fields =
    kind === 'ssh' || kind === 'sftp' ? (
      <>
        <label className="cv-field cv-field-narrow">
          <span>{t('cred.username')}</span>
          <input className="cv-input" value={ssh.username} autoComplete="off" disabled={disabled || busy}
            onChange={(e) => setSsh({ ...ssh, username: e.target.value })} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('cred.password')}</span>
          <input className="cv-input" type="password" value={ssh.password} autoComplete="new-password"
            disabled={disabled || busy} onChange={(e) => setSsh({ ...ssh, password: e.target.value })} />
        </label>
        {kind === 'ssh' && (
          <label className="cv-field cv-field-narrow">
            <span>{t('cred.enable')}</span>
            <input className="cv-input" type="password" value={ssh.enable ?? ''} autoComplete="new-password"
              disabled={disabled || busy} onChange={(e) => setSsh({ ...ssh, enable: e.target.value })} />
          </label>
        )}
        {offersWindows && (
          <label className="cv-check" title={t('cred.windowsHint')}>
            <input type="checkbox" data-field="cred-windows" checked={asWindows} disabled={disabled || busy}
              onChange={(e) => setSsh({ ...ssh, windows: e.target.checked })} />
            {t('cred.windows')}
          </label>
        )}
      </>
    ) : (
      <>
        <label className="cv-field cv-field-narrow">
          <span>{t('cred.version')}</span>
          <select className="cv-input" value={snmp.version} disabled={disabled || busy}
            onChange={(e) => setSnmp({ ...snmp, version: e.target.value as 'v2c' | 'v3' })}>
            <option value="v2c">v2c</option>
            <option value="v3">v3</option>
          </select>
        </label>
        {snmp.version === 'v2c' ? (
          <label className="cv-field">
            <span>{t('cred.community')}</span>
            <input className="cv-input" type="password" value={snmp.community ?? ''} autoComplete="new-password"
              disabled={disabled || busy} onChange={(e) => setSnmp({ ...snmp, community: e.target.value })} />
          </label>
        ) : (
          <>
            <label className="cv-field cv-field-narrow">
              <span>{t('cred.user')}</span>
              <input className="cv-input" value={snmp.user ?? ''} autoComplete="off" disabled={disabled || busy}
                onChange={(e) => setSnmp({ ...snmp, user: e.target.value })} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>{t('cred.auth')}</span>
              <select className="cv-input" value={snmp.auth ?? 'sha'} disabled={disabled || busy}
                onChange={(e) => setSnmp({ ...snmp, auth: e.target.value })}>
                <option value="sha">sha</option>
                <option value="md5">md5</option>
                <option value="sha256">sha256</option>
                <option value="sha384">sha384</option>
                <option value="sha512">sha512</option>
              </select>
            </label>
            <label className="cv-field cv-field-narrow">
              <span>{t('cred.authPassword')}</span>
              <input className="cv-input" type="password" value={snmp.authPassword ?? ''} autoComplete="new-password"
                disabled={disabled || busy} onChange={(e) => setSnmp({ ...snmp, authPassword: e.target.value })} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>{t('cred.privacy')}</span>
              <select className="cv-input" value={snmp.privacy ?? 'aes 256'} disabled={disabled || busy}
                onChange={(e) => setSnmp({ ...snmp, privacy: e.target.value })}>
                <option value="none">none</option>
                <option value="des">des</option>
                <option value="aes">aes</option>
                <option value="aes 192">aes 192</option>
                <option value="aes 256">aes 256</option>
              </select>
            </label>
            <label className="cv-field cv-field-narrow">
              <span>{t('cred.privacyPassword')}</span>
              <input className="cv-input" type="password" value={snmp.privacyPassword ?? ''} autoComplete="new-password"
                disabled={disabled || busy} onChange={(e) => setSnmp({ ...snmp, privacyPassword: e.target.value })} />
            </label>
          </>
        )}
      </>
    );

  return (
    <div className="cv-cred-override" data-kind={kind}>
      <div className="cv-cred-override-head">
        <strong>
          {t(kind === 'sftp'
            ? 'cred.sftpProject'
            : scope === 'project'
              ? (kind === 'ssh' ? 'cred.sshProject' : 'cred.snmpProject')
              : (kind === 'ssh' ? 'cred.ssh' : 'cred.snmp'))}
        </strong>
        <span className="cv-help">{t(kind === 'sftp' ? 'cred.sftpHint' : scope === 'project' ? 'cred.projectHint' : 'cred.override')}</span>
      </div>

      {held && !editing ? (
        <div className="cv-keep-cred-held">
          <span className="cv-help">{t('cred.savedAs', { label: held.label })}</span>
          <>
              <button type="button" className="cv-btn cv-btn-small" disabled={disabled || busy}
                onClick={() => { setEditing(true); setNote(null); setProblem(null); }}>
                {t('cred.replace')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" disabled={disabled || busy}
                onClick={() => void clear(held.label)}>
                {t('cred.clear')}
              </button>
              {/* Only for SSH — an SNMP credential is not something a
                  shell can authenticate, and offering a button that cannot
                  mean anything is worse than not offering one. */}
              {kind === 'ssh' && (
                <>
                  <label className="cv-field cv-field-narrow cv-cred-test-at">
                    <span>{t('cred.testAgainst')}</span>
                    <input className="cv-input cv-mono" value={testAt} spellCheck={false}
                      disabled={disabled || testing} placeholder={t('cred.testAtPlaceholder')}
                      onChange={(e) => { setTestAt(e.target.value); setTested(null); }} />
                  </label>
                  <button type="button" className="cv-btn cv-btn-small" title={t('cred.testHint')}
                    disabled={disabled || testing || !testAt.trim()} onClick={test}>
                    {testing ? t('cred.testing') : t('cred.test')}
                  </button>
                </>
              )}
          </>
        </div>
      ) : (
        <>
          {/* The logins are listed by name with the vault locked too, so one
              that is not in the list is gone and nothing is waited for. */}
          {!held && credentialId && saved && <p className="cv-help">{t('cred.gone')}</p>}
          <div className="cv-row">{fields}</div>
          {gate ? (
            <VaultPassphraseForm vault={vault} disabled={busy} onProblem={setProblem}
              onCancel={() => setGate(false)} onOpened={() => { void refreshVault().then(save); }} />
          ) : (
            <div className="cv-keep-cred-held">
              <button type="button" className="cv-btn cv-btn-small cv-btn-start" disabled={disabled || busy || Boolean(problemNow)}
                title={problemNow ?? undefined} onClick={saveOrGate}>
                {busy ? t('cred.saving') : t('cred.save')}
              </button>
              {editing && (
                <button type="button" className="cv-btn cv-btn-small" onClick={() => { setEditing(false); setProblem(null); }}>
                  {t('cred.cancel')}
                </button>
              )}
            </div>
          )}
        </>
      )}
      {tested && (
        <p className={tested.outcome === 'reached' ? 'cv-help cv-cred-reached' : 'cv-problem'}>
          {t(
            tested.outcome === 'reached'
              ? 'cred.testReached'
              : tested.outcome === 'refused'
                ? 'cred.testRefused'
                : 'cred.testUnreachable',
            { detail: tested.detail, millis: tested.millis },
          )}
        </p>
      )}
      {problem && <p className="cv-problem">{problem}</p>}
      {!problem && note && <p className="cv-help">{note}</p>}
    </div>
  );
}
