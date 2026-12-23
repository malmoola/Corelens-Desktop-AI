/**
 * Opening a shell on a device: from the canvas menu, and
 * from the inspector's action row. One place, so both ask the same
 * questions in the same order and report the same refusals.
 */
import { ipc } from '../lib/ipc';
import { fillDeviceInfo } from '../lib/deviceInfo';
import { choosePort, shortPort } from '../lib/consolePort';
import { planSsh, sshAddress, sshLabel } from '../lib/sshLaunch';
import { t } from '../i18n';
import { useStore } from '../state/store';
import { usePolicy } from '../state/policy';
import { dispose } from './sshFeed';
import type { DeviceNodeData } from '../types/domain';

/**
 * Opens a shell on a device and puts its tab in front.
 *
 * The two ways this fails before anything is sent — no address, no credential
 * of its own — are decided by `planSsh` and reported as themselves. A timeout
 * would be the wrong answer to both.
 *
 * With `via`, the session goes through that neighbour: this machine logs in
 * to it, and it to the device, with the same login.
 */
export async function openSsh(nodeId: string, data: DeviceNodeData, via?: { address: string; label: string }) {
  const store = useStore.getState();
  // The project's login is what a device with none of its own uses.
  const plan = planSsh(data, store.doc.credentialDefaults?.ssh);
  if (!plan.ok) {
    // With no login saved for it, the device's address goes to the Connect
    // form, where its user name and password are typed for this session.
    // Not through a neighbour: a typed login is given to one device only.
    if (plan.reason === 'noCredential' && !via) {
      const name = sshLabel(data);
      store.requestTerminalConnect({ address: sshAddress(data), label: name, nodeId });
      store.setStatusMessage(t('ssh.typeLogin', { name }));
      return;
    }
    store.setStatusMessage(t(plan.reason === 'noAddress' ? 'ssh.noAddress' : 'ssh.noCredential'));
    return;
  }
  store.setStatusMessage(via ? t('ssh.openingThrough', { name: plan.label, via: via.label }) : t('ssh.opening', { name: plan.label }));
  store.requestPanelTab('ssh');
  // The panel's own event listener turns each login stage into the
  // status line while this open is pending, so the wait is legible instead
  // of a frozen "Connecting…".
  try {
    // A size the device can use straight away; the terminal tells it the real
    // one as soon as it has been laid out.
    const { keepaliveSeconds, keepAwake, logByDefault } = store.settings.terminal;
    const project = store.meta?.id;
    const id = await ipc.sshOpen(plan.address, plan.credentialId, { cols: 120, rows: 30 }, undefined, keepaliveSeconds, via?.address, keepAwake, nodeId);
    // The login can take as long as a push takes to be approved. A project
    // closed meanwhile has no tab for it to open in: the session is closed,
    // where it used to stay logged in under whatever was opened next.
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return;
    }
    useStore.getState().openSshTab({ id, address: plan.address, label: plan.label, nodeId, status: 'open', credentialId: plan.credentialId, ...(via ? { via } : {}) });
    useStore.getState().setStatusMessage(null);
    // Logging every session without being asked each time.
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await ipc
        .sshLogStart(id, { folder, device: plan.label, address: plan.address, site: data.site ?? '' })
        .catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
    }
  } catch (e: unknown) {
    useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e));
  }
}

/**
 * Opens a telnet session on a device in the panel, beside the SSH ones.
 *
 * Only ever asked for by name: everything typed crosses the network
 * unencrypted, and the status line says so. The device's own login, or the
 * project's, logs it in; with neither the device's questions are on the
 * screen, which is how a device with only a line password is reached.
 */
export async function openTelnet(nodeId: string, data: DeviceNodeData) {
  const store = useStore.getState();
  if (usePolicy.getState().policy?.telnetOff) {
    store.setStatusMessage(t('telnet.policyOff'));
    return;
  }
  const plan = planSsh(data, store.doc.credentialDefaults?.ssh);
  if (!plan.ok && plan.reason === 'noAddress') {
    store.setStatusMessage(t('ssh.noAddress'));
    return;
  }
  const address = sshAddress(data);
  const name = sshLabel(data);
  const credentialId = plan.ok ? plan.credentialId : undefined;
  store.setStatusMessage(t('telnet.opening', { name }));
  store.requestPanelTab('ssh');
  try {
    const { keepaliveSeconds, keepAwake, logByDefault } = store.settings.terminal;
    const project = store.meta?.id;
    const id = await ipc.telnetOpen(address, credentialId, { cols: 120, rows: 30 }, keepaliveSeconds, keepAwake, nodeId);
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return;
    }
    useStore.getState().openSshTab({
      id, address, label: t('telnet.tab', { name }), device: name, nodeId, status: 'open', telnet: true,
      ...(credentialId ? { credentialId } : {}),
    });
    useStore.getState().setStatusMessage(t(credentialId ? 'telnet.opened' : 'telnet.openedNoLogin', { name }));
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await ipc
        .sshLogStart(id, { folder, device: name, address, site: data.site ?? '' })
        .catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
    }
  } catch (e: unknown) {
    useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e));
  }
}

