import { useEffect, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { parseTerminalPort, parseTerminalTarget, type TargetProblem } from '../lib/terminalTarget';
import { useStore } from '../state/store';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { SavedCredentialSelect } from './CredentialPicker';
import { openSshToAddress } from './sshActions';

const PROBLEM: Record<TargetProblem, MessageKey> = {
  empty: 'ssh.connect.empty',
  spaces: 'ssh.connect.spaces',
  login: 'ssh.connect.badLogin',
  scheme: 'ssh.connect.scheme',
  invalid: 'ssh.connect.invalid',
  port: 'ssh.connect.badPort',
};

/**
 * The terminal's Connect form: a session to an address typed here, for a
 * device that is not on the diagram. The login is chosen from the saved
 * ones (the vault's, a device's own among them), never typed, and telnet
 * is offered only where the administrator has not turned it off. Nothing
 * is drawn and nothing is written into the project.
 */
export function SshConnect({ onDone }: { onDone?: () => void }) {
  const projectLogin = useStore((s) => s.doc.credentialDefaults?.ssh);
  const request = useStore((s) => s.terminalConnectRequest);
  const telnetOff = !!useAdminPolicy()?.telnetOff;
  const [address, setAddress] = useState('');
  const [port, setPort] = useState('');
  const [telnet, setTelnet] = useState(false);
  const [credentialId, setCredentialId] = useState<string | undefined>(projectLogin || undefined);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // An address handed over from a result elsewhere fills the form; the
  // login is still chosen here.
  useEffect(() => {
    if (!request) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setAddress(request.address);
    setProblem(null);
    useStore.getState().requestTerminalConnect(null);
  }, [request]);

  // A policy that turns telnet off while it is chosen takes it away.
  const overTelnet = telnet && !telnetOff;

  const connect = () => {
    const target = parseTerminalTarget(address);
    if (!target.ok) {
      setProblem(t(PROBLEM[target.problem]));
      return;
    }
    const typedPort = parseTerminalPort(port);
    if (!typedPort.ok) {
      setProblem(t(PROBLEM.port));
      return;
    }
    if (!overTelnet && !credentialId) {
      setProblem(t('ssh.connect.needLogin'));
      return;
    }
    setProblem(null);
    setBusy(true);
    void openSshToAddress({ host: target.host, port: typedPort.port, credentialId, telnet: overTelnet })
      .then((why) => {
        if (why) setProblem(why);
        else onDone?.();
      })
      .finally(() => setBusy(false));
  };

  return (
    <form className="cv-discover-form cv-ssh-connect" data-region="ssh-connect"
      onSubmit={(e) => { e.preventDefault(); connect(); }}>
      <label className="cv-field">
        <span>{t('ssh.connect.address')}</span>
        <input className="cv-input cv-mono" data-field="connect-address" value={address} spellCheck={false} autoComplete="off"
          placeholder={t('ssh.connect.addressPlaceholder')} aria-invalid={problem !== null}
          onChange={(e) => { setAddress(e.target.value); setProblem(null); }} />
      </label>
      <label className="cv-field cv-field-narrow">
        <span>{t('ssh.connect.protocol')}</span>
        <select className="cv-input" data-field="connect-protocol" value={overTelnet ? 'telnet' : 'ssh'}
          onChange={(e) => { setTelnet(e.target.value === 'telnet'); setProblem(null); }}>
          <option value="ssh">{t('ssh.connect.ssh')}</option>
          <option value="telnet" disabled={telnetOff}>{t('ssh.connect.telnet')}</option>
        </select>
        <ManagedNote policyKey="telnet" />
      </label>
      <label className="cv-field cv-field-narrow cv-ssh-size">
        <span>{t('ssh.connect.port')}</span>
        <input className="cv-input" data-field="connect-port" inputMode="numeric" value={port}
          placeholder={overTelnet ? '23' : '22'} onChange={(e) => { setPort(e.target.value); setProblem(null); }} />
      </label>
      <label className="cv-field cv-field-narrow">
        <span>{t('ssh.connect.login')}</span>
        <SavedCredentialSelect kind="ssh" triesAll={!overTelnet} label={t('ssh.connect.login')} value={credentialId}
          onChange={(id) => { setCredentialId(id); setProblem(null); }} />
      </label>
      <button type="submit" className="cv-btn cv-btn-small cv-btn-start" data-action="connect-open" disabled={busy}>
        {busy ? t('ssh.connect.connecting') : t('ssh.connect.go')}
      </button>
      {overTelnet && <p className="cv-help cv-transport-warning" data-hint="connect-telnet">{t('ssh.connect.telnetWarning')}</p>}
      {problem && <p className="cv-problem" role="alert">{problem}</p>}
    </form>
  );
}
