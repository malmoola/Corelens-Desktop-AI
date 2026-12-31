import { useEffect, useId, useMemo, useRef, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { connectOffers, recentFromSetting, recentToSetting, withRecent } from '../lib/connectAddresses';
import { ownPort, USUAL_PORT } from '../lib/devicePort';
import { ipc } from '../lib/ipc';
import { monitoredNodes } from '../state/chromeSelectors';
import { planConnect, type LoginProblem } from '../lib/terminalLogin';
import { parseTerminalPort, parseTerminalTarget, type TargetProblem } from '../lib/terminalTarget';
import { useStore } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { SavedCredentialSelect } from './CredentialPicker';
import { useVaultRefusal } from './VaultGate';
import { drawnDeviceFor, openSshToAddress } from './sshActions';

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
 * off. Nothing is drawn. The address field offers the project's devices by
 * name and address, then the addresses this project opened a session to
 * from here before; those are kept with the project, addresses only.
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
  useVaultRefusal(problem, () => setProblem(null));
  const [busy, setBusy] = useState(false);
  const userField = useRef<HTMLInputElement>(null);
  // The addresses opened from here before, kept with the project, and
  // what the address field offers from them and the diagram.
  const [recent, setRecent] = useState<string[]>([]);
  const projectId = useStore((s) => s.meta?.id ?? null);
  useEffect(() => {
    let gone = false;
    void ipc.getSettings().then((st) => { if (!gone) setRecent(recentFromSetting(st.sshRecentAddresses)); }).catch(() => undefined);
    return () => { gone = true; };
  }, [projectId]);
  const nodes = useStore(monitoredNodes);
  const offers = useMemo(() => connectOffers(nodes, recent, t('ssh.connect.earlier')), [nodes, recent]);
  const listId = useId();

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

  // What an empty port stands for: the port the device at the address
  // keeps, else the protocol's own.
  const over = telnet && !telnetOff ? 'telnet' : 'ssh';
  const emptyPort = useMemo(() => {
    const target = parseTerminalTarget(address);
    if (!target.ok) return USUAL_PORT[over];
    const handed = device && device.address === target.host ? nodes.find((n) => n.id === device.nodeId) : undefined;
    const data = handed ? (handed.data as DeviceNodeData) : drawnDeviceFor(target.host, undefined, over === 'telnet')?.data;
    return ownPort(data, over) ?? USUAL_PORT[over];
    // `nodes` is what the device is read from.
  }, [address, device, nodes, over]);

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
    // The project the address belongs to: a session that opens after
    // another project was opened adds nothing to that one's list.
    const startedIn = useStore.getState().meta?.id ?? null;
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
        // Nothing of a typed login stays behind a session that opened; its
        // address is kept to be offered again, and nothing else.
        setUsername('');
        if (startedIn && useStore.getState().meta?.id === startedIn) {
          const next = withRecent(recent, target.host);
          setRecent(next);
          void ipc.setSetting('sshRecentAddresses', recentToSetting(next), startedIn).catch(() => {});
        }
        onDone?.();
      })
      .finally(() => setBusy(false));
  };

  // One grid of four columns in two rows: where the session goes (the
  // address, the protocol, the port), then who logs in (a saved login, or a
  // user name and password typed here). Each label is over its field and
  // the labels of a row are level; what is said under a field hangs below
  // it and moves nothing. The button has the line under the fields.
  return (
    <form className="cv-ssh-connect" data-region="ssh-connect"
      onSubmit={(e) => { e.preventDefault(); connect(); }}>
      <div className="cv-ssh-connect-grid">
        <label className="cv-field cv-ssh-connect-wide">
          <span>{t('ssh.connect.address')}</span>
          <input className="cv-input cv-mono" data-field="connect-address" value={address} spellCheck={false} autoComplete="off"
            placeholder={t('ssh.connect.addressPlaceholder')} aria-invalid={problem !== null} list={offers.length ? listId : undefined}
            onChange={(e) => { setAddress(e.target.value); setProblem(null); }} />
          {offers.length > 0 && (
            <datalist id={listId} data-region="connect-offers">
              {offers.map((o) => <option key={o.address} value={o.address} label={o.label} />)}
            </datalist>
          )}
        </label>
        <label className="cv-field cv-ssh-connect-cell">
          <span>{t('ssh.connect.protocol')}</span>
          <select className="cv-input" data-field="connect-protocol" value={overTelnet ? 'telnet' : 'ssh'}
            onChange={(e) => { setTelnet(e.target.value === 'telnet'); setProblem(null); }}>
            <option value="ssh">{t('ssh.connect.ssh')}</option>
            <option value="telnet" disabled={telnetOff}>{t('ssh.connect.telnet')}</option>
          </select>
          <ManagedNote policyKey="telnet" />
        </label>
        <label className="cv-field cv-ssh-connect-cell">
          <span>{t('ssh.connect.port')}</span>
          <input className="cv-input" data-field="connect-port" inputMode="numeric" value={port}
            placeholder={String(emptyPort)} onChange={(e) => { setPort(e.target.value); setProblem(null); }} />
        </label>
        <label className="cv-field cv-ssh-connect-wide">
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
        <label className="cv-field cv-ssh-connect-cell">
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
        <label className="cv-field cv-ssh-connect-cell">
          <span>{t('ssh.connect.password')}</span>
          <input className="cv-input" type="password" data-field="connect-password" value={password} spellCheck={false}
            autoComplete="off" autoCapitalize="off" autoCorrect="off"
            onChange={(e) => {
              setPassword(e.target.value);
              if (e.target.value) setCredentialId(undefined);
              setProblem(null);
            }} />
        </label>
      </div>
      <div className="cv-ssh-connect-go">
        <button type="submit" className="cv-btn cv-btn-small cv-btn-start" data-action="connect-open" disabled={busy}>
          {busy ? t('ssh.connect.connecting') : t('ssh.connect.go')}
        </button>
        <p className="cv-help" data-hint="connect-typed">{t('ssh.connect.typedNote')}</p>
      </div>
      {overTelnet && <p className="cv-help cv-transport-warning" data-hint="connect-telnet">{t('ssh.connect.telnetWarning')}</p>}
      {problem && <p className="cv-problem" role="alert">{problem}</p>}
    </form>
  );
}