/**
 * Opens a session from the terminal's Connect form: to an address typed
 * there, for a device that is not on the diagram, or to a device of the
 * diagram whose address was handed to the form (`nodeId`). The host has
 * been read by `parseTerminalTarget` already. The login is a saved one,
 * named by its vault id, or one typed in the form for this session; over
 * telnet it may be neither, and the device asks on the screen. The host
 * key is checked against the project's store and kept there, as for a
 * drawn device, and nothing is written into the document: the tab is the
 * only trace of it.
 *
 * A typed login goes to the backend once and nowhere else: not into the
 * tab, the store, a status line or the transcript's name. The tab records
 * only that the login was typed.
 *
 * Resolves with the message to show when it did not open, else null.
 */
export async function openSshToAddress(o: {
  host: string;
  port?: number;
  credentialId?: string;
  login?: { username: string; password: string };
  telnet: boolean;
  nodeId?: string;
}): Promise<string | null> {
  const store = useStore.getState();
  if (!o.telnet && !o.credentialId && !o.login) return t('ssh.connect.needLogin');
  // The device the address was handed over from, if it is still drawn.
  const node = o.nodeId
    ? store.doc.pages.flatMap((page) => page.nodes).find((n) => n.id === o.nodeId && n.type === 'device')
    : undefined;
  const data = node?.data as DeviceNodeData | undefined;
  const at = o.port ? `${o.host}:${o.port}` : o.host;
  const name = data ? sshLabel(data) : at;
  // One source: a typed login is sent without a saved one's id.
  const credentialId = o.login ? undefined : o.credentialId;
  store.setStatusMessage(t(o.telnet ? 'telnet.opening' : 'ssh.opening', { name }));
  try {
    const { keepaliveSeconds, keepAwake, logByDefault } = store.settings.terminal;
    const project = store.meta?.id;
    const id = o.telnet
      ? await ipc.telnetOpen(o.host, credentialId, { cols: 120, rows: 30 }, keepaliveSeconds, keepAwake, node?.id, o.port, o.login)
      : await ipc.sshOpen(o.host, credentialId, { cols: 120, rows: 30 }, o.port, keepaliveSeconds, undefined, keepAwake, node?.id, o.login);
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return null;
    }
    useStore.getState().openSshTab({
      id, address: o.host, label: o.telnet ? t('telnet.tab', { name }) : name, device: name, status: 'open',
      ...(node ? { nodeId: node.id } : {}),
      ...(credentialId ? { credentialId } : {}),
      ...(o.login ? { typed: true } : {}),
      ...(o.telnet ? { telnet: true } : {}),
      ...(o.port ? { port: o.port } : {}),
    });
    useStore.getState().setStatusMessage(
      o.telnet ? t(o.login ? 'telnet.openedTyped' : credentialId ? 'telnet.opened' : 'telnet.openedNoLogin', { name }) : null,
    );
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await ipc
        .sshLogStart(id, { folder, device: data ? name : o.host, address: o.host, site: data?.site ?? '' })
        .catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
    }
    return null;
  } catch (e: unknown) {
    const why = e instanceof Error ? e.message : String(e);
    useStore.getState().setStatusMessage(why);
    return why;
  }
}

/**
 * Hands the device to whatever terminal the machine already has.
 *
 * The username goes with it and the password does not: every external client
 * that takes one takes it on a command line, where the rest of the machine can
 * read it. The client asks. Corelens then knows nothing about the session —
 * no transcript, no colouring, no keepalive, which is what the panel is for.
 */
export async function openSshElsewhere(data: DeviceNodeData) {
  const store = useStore.getState();
  const address = sshAddress(data);
  if (!address) {
    store.setStatusMessage(t('ssh.noAddress'));
    return;
  }
  try {
    const argv = await ipc.sshExternal(address, await sshUsername(data), undefined, store.settings.terminal.externalCommand);
    store.setStatusMessage(t('ssh.externalRan', { command: argv[0] ?? '' }));
  } catch (e: unknown) {
    store.setStatusMessage(e instanceof Error ? e.message : String(e));
  }
}

/**
 * The username an external client should be handed.
 *
 * It comes out of the vault's *summary* — the label and username of a saved
 * credential, which is not a secret and is already listed in Settings. The
 * password stays where it is. A device with no login of its own takes the
 * project's, as it does in the panel, and that login's name is the one to
 * pass. With neither there is nothing to pass, and the client asks for both.
 */
