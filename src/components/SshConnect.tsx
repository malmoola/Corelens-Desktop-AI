import { useEffect, useRef, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { planConnect, type LoginProblem } from '../lib/terminalLogin';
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

const LOGIN_PROBLEM: Record<LoginProblem, MessageKey> = {
  needLogin: 'ssh.connect.needLogin',
  needUser: 'ssh.connect.needUser',
  needPassword: 'ssh.connect.needPassword',
  badUser: 'ssh.connect.badUser',
  badPassword: 'ssh.connect.badPassword',
};

/**
 * The terminal's Connect form: a session to an address typed here, for a
 * device that is not on the diagram, or to a device of the diagram that
 * has no saved login, whose address is handed over filled in. The login is
 * a user name and password typed here, or one of the saved ones (the
 * vault's, a device's own among them): one source at a time, so typing
 * takes the saved choice away and choosing a saved login empties what was
 * typed. Telnet is offered only where the administrator has not turned it
 * off. Nothing is drawn and nothing is written into the project.
 *
 * A typed password lives in this form and nowhere else. It is taken out of
 * the field the moment it is sent, whether the device then lets the
 * session in or refuses it, and it goes with the form when the form does.
 */
export function SshConnect({ onDone }: { onDone?: () => void }) {
  const projectLogin = useStore((s) => s.doc.credentialDefaults?.ssh);
  const request = useStore((s) => s.terminalConnectRequest);
  const telnetOff = !!useAdminPolicy()?.telnetOff;
  const [address, setAddress] = useState('');
  const [port, setPort] = useState('');
  const [telnet, setTelnet] = useState(false);
  const [credentialId, setCredentialId] = useState<string | undefined>(projectLogin || undefined);
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  // The device an address was handed over from: the session is opened as
  // that device's for as long as the address is still the one handed over.
  const [device, setDevice] = useState<{ nodeId: string; address: string } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const userField = useRef<HTMLInputElement>(null);

  // An address handed over from a result elsewhere, a device with no saved
  // login, or an ended session whose login was typed, fills the form; the
  // login is still typed or chosen here.
  useEffect(() => {
    if (!request) return;
    /* eslint-disable react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it */
    setAddress(request.address);
    setPort(request.port ? String(request.port) : '');
    setTelnet(!!request.telnet);
    setDevice(request.nodeId ? { nodeId: request.nodeId, address: request.address } : null);
    setPassword('');
    setProblem(null);
    /* eslint-enable react-hooks/set-state-in-effect */
    useStore.getState().requestTerminalConnect(null);
    // What is left to do is type the login.
    userField.current?.focus();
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
    const plan = planConnect({ telnet: overTelnet, credentialId, username, password });
    if (!plan.ok) {
      setProblem(t(LOGIN_PROBLEM[plan.problem]));
      return;
    }
    // The password leaves the field as it is sent: it is not on the screen,
    // or in this form's state, while the device answers or after it has.
    const login = plan.how === 'typed' ? { username: plan.username, password } : undefined;
    if (login) setPassword('');
    setProblem(null);
    setBusy(true);
    void openSshToAddress({
      host: target.host,
      port: typedPort.port,
      telnet: overTelnet,
      ...(plan.how === 'saved' ? { credentialId: plan.credentialId } : {}),
      ...(login ? { login } : {}),
      ...(device && device.address === target.host ? { nodeId: device.nodeId } : {}),
    })
      .then((why) => {
        if (why) {
          setProblem(why);
          return;
        }
        // Nothing of a typed login stays behind a session that opened.
        setUsername('');
        onDone?.();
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
        <span>{t('ssh.connect.user')}</span>
        <input ref={userField} className="cv-input" data-field="connect-user" value={username} spellCheck={false}
          autoComplete="off" autoCapitalize="off" autoCorrect="off"
          onChange={(e) => {
            setUsername(e.target.value);
            // One source: a login being typed is not also a saved one.
            if (e.target.value) setCredentialId(undefined);
            setProblem(null);
          }} />
      </label>
      <label className="cv-field cv-field-narrow">
        <span>{t('ssh.connect.password')}</span>
        <input className="cv-input" type="password" data-field="connect-password" value={password} spellCheck={false}
          autoComplete="off" autoCapitalize="off" autoCorrect="off"
          onChange={(e) => {
            setPassword(e.target.value);
            if (e.target.value) setCredentialId(undefined);
            setProblem(null);
          }} />
      </label>
      <label className="cv-field cv-field-narrow">
        <span>{t('ssh.connect.login')}</span>
        <SavedCredentialSelect kind="ssh" triesAll={!overTelnet} label={t('ssh.connect.login')} value={credentialId}
          onChange={(id) => {
            setCredentialId(id);
            // And a saved login chosen takes away what was typed.
            if (id) {
              setUsername('');
              setPassword('');
            }
            setProblem(null);
          }} />
      </label>
      <button type="submit" className="cv-btn cv-btn-small cv-btn-start" data-action="connect-open" disabled={busy}>
        {busy ? t('ssh.connect.connecting') : t('ssh.connect.go')}
      </button>
      <p className="cv-help" data-hint="connect-typed">{t('ssh.connect.typedNote')}</p>
      {overTelnet && <p className="cv-help cv-transport-warning" data-hint="connect-telnet">{t('ssh.connect.telnetWarning')}</p>}
      {problem && <p className="cv-problem" role="alert">{problem}</p>}
    </form>
  );
}
