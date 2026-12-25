/**
 * Exactly what each structured command is sent.
 *
 * The backend refuses any field it does not declare, so a typo, a stale field
 * or something injected into an object on its way is an error rather than
 * silently ignored. That only works if this side sends nothing extra: a probe
 * in the document carries notes and a primary flag the probe engine has no
 * use for, and a project package read from a file can carry anything. So
 * every structured input is built here from a list of the fields the Rust
 * struct declares, and nothing else.
 *
 * `src-tauri/fixtures/ipc/*.json` holds one full payload per input, written
 * from these builders; `ipcPayloads.test.ts` checks they still match, and the
 * Rust side checks it can read each one and refuses one field more.
 */
import type { EventRow, Probe, ProjectMeta } from '../types/domain';
import { leanWhenShorter, type LeanText } from './longStrings';

/** snake_case keys, as the probe engine and the database declare them. */
export function snake(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(snake);
  if (value && typeof value === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      out[k.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`)] = snake(v);
    }
    return out;
  }
  return value;
}

/** Only `keys`, and only those with a value. */
export function only<T extends object, K extends keyof T>(value: T, keys: readonly K[]): Pick<T, K> {
  const out = {} as Pick<T, K>;
  for (const k of keys) if (value[k] !== undefined) out[k] = value[k];
  return out;
}

/** `ProbeConfig` in `corelens-probe/src/types.rs`. */
export const PROBE_CONFIG_KEYS = [
  'id', 'projectId', 'objectKind', 'objectId', 'name', 'kind', 'target', 'tcpPort', 'intervalSeconds', 'timeoutMs',
  'failureThreshold', 'recoveryThreshold', 'warningLatencyMs', 'enabled', 'maintenance', 'httpPath', 'ignoreCertErrors',
  'expectedAddress', 'expectedBody', 'udpPayload', 'dnsServer', 'dnsRecord', 'snmpCredentialId',
] as const satisfies readonly (keyof Probe)[];

export const probeConfig = (p: Probe) => snake(only(p, PROBE_CONFIG_KEYS));

/** `ProjectMeta` in `src-tauri/src/db.rs`. */
export const PROJECT_META_KEYS = ['id', 'name', 'customer', 'site', 'ticket', 'engineer', 'description', 'createdAt', 'updatedAt', 'archived'] as const satisfies readonly (keyof ProjectMeta)[];

/** `ProjectPackage`: the document stays opaque to Rust and is sent whole. */
export const projectPackage = (pkg: { meta: ProjectMeta; documentVersion: number; document: unknown }) => ({
  meta: snake(only(pkg.meta, PROJECT_META_KEYS)),
  document_version: pkg.documentVersion,
  document: pkg.document,
});

/** `LeanDocument` in `src-tauri/src/lean.rs`: a document as text, with each
 *  of its long strings once beside it. */
export const leanDocument = (lean: LeanText) => ({ text: lean.text, strings: lean.strings });

/** A save sends its document lean when that is at least this many
 *  characters shorter: a picture many devices carry, sent once. */
export const LEAN_SAVES = 256 * 1024;

/**
 * What `save_project` is sent. A document whose long strings repeat goes as
 * lean text with the strings beside it, and the backend makes it whole before
 * it stores it: what is stored is the same either way. A thousand devices
 * drawn with a dozen stencils are twenty megabytes of JSON, nearly all of it
 * the pictures repeated, and a megabyte sent this way.
 */
export const saveProjectArgs = (
  pkg: { meta: ProjectMeta; documentVersion: number; document: unknown },
  known: number | null | undefined,
  workspaceId: string | null | undefined,
) => {
  const lean = leanWhenShorter(pkg.document, LEAN_SAVES);
  const rest = { knownUpdatedAt: known ?? null, workspaceId: workspaceId ?? null };
  return lean
    ? { package: projectPackage({ ...pkg, document: null }), lean: leanDocument(lean), ...rest }
    : { package: projectPackage(pkg), ...rest };
};

/** `EventRow` in `src-tauri/src/db.rs`. */
export const EVENT_ROW_KEYS = [
  'id', 'projectId', 'sessionId', 'timestampMs', 'objectType', 'objectId', 'objectName', 'eventType', 'previousStatus',
  'currentStatus', 'probeType', 'target', 'rttMs', 'message',
] as const satisfies readonly (keyof EventRow)[];

export const eventRow = (e: EventRow) => snake(only(e, EVENT_ROW_KEYS));

type Obj = Record<string, unknown>;
const pickAll = (value: unknown, keys: readonly string[]): Obj => only((value ?? {}) as Obj, keys);

/** `CredentialInput` in `src-tauri/src/discovery.rs`. */
export const credentialInput = (c: { username: string; password: string; enablePassword?: string }) =>
  pickAll(c, ['username', 'password', 'enablePassword']);

/** `TerminalLogin` in `src-tauri/src/terminal.rs`: a login typed in the
 *  terminal's Connect form, for the one session it opens. */
export const terminalLogin = (l: { username: string; password: string }) => pickAll(l, ['username', 'password']);

const SNMP_INPUT_KEYS = ['version', 'community', 'username', 'authProtocol', 'authPassword', 'privacy', 'privacyPassword'];

/** `CrawlInput` and what it holds, in `src-tauri/src/discovery.rs`. */
export const crawlInput = (input: object) => {
  const i = input as Obj;
  const out = pickAll(i, [
    'seed', 'subnets', 'crawlClasses', 'followAnywhere', 'maxHops', 'maxDevices', 'secondFactor', 'addressPreference', 'interfaceName', 'port',
    'transport', 'vdom', 'snmp', 'credentialId', 'snmpCredentialIds', 'details', 'bindings', 'reverseDns', 'concurrency',
    'perHostTimeoutSecs', 'retries', 'debugLog', 'supportCapture', 'fallbackCredentialIds', 'projectId', 'reach', 'scanSubnets',
  ]);
  if (Array.isArray(i.snmp)) out.snmp = i.snmp.map((s) => pickAll(s, SNMP_INPUT_KEYS));
  // `vrfs` and `overlay` were missing here added them,
  // so the two tick-boxes never reached Rust and the crawl never read either.
  if (i.details) out.details = pickAll(i.details, ['routes', 'spanningTree', 'vlans', 'vrfs', 'overlay']);
  if (Array.isArray(i.bindings)) out.bindings = i.bindings.map((b) => pickAll(b, ['scope', 'value', 'credentialId']));
  return out;
};

/** `BackupInput` and `BackupTarget`. */
export const backupInput = (input: object) => {
  const i = input as Obj;
  const out = pickAll(i, ['credentialId', 'targets', 'kinds', 'secondFactor', 'port', 'showCommands', 'paging', 'filePattern', 'snmpCopy', 'tables', 'transport']);
  if (Array.isArray(i.targets)) out.targets = i.targets.map((t) => pickAll(t, ['address', 'name', 'commands', 'site', 'sshPort', 'telnetPort']));
  if (i.snmpCopy && typeof i.snmpCopy === 'object') out.snmpCopy = pickAll(i.snmpCopy, ['credentialId', 'port']);
  return out;
};

/** `CollectionInput` in `src-tauri/src/collection.rs`. */
export const collectionInput = (o: object) => {
  const i = o as Obj;
  const out = pickAll(i, ['projectId', 'targets', 'port', 'osHint', 'roleOverride', 'planOnly', 'lightOnly', 'credentialId', 'keepDiagnostic', 'askAgain', 'loginClasses', 'transport', 'hopThrough', 'connectTimeoutSecs', 'authTimeoutSecs', 'apiCredentialId', 'fmcHost', 'snmpCredentialId', 'follow', 'fallbackCredentialIds', 'scanSubnets', 'legacySshHosts', 'forbidOlderSsh', 'secondFactor', 'atOnce', 'perHostTimeoutSecs', 'retries', 'sessionRetries', 'loginGapSecs', 'jumpGapSecs', 'commandPauseMs']);
  // How far to follow neighbours.
  if (i.follow && typeof i.follow === 'object') out.follow = pickAll(i.follow, ['maxHops', 'maxDevices', 'subnetLimit', 'followAnywhere']);
  // The jump server: where it is, its own saved login by id, and its reach.
  if (i.jumpServer && typeof i.jumpServer === 'object') out.jumpServer = pickAll(i.jumpServer, ['host', 'port', 'credentialId', 'reach']);
  // The saved-login rules: ids, never what a login holds.
  if (Array.isArray(i.bindings)) out.bindings = i.bindings.map((b) => pickAll(b, ['scope', 'value', 'credentialId']));
  return out;
};

/** `ViewOptions` in `corelens-topology/src/crawl_view.rs`. */
export const topologyViewOptions = (o: object) => pickAll(o, ['collapseBundles', 'collapseStacks', 'placeholders', 'minConfidence', 'vlan', 'vrf', 'seeds']);

/** `Request` and `DownLink` in `corelens-path/src/walk.rs`. */
export const pathRequest = (o: object) => {
  const r = o as Obj;
  const out = pickAll(r, ['from', 'to', 'vrf', 'protocol', 'port', 'sourcePort', 'downDevices', 'downLinks', 'traceroute', 'noReverse']);
  if (Array.isArray(r.downLinks)) out.downLinks = r.downLinks.map((l) => pickAll(l, ['device', 'interface']));
  return out;
};

/** `PathLiveInput` in `src-tauri/src/collection.rs`. */
export const pathLiveInput = (o: object) => {
  const i = o as Obj;
  const out = pickAll(i, ['runId', 'request', 'credentialId', 'port', 'path']);
  if (i.request && typeof i.request === 'object') out.request = pathRequest(i.request);
  return out;
};

/** `NeighboursInput` in `src-tauri/src/neighbours.rs`: a saved login by id, never one typed. */
export const neighboursInput = (o: object) => pickAll(o, ['projectId', 'address', 'credentialId', 'port']);

/** `CompareLiveInput` in `src-tauri/src/live_compare.rs`: one capture, and how its device is reached. */
export const compareLiveInput = (o: object) =>
  pickAll(o, ['device', 'filename', 'address', 'site', 'credentialId', 'port', 'telnetPort', 'transport', 'paging', 'filePattern']);

/** `SweepOptions` in `corelens-probe/src/sweep.rs`. */
export const sweepOptions = (o: object) => pickAll(o, ['timeoutMs', 'concurrency', 'identify', 'scanPorts', 'ports']);

/** `SaveCredential` in `src-tauri/src/vault_commands.rs`. */
export const saveCredential = (c: object) => pickAll(c, ['id', 'label', 'kind', 'username', 'secret', 'secondSecret', 'detail', 'forWorkspace']);

/** `Check` in `corelens-discover/src/checks.rs`. */
export const backupCheck = (c: object) => pickAll(c, ['id', 'name', 'command', 'expect', 'pattern', 'ignoreCase', 'block', 'severity', 'roles']);

/** `BaselineInput` in `src-tauri/src/baselines.rs`. */
export const baselineInput = (b: object) => pickAll(b, ['id', 'name', 'groupKind', 'groupValue', 'ignore', 'text']);

/** `ConnectedScope` in `src-tauri/src/connected.rs`: what a connected-devices list is narrowed to. */
export const connectedScope = (s: object) => pickAll(s, ['switches', 'vlans', 'kinds', 'text', 'needsReview', 'includeGone']);

/** `DeviceNote` in `src-tauri/src/connected.rs`: the engineer's word about one connected device. */
export const deviceNote = (n: object) => pickAll(n, ['kind', 'owner', 'location', 'notes']);

/** `DeviceKeys` in `corelens-discover/src/baseline.rs`: what the diagram says of one device. */
export const deviceKeys = (k: object) => pickAll(k, ['site', 'role', 'vendor', 'tags']);

/** Shape Data rows: `VisioDatum`. Absent stays absent. */
const visioData = (o: Obj) => (Array.isArray(o.data) ? { data: (o.data as unknown[]).map((r) => pickAll(r, ['label', 'value'])) } : {});

/** `VisioFont`. Absent stays absent. */
const visioFontOf = (o: Obj, key: 'font' | 'labelFont' | 'portFont' = 'font') =>
  o[key] && typeof o[key] === 'object' ? { [key]: pickAll(o[key] as object, ['face', 'size', 'bold', 'italic', 'color']) } : {};

/** `VisioDrawing`, `VisioPage`, `VisioShape`, `VisioLink`, `VisioZone`,
 *  `VisioNote`, `VisioDatum`, `VisioGlyph` and `VisioImage` in
 *  `src-tauri/src/visio.rs`. */
export const visioDrawing = (d: object) => {
  const drawing = d as Obj;
  return {
    ...pickAll(drawing, ['title']),
    ...(Array.isArray(drawing.glyphs) ? { glyphs: (drawing.glyphs as unknown[]).map((g) => pickAll(g, ['deviceType', 'svg'])) } : {}),
    ...(Array.isArray(drawing.images) ? { images: (drawing.images as unknown[]).map((i) => pickAll(i, ['id', 'dataUrl'])) } : {}),
    pages: ((drawing.pages as unknown[]) ?? []).map((p) => {
      const page = p as Obj;
      return {
        ...pickAll(page, ['name', 'width', 'height']),
        shapes: ((page.shapes as unknown[]) ?? []).map((s) => ({
          ...pickAll(s, ['id', 'name', 'x', 'y', 'width', 'height', 'deviceType', 'caption', 'fill', 'line', 'icon', 'outline', 'image']),
          ...visioData(s as Obj),
          ...visioFontOf(s as Obj),
        })),
        links: ((page.links as unknown[]) ?? []).map((l) => ({
          ...pickAll(l, ['from', 'to', 'label', 'points', 'sourcePort', 'targetPort', 'sourcePoint', 'targetPoint', 'route', 'color', 'weight', 'pattern', 'arrows', 'double']),
          ...visioData(l as Obj),
          ...visioFontOf(l as Obj, 'labelFont'),
          ...visioFontOf(l as Obj, 'portFont'),
        })),
        ...(Array.isArray(page.zones) ? { zones: (page.zones as unknown[]).map((z) => pickAll(z, ['name', 'x', 'y', 'width', 'height', 'fill', 'line'])) } : {}),
        ...(Array.isArray(page.notes) ? { notes: (page.notes as unknown[]).map((n) => ({ ...pickAll(n, ['text', 'x', 'y', 'width', 'height']), ...visioFontOf(n as Obj) })) } : {}),
      };
    }),
  };
};

/** `ClientError` in `src-tauri/src/applog.rs`: an error in the page, for the app's log. */
export const clientError = (e: object) => pickAll(e, ['where', 'kind', 'message', 'stack']);

/** `PageNote` in `src-tauri/src/applog.rs`: what a page whose process ended
 *  had noted about itself, for the app's log. Numbers and one word. */
export const pageNote = (n: object) =>
  pickAll(n, ['ageSeconds', 'upSeconds', 'devices', 'links', 'pages', 'inFront', 'monitoring', 'jobs', 'shells', 'lastAction', 'lastActionSeconds', 'heapMb']);

/** `DeviceIn` in `crates/corelens-advisories/src/lib.rs`: a device for a
 *  known-advisory check. Only the platform, model and version read from it
 *  may ever be sent online; the key and label stay on this computer. */
export const advisoryDevice = (d: object) => pickAll(d, ['key', 'label', 'vendor', 'model', 'software', 'platform', 'version']);
