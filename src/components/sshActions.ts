/**
 * Opening a shell on a device: from the canvas menu, and
 * from the inspector's action row. One place, so both ask the same
 * questions in the same order and report the same refusals.
 */
import { confirmInApp } from '../lib/ask';
import { ipc, MarkedLoginsLeft } from '../lib/ipc';
import { fillDeviceInfo } from '../lib/deviceInfo';
import { choosePort, shortPort } from '../lib/consolePort';
import { drawnAt, loginPort, ownPort, USUAL_PORT } from '../lib/devicePort';
import { knownDevices } from '../lib/deviceNames';
import { planSsh, sshAddress, sshLabel, type SshPlan } from '../lib/sshLaunch';
import { MAX_SSH_AT_ONCE, sshBatch, type PickedDevice } from '../lib/selectionActions';
import { t } from '../i18n';
import { useStore } from '../state/store';
import { usePolicy } from '../state/policy';
import { dispose, endedTabFor, reopenIn } from './sshFeed';
import type { SshTab } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

/**
 * Puts a session that has just opened in front: in the tab of an ended
 * session to the same place where there is one, its screen kept, else in a
 * tab of its own. Connecting again leaves one tab, not a dead one beside a
 * live one of the same name.
 */
function showOpened(tab: SshTab) {
  const ended = endedTabFor({ address: tab.address, port: tab.port, telnet: tab.telnet, server: tab.server, via: tab.via?.address });
  if (!ended) {
    useStore.getState().openSshTab(tab);
    return;
  }
  const { id, ...opened } = tab;
  // What the ended session was opened as goes with it.
  const none = { nodeId: undefined, credentialId: undefined, anySaved: undefined, typed: undefined, via: undefined, port: undefined, portTyped: undefined, telnet: undefined, server: undefined, device: undefined };
  reopenIn(ended.id, id, { ...none, ...opened });
}

/** Starts a session's transcript, in the file named with the moment the
 *  session of its tab began: one file to a session, whether its log is
 *  stopped and started again or its connection is. */
export function startSessionLog(id: string, where: { folder: string; device: string; address: string; site?: string }): Promise<string> {
  const began = useStore.getState().sshSessions.find((tab) => tab.id === id)?.began;
  return ipc.sshLogStart(id, { ...where, ...(began ? { began } : {}) });
}

/**
 * The drawn device an address typed in the Connect form belongs to: the one
 * device of the project with that address among its own, on however many
 * pages it is drawn. Of several, which answer on it at different ports, the
 * one on the port typed. None where no device has it, or more than one does.
 */
export function drawnDeviceFor(host: string, port: number | undefined, telnet: boolean): { id: string; data: DeviceNodeData } | undefined {
  const { doc } = useStore.getState();
  const over = telnet ? 'telnet' : 'ssh';
  const at = new Set(drawnAt(doc.pages.flatMap((page) => page.nodes), host).map((n) => n.id));
  if (at.size === 0) return undefined;
  const portOf = (data: unknown) => ownPort(data as DeviceNodeData, over);
  // Each device once, by the drawing that says its port where one does.
  const there = knownDevices(doc)
    .map((d) => d.drawings.map((x) => x.node).filter((n) => at.has(n.id)))
    .filter((nodes) => nodes.length > 0)
    .map((nodes) => nodes.find((n) => portOf(n.data) !== undefined) ?? nodes[0]!);
  const one = there.length > 1 && port !== undefined ? there.filter((n) => (portOf(n.data) ?? USUAL_PORT[over]) === port) : there;
  return one.length === 1 ? { id: one[0]!.id, data: one[0]!.data as DeviceNodeData } : undefined;
}

/** A session that starts from no named login: each saved one is tried. */
type AnySaved = Omit<Extract<SshPlan, { ok: true }>, 'credentialId'> & { credentialId: undefined };

/** Whether the project keeps an SSH login at all. */
const keepsSshLogin = () => ipc.listCredentials().then((all) => all.some((c) => c.kind === 'ssh')).catch(() => false);

/**
 * Opens a shell on a device and puts its tab in front.
 *
 * A device with no login of its own is offered the SSH logins the project
 * keeps, in turn, from the project's default. Those marked Only where chosen
 * are not among them: where the rest are refused, the person is asked about
 * them by name, for this device, unless `ask` is false.
 *
 * The two ways this fails before anything is sent — no address, no credential
 * of its own — are decided by `planSsh` and reported as themselves. A timeout
 * would be the wrong answer to both.
 *
 * With `via`, the session goes through that neighbour: this machine logs in
 * to it, and it to the device, with the same login.
 *
 * Answers whether a tab was opened, for whoever opens several.
 */