async function sshUsername(data: DeviceNodeData): Promise<string> {
  const id = data.sshCredentialId?.trim() || useStore.getState().doc.credentialDefaults?.ssh?.trim();
  if (!id) return '';
  const saved = await ipc.listCredentials().catch(() => []);
  return saved.find((c) => c.id === id)?.username ?? '';
}

/**
 * Asks one device what it is and writes what it said into its fields.
 *
 * Not a crawl: one login to this device's own address with its own login
 * (or the project's), identity questions only, and no other device
 * contacted. The status line says what was asked, so whoever pressed it can
 * tell a network's owner exactly what was sent.
 */
export async function getDeviceInfo(nodeId: string, data: DeviceNodeData) {
  const store = useStore.getState();
  const plan = planSsh(data, store.doc.credentialDefaults?.ssh);
  if (!plan.ok) {
    store.setStatusMessage(t(plan.reason === 'noAddress' ? 'ssh.noAddress' : 'ssh.noCredential'));
    return;
  }
  store.setStatusMessage(t('deviceInfo.asking', { name: plan.label }));
  try {
    const info = await ipc.getDeviceInfo(plan.address, plan.credentialId);
    // The project as it is now: the device may have been edited while this
    // ran, and the page in front may be another one. Every drawing of the
    // device is filled, on whatever page it is.
    const state = useStore.getState();
    const { pages, filled, changed } = fillDeviceInfo(state.doc.pages, nodeId, info, Date.now(), plan.address);
    if (filled.length === 0) {
      state.setStatusMessage(t('deviceInfo.gone', { name: plan.label }));
      return;
    }
    useStore.setState((s) => ({ doc: { ...s.doc, pages }, dirty: true }));
    // The primary check follows the primary address, as after any edit of it.
    for (const id of filled) useStore.getState().ensureNodeCheck(id);
    const asked = info.commands.join(', ');
    // Said only when there is more than one, so the usual case reads as before.
    const drawings = filled.length > 1 ? t('deviceInfo.drawings', { count: filled.length }) : '';
    state.setStatusMessage(
      (changed.length
        ? t('deviceInfo.filled', { name: plan.label, fields: changed.join(', '), asked })
        : t('deviceInfo.nothingNew', { name: plan.label, asked })) + drawings,
    );
  } catch (e: unknown) {
    useStore.getState().setStatusMessage(t('deviceInfo.failed', { name: plan.label, why: e instanceof Error ? e.message : String(e) }));
  }
}

/**
 * Opens a serial console in the terminal panel, beside the SSH sessions.
 *
 * The port is found, not asked for: the machine's serial ports are listed
 * and the only USB serial adapter among them — the console cable — is
 * opened. With two cables in, or none, nothing is opened and the status
 * line says to choose on the Console tab: a guess would type into the wrong
 * device. `wanted` is a port somebody did choose.
 *
 * Nothing is sent to the device by opening it. From a device's menu the tab
 * carries the device's name; the cable is still whichever one is plugged in
 * — Corelens cannot tell what is at the other end of it.
 *
 * Returns the ports it found, so the panel can offer them.
 */
export async function openConsole(wanted = '', from?: { nodeId: string; data: DeviceNodeData }) {
  const store = useStore.getState();
  store.requestPanelTab('console');
  try {
    const found = await ipc.consolePorts();
    const choice = choosePort(found.ports, found.chosen, wanted);
    if ('ask' in choice) {
      store.setStatusMessage(t(choice.ask === 'none' ? 'console.noPorts' : choice.ask === 'noCable' ? 'console.noCable' : 'console.several'));
      return found.ports;
    }
    const baud = store.settings.terminal.consoleBaud;
    const port = shortPort(choice.open);
    store.setStatusMessage(t('console.opening', { port, baud }));
    const { keepaliveSeconds, keepAwake } = store.settings.terminal;
    const id = await ipc.consoleOpen(choice.open, baud, from?.nodeId, { keepaliveSeconds, keepAwake });
    const label = from ? t('console.tabDevice', { name: sshLabel(from.data) }) : t('console.tab', { port });
    useStore.getState().openSshTab({
      id, address: port, label, status: 'open', console: { port: choice.open, baud },
      ...(from ? { nodeId: from.nodeId } : {}),
    });
    useStore.getState().setStatusMessage(t('console.opened', { port, baud }));
    const { logByDefault } = useStore.getState().settings.terminal;
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await ipc
        .sshLogStart(id, { folder, device: label, address: port, site: from?.data.site ?? '' })
        .catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
    }
    return found.ports;
  } catch (e: unknown) {
    useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e));
    return null;
  }
}