export async function openSsh(nodeId: string, data: DeviceNodeData, via?: { address: string; label: string; port?: number }, ask = true): Promise<boolean> {
  const store = useStore.getState();
  // The project's login is what a device with none of its own uses.
  let plan: SshPlan | AnySaved = planSsh(data, store.doc.credentialDefaults?.ssh);
  // With none of its own and none for the project, the saved ones are tried.
  if (!plan.ok && plan.reason === 'noCredential' && !via && await keepsSshLogin()) {
    const own = ownPort(data);
    plan = { ok: true, address: sshAddress(data), credentialId: undefined, label: sshLabel(data), inherited: true, ...(own ? { port: own } : {}) };
  }
  if (!plan.ok) {
    // With no login saved for it, the device's address goes to the Connect
    // form, where its user name and password are typed for this session.
    // Not through a neighbour: a typed login is given to one device only.
    if (plan.reason === 'noCredential' && !via) {
      const name = sshLabel(data);
      store.requestTerminalConnect({ address: sshAddress(data), label: name, nodeId });
      store.setStatusMessage(t('ssh.typeLogin', { name }));
      return false;
    }
    store.setStatusMessage(t(plan.reason === 'noAddress' ? 'ssh.noAddress' : 'ssh.noCredential'));
    return false;
  }
  const anySaved = plan.inherited && !via;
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
    const { address, credentialId, port, label } = plan;
    const open = (markedToo?: boolean) => ipc.sshOpen(address, credentialId, { cols: 120, rows: 30 }, port, keepaliveSeconds, via?.address, keepAwake, nodeId, undefined, via?.port, anySaved, markedToo);
    const id = await open().catch(async (e: unknown) => {
      if (!ask || !(e instanceof MarkedLoginsLeft)) throw e;
      const yes = await confirmInApp(t('ssh.markedAsk', { name: label, address, logins: e.names }), { yes: t('ssh.markedYes'), no: t('ssh.markedNo') });
      // Another project by now: its logins are not this device's.
      if (!yes || useStore.getState().meta?.id !== project) throw e;
      return open(true);
    });
    // The login can take as long as a push takes to be approved. A project
    // closed meanwhile has no tab for it to open in: the session is closed,
    // where it used to stay logged in under whatever was opened next.
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return false;
    }
    showOpened({ id, address: plan.address, label: plan.label, nodeId, status: 'open', ...(plan.credentialId ? { credentialId: plan.credentialId } : {}), ...(anySaved ? { anySaved } : {}), ...(plan.port ? { port: plan.port } : {}), ...(via ? { via } : {}) });
    useStore.getState().setStatusMessage(null);
    // Logging every session without being asked each time.
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await startSessionLog(id, { folder, device: plan.label, address: plan.address, site: data.site ?? '' })
        .catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
    }
    return true;
  } catch (e: unknown) {
    useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e));
    return false;
  }
}

/** What the entry that opens a shell on each selected device is called:
 *  how many it opens, and of how many where that is fewer. */
export function sshTheseLabel(devices: readonly PickedDevice[], projectSsh = useStore.getState().doc.credentialDefaults?.ssh): string {
  const batch = sshBatch(devices, projectSsh);
  const total = batch.open.length + batch.over;
  if (total === 0) return t('ssh.these', { count: devices.length });
  return batch.over > 0 ? t('ssh.theseFirst', { count: batch.open.length, total }) : t('ssh.these', { count: total });
}

/**
 * Opens a shell on each of the selected devices, a tab each.
 *
 * Only on a device with an address and a saved login, and no more than
 * `MAX_SSH_AT_ONCE`: a login typed into the Connect form is for one device,
 * and a selection can be a whole site. The logins run side by side, since
 * one device that does not answer should not hold up the rest. Whatever was
 * left out, or did not open, is said in one line when they have all ended.
 */
export async function openSshMany(devices: readonly PickedDevice[]) {
  const store = useStore.getState();
  const project = store.meta?.id;
  const batch = sshBatch(devices, store.doc.credentialDefaults?.ssh);
  if (batch.open.length === 0) {
    store.setStatusMessage(t('ssh.theseNone'));
    return;
  }
  const opened = await Promise.all(batch.open.map((d) => openSsh(d.id, d.data, undefined, false)));
  // Closed meanwhile: the line would be about another project's devices.
  if (useStore.getState().meta?.id !== project) return;
  const failed = batch.open.filter((_, i) => !opened[i]).map((d) => sshLabel(d.data));
  if (failed.length === 0 && batch.over === 0 && batch.noLogin === 0) return;
  const said = [t('ssh.theseOpened', { count: batch.open.length - failed.length })];
  if (failed.length) said.push(t('ssh.theseFailed', { count: failed.length, names: failed.join(', ') }));
  if (batch.noLogin) said.push(t('ssh.theseNoLogin', { count: batch.noLogin }));
  if (batch.over) said.push(t('ssh.theseOver', { count: batch.over, limit: MAX_SSH_AT_ONCE }));
  useStore.getState().setStatusMessage(said.join(' '));
}

/**
 * Opens an SSH session on a Windows server in the panel.
 *
 * The server is the drawn device, signed in to with the Windows login
 * saved for it and never with a network device's; which login and which
 * port is decided where the logins are kept, as it is for Ask AI. The
 * device has to be in the saved project: that is where the server is
 * looked up.
 */
export async function openServer(nodeId: string, data: DeviceNodeData) {
  const store = useStore.getState();
  const address = sshAddress(data);
  if (!address) {
    store.setStatusMessage(t('ssh.noAddress'));
    return;
  }
  const name = sshLabel(data);
  store.setStatusMessage(t('windowsServer.opening', { name }));
  store.requestPanelTab('ssh');
  try {
    const { keepaliveSeconds, keepAwake, logByDefault } = store.settings.terminal;
    const project = store.meta?.id;
    const id = await ipc.serverOpen(nodeId, undefined, { keepaliveSeconds, keepAwake });
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return;
    }
    showOpened({ id, address, label: name, device: name, nodeId, status: 'open', server: true });
    useStore.getState().setStatusMessage(null);
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await startSessionLog(id, { folder, device: name, address, site: data.site ?? '' })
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
  const port = ownPort(data, 'telnet');
  store.setStatusMessage(t('telnet.opening', { name }));
  store.requestPanelTab('ssh');
  try {
    const { keepaliveSeconds, keepAwake, logByDefault } = store.settings.terminal;
    const project = store.meta?.id;
    const id = await ipc.telnetOpen(address, credentialId, { cols: 120, rows: 30 }, keepaliveSeconds, keepAwake, nodeId, port);
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return;
    }
    showOpened({
      id, address, label: t('telnet.tab', { name }), device: name, nodeId, status: 'open', telnet: true,
      ...(credentialId ? { credentialId } : {}),
      ...(port ? { port } : {}),
    });
    useStore.getState().setStatusMessage(t(credentialId ? 'telnet.opened' : 'telnet.openedNoLogin', { name }));
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await startSessionLog(id, { folder, device: name, address, site: data.site ?? '' })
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
  // The device the address was handed over from, if it is still drawn;
  // else the drawn device the address typed is of.
  const nodeId = o.nodeId ?? drawnDeviceFor(o.host, o.port, o.telnet)?.id;
  const node = nodeId
    ? store.doc.pages.flatMap((page) => page.nodes).find((n) => n.id === nodeId && n.type === 'device')
    : undefined;
  const data = node?.data as DeviceNodeData | undefined;
  const at = o.port ? `${o.host}:${o.port}` : o.host;
  // The port typed, else the device's own.
  const port = loginPort(o.port, data && ownPort(data, o.telnet ? 'telnet' : 'ssh'));
  const name = data ? sshLabel(data) : at;
  // One source: a typed login is sent without a saved one's id.
  const credentialId = o.login ? undefined : o.credentialId;
  store.setStatusMessage(t(o.telnet ? 'telnet.opening' : 'ssh.opening', { name }));
  try {
    const { keepaliveSeconds, keepAwake, logByDefault } = store.settings.terminal;
    const project = store.meta?.id;
    const id = o.telnet
      ? await ipc.telnetOpen(o.host, credentialId, { cols: 120, rows: 30 }, keepaliveSeconds, keepAwake, node?.id, port, o.login)
      : await ipc.sshOpen(o.host, credentialId, { cols: 120, rows: 30 }, port, keepaliveSeconds, undefined, keepAwake, node?.id, o.login);
    if (useStore.getState().meta?.id !== project) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return null;
    }
    showOpened({
      id, address: o.host, label: o.telnet ? t('telnet.tab', { name }) : name, device: name, status: 'open',
      ...(node ? { nodeId: node.id } : {}),
      ...(credentialId ? { credentialId } : {}),
      ...(o.login ? { typed: true } : {}),
      ...(o.telnet ? { telnet: true } : {}),
      ...(port ? { port } : {}),
      ...(o.port ? { portTyped: true } : {}),
    });
    useStore.getState().setStatusMessage(
      o.telnet ? t(o.login ? 'telnet.openedTyped' : credentialId ? 'telnet.opened' : 'telnet.openedNoLogin', { name }) : null,
    );
    const folder = useStore.getState().settings.backupFolder;
    if (logByDefault && folder) {
      await startSessionLog(id, { folder, device: data ? name : o.host, address: o.host, site: data?.site ?? '' })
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
    const argv = await ipc.sshExternal(address, await sshUsername(data), ownPort(data), store.settings.terminal.externalCommand);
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
    const info = await ipc.getDeviceInfo(plan.address, plan.credentialId, plan.port);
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
      await startSessionLog(id, { folder, device: label, address: port, site: from?.data.site ?? '' })
        .catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
    }
    return found.ports;
  } catch (e: unknown) {
    useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e));
    return null;
  }
}
