/**
 * The only place the frontend talks to Rust.
 *
 * When the bundle is loaded in a plain browser (`npm run dev` without Tauri)
 * there is no backend, so project storage falls back to localStorage and any
 * probe call fails loudly. Nothing is simulated: a browser session cannot
 * produce probe results, and the UI says so.
 */
import { EMPTY_TREE, readTree, type FolderTree } from './projectFolders';
import { EMPTY_WORKSPACES, privacyChanged, readStamp, readWorkspaceSettings, readWorkspaces, type Workspace, type WorkspaceKey, type WorkspaceSettings, type WorkspaceStamp, type WorkspaceTree } from './workspaces';
import type { PagingMode } from './showCommands';
import { readAiSettings } from './aiSettings';
import { attachmentPayload, type Suggestion, type TerminalAttachment } from './copilot';
import type { AssertionSet, IntentDraft, Judged as IntentJudged } from './assertions';
import { orderedWrites } from './orderedWrites';
import { refusedBy } from './sharedProjects';
import type { BackupCheck, CheckResult } from './checks';
import type { VisioDrawing } from './visioExport';
import type { PageNote } from './pageNote';
import { advisoryDevice, backupCheck, backupInput, baselineInput, connectedScope, deviceNote, deviceKeys, clientError, pageNote, crawlInput, credentialInput, eventRow, probeConfig, saveCredential, saveProjectArgs, sweepOptions, visioDrawing, collectionInput, compareLiveInput, topologyViewOptions, pathRequest, pathLiveInput, neighboursInput, terminalLogin } from './ipcPayloads';
import type {
  EventRow,
  Probe,
  ProjectMeta,
  SessionState,
  VirtualAddress,
} from '../types/domain';

export const isDesktop =
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export class BackendUnavailable extends Error {
  constructor(what: string) {
    super(
      `${what} needs the Corelens desktop app. Run "npm run tauri dev" instead of opening the page in a browser.`,
    );
    this.name = 'BackendUnavailable';
  }
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const api = await import('@tauri-apps/api/core');
  return api.invoke<T>(cmd, args);
}

/** Whether the window has the whole screen, as the system has it. */
export async function windowIsFullScreen(): Promise<boolean> {
  return (await invoke<unknown>('window_full_screen')) === true;
}

/** Gives the window the whole screen, or takes it back: the main window,
 *  named by the call, and nothing else about it. */
export async function setWindowFullScreen(on: boolean): Promise<void> {
  await invoke('plugin:window|set_fullscreen', { label: 'main', value: on });
}

export interface ProjectPackage {
  meta: ProjectMeta;
  documentVersion: number;
  document: unknown;
}

/** `project.lock` beside a kept project, as `shared.rs` reports it. */
export interface LockView {
  engineer: string;
  machine: string;
  sinceMs: number;
  seenMs: number;
  mine: boolean;
  stale: boolean;
  /** Who else has the project open, this machine left out. */
  others?: (SharedPerson & { sinceMs: number })[];
}

/** Somebody, on some machine. */
export interface SharedPerson {
  engineer: string;
  machine: string;
}

/** One project found in the shared folder. */
export interface SharedEntry {
  folder: string;
  id: string;
  name: string;
  customer: string;
  site: string;
  ticket: string;
  engineer: string;
  updatedAt: number;
  lock: LockView | null;
  /** What the copy says of the workspace it was kept from; null for a
   *  copy written before workspaces. */
  workspace?: WorkspaceStamp | null;
}

/** The backend's question whether the window may go. */
export interface LeavingAsk {
  turn: number;
  why: 'close' | 'quit' | 'update' | 'goBack';
}

/** Where a project brought in goes: a workspace that exists, or one to make. */
export type ImportTarget = { workspaceId: string } | { newName: string };

/** What making a workspace ready for a project brought in did. */
export interface Placed {
  workspaceId: string;
  /** The workspace was made for it. */
  made: boolean;
  /** Local only was turned on for it, as it held where the project came from. */
  madeLocalOnly: boolean;
  /** Assistants were kept out of it, as they were where the project came from. */
  keptAssistantsOut: boolean;
}

const targetArgs = (target: ImportTarget) => ({
  workspaceId: 'workspaceId' in target ? target.workspaceId : null,
  newName: 'newName' in target ? target.newName : null,
});

/** The shared copy of a kept project, as it stands. */
export interface KeptStatus {
  folder: string;
  exists: boolean;
  updatedAt: number | null;
  /** The stamp of the shared copy this machine last read or wrote, when
   *  that is on record. */
  seenAt?: number | null;
  /** Why there is no copy to speak of: the folder is away, or what is in it
   *  cannot be read. */
  problem?: string | null;
  /** The project's name in that copy, and who saved it, where it says. */
  name?: string | null;
  savedBy?: SharedPerson | null;
  /** The stamps of the copies that were set aside for this one. */
  setAside?: number[];
  lock: LockView | null;
}

/** What writing the shared copy did. */
export interface KeptWritten {
  folder: string;
  /** The `updatedAt` of the shared copy that is there, when it is not the
   *  one this machine last saw: nothing was written then. */
  refused?: number | null;
  /** Who saved that copy, where it says. */
  refusedBy?: SharedPerson | null;
  /** The file a copy that could not be read was kept in first. */
  unreadableKept?: string | null;
  lock: LockView | null;
}

export interface ProbeResultDto {
  probeId: string;
  timestampMs: number;
  outcome:
    | 'success'
    | 'timeout'
    | 'unreachable'
    | 'refused'
    | 'dns_failure'
    | 'no_answer'
    | 'name_unknown'
    | 'os_error'
    | 'invalid_target'
    | 'not_run'
    | 'http_error'
    | 'certificate_error'
    | 'address_mismatch'
    | 'body_mismatch'
    /** Answered, and its uptime went backwards. */
    | 'restarted';
  rttMs: number | null;
  resolved: string[];
  summary: string;
  errorMessage: string | null;
}

export interface TracerouteProbeDto {
  host: string | null;
  rttMs: number | null;
}

export interface TracerouteHopDto {
  hop: number;
  probes: TracerouteProbeDto[];
}

export interface TracerouteResultDto {
  target: string;
  hops: TracerouteHopDto[];
  /** False when the run was cut short by its wall clock. The hops
   *  present are real; what lies past the last one is simply unknown. */
  complete: boolean;
  /** Cut short by a Stop, wherever it was pressed, not by its clock. */
  stopped?: boolean;
  /** The address it was sent to; null where the tool did not say. */
  address?: string | null;
}

export interface SessionInfo {
  sessionId: string | null;
  projectId: string | null;
  state: SessionState;
  probeCount: number;
}

const LS_KEY = 'corelens.projects.v1';

function lsAll(): Record<string, ProjectPackage> {
  try {
    const current = localStorage.getItem(LS_KEY);
    return current === null ? {} : JSON.parse(current);
  } catch {
    return {};
  }
}

function lsWrite(all: Record<string, ProjectPackage>) {
  localStorage.setItem(LS_KEY, JSON.stringify(all));
}

/** Rust returns snake_case; the UI uses camelCase. */
function camel<T>(value: unknown): T {
  if (Array.isArray(value)) return value.map((v) => camel(v)) as unknown as T;
  if (value && typeof value === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      out[k.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase())] = camel(v);
    }
    return out as T;
  }
  return value as T;
}


/** What a Visio drawing yielded. Mirrors `visio_import.rs`. */
export type ImportedDevice = {
  id: string;
  label: string;
  addresses: string[];
  deviceType: string;
  model: string;
  properties: Record<string, string>;
  /** The shape's centre, in inches from the drawing's bottom-left. */
  x: number;
  y: number;
  /** The shape's own size in inches, or 0 where the drawing left it to the
   *  master. A rack unit and a router icon are nothing like the same shape. */
  width: number;
  height: number;
  /** How the drawing set its name, where it said. Size in points. */
  labelStyle?: { bold: boolean; italic: boolean; size: number | null; color: string; align: string } | null;
};
export type ImportedLink = {
  source: string;
  target: string;
  label: string;
  sourcePort: string;
  targetPort: string;
  /** False means the link was inferred, not stated by the drawing. */
  glued: boolean;
  /** The colour the line was drawn in, as `#rrggbb`, or empty where the
   *  drawing left it to the theme. */
  color: string;
  /** The bends the connector was routed through, in drawing inches. */
  waypoints?: [number, number][];
};
export type ImportedPage = { name: string; devices: ImportedDevice[]; links: ImportedLink[] };
/** What the licence check found (src-tauri/src/licence). */
export interface LicenceView {
  state: 'trial' | 'licensed' | 'expiring' | 'expired' | 'trialOver';
  readOnly: boolean;
  daysLeft: number | null;
  trialEnds: string | null;
  customer: string | null;
  licenceId: string | null;
  expiry: string | null;
  seats: number | null;
  features: string[];
  problem: string | null;
  /** The reason a licence file is not used, as a short name the page words
   *  itself; null when there is none. Older backends send nothing. */
  problemKind?: LicenceProblemKind | null;
  /** The expiry date of a licence refused as expired. */
  problemExpiry?: string | null;
  /** This computer's request code, which a licence for it is issued for. */
  requestCode?: string | null;
  /** Why this computer has no request code. */
  machineProblem?: string | null;
  clockBack: boolean;
}
/** Why a licence was not used or not loaded. `file` is a file that could not
 *  be read at all. */
export type LicenceProblemKind = 'otherComputer' | 'unbound' | 'signature' | 'expired' | 'noMachine' | 'malformed' | 'newer' | 'invalid' | 'file';
/** What licence_load rejects with. */
export interface LicenceLoadError {
  kind: LicenceProblemKind;
  message: string;
  expiry: string | null;
}

/** The AI bridge as Settings shows it. */
export interface McpStatus {
  enabled: boolean;
  /** Local only is on: the bridge is off and cannot be switched on. */
  localOnly?: boolean;
  listening: boolean;
  error: string | null;
  executable: string;
  /** What each MCP client needs to start this executable, in the dropdown's order. */
  setups: { client: McpClientId; text: string }[];
  /** After an upgrade that left every workspace letting assistants in, the
   *  workspaces that still do, until the notice is dismissed. */
  allowedNotice?: { id: string; name: string; unassigned?: boolean }[];
}
export type McpClientId = 'claudeCode' | 'claudeDesktop' | 'vscode' | 'vscodeCli' | 'copilotCli' | 'visualStudio' | 'codex' | 'cursor' | 'windsurf' | 'gemini' | 'other';

/** One call a client made, as the audit log keeps it (already redacted). */
export interface McpActivity {
  id: number;
  atMs: number;
  projectId: string | null;
  tool: string;
  arguments: string;
  device: string;
  address: string;
  command: string;
  outcome: 'ok' | 'error' | 'withheld' | 'refused';
  result: string;
  bytes: number;
  durationMs: number;
  /** The investigation the call was part of; empty when none, null on a row
   *  written before the record kept it. */
  investigationId: string | null;
}

/** Why a chain of the ledger stops verifying, at its first broken record. */
export type LedgerBreak = 'missing' | 'altered' | 'unlinked' | 'bodyAltered' | 'bodyMissing' | 'erasedUnrecorded';

/** What a chain's signed checkpoints show is wrong. */
export type LedgerProblem =
  | { kind: 'badSignature'; headSeq: number; atMs: number }
  | { kind: 'rewritten'; seq: number; atMs: number }
  | { kind: 'truncated'; signedHeadSeq: number; chainEndsAt: number; atMs: number }
  | { kind: 'unpinnedKey'; fingerprint: string; declared: boolean }
  | { kind: 'unsignedGap'; below: number; anchorSeq: number }
  | { kind: 'noSignedCheckpoint' }
  | { kind: 'keyNotPinned' };

/** One chain of the ledger, checked against a pinned key. */
export interface LedgerChainCheck {
  /** `app`, or `project:<id>`. */
  name: string;
  records: number;
  ok: boolean;
  chain: {
    checked: number;
    broken: { seq: number; reason: { kind: LedgerBreak } } | null;
    erased: { seq: number; reason: string }[];
    /** Records removed from the chain's start by age, as its anchor declares them. */
    pruned: { below: number; anchorSeq: number; atMs: number; cutoffMs: number; removed: number } | null;
  };
  problem: LedgerProblem | null;
  lastSigned: { headSeq: number; atMs: number; reason: string; fingerprint: string } | null;
  checkpoints: number;
  pinnedCheckpoints: number;
  unsignedAfter: number;
  owed: number[];
  /** Why nothing vouches for a whole chain of this computer: no checkpoint
   *  has signed it yet; ones this computer signed of it are gone from the
   *  ledger, whatever is left of them; or it is not known. */
  unsigned?: 'notYet' | 'missing' | 'unknown';
  /** The record from which a person had it signed again although signatures
   *  before it were missing. */
  signedFrom?: { seq: number; atMs: number };
  /** Read from a workspace's export: records there without their content. */
  withheld?: number;
  /** Read from a workspace's export: records shown with a name replaced. */
  redacted?: number[];
}

/** Which part of the ledger the Audit page shows: the application's
 *  chain, a workspace (its projects' chains and the application's records
 *  that name them), or a project's chain. Without an id, what is open. */
export interface AuditScope {
  kind: 'app' | 'workspace' | 'project';
  id?: string | null;
}

/** What the Audit page narrows the records to. A kind ending in a dot is
 *  a family of kinds (`change.`). */
export interface AuditFilter {
  kind?: string | null;
  device?: string | null;
  fromMs?: number | null;
  toMs?: number | null;
}

/** One record of the ledger as the Audit page lists it. */
export interface LedgerRecord {
  chain: string;
  projectId: string | null;
  project: string | null;
  seq: number;
  atMs: number;
  kind: string;
  actor: string;
  devices: string[];
  body: unknown;
  /** Why its content was erased. */
  erased?: string;
  /** Another workspace's name was replaced in what is shown. */
  redacted?: boolean;
}

export interface AuditListing {
  records: LedgerRecord[];
  matching: number;
  total: number;
  kinds: string[];
  devices: string[];
}

/** The ledger checked in Settings. */
/** How a project's ledger records travel to its syslog server. */
export type ForwardTransport = 'tls' | 'tcp' | 'udp';

/** A project's forwarding of its ledger to the person's syslog server. */
export interface ForwardStatus {
  configured: boolean;
  enabled: boolean;
  host: string;
  port: number;
  transport: ForwardTransport;
  caPem: string | null;
  optedInMs: number | null;
  sentSeq: number;
  headSeq: number;
  pending: number;
  lastSentMs: number | null;
  lastError: string | null;
  lastErrorMs: number | null;
  /** Why it is off when it was not turned off by hand: local only turned it off. */
  offReason: 'localOnly' | null;
}

/** Where forwarding is turned on to. */
export interface ForwardTarget {
  host: string;
  port: number | null;
  transport: ForwardTransport;
  caPem: string | null;
}

export interface AuditCheck {
  pinned: string[];
  /** The key checked against is the one this computer signs with now. */
  pinnedIsCurrent: boolean;
  currentKey: string | null;
  chains: LedgerChainCheck[];
}

/** A call starting or ending, for the status strip. */
export interface McpCall {
  tool: string;
  device: string;
  running: boolean;
  outcome: string;
}

/** A configuration change a model proposed, as Rust keeps it
 *  (`src-tauri/src/mcp/changes`). Every text in it is already redacted. */
export interface ChangeDiffLine {
  mark: ' ' | '+' | '-';
  text: string;
}
export interface ChangeHardBlock {
  command: string;
  risk: string;
}
export interface ChangeAssessment {
  class: 'low' | 'medium' | 'high';
  hardBlocks: ChangeHardBlock[];
  summary: string;
}
export interface ChangeExchange {
  command: string;
  output: string;
}
export interface ChangeCheck {
  command: string;
  ok: boolean;
  output: string;
}
export type ChangeTargetStatus =
  | 'pending'
  | 'denied'
  | 'notRun'
  | 'running'
  | 'pushFailed'
  | 'verified'
  | 'verifyFailed'
  | 'deviceRollingBack'
  | 'rolledBack'
  | 'rollbackFailed'
  | 'kept'
  | 'keepFailed'
  | 'saved'
  | 'saveFailed'
  | 'commandSent'
  | 'commandFailed'
  | 'interrupted';
export type ChangeStatus = 'pending' | 'denied' | 'timedOut' | 'withdrawn' | 'running' | 'done' | 'failed' | 'interrupted';
/** How heavy a verify command is: a read the catalog calls light or heavy, or a probe that sends packets. */
export type VerifyRating = 'light' | 'heavy' | 'probe';
/** What a read-back after a device's confirm timer found. */
export type ChangeTimerFound = 'rolledBackByDevice' | 'stillChanged' | 'unknown';

export interface ChangeTarget {
  seq: number;
  device: string;
  address: string;
  /** The SSH port it was read on for the proposal, and the only one the
   *  change is sent to; absent in a record from before it was kept, whose
   *  device was dialled on 22. */
  port?: number;
  platform: string;
  platformName: string;
  /** The lines as approved, through the gate: a secret in one shows as the mark. */
  commands: string[];
  /** Whether the gate took something out of `commands`; absent in a record kept before it was told. */
  touchesSecret?: boolean;
  verifyCommands: string[];
  /** How heavy each verify command is, in the same order; empty in a record kept before they were rated. */
  verifyRatings: VerifyRating[];
  assessment: ChangeAssessment;
  predicted: ChangeDiffLine[];
  predictedIsModel: boolean;
  rollbackPlan: string;
  status: ChangeTargetStatus;
  message: string;
  snapshot: string;
  actual: ChangeDiffLine[];
  push: ChangeExchange[];
  verification: ChangeCheck[];
  rollback: ChangeExchange[];
  /** What the device said when it was read back after its confirm timer: reads only. */
  readBack?: ChangeExchange[];
  /** When the device puts the configuration from before the change back by itself unless confirmed, by Corelens's clock; null where no timer counts down. */
  confirmByMs: number | null;
  /** When Corelens reads the device back by itself after its deadline; absent or null where no read-back is due. */
  readBackAtMs?: number | null;
  /** What the read-back after the device's timer found, where it settled the timer; absent or null where none did. Kept apart from `status`, which what came after (a rollback approved) moves on. */
  readBackFound?: ChangeTimerFound | null;
  /** The device's own confirm timer for this change, sized and frozen at proposal; absent where the device runs none. */
  timer?: ChangeTimer | null;
  /** The platform's safety net as data; absent on a rollback, a keep or a save. */
  safetyNet?: ChangeSafetyNet | null;
  updatedMs: number;
  /** A rollback's one mechanism; absent or null on any other kind. */
  mechanism?: ChangeRollbackMechanism | null;
  /** What a rollback that restores a whole configuration asks the device first: its preview of the restore, compared with the rollback's diff before anything is restored. Its reply is in `rollback` under the same command once read. */
  preview?: string | null;
  /** What a rollback would undo beyond the change it puts back, as the device's preview showed it. */
  alsoUndoes?: ChangeDiffLine[];
  /** Mechanisms that already failed for the change this rollback puts back. */
  failedMechanisms?: ChangeRollbackMechanism[];
  /** The lines (their place in `commands`) whose secret the engineer types in the dialog, where the line shows `<secret-typed-at-approval>`. */
  secretSlots?: number[];
  /** How the change would be undone, said before approval where Corelens works it out; absent on other platforms and kinds. */
  undo?: ChangeUndo | null;
  /** What is read before the push and after it, chosen at proposal; absent on a rollback, a keep, or a record kept before checks were planned. */
  checkPlan?: ChangeCheckPlan | null;
  /** The readings before and after the push, compared fact by fact. */
  checks?: ChangeChecks | null;
  /** What the change reaches over the project's newest collection run, and the devices read before and after it; a change's only. */
  blastRadius?: ChangeBlastRadius | null;
  /** Every line the push types, in order: a change's only. */
  typed?: ChangeTypedLine[];
  /** The device's own diff of the lines, typed into its candidate configuration at proposal and discarded; Junos and IOS XR only. */
  trial?: ChangeTrial | null;
}
/** One line a push types: a read, a line that opens or leaves configuration mode, one of the change's lines, or the commit. */
export interface ChangeTypedLine {
  text: string;
  kind: 'read' | 'mode' | 'line' | 'commit';
}
/** The trial at proposal: the read of the candidate's diff, its reply, why there is none, and what was sent. */
export interface ChangeTrial {
  command: string;
  diff: string;
  note: string;
  exchanges: { command: string; output: string }[];
}
/** A device's own confirm timer as sized for one change: the number the push types. */
export interface ChangeTimer {
  minutes: number;
  unit: string;
  /** As typed. */
  command: string;
  /** What runs under it, by allowance. */
  estimateMs: number;
  /** The time left inside it to decide on a change its checks held. */
  decisionMs: number;
  /** The margin before the deadline inside which nothing is confirmed. */
  marginMs: number;
  min: number;
  max: number;
  /** Checks left out so that the timer fits. */
  dropped: string[];
  /** How long after the deadline Corelens reads the device back; absent in a record kept before it was given. */
  readBackGraceMs?: number;
}
/** A platform's own confirm timer, as the platform takes it. */
export interface ChangeTimerRange {
  command: string;
  unit: string;
  min: number;
  max: number;
  needs: string | null;
}
/** One platform's safety net, as Rust's table holds it. */
/** How a change would be undone, worked out before it is pushed. */
export interface ChangeUndo {
  /** Whether Corelens can propose the undo itself after the push; where it cannot, approving needs the engineer's tick. */
  automatic: boolean;
  how: string;
  /** The lines that would undo it, secrets masked. */
  lines: string[];
}

/** A secret typed in the approval dialog for one line of one device. */
export interface ChangeSlotValue {
  seq: number;
  line: number;
  value: string;
}

export interface ChangeSafetyNet {
  platform: string;
  /** What the device keeps before the push. */
  mechanism: string;
  timer: ChangeTimerRange | null;
  confirm: string | null;
  statusRead: string | null;
  /** The way a change is rolled back once pushed, each its own approval. */
  rollback: string;
  persistence: string;
  save: string | null;
  refusedLine: string;
  /** What the device does by itself when its timer runs out; absent or null without a timer. */
  atExpiry?: string | null;
  /** Whether the platform's procedure has met a device of its kind; absent on older records, which had not. */
  verifiedAgainstHardware?: boolean;
}
/** Where a claim about what a change reaches was read: a device's reply to a command, by Corelens's clock. */
export interface ChangeCited {
  device: string;
  command: string;
  ranMs: number;
  clock: string;
}
/** Whether the run still describes the device: its kept configuration against the one read for the proposal. */
export type ChangeStaleness = { state: 'current' } | { state: 'stale'; lines: number } | { state: 'notKept' } | { state: 'notInRun' } | { state: 'noRun' };
/** Why what a line or an object reaches cannot be said: `not_mapped`, `not_collected` (with the table), `not_in_run`, `no_run`. */
export interface ChangeUnknownReach {
  reason: string;
  table?: string;
}
/** One device the change reaches: read before and after it in a login of its own at `address`, or not read and why. */
export interface ChangeNeighbourSeen {
  device: string;
  runName: string;
  address: string | null;
  /** The port it is dialled on, where that is not 22. */
  port?: number;
  read: boolean;
  why: string | null;
  steps: ChangePlannedCheck[];
}
/** What a device's change reaches, as Rust worked it out over the project's newest collection run. Text in it was read from devices: data, shown as such. */
export interface ChangeBlastRadius {
  run: { id: string; finishedMs: number; ageMs: number } | null;
  staleness: ChangeStaleness;
  objects: {
    object: Record<string, unknown>;
    change: string;
    known: boolean;
    unknown: ChangeUnknownReach | null;
    dependents: { device: string; kind: string; subject: string; because: string; cite: ChangeCited }[];
    reached: string[];
  }[];
  unknownLines: { line: string; unknown: ChangeUnknownReach }[];
  /** Each flow of interest re-traced: its `flow` (`from`, `to`) and `verdict` (`unchanged`, `changed`, `stops`, `unknown`), among the rest. */
  flows: { flow?: { from?: string; to?: string }; verdict?: string }[];
  neighbours: ChangeNeighbourSeen[];
  raised: string[];
  classByText: string;
}
/** Where a check plan's gates were evaluated from: the device's capabilities
 *  in the project's newest collection run, or, without one, only the
 *  commands every device of the platform answers. */
export type ChangeGates = { from: 'run'; run: string; finishedMs: number } | { from: 'noRun' } | { from: 'notInRun'; run: string };
/** One command of a check plan. */
export interface ChangePlannedCheck {
  /** The catalog step it is; null for a verify command no step is. */
  step: string | null;
  command: string;
  /** The tables its rows fill; empty for one read as text. */
  tables: string[];
  /** `light`, `heavy` or `probe`. */
  weight: string;
  /** Compared fact by fact; otherwise read by the engineer. */
  compared: boolean;
  /** Given by the proposal as a verify command. */
  verify: boolean;
}
export interface ChangeCheckPlan {
  steps: ChangePlannedCheck[];
  /** The tables compared. */
  tables: string[];
  gates: ChangeGates;
  /** The objects the lines touch, as the configuration names them. */
  objects: string[];
  /** Lines whose object could not be said. */
  unmapped: string[];
  leftOut: { command: string; why: string }[];
  /** What the dialog says about the plan, where it has something to say. */
  note: string;
  /** The devices the change reaches, each read before and after it in a login of its own at this address. */
  neighbours?: { device: string; address: string; /** Where it is not 22. */ port?: number; steps: ChangePlannedCheck[] }[];
}
/** One reading of one planned command. `ranMs` is when the reply arrived by
 *  Corelens's own clock, which `clock: 'computed'` says. */
export interface ChangeReading {
  ranMs: number;
  clock: string;
  /** `ok`, `refused`, `failed` or `unreadable`. */
  status: string;
  output: string;
  why: string | null;
}
/** One fact that moved between the two readings of a command. */
export interface ChangeMoved {
  device: string;
  table: string;
  key: string;
  /** `new`, `lost` or `changed`; for a read judged line by line, `absent`
   *  (a pushed line not there after) or `unprinted` (in effect, confirmed
   *  by another read, though the running configuration does not print it). */
  change: string;
  columns: { column: string; before: string; after: string }[];
  expected: boolean;
}
/** How a command's two readings were compared: fact by fact, as text for
 *  the engineer, or not at all since one of them was not read. */
export type ChangeCompared = 'facts' | 'text' | 'notCaptured';
/** One planned command, its two readings and what moved. */
export interface ChangeCheckRow {
  /** The port it was read on; absent in a record from before it was kept, which is 22. */
  port?: number;
  device: string;
  address: string;
  command: string;
  step: string | null;
  before: ChangeReading | null;
  after: ChangeReading | null;
  compared: ChangeCompared;
  moved: ChangeMoved[];
}
export type ChangeVerdict = 'clean' | 'regressed' | 'incomplete';
/** A device's checks: each planned command before and after. */
export interface ChangeChecks {
  rows: ChangeCheckRow[];
  regressions: number;
  notCompared: number;
  verdict: ChangeVerdict;
}
/** How a rollback puts a device back: exactly one per proposal. */
export type ChangeRollbackMechanism = 'revertNow' | 'abortSession' | 'deviceCopy' | 'reverseLines';
/** Diagnose network: what a run is asked for. */
export type DiagnoseScopeKind = 'project' | 'site' | 'devices' | 'path';
export interface DiagnoseArgs {
  scope: DiagnoseScopeKind;
  site?: string | null;
  targets?: string[] | null;
  src?: string | null;
  dst?: string | null;
  port?: number | null;
  depth?: 'auto' | 'quick' | 'full';
  symptom?: string | null;
  /** The most commands any one device is asked over the run. */
  budget?: number | null;
  /** Call on these domain specialists alone; none for all of them. */
  specialists?: string[] | null;
  /** For one client's complaint: its MAC address or user name, which each
   *  saved ISE is asked about. */
  client?: string | null;
  /** The person's approval to ask the online advisory sources about the
   *  run's devices (from `advisoriesPlan`). */
  advisoryApproval?: string | null;
}
// ------------------------------------------------------- known advisories

/** Where an advisory came from. */
export type AdvisorySource = 'builtin' | 'ciscoPsirt' | 'nvd' | 'cisaKev' | 'paloAlto';
/** A device for a known-advisory check. Only the platform, model and
 *  version read from it may be sent online; `key` and `label` never are. */
export interface AdvisoryDevice {
  key: string;
  label: string;
  vendor?: string;
  model?: string;
  software?: string;
  platform?: string | null;
  version?: string | null;
}
export interface Advisory {
  id: string;
  cves: string[];
  title: string;
  severity: 'Critical' | 'High' | 'Medium' | 'Low' | 'Unknown';
  cvss: number | null;
  affected: string | null;
  fixed: string[];
  exploited: boolean;
  source: AdvisorySource;
  url: string;
  condition: string | null;
}
/** Why a device, or one source for it, was not checked. */
export interface AdvisoryUnchecked {
  source: AdvisorySource | null;
  reason: 'noVersion' | 'unknownPlatform' | 'notCovered' | 'notApproved' | 'off' | 'noCredentials' | 'failed';
  detail: string;
}
/** One request an online source would make: everything it carries. */
export interface AdvisoryRequest {
  source: AdvisorySource;
  host: string;
  platform: string;
  model: string | null;
  version: string;
  sent: string;
}
export interface AdvisoryDevicePlan {
  key: string;
  label: string;
  platform: string | null;
  platformLabel: string | null;
  version: string | null;
  model: string;
  requests: AdvisoryRequest[];
  unchecked: AdvisoryUnchecked[];
}
export interface AdvisoryPlanOut {
  plan: {
    devices: AdvisoryDevicePlan[];
    requests: AdvisoryRequest[];
    downloads: { source: AdvisorySource; host: string; sent: string }[];
  };
  /** The id the person approves the online part by; null when nothing
   *  would be sent. */
  approval: string | null;
  localOnly: boolean;
  sources: AdvisorySource[];
}
export interface AdvisoryDeviceResult {
  key: string;
  label: string;
  platform: string | null;
  platformLabel: string | null;
  version: string | null;
  advisories: Advisory[];
  checked: AdvisorySource[];
  unchecked: AdvisoryUnchecked[];
}
export interface AdvisorySettings {
  cisco: boolean;
  nvd: boolean;
  kev: boolean;
  paloAlto: boolean;
  /** Whether each is kept; null where the keychain could not be read. */
  ciscoClientId: boolean | null;
  ciscoClientSecret: boolean | null;
  nvdKey: boolean | null;
  localOnly: boolean;
}
export type AdvisoryKey = 'ciscoClientId' | 'ciscoClientSecret' | 'nvdKey';
export type AdvisoryToggle = 'cisco' | 'nvd' | 'kev' | 'paloAlto';

/** A domain specialist a run can be focused on. */
export interface DiagnoseSpecialist {
  id: string;
  title: string;
  about: string;
}
/** What one specialist looked at and found in a run. */
export interface DiagnoseSpecialistSummary {
  id: string;
  title: string;
  called: boolean;
  passed: number;
  findings: number;
  worst: DiagnoseSeverity | null;
  notChecked: number;
  causes: string[];
}
/** What one platform's playbook asks at a depth, before anything is sent. */
export interface DiagnosePreview {
  platform: string;
  title: string;
  /** Asked first; with `auto`, `then` only when those name no cause. */
  first: string[];
  then: string[];
}
export type DiagnoseSeverity = 'info' | 'warning' | 'critical';
export type DiagnoseLayer = 'health' | 'l1' | 'l2' | 'l3' | 'services' | 'firewall' | 'drift' | 'path';
export interface DiagnoseFinding {
  id: string;
  check: string;
  title: string;
  layer: DiagnoseLayer;
  severity: DiagnoseSeverity;
  device: string;
  says: string;
  fields: Record<string, string>;
  evidence: string[];
  fix?: string;
  /** The command it was read from, as sent; empty or absent when read
   *  across devices or by an older build. */
  command?: string;
  /** When that command was answered, ms since the epoch; 0 or absent when
   *  not known. */
  askedMs?: number;
  /** Every answer it was read from; absent in a report stored before
   *  findings cited their answers. */
  cites?: DiagnoseCite[];
}
/** One answer a finding was read from. */
export interface DiagnoseCite {
  device: string;
  /** The table its rows went into; absent when the text itself was read. */
  table?: string;
  /** The command as sent. */
  command: string;
  /** When it was answered, ms since the epoch; 0 when not known. */
  atMs: number;
  /** The run it was answered in, when not this one. */
  run?: string;
  /** That run is a collection run, not a diagnosis. */
  collected?: boolean;
}
export interface DiagnoseCause {
  id: string;
  title: string;
  severity: DiagnoseSeverity;
  confidence: number;
  why: string;
  findings: string[];
  supporting: string[];
  rulingOut: string[];
  /** What could be lost (changes that are not saved), not what is broken. */
  risk?: boolean;
}
/** The application's Meraki key, without the key. */
export interface MerakiAppKey {
  set: boolean;
  label: string;
  /** A project's key just adopted as the application's: said once. */
  movedFrom: string | null;
}
/** The id that asks the backend for the application's Meraki key. */
export const MERAKI_APP_KEY_ID = 'meraki-application-key';
export interface DiagnosePlanStep {
  seq: number;
  cause: string;
  /** What was found on this device, where the cause is named for the device
   *  at the other end of the link. */
  atThisEnd?: string;
  device: string;
  kind: 'change' | 'save' | 'api';
  title: string;
  commands: string[];
  verify: string[];
  impact: string;
  rollback: string;
  risk: string;
  status: 'ready' | 'proposed' | 'suggested' | 'manual' | 'notProposed';
  note: string;
  proposalId: string | null;
  /** The API change (Meraki, FMC) this step was proposed as. */
  apiProposalId?: string | null;
  /** What applies an API step: `meraki`. */
  target?: string;
  /** A fix made through a vendor's API (Meraki, an FMC, ISE): the request
   *  that would make it and, for an FMC, the deployment after it. */
  api?: DiagnoseApiCall;
}
/** One request to a vendor's API, as a fix plan proposes it. Nothing sends
 *  it from Diagnose. */
export interface DiagnoseApiCall {
  target: 'meraki' | 'fmc' | 'cdfmc' | 'ise' | '';
  method: string;
  path: string;
  body?: unknown;
  /** Each setting the body changes and its value now. */
  before?: Record<string, string>;
  merge?: boolean;
  note?: string;
  then?: DiagnoseApiCall;
}
export interface DiagnoseHopCheck {
  what: string;
  ok: boolean;
  detail: string;
  /** It passes traffic, but not cleanly (port errors, a finding below
   *  critical). Absent from reports of older builds. */
  warn?: boolean;
  /** The finding it is, by id; empty for a check read from a table. */
  finding?: string;
  /** The command it was read from, as sent; empty when not known. */
  command?: string;
  /** When that command was answered, ms since the epoch; 0 when not known. */
  askedMs?: number;
  /** Answered in the collection run the path was modeled over. */
  collected?: boolean;
}
export interface DiagnoseHop {
  device: string;
  inPort: string;
  outPort: string;
  checks: DiagnoseHopCheck[];
  /** Findings at warning or critical on this device in the forwarding
   *  layers (1, 2, 3, firewall), by id: the hop is degraded. */
  faults?: string[];
}
/** One of the paths a packet may take between the two ends. */
export interface DiagnosePathLeg {
  hops: DiagnoseHop[];
  firstBreak: number | null;
  /** The device a modeled path stops at before the far end. */
  endsAt?: string;
}
/** Where a plan step still ready stands in the plan the app is proposing:
 *  waiting for the step before it on the same device, or having its
 *  device read for the proposal. */
export type DiagnoseQueued = { state: 'waits'; after: number } | { state: 'proposing' };

export interface DiagnoseReport {
  id: string;
  /** By step number, for the steps still ready that the app is proposing
   *  now. A ready step it does not name is one nothing is proposing. */
  queue?: Record<number, DiagnoseQueued>;
  /** By step number, for the steps proposed through a vendor's API: what
   *  became of the change, as its record says now. */
  api?: Record<number, ApiChangeStatus>;
  scope: { kind: DiagnoseScopeKind; site?: string; devices?: string[]; src?: string; dst?: string };
  depth: 'quick' | 'full';
  symptom: string | null;
  startedMs: number;
  finishedMs: number;
  cancelled: boolean;
  summary: string[];
  devices: { name: string; address: string; platform: string; reached: boolean; error: string | null; commandsRun: number; commandsFailed: number; via?: string | null }[];
  causes: DiagnoseCause[];
  findings: DiagnoseFinding[];
  passed: { check: string; title: string; layer: DiagnoseLayer; devices: string[]; says: string }[];
  /** `title`: what the check is called; `absent`: the device does not have
   *  what it is about, so nothing was missed. Neither is in a report stored
   *  by an older build. */
  notChecked: { device: string; check: string; title?: string; why: string; absent?: boolean }[];
  plan: DiagnosePlanStep[];
  diff: { previousId: string; previousMs: number; new: string[]; resolved: string[]; unchanged: number; /** Not looked at again this time. */ notChecked?: string[] } | null;
  path: {
    src: string;
    dst: string;
    hops: DiagnoseHop[];
    firstBreak: number | null;
    probe: string[];
    note: string;
    /** Every path the packet may take, the first being `hops`; absent from
     *  reports of older builds. */
    legs?: DiagnosePathLeg[];
    /** What is not known of how an end is plugged in, as sentences. */
    openEnds?: string[];
    /** Modeled over a collection run, not taken from the drawn links. */
    modeled?: boolean;
  } | null;
  playbooks: string[];
  /** Per device, per table, the rows the run parsed, values redacted;
   *  what a hop's checks read. */
  tables?: Record<string, Record<string, Record<string, string>[]>>;
  /** The symptom playbook the complaint matched, `id@version`. */
  symptomPlaybook?: string | null;
  /** What that playbook considered, and what became of each. */
  hypotheses?: DiagnoseHypothesis[];
  /** How the run went, stage by stage. */
  timeline?: { atMs: number; title: string; detail: string }[];
  /** Saved patterns a complaint like this one matches. */
  seenBefore?: DiagnoseSeenBefore[];
  /** What each domain specialist looked at and found. */
  specialists?: DiagnoseSpecialistSummary[];
  /** An automatic run's checks after the quick ones, one at a time, and
   *  what they left unknown. Absent on runs that never went past them. */
  investigation?: DiagnoseInvestigation | null;
}
/** A device a hypothesis was not settled on, and why. */
export interface DiagnoseGap {
  device: string;
  why: string;
}
/** One check an investigation asked. */
export interface DiagnoseRound {
  n: number;
  check: string;
  title: string;
  devices: string[];
  /** `DEVICE: command`, each as it was sent. */
  commands: string[];
  cost: number;
  bearsOn: string[];
  why: string;
  alternatives: string[];
  outcome: string;
}
/** A hypothesis an investigation could not settle. */
export interface DiagnoseUnknown {
  cause: string;
  title: string;
  state: 'found' | 'not_checked' | 'cannot_be_checked';
  why: string;
  devices: DiagnoseGap[];
}
/** The check an investigation would ask next. */
export interface DiagnoseNextCheck {
  check: string;
  title: string;
  devices: string[];
  commands: string[];
  cost: number;
  settles: string[];
  why: string;
  /** Why it was not asked, when the budget stopped it. */
  blocked: string | null;
}
export interface DiagnoseInvestigation {
  rounds: DiagnoseRound[];
  stopped: string;
  unknown: DiagnoseUnknown[];
  next: DiagnoseNextCheck | null;
  /** What to check by hand when no next check can be named and the run
   *  did not settle. */
  byHand: string[];
  /** The run ended on a cause it is sure enough of: nothing more to ask.
   *  Absent on reports stored before it was kept. */
  settled?: boolean;
  /** After its checks, the rest of every playbook was asked. */
  restAsked?: boolean;
}
/** A saved pattern a run's complaint matched. The complaint's words and the
 *  commands come only for the project it was saved in. */
export interface DiagnoseSeenBefore {
  pattern: number;
  savedMs: number;
  cause: string;
  title: string;
  platform: string;
  foundNow: boolean;
  sameProject: boolean;
  symptom: string;
  commands: string[];
  runId: string;
}
export interface DiagnosePattern {
  id: number;
  savedMs: number;
  playbook: string;
  cause: string;
  platform: string;
  sameProject: boolean;
  symptom: string;
  commands: string[];
  runId: string;
}
export interface DiagnoseHypothesis {
  cause: string;
  title: string;
  /** `explained`: its check found something, which a likelier cause explains. */
  status: 'found' | 'explained' | 'ruled_out' | 'not_checked';
  why: string;
  found: string | null;
  /** The devices it was not settled on, and why. */
  left?: DiagnoseGap[];
  /** Why it cannot be checked here, or how it was narrowed. */
  note?: string;
}
export interface DiagnoseSummary {
  id: string;
  scope: string;
  startedMs: number;
  source: string;
  critical: number;
  warning: number;
  topCause: string | null;
  cancelled: boolean;
}
export interface DiagnoseProgress {
  runId: string;
  projectId: string;
  kind: 'started' | 'device' | 'finished' | 'failed' | 'plan';
  scope: string;
  devices: string[];
  device: string;
  state: '' | 'waiting' | 'running' | 'done' | 'unreachable' | 'stopped';
  done: number;
  total: number;
  command: string;
  summary: string[];
  error: string;
}

/** Which vendor API an API change goes through. */
export type ApiTarget = 'meraki' | 'fmc' | 'cdfmc';
export type ApiMethod = 'PUT' | 'POST' | 'DELETE';
export interface ApiStep {
  method: ApiMethod;
  path: string;
  body?: unknown;
  /** The GET that reads the object first; its answer is what a rollback puts back. */
  read?: string | null;
  what: string;
}
export interface ApiSetting { name: string; before: string; after: string }
export interface ApiExpect { path: string; pointer: string; value: unknown }
export interface ApiDeployDevice { id: string; name: string }
export interface ApiTouches { organization?: string | null; network?: string | null; device?: string | null; object?: string | null; name: string }
export interface ApiProposal {
  target: ApiTarget;
  host?: string | null;
  credentialId: string;
  touches: ApiTouches;
  title: string;
  why: string;
  evidence: string[];
  settings: ApiSetting[];
  steps: ApiStep[];
  expect: ApiExpect[];
  risk: string;
  blastRadius: string;
  deployTo: ApiDeployDevice[];
  manualSteps: string[];
  undoSteps: string[];
}
export type ApiChangeStatus = 'pending' | 'denied' | 'running' | 'verified' | 'failed' | 'rollbackFailed' | 'rolledBack' | 'interrupted' | 'unverified' | 'notDeployed';
export interface ApiExchange { atMs: number; phase: string; method: string; path: string; ok: boolean; said: string }
export interface ApiSnapshot { step: number; path: string; body: unknown }
export interface ApiVerified { path: string; pointer: string; expected: unknown; found: unknown; ok: boolean; /** The object could not be read back. */ unread?: boolean }
export interface ApiDeployment { task: string | null; status: string; ok: boolean; said: string; nothingPending?: boolean }
/** A device an FMC change deploys to, as the FMC names it, and what already waits on it. */
export interface ApiDeployCheck { id: string; shown: string; named: string | null; listed: boolean; pending: string[] }
/** A change made through the Meraki Dashboard or an FMC's API, as the record keeps it. */
/** A body field that waits for a secret the engineer types at approval. */
export interface ApiSecretSlot { step: number; pointer: string; field: string }
/** A secret typed for one slot: sent with the approval only. */
/** A step of a plan and what became of it. The assistant's own fields are
 *  named as its tool names them. */
export interface PlanStep {
  target: string;
  title: string;
  part?: string;
  kind: 'config' | 'command' | 'windows' | 'certificate' | 'check';
  commands: string[];
  check: string[];
  expect: string[];
  undo: string[];
  undo_note: string;
  source: string;
  login?: string;
  save_as?: string;
  /** Whether anything of it was sent. */
  sent: boolean;
  status: 'pending' | 'running' | 'done' | 'failed' | 'notRun' | 'undone' | 'undoFailed';
  partNo: number;
  warnings: { command: string; risk: string }[];
  /** How a step for a Windows server reaches it; empty for a network
   *  device. Absent in a plan recorded before it was kept. */
  transport?: 'https' | 'http' | '';
  repair: boolean;
  before: string;
  output: string;
  message: string;
  changeId: string;
}
export interface PlanSlot { name: string; steps: number[]; label: string }
export interface Plan {
  id: string;
  projectId: string;
  proposer: string;
  title: string;
  reason: string;
  status: 'pending' | 'denied' | 'timedOut' | 'running' | 'review' | 'stopped' | 'repair' | 'done' | 'interrupted' | 'takenBack';
  createdMs: number;
  deadlineMs: number;
  steps: PlanStep[];
  constraints: string[];
  decisions: string[];
  pause: boolean;
  slots: PlanSlot[];
  note: string;
}
/** Where the job a project's chat is on stands. */
export interface ChatJob {
  goal: string;
  completed: string[];
  inProgress: string[];
  next: string[];
  constraints: string[];
  decisions: string[];
  done: boolean;
  part: number;
}
export interface ApiSecretValue { step: number; pointer: string; value: string }
export interface ApiChange {
  id: string;
  projectId: string | null;
  source: string;
  proposer: string;
  createdMs: number;
  proposal: ApiProposal;
  touchesSecret: boolean;
  status: ApiChangeStatus;
  decidedMs: number | null;
  decidedBy: string;
  note: string;
  downloads: { atMs: number; format: string }[];
  before: ApiSnapshot[];
  beforeTouchesSecret: boolean;
  after: ApiSnapshot[];
  created: [number, string][];
  applied: number;
  /** Steps sent without a clear answer. */
  uncertain?: number[];
  /** What a rollback cannot put back, each in plain words. */
  rollbackLimits?: string[];
  /** A rollback put the steps back but its deployment did not end well. */
  redeployPending?: boolean;
  exchanges: ApiExchange[];
  deployment: ApiDeployment | null;
  verification: ApiVerified[];
  rollbackDeployment: ApiDeployment | null;
  /** The body fields whose secret the engineer types in the dialog. */
  secretSlots?: ApiSecretSlot[];
  updatedMs: number;
}

export interface Change {
  id: string;
  projectId: string | null;
  /** A rollback or a keep is a proposal of its own about one device of an earlier change (`parent`). */
  kind: 'change' | 'save' | 'rollback' | 'keep' | 'command';
  source: 'mcp' | 'chat' | 'operator' | 'diagnose' | 'plan' | 'corelens';
  proposer: string;
  reason: string;
  createdMs: number;
  deadlineMs: number;
  status: ChangeStatus;
  decidedMs: number | null;
  decidedBy: string;
  note: string;
  targets: ChangeTarget[];
  /** The change and device a rollback or a keep is about. */
  parent?: { id: string; seq: number } | null;
  /** The ticket, class and window the change board asks for. */
  request?: ChangeRequest;
}

/** The change board's ticket, class and window, and who they are from. */
export interface ChangeRequest {
  ticket: string;
  /** Empty when not given. */
  changeType: '' | 'standard' | 'normal' | 'emergency';
  window: string;
  /** `proposer` until the engineer sets or confirms them in the dialog. */
  by: '' | 'proposer' | 'engineer';
}

/** What the engineer set in the dialog, sent with a decision. */
export interface ChangeRequestEdit {
  ticket: string;
  changeType: ChangeRequest['changeType'];
  window: string;
  /** Ticked that they are right as they stand. */
  confirmed: boolean;
  /** The second approver's name, where the administrator's policy requires one. */
  approver?: string;
}

/** An assistant's investigation (`src-tauri/src/mcp/investigations.rs`):
 *  the only way it reaches a device, read-only, held to the devices and
 *  the command budget the engineer approved. */
export type InvestigationState = 'proposed' | 'approved' | 'denied' | 'timedOut' | 'closed' | 'expired' | 'withdrawn' | 'opened';

export interface Investigation {
  id: string;
  projectId: string;
  /** Who is asking, as the dialog names them. */
  proposer: string;
  source: string;
  symptom: string;
  /** The devices in scope, by their names on the diagram. */
  devices: string[];
  budget: number;
  used: number;
  state: InvestigationState;
  createdMs: number;
  deadlineMs: number;
  decidedMs: number | null;
  lastUsedMs: number;
  note: string;
  /** The start of the live session that approved it without a dialog. */
  live: number | null;
  /** An assistant over the AI bridge has worked in it. */
  bridge?: boolean;
  /** Ask AI opened it for its own record; nobody was asked to approve it. */
  unasked?: boolean;
}

/** A live session: investigations inside its devices start without a
 *  dialog until `untilMs`. */
export interface LiveSession {
  projectId: string;
  devices: string[];
  startedMs: number;
  untilMs: number;
}

/** How much of a cost is known: every answer priced, some, or none. */
export type CostKnown = 'known' | 'partly' | 'unknown';

/** The in-app chat's answers that worked on an investigation, or on
 *  several counted once each (`src-tauri/src/mcp/investigation_cost.rs`). */
export interface InvestigationChatCost {
  answers: number;
  /** Of those, the answers whose cost is known. */
  priced: number;
  /** Every prompt token, the cache's included. */
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  /** Millionths of a dollar: the whole cost when `known`, the priced
   *  answers' part when `partly`, 0 when `unknown`. */
  costMicros: number;
  known: CostKnown;
  /** Answers also counted against another investigation. */
  shared: number;
}

/** What an investigation has used. */
export interface InvestigationSummary {
  id: string;
  used: number;
  budget: number;
  /** The chat's answers; null when it has none. */
  chat: InvestigationChatCost | null;
  /** An assistant over the AI bridge proposed it or worked in it: its own
   *  provider bills those tokens. */
  external: boolean;
}

/** What Rust says happened, on `corelens://investigations-changed`. */
export type InvestigationChange = 'proposed' | 'approved' | 'denied' | 'timedOut' | 'withdrawn' | 'expired' | 'closed' | 'opened' | 'used' | 'liveStarted' | 'liveStopped' | 'liveEnded';

export interface InvestigationsChanged {
  what: InvestigationChange;
  projectId: string;
  investigation: Investigation | null;
  live: LiveSession | null;
}

/** The open project's investigations, newest first, the live session, and
 *  the proposals still waiting for a decision. */
export interface InvestigationsView {
  items: Investigation[];
  live: LiveSession | null;
  waiting: string[];
  /** What each listed investigation has used, by its id. */
  summaries: Record<string, InvestigationSummary>;
  /** The chat's answers over all the project's investigations, each
   *  counted once; null when there are none. */
  chatTotal: InvestigationChatCost | null;
}

export const NO_INVESTIGATIONS: InvestigationsView = { items: [], live: null, waiting: [], summaries: {}, chatTotal: null };

/** A view as Rust sends it, read defensively: whatever is missing is empty. */
export function investigationsView(v: Partial<InvestigationsView> | null | undefined): InvestigationsView {
  const summaries = v?.summaries;
  return {
    items: Array.isArray(v?.items) ? v.items : [],
    live: v?.live ?? null,
    waiting: Array.isArray(v?.waiting) ? v.waiting : [],
    summaries: summaries && typeof summaries === 'object' && !Array.isArray(summaries) ? summaries : {},
    chatTotal: v?.chatTotal ?? null,
  };
}

/** The in-app chat (`src-tauri/src/ai`). The page never sees a key or a
 *  request; only text, settings and whether a key is kept. */
export type AiProviderId = 'anthropic' | 'openai' | 'ollama' | 'snowflake' | 'local';
/** A runbook Part, as the chat panel lists it: how many steps, how many
 *  done or skipped, how many failed, and the next one. */
export interface RunbookPartDto {
  label: string;
  title: string;
  steps: number;
  done: number;
  failed: number;
  next: string | null;
}

/** One of the engineer's documents, read on this computer. */
export interface LibraryDocDto {
  name: string;
  kind: string;
  project: boolean;
  /** Attached to the project in the chat, and removable there. */
  attached: boolean;
  error: string | null;
  /** The runbook's title when the document is one. */
  runbook: string | null;
  parts: RunbookPartDto[];
  /** A PDF beside the Word file it was made from: that file is the one read. */
  copyOf: string | null;
}

export interface LibraryStatusDto {
  folders: { project: string | null; library: string | null };
  projectOpen: boolean;
  documents: LibraryDocDto[];
}

/** The documents status as Rust sent it, or null when it is not that
 *  shape: a page that could not read it shows nothing found rather than
 *  failing. */
export function readLibraryStatus(v: unknown): LibraryStatusDto | null {
  if (typeof v !== 'object' || v === null) return null;
  const o = v as Partial<LibraryStatusDto>;
  if (typeof o.folders !== 'object' || o.folders === null || !Array.isArray(o.documents)) return null;
  const str = (x: unknown) => (typeof x === 'string' && x ? x : null);
  return {
    folders: { project: str(o.folders.project), library: str(o.folders.library) },
    projectOpen: o.projectOpen === true,
    documents: o.documents.filter((d): d is LibraryDocDto => typeof d === 'object' && d !== null && typeof d.name === 'string').map((d) => ({
      ...d,
      attached: d.attached === true,
      parts: Array.isArray(d.parts) ? d.parts : [],
      runbook: str(d.runbook),
      copyOf: str(d.copyOf),
      error: str(d.error),
    })),
  };
}

/** A discovery run the AI proposed, waiting for the engineer's approval. */
export interface DiscoveryProposal {
  id: string;
  projectId: string;
  engine: 'collect' | 'crawl' | 'sweep';
  targets: string[];
  credentialId: string | null;
  credentialLabel: string | null;
  maxHops: number;
  maxDevices: number;
  /** Subnets a follow stays inside; empty, only the limits hold it. */
  within: string[];
  why: string;
  askedBy: string;
  createdMs: number;
  /** Asked by the application's own chat: started here at once, with no
   *  dialog. One an assistant over the bridge asked for waits for a decision. */
  auto?: boolean;
  /** The targets the application's own chat chose that the engineer did not
   *  write in the chat and the project does not hold: why such a run waits
   *  for a decision. Empty for an assistant over the bridge. */
  unvouched?: string[];
}

/** A change to the diagram an assistant's tool asked for: the window makes
 *  it, as one undo step, and answers with what it did. */
export interface DiagramRequest {
  id: string;
  projectId: string;
  tool: 'edit_diagram' | 'draw_discovery';
  askedBy: string;
  createdMs: number;
  /** The call's arguments, checked by the backend. */
  args: Record<string, unknown>;
  /** The devices the call names that the saved project holds: the name as
   *  given, and the id of its drawing. */
  known: Record<string, string>;
}

/** A Meraki live-tool run the AI asked for, waiting for the engineer's approval. */
export interface MerakiLiveProposal {
  id: string;
  projectId: string;
  serial: string;
  tool: 'ping' | 'arpTable' | 'macTable' | 'cableTest';
  /** What it does, in a sentence. */
  what: string;
  /** It drops links while it runs (a cable test). */
  disruptive: boolean;
  why: string;
  askedBy: string;
  createdMs: number;
}

export interface AiSettingsDto {
  chatEnabled: boolean;
  /** The AI may read connected devices and write their workbook (off unless ticked). */
  connectedTools?: boolean;
  /** An assistant over the bridge may propose discovery runs, each approved by the engineer (off unless ticked). */
  discoveryTools?: boolean;
  /** An assistant over the bridge may change the diagram (off unless ticked). */
  diagramTools?: boolean;
  /** Questions go only to Ollama or a local AI server on this computer: this computer's switch or the open project's workspace's is on. */
  localOnly?: boolean;
  /** This computer's own local-only switch, which holds in every workspace. */
  localOnlyApp?: boolean;
  /** The open project's workspace's local-only switch. */
  localOnlyWorkspace?: boolean;
  /** Personal identifiers are replaced by placeholders before a question leaves this computer (off unless ticked). */
  holdPersonal?: boolean;
  provider: AiProviderId;
  models: Record<AiProviderId, string>;
  openaiBaseUrl: string;
  openaiStyle: 'responses' | 'chat';
  ollamaBaseUrl: string;
  /** The address of an OpenAI-compatible server on this computer or elsewhere,
   *  for the `local` provider. Absent from a backend older than it. */
  localBaseUrl?: string;
  /** The Snowflake account identifier as typed; empty until one is. */
  snowflakeAccount?: string;
  /** The Anthropic workspace a key scoped to the organization names,
   *  wrkspc_…; empty for a key scoped to one workspace. */
  anthropicWorkspace?: string;
  maxToolCalls: number;
  toolOutputChars: number;
  chatRetentionDays: number;
  auditRetentionDays: number;
  proposalTimeoutMinutes: number;
  /** Whether a key is kept; a provider left out is one the keychain could
   *  not be read for. */
  keys: Partial<Record<AiProviderId, boolean>>;
  /** Whether the person agreed to questions going to the provider and the
   *  address chosen now. A reply without it is not an agreement. */
  agreed?: boolean;
  /** Whether the AI using each provider may propose changes; off is diagnose
   *  only. Absent from a backend older than it. */
  mayChange?: Partial<Record<AiProviderId, boolean>>;
  /** The context length, in tokens, for each local provider (`ollama`,
   *  `local`). Absent from a backend older than it. */
  contextTokens?: Partial<Record<AiProviderId, number>>;
  /** While local only runs the chat on another provider: the one chosen,
   *  used again when local only is off. */
  providerAfter?: AiProviderId | null;
}
/** A local provider's context as Settings → AI shows it. */
export interface AiContextCheck {
  setting: number;
  /** What LM Studio says the model is loaded with; read only on request. */
  loaded: number | null;
  /** The most the model can hold, as LM Studio says. */
  max: number | null;
  /** The estimated context a chat with the whole tool list needs. */
  needed: number;
  model: string;
  /** What to do when the context is below what is needed; empty when it is not. */
  fix: string;
}
export interface AiModel {
  id: string;
  label: string;
  tools: boolean | null;
  /** The name marks a model Ollama runs in its own cloud. */
  cloud?: boolean;
  /** The most context it can hold, in tokens, where the provider says. */
  maxContext?: number;
}
export interface AiUsage {
  /** Every prompt token, the provider's cache included. */
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens?: number;
  cacheWriteTokens?: number;
  /** Millionths of a dollar; null where the price is not known. */
  costMicros?: number | null;
}
export interface AiToolCall {
  id: string;
  name: string;
  arguments: Record<string, unknown>;
}
export interface AiToolResult {
  id: string;
  name: string;
  content: string;
  isError: boolean;
}
export type AiMessage =
  | { role: 'user'; text: string }
  | { role: 'assistant'; text: string; calls: AiToolCall[]; provider: string }
  | { role: 'tools'; results: AiToolResult[] };
export interface AiChatRow {
  id: number;
  atMs: number;
  provider: string;
  model: string;
  usage: AiUsage;
  message: AiMessage;
  /** What an answer rested on, checked when its turn ended; absent where
   *  nothing was marked and on a message written before they were kept. */
  grounding?: { invented: string[]; uncitedSentences: string[]; mismatched: AiMismatch[] };
}
/** What ended or interrupted a turn, kept with the conversation: it sits
 *  among the rows by its id. */
export interface AiChatNote {
  id: number;
  atMs: number;
  kind: 'error' | 'notice' | 'stopped';
  text: string;
}
export interface AiChatHistory {
  rows: AiChatRow[];
  session: AiUsage;
  running: boolean;
  notes: AiChatNote[];
  /** The reply a running turn is writing, as far as it has come. */
  streaming: string;
  /** What a running turn is waiting for, if it is waiting. */
  waiting: string | null;
}
/** A cited sentence of a chat answer whose names and numbers the cited
 *  rows do not hold. */
export interface AiMismatch {
  sentence: string;
  handles: string[];
  missing: string[];
}
export type AiChatEvent = { projectId: string } & (
  | { kind: 'started' }
  | { kind: 'text'; text: string }
  | { kind: 'toolCall'; id: string; name: string; target: string; command: string }
  | { kind: 'toolResult'; id: string; name: string; isError: boolean; text: string }
  | { kind: 'grounding'; invented: string[]; uncitedSentences: string[]; mismatched: AiMismatch[] }
  | { kind: 'done'; usage: AiUsage; session: AiUsage }
  /** What a terminal copilot answer suggested, each classified by Rust. */
  | { kind: 'suggestions'; device: string | null; items: Suggestion[] }
  | { kind: 'error'; message: string }
  | { kind: 'notice'; message: string }
  /** A request is being sent again after a wait, or the turn waits for the
   *  engineer (`forYou`). With `discard` the answer shown since the last
   *  tool call is dropped: it is asked for again from its start. */
  | { kind: 'waiting'; message: string; discard: boolean; forYou: boolean }
  /** Stop was pressed while a change is carried out: the turn runs on
   *  until the change has finished. */
  | { kind: 'stopping'; message: string }
  | { kind: 'stopped' }
);
export interface AppLogInfo {
  folder: string;
  files: [string, number][];
  totalBytes: number;
  limitBytes: number;
  verboseUntilMs: number;
}

/** One file of a diagnostic bundle, already redacted, as the preview lists it. */
export interface DiagnosticBundleFile {
  name: string;
  kind: 'readme' | 'system' | 'settings' | 'log' | 'crash';
  bytes: number;
  removed: number;
  masked: number;
  withheldLines: number;
  /** Home folders replaced: this account's with ~, another's with ~<account>. */
  homes: number;
}

/** A diagnostic bundle prepared on this computer and not yet saved. */
export interface DiagnosticBundlePreview {
  id: string;
  files: DiagnosticBundleFile[];
  totalBytes: number;
  suggestedName: string;
  leftOut: string[];
}

/** A crash report written since the person last dealt with one: the
 *  newest, by its file name, and how many there are. */
export interface PendingCrash {
  name: string;
  writtenMs: number;
  unseen: number;
}

/** A crash report or a problem report prepared on this computer: `text` is
 *  exactly what Copy and Save pass on. */
export interface TextReport {
  id: string;
  text: string;
  suggestedName: string;
  masked: boolean;
  maskCounts: { addresses: number; macs: number; names: number };
  removed: number;
  withheldLines: number;
}

export type VisioImport = { pages: ImportedPage[]; warnings: string[] };

/** What happened when a stencil pack was removed. */
export type PackRemoval = { deleted: boolean; reason: string | null };

export type SubnetInfo = { network: string; broadcast: string; prefix: number; hosts: number };
export type SweepOptions = {
  timeoutMs: number;
  concurrency: number;
  /** Find out what each host that answers is: name, MAC, manufacturer. Off,
   *  the sweep pings and nothing else: no name is looked up, in DNS or of
   *  the host, and no port is tried whatever `scanPorts` says. */
  identify: boolean;
  /** Try the common TCP ports on each host that answers. */
  scanPorts: boolean;
  /** The ports to try instead of the common list; empty means the common list. */
  ports?: number[];
};
/** A port that completed a TCP handshake. `service` is what is registered for
 *  that number, not what was found listening: nothing reads a banner. */
export type OpenPort = { port: number; service: string };
/** Where a name came from, best first. A PTR record is the network's answer;
 *  LLMNR, NetBIOS and mDNS are the host's own. LLMNR outranks NetBIOS because
 *  Windows answers it with the real hostname rather than the 15-character
 *  uppercase NetBIOS form of it. */
export type NameSource = 'dns' | 'llmnr' | 'netBios' | 'mdns' | 'certificate';
/** `hostname` is what this host is called — a PTR record, else what
 *  the host answers over NetBIOS or mDNS. Null where nothing knew,
 *  never the address repeated back. `mac` is null for anything not on this
 *  segment, because ARP does not cross a router. */
export type SweepHit = {
  ip: string;
  rttMs: number | null;
  hostname: string | null;
  nameSource: NameSource | null;
  mac: string | null;
  vendor: string | null;
  ports: OpenPort[];
  /** The device serial its certificate carries, and the product it
   *  names (`Fortinet FortiSwitch`). Null where it has no certificate or the
   *  certificate says neither. */
  serial: string | null;
  product: string | null;
  /** The plain-HTTP page's `Server` header (`cisco-IOS`) and its
   *  title when it is not a default page. The software, never a name. */
  webServer: string | null;
  webTitle: string | null;
};
/** One of this machine's own subnets: the interface, its address on it,
 *  the subnet as a sweep takes it, and whether the default route leaves by
 *  it. Mirrors `localnet::LocalInterface`. */
export type LocalInterface = {
  name: string;
  address: string;
  prefix: number;
  subnet: string;
  hosts: number;
  defaultRoute: boolean;
};
/** The default route's interface first. `gateway` is null where the system
 *  does not say (macOS) or there is no default route. */
export type LocalNetworks = { interfaces: LocalInterface[]; gateway: string | null };
/** A kept sweep, without its hosts. Mirrors `sweep_store::SweepRunRow`. */
export type SweepRunSummary = {
  id: string;
  takenAt: number;
  subnets: string[];
  scanned: number;
  alive: number;
  /** False when it was stopped before the end. */
  complete: boolean;
};
/** One address that answered a kept sweep. Mirrors `sweep_store::SweepHostRow`. */
export type KeptSweepHost = {
  ip: string;
  mac: string | null;
  vendor: string | null;
  hostname: string | null;
  ports: OpenPort[];
  rttMs: number | null;
};
/** Mirrors the Rust SweepEvent enum, which is tagged with `kind`. */
export type SweepEvent =
  | { kind: 'started'; total: number }
  | ({ kind: 'alive' } & SweepHit)
  | { kind: 'progress'; done: number; total: number }
  | { kind: 'finished'; alive: number; scanned: number; cancelled: boolean };

/** Sent for one run and never stored. The backend has no way to give these
 *  back — nothing reads a password out of Corelens once it is in. */
export type CredentialInput = {
  username: string;
  password: string;
  enablePassword?: string;
};

export type DeviceClassName =
  | 'router' | 'switch' | 'firewall' | 'wireless-controller' | 'access-point'
  | 'phone' | 'camera' | 'printer' | 'server' | 'endpoint' | 'unknown';

export type DeviceAddress = { ip: string; interface: string | null; isManagement: boolean };

export type Neighbor = {
  deviceId: string;
  shortName: string;
  addresses: DeviceAddress[];
  localInterface: string | null;
  remoteInterface: string | null;
  platform: string | null;
  /** The chassis serial, where the neighbour advertised one. CDP carries it
   *  in brackets after the device id; LLDP and FortiLink do not. */
  serial: string | null;
  capabilities: string[];
  version: string | null;
  class: DeviceClassName;
  /** `subnet` — no protocol said so; the two share a /30 or /31.
   *  `defaultRoute`: no protocol said so either; the device's default
   *  route names this address as its next hop. The way out of the network,
   *  known by its address alone and never logged in to; not a cable anything
   *  heard. */
  discoveredBy: 'cdp' | 'lldp' | 'fortiLink' | 'controller' | 'subnet' | 'description' | 'manual' | 'defaultRoute';
  chassisId: string | null;
  /** The MAC its LLDP frames came from, where the switch printed it. */
  peerMac?: string | null;
  /** Where the first address came from when the neighbour advertised none:
   *  `arp`, an ARP table gave it for its MAC (the rest are that MAC's other
   *  addresses); `mac_table`, a forwarding table that prints the address it
   *  saw each MAC use. */
  addressSource?: 'arp' | 'mac_table' | null;
  /** Who registered the chassis id's MAC prefix. The maker only — a vendor
   *  does not say what a device is. */
  vendor: string | null;
};

/**
 * What kind of place a sighting names.
 *
 * A switch's MAC table places a MAC on a socket. A firewall or a router
 * knows a host by the interface whose network it is in, and a wireless
 * controller by the wireless network it joined: both say that the host
 * exists and neither says what it is plugged into.
 */
export type PortKind = 'switch_port' | 'l3_interface' | 'ssid';

/** Something seen on a switch port that announced nothing about itself. */
export type AttachedDevice = {
  mac: string;
  port: string;
  /** What kind of place `port` names. Absent in a result kept from before
   *  the engines said, where the page works it out for itself. */
  portKind?: PortKind;
  /** For a wireless client, the access point it is associated with, named
   *  exactly as its controller names that access point. */
  accessPoint?: string | null;
  address: string | null;
  vendor: string | null;
  /** What the device calls itself, when something on the path knew. A MAC and
   *  an OUI give "Hewlett Packard"; this gives "HPLJ-3rdfloor". */
  hostname: string | null;
  /** What it is, when a device that could actually tell said so. */
  class: DeviceClassName | null;
  /** The VLAN the switch learned it on, when the MAC table said so. */
  vlan?: string | null;
  /** Distinct addresses sharing that port. One means something is plugged in;
   *  many means the port leads to another switch. A count only on a switch
   *  port: for a sighting on an interface or a wireless network both
   *  engines send zero. A result kept from before they agreed may carry
   *  the size of the network there instead, which says nothing about
   *  cabling. */
  portPopulation: number;
};

/** One box inside a stack or chassis pair. */
export type StackMember = {
  id: string;
  role: string | null;
  state: string | null;
  model: string | null;
  serial: string | null;
  mac: string | null;
  priority: string | null;
};

/** What a device said about being stacked.
 *
 *  `kind` decides how it draws: a stack, VSF or Virtual Chassis is one node;
 *  VSX, StackWise Virtual, VSS and a FortiSwitch MCLAG pair are two chassis
 *  with an inter-switch link, and collapsing those would hide the redundancy
 *  they exist to provide. `unverified` is true while the parser behind this
 *  has not yet met real hardware — the interface must not present a
 *  documentation-derived guess as a fact. */
export type StackInfo = {
  kind:
    | 'stack-wise'
    | 'stack-wise-virtual'
    | 'vss'
    | 'vsf'
    | 'vsx'
    | 'virtual-chassis'
    | 'vendor-stack'
    | 'forti-link-stack'
    /** ArubaOS-Switch backplane stacking, a 2930M ring. */
    | 'aruba-stack';
  members: StackMember[];
  peer: string | null;
  interSwitchLink: string | null;
  peerReachable: boolean | null;
  unverified: boolean;
};

/** What one device said about itself when asked, and what it was asked. */
export type DeviceInfo = {
  hostname: string;
  family: string;
  model: string | null;
  serials: string[];
  software: string | null;
  mac: string | null;
  uptimeSeconds: number | null;
  /** The addresses on its own interfaces that are up. */
  addresses: DeviceAddress[];
  stack: StackInfo | null;
  /** Every command sent, in order. */
  commands: string[];
  /** A reader behind some of this has met no real hardware. */
  unverified: boolean;
};

/**
 * Why a device's reading was cut short, and what was not read.
 *
 * `stopped`: the run was stopped while the device was being read.
 * `time-limit`: the time allowed for one device ran out. `failed`: its
 * session failed part-way. `notRead` names
 * what was not read in the crawler's own words for its tables (ports,
 * VLANs, routes, MAC table, neighbours and so on).
 */
export type Incomplete = { reason: 'stopped' | 'time-limit' | 'failed' | 'enable-refused' | 'enable-missing'; notRead: string[] };

/** What a device refused of what it was given to log in with, or asked for
 *  and was not given. */
export type RefusedAtLogin = 'login' | 'enable' | 'enable-missing';

export type CrawledDevice = {
  hostname: string;
  address: string;
  addresses: DeviceAddress[];
  probeTarget: string;
  class: DeviceClassName;
  platform: string | null;
  /** The maker of the platform the run recognised it as, where it
   *  recognised one. Absent in a result kept from before a run named it. */
  vendor?: string | null;
  /** Every chassis serial the device reported, comma-separated. A list rather
   *  than a value because a stack is one device with several boxes in it. */
  serial: string | null;
  version: string | null;
  neighbors: Neighbor[];
  hops: number;
  /** How the device answered. SSH gives neighbours and interfaces; SNMP gives
   *  a name and nothing about what it connects to. */
  reachedBy: 'ssh' | 'snmp' | 'reported';
  /** Set where the reading was cut short: the device's tables are partial,
   *  and one that is empty may only not have been read. Absent for a device
   *  read in full. */
  incomplete?: Incomplete | null;
  /** Set where the device refused the run's login, or its enable password:
   *  it is there, and nothing here is its own word. Such a device is
   *  `reported`. */
  refused?: RefusedAtLogin | null;
  /** The device's own interface MACs where it lists them (a FortiGate's
   *  NICs): a sighting of one of them is this device, never a host. */
  ownMacs?: { port: string; mac: string }[];
  /** The port of its own the run logged in to it on, over SSH or telnet.
   *  Absent for a device reached through another, and in a result kept from
   *  before a run said it. */
  sshPort?: number | null;
  telnetPort?: number | null;
  attached: AttachedDevice[];
  /** Devices this one administers over the network (a firewall's managed
   *  switches, a controller's access points) where nothing names a port at
   *  either end. A relation, not a cable: one whose ports are known is among
   *  `neighbors` instead. */
  managed?: Neighbor[];
  /** Which neighbour tables were read from it, whether or not they listed
   *  anything: none for a platform that has no such table here, or that
   *  refused the commands. Absent where the run did not say: a collection's,
   *  a reading over SNMP, and a result kept from before runs said. */
  neighborTables?: ('cdp' | 'lldp')[];
  /** Where this device sends traffic it has no other route for —
   *  its default route's next hop. Resolved to a device by the topology
   *  builder, which is what turns it into a direction on a link. Null where
   *  it has no default route or nothing answered: never a guess. */
  defaultNextHop?: string | null;
  /** Every next hop of the default route, each with the interface the
   *  device says it leaves by: two providers at equal cost are two ways
   *  out. The first is `defaultNextHop`. Absent where the device has no
   *  default route, and in a result kept from before a run listed them. */
  defaultNextHops?: { address: string; interface: string | null }[];
  /** The device itself named nothing over CDP or LLDP; what `neighbors`
   *  lists of it, other devices said. */
  namesNoNeighbour?: boolean;
  /** Whether this is one switch or several. Null means nothing
   *  reported a stack, which for most devices is the truth. */
  stack?: StackInfo | null;
  /** What the device says it has aggregated: `show etherchannel
   *  summary`, so two cables in a LAG draw as one link. */
  portChannels?: { name: string; protocol: string; members: string[] }[];
  /** The IPv4 and IPv6 routing tables. */
  routes?: RouteRow[];
  /** Per-VRF routing tables, by VRF name. A device with a table for a
   *  VRF routes that VRF from it and from nothing else. */
  vrfRoutes?: Record<string, RouteRow[]>;
  /** Where policy routing is applied on this device; a trace says it was not evaluated. */
  policyRoutes?: { interface: string | null; name: string }[];
  /** This device is a VXLAN tunnel endpoint. Filled from `overlay`
   *  below where a crawl collected it, or by an import. */
  vtep?: { address: string; segments: { vni: number; vlan?: number | null; prefix?: string | null }[] };
  /** What a crawl read about this device's overlay, as the fabric
   *  printed it. Shaped by the device rather than by the path engine, so it is
   *  mapped onto `vtep` where it is used. */
  overlay?: {
    vtep?: string | null;
    segments: { vni: number; vlan?: number | null; kind?: string | null }[];
    peers: { address: string; state?: string | null; vnis: number[] }[];
    learned: { routeType: number; vni?: number | null; mac?: string | null; address?: string | null; nextHop?: string | null }[];
  };
  /** The HA cluster or vPC/MLAG/VSX pair this box is one of, from a collection's graph. */
  ha?: HaPair;
  /** Tunnels this device is one end of, from a collection's graph. */
  tunnels?: { kind: string; name?: string | null; local?: string | null; remote?: string | null; peer?: string | null }[];
  /** OTV on a Nexus 7000 — the VLANs it extends, the far edges, and
   *  which edge owns each MAC. */
  otv?: {
    overlays: { name: string; extendedVlans: number[]; joinInterface?: string | null; joinAddress?: string | null }[];
    adjacencies: { overlay: string; hostname: string; address?: string | null; state?: string | null }[];
    routes: { vlan: number; mac: string; owner: string; nextHop: string }[];
  } | null;
  /** Address translation it performs. */
  nat?: { kind: 'destination' | 'source'; matches: string; becomes: string; port?: number | null; description?: string }[];
  /** Addresses in use that no one device owns, as this one's tables have
   *  them: gateway groups, anycast gateways, virtual IPs, translations. */
  virtualAddresses?: VirtualAddress[];
  /** Which of the tables those come from the run read to their end: `arp`,
   *  `fhrp`, `nat_rule`, `tunnel`. Absent where the run does not say. */
  virtualTablesRead?: string[];
  /** Virtual addresses it answers for, and what is behind them. */
  vips?: { address: string; port?: number | null; members: string[]; description?: string }[];
  /** One entry per spanning-tree instance. */
  spanningTree?: StpInstance[];
  /** The device was asked and says it runs no spanning tree: nothing on it
   *  blocks a port. Absent where it was not asked or did not answer. */
  spanningTreeOff?: boolean;
  /** The tables the device was asked for, every command of them, and holds
   *  nothing in. One that is empty and not named here may only not have
   *  been read. A collection's; absent in a crawl's. */
  emptyTables?: ('vlans' | 'routes')[];
  /** VLANs, and each port's mode. */
  vlans?: VlanRow[];
  portVlans?: PortVlansRow[];
  /** Every port with status, speed and duplex, and the uptime. */
  ports?: PortStatusRow[];
  uptimeSeconds?: number | null;
  /** Each port's error counters, by its full name. */
  counters?: { port: string; inputErrors: number; crc: number; outputErrors: number; collisions: number; resets: number; outputDrops: number; duplexSpeed: string | null }[];
  /** Its PTR name, where DNS has one. */
  dnsName?: string | null;
  /** Where the device says it is (SNMP sysLocation), free text as typed on
   *  it. Offered in the review as the device's rack, never set unasked. */
  location?: string | null;
  /** Where each field came from, by field name. */
  evidence?: Record<string, Evidence>;
};

export type RouteRow = {
  family: 4 | 6;
  prefix: string;
  code: string;
  protocol: string;
  nextHops: string[];
  interface: string | null;
  distance: number | null;
  metric: number | null;
  /** The table the next hop is resolved in, where the device named
   *  one — NX-OS's `*via 203.0.113.4%default` in a tenant VRF. */
  nextHopVrf?: string | null;
  /** The VXLAN segment this route crosses, from `segid: … encap:
   *  VXLAN`. Absent on a route that stays on a wire. */
  segmentId?: number | null;
};

export type StpInstance = {
  instance: string;
  vlan: number | null;
  protocol: string | null;
  rootBridge: string | null;
  rootPriority: number | null;
  isRoot: boolean;
  rootPort: string | null;
  bridgeAddress: string | null;
  ports: { port: string; role: string; state: string; cost: number | null }[];
};

export type VlanRow = { id: number; name: string; status: string; ports: string[] };
/** `carriesNone`: the trunk's list was read and names no VLAN the device
 *  has. Without it an empty `trunkVlans` is a list that was not read. */
export type PortVlansRow = { port: string; mode: 'trunk' | 'access' | 'routed'; vlan: number | null; trunkVlans: number[]; carriesNone?: boolean };
export type PortStatusRow = {
  port: string;
  description: string;
  status: string;
  vlan: string;
  duplex: string;
  speed: string;
  media: string;
};

/** Optional, and only used for devices that refuse SSH. */
export type SnmpInput = {
  version: 'v2c' | 'v3';
  community?: string;
  username?: string;
  /** The word a device configuration uses: "sha", "md5", "sha256". */
  authProtocol?: string;
  authPassword?: string;
  /** "aes 256", "aes", "des"; omit for authentication without privacy. */
  privacy?: string;
  privacyPassword?: string;
};

/** One catalog-driven collection, as `CollectionInput` in src-tauri/src/collection.rs. */
export type CollectionInput = {
  projectId: string;
  targets: string;
  port: number;
  osHint?: string;
  roleOverride?: string;
  planOnly: boolean;
  lightOnly: boolean;
  credentialId?: string;
  keepDiagnostic: boolean;
  /** Ask every command again, even those the host refused last time. */
  askAgain?: boolean;
  /** The kinds of device to log into, as the classic crawler's chips name them. */
  loginClasses?: string[];
  /** 'ssh', 'sshThenTelnet' or 'telnet'. */
  transport?: 'ssh' | 'sshThenTelnet' | 'telnet';
  /** Reach each followed device through the one that found it. */
  hopThrough?: boolean;
  connectTimeoutSecs?: number;
  authTimeoutSecs?: number;
  /** A saved API login for FortiOS/AOS-CX REST, and for an FMC. */
  apiCredentialId?: string;
  /** The FMC that manages the FTDs in this collection. */
  fmcHost?: string;
  /** A saved SNMP login, used only where SSH could not open a session. */
  snmpCredentialId?: string;
  /** Follow CDP/LLDP neighbours from the targets, as Discover devices does. */
  follow?: { maxHops: number; maxDevices: number; subnetLimit?: string; followAnywhere?: boolean };
  /** The project's other saved SSH logins, by id, tried in turn on a
   *  device whose first login is refused, before the typed second login. */
  fallbackCredentialIds?: string[];
  /** Subnets whose scan box is ticked. */
  scanSubnets?: string[];
  /** The devices, by address, offered the older SSH algorithms, after the
   *  newer ones, at the first connection. */
  legacySshHosts?: string[];
  /** Never connect a second time, with the older SSH algorithms, to a
   *  device that agreed on none of the newer ones; absent or false, such a
   *  device is connected to once more with them and its log says so. */
  forbidOlderSsh?: boolean;
  /** The saved-login rules, and each device's own login as a rule for
   *  that device: which saved login to offer where, first. Ids only. */
  bindings?: { scope: 'device' | 'subnet' | 'vendor'; value: string; credentialId: string }[];
  /** Behind Duo or another push factor: one login at a time across the
   *  run, each waiting at least 90 seconds for the approval. */
  secondFactor?: boolean;
  /** Devices collected at once, at most 32; absent, four. */
  atOnce?: number;
  /** How long one device may take, in seconds (30 to 1800); absent, no limit. */
  perHostTimeoutSecs?: number;
  /** How many more times a silent login port is dialled before the first
   *  login (at most 3); absent, none. */
  retries?: number;
  /** How many more times a login or a command that timed out is tried
   *  (at most 3); absent, none. A refused login is never sent again. */
  sessionRetries?: number;
  /** The least seconds between two logins to one device (at most 60). */
  loginGapSecs?: number;
  /** The least seconds between two sessions through one jump host (at most 60). */
  jumpGapSecs?: number;
  /** The pause between a device's commands, in ms (at most 5000). */
  commandPauseMs?: number;
  /** A jump server the devices (or those `reach` names) are reached
   *  through, by an SSH tunnel it opens. Its login is a saved one of its
   *  own, by vault id. */
  jumpServer?: JumpServerInput;
};

/** `JumpServerInput` in src-tauri/src/collection.rs. */
export type JumpServerInput = {
  host: string;
  /** Absent, 22. */
  port?: number;
  credentialId: string;
  /** Subnets, addresses and host names, separated by commas or spaces;
   *  empty, every device of the run. */
  reach: string;
};

/** What a live run was pointed at, as `RunScope` in src-tauri/src/collection.rs:
 *  the input without what belongs to one press. Logins by vault id only. */
export type CollectionScope = Omit<CollectionInput, 'projectId' | 'planOnly' | 'keepDiagnostic' | 'askAgain'>;

export type CollectionRunSummary = {
  /** `devices`: the devices the run read anything from, which its tables
   *  and its topology are built from. */
  id: string; projectId: string; seed: string; startedMs: number; finishedMs: number | null; status: string; planOnly: boolean; diagnosticDir: string | null; source: string; devices: number;
  /** What is said of the run wherever it is named, every device of it
   *  once: read to its end, failed (whatever it had answered by then), or
   *  the run was stopped on it. */
  read?: number;
  failed?: number;
  stopped?: number;
  /** What a live run was pointed at; null for an import or a run from before it was kept. */
  scope?: CollectionScope | null;
};

export type CollectionPlanStep = {
  id: string; cmd: string; gate: string; because: string[]; parser: string; feeds: string[]; weight: 'light' | 'heavy'; timeout: number; verified: 'lab' | 'docs' | 'unverified'; context: [string, string] | null; scope: string | null;
};
export type CollectionPlan = { steps: CollectionPlanStep[]; skipped: { id: string; cmd: string; reason: string }[] };

export type CollectionDevice = {
  deviceId: string; host: string; os: string | null; role: string | null; caps: string[]; versionText: string; prompt: string; contextKind: string | null; contexts: string[]; failure: string | null; log: string[]; plan: CollectionPlan | null; collectedAt: number;
  /** The commands it answered and nothing was read from, each once. */
  unread?: string[];
};

export type CollectionLogEntry = {
  deviceId: string; seq: number; stepId: string; cmd: string; kind: 'probe' | 'command'; contextKind: string | null; contextName: string | null; gate: string; parser: string; feeds: string[]; status: string; durationMs: number; rows: number; rawRef: string | null; error: string | null; verified: string | null;
  /** What carried the command: `rust`, `snmp` or `api`; `sidecar` in a run
   *  kept by an earlier version, whose second session engine that was.
   *  `shadow` and `shadowDetail` are such a run's too: `match`, `mismatch`
   *  or `error` where two parsers read the reply, and the first difference.
   *  This version writes neither; see `collectionLog.ts`. */
  shadow?: string | null; shadowDetail?: string | null; engine?: string | null;
};

/** The topology builder's graph, as `corelens-topology` serialises it. */
export type TopologyEnd = { node: string; port: string | null };
/** Which collected device's table said so, by which command, in words. */
export type TopologyEvidence = { device: string; command: string; note: string };
export type TopologyLink = {
  a: TopologyEnd; b: TopologyEnd;
  /** `default_route`: no cable anything heard. `b` is the next hop of `a`'s
   *  default route, the way out, on the port `a`'s own tables place it at. */
  kind: 'cdp' | 'lldp' | 'api' | 'inferred_mac' | 'stp' | 'lacp' | 'heartbeat' | 'fdb' | 'description' | 'manual' | 'default_route';
  confidence: number; both_directions: boolean;
  bundle: { a_name: string | null; b_name: string | null; members: [string, string][] } | null;
  evidence: TopologyEvidence[];
};
/** `way_out`: the next hop of a default route at a public address, a
 *  provider's router known by its address alone and never collected. */
export type TopologyNode = { id: string; name: string; kind: 'collected' | 'neighbor' | 'unknown_switch' | 'way_out'; os: string | null; role: string | null; model: string | null; stack_kind: string | null; members: { id: string }[]; pair: [string, string] | null; mgmt_ip: string | null };
/** A device another one administers, as the controller's own list says it,
 *  with no port named at either end: a relation, never a cable. `via` is
 *  the controller's logical interface the management runs over, where it
 *  names one. */
export type TopologyManaged = { controller: string; node: string; kind: 'fortilink' | 'controller'; via: string | null; evidence: TopologyEvidence[] };
/** How a host was placed where it is listed: by a forwarding table, by an
 *  ARP table, as a wireless client by a controller's or an access point's
 *  own list, or from a firewall's list of the devices it knows. */
export type EndpointSource = 'mac_table' | 'arp' | 'wireless' | 'device_list';
/** A host the graph places on a device. `port` is a switch port for a
 *  forwarding table's sighting, the interface for an ARP table's, and for
 *  a wireless client the interface or the wireless network's name; empty
 *  where the host is behind a neighbour nobody collected. `source` is
 *  absent in a graph kept from before it was said, which reads as a
 *  forwarding table; a word this version does not know is kept as it came. */
export type TopologyEndpoint = {
  switch: string; port: string; mac: string; ip: string | null; vlan: string | null; randomized?: boolean;
  source?: EndpointSource | (string & {});
};
/** Where a neighbour that advertised no address got one: which device's
 *  table, by which command, in words, and which kind of table it was. */
export type TopologyTableAddress = TopologyEvidence & { source: 'arp' | 'mac_table' };
export type TopologyGraph = {
  nodes: TopologyNode[];
  links: TopologyLink[];
  /** What each controller administers with no port named. */
  managed?: TopologyManaged[];
  l3: { a: string; a_if: string | null; b: string; b_if: string | null; subnet: string; confirmed_by: string[]; confidence: number }[];
  /** A subnet with three or more routers on it: one segment they all join. */
  l3_segments?: { vrf: string | null; subnet: string; members: { node: string; iface: string | null; ip: string }[] }[];
  overlays: { a: string; b: string | null; kind: string; name: string | null; local_ip: string | null; remote_ip: string | null }[];
  endpoints: TopologyEndpoint[];
  /** MACs learned only where one switch leads to another: not placed. */
  unplaced?: { mac: string; ip: string | null; seen_on: [string, string][] }[];
  /** Stacks, HA clusters and vPC/MLAG pairs, each kept as its own kind. */
  groups?: { kind: 'stack' | 'ha_cluster' | 'mlag'; name: string | null; nodes: string[]; members: string[] }[];
  findings: { kind: string; note: string; nodes: string[] }[];
  /** Neighbours given an address from a table, by node id. */
  arp_addresses?: Record<string, TopologyTableAddress>;
};
/** A cable entered by hand: each end a device by its name and a port. */
export type ManualLink = { a: string; aPort: string; b: string; bPort: string };
export type TopologyViewOptions = { collapseBundles: boolean; collapseStacks: boolean; placeholders: boolean; minConfidence: number; vlan?: string; vrf?: string };
/** What a collection run did not visit: the device limit when that is
 *  what ended it with addresses still waiting, and each neighbour not
 *  followed with the reason. */
/** Why an address the run saw is a candidate: a routing protocol's neighbour,
 *  an ARP or endpoint entry whose MAC a network maker registered, or a routed
 *  network no subnet of the run covers. As `Unreached` in corelens-topology. */
export type UnreachedKind = 'routingNeighbor' | 'networkVendor' | 'uncoveredPrefix';
export type Unreached = { address: string; kind: UnreachedKind; detail: string; seenOn: string };
export type LeftOut = { deviceLimit: number | null; notFollowed: { address: string; reason: string; /** A host's address, not a network device's. */ host?: boolean }[]; unreached?: Unreached[] };
export type TopologyBuilt = { crawlRunId: string; devices: CrawledDevice[]; notVisited: Neighbor[]; graph: TopologyGraph; leftOut?: LeftOut };

// The path builder over a collection run (crates/corelens-path).
export type PathRequest = {
  from: string; to: string; vrf?: string | null; protocol?: string | null; port?: number | null; sourcePort?: number | null;
  downDevices?: string[]; downLinks?: { device: string; interface: string }[];
  /** Verify: each traceroute hop's answering address, null for `*`. */
  traceroute?: (string | null)[] | null;
  noReverse?: boolean;
};
/** `table`: which of the device's tables answered; `addresses` is a subnet read from its own interface addresses, where no routing table was collected. */
/** `command`: the collection step it was read from; `sent`: that step's command as it was typed. */
export type PathMatched = { prefix: string; protocol: string; kind: string; distance: number | null; metric: number | null; nextHop: string | null; command: string; sent?: string; table: 'forwarding' | 'routing' | 'policy' | 'addresses' };
export type PathL2Step = { device: string; inPort: string | null; outPort: string | null; vlan: string | null; blocked: boolean };
/** `commands`: the collection steps the decision rests on (the rule's, then its objects'); absent for a default. */
export type PathFirewall = { zoneIn: string | null; zoneOut: string | null; policy: string | null; action: string | null; verdict: 'allow' | 'deny' | 'undetermined'; reason: string; commands?: string[] };
export type PathRewrite = { rule: string; kind: string; field: 'source' | 'destination'; was: string; now: string };
export type PathOverlay = { tunnel: string; kind: string | null; local: string | null; remote: string; underlay: string[] };
/** `sdwan`: a FortiGate's SD-WAN rule chose among the members its routes leave by;
 *  each member it may take is a path of its own.
 *  `gateway`: no routing table was collected and the packet is the device's own, handed to its subnet's gateway.
 *  `stopped`: no decision was read here; the walk ends at this device and the path's ending says why. */
export type PathDecision = 'local' | 'connected' | 'lpm' | 'default' | 'pbr' | 'sdwan' | 'gateway' | 'stopped';
export type PathHop = {
  device: string; inInterface: string | null; vrf: string; src: string; dst: string; decision: PathDecision;
  matched: PathMatched | null; via: PathMatched[]; outInterface: string | null; nextHop: string | null; nextHopMac: string | null;
  nextDevice: string | null; l2: PathL2Step[]; firewall: PathFirewall | null; nat: PathRewrite[]; ecmp: number; overlay: PathOverlay | null; notes: string[];
};
export type PathPlace = { switch: string; port: string; vlan: string | null; mac: string };
export type PathEnding =
  | { kind: 'delivered'; device: string | null; endpoint: PathPlace | null }
  | { kind: 'dropped'; at: string; reason: string }
  | { kind: 'denied'; at: string; policy: string | null }
  | { kind: 'unmanaged'; at: string; nextHop: string; mac: string | null; name: string | null }
  | { kind: 'insufficient'; at: string | null; reason: string }
  | { kind: 'loop'; at: string };
export type CollectedPath = { hops: PathHop[]; ending: PathEnding };
export type PathTrace = {
  from: string; to: string; source: { starts: string[]; endpoint: PathPlace | null; how: string; /** The switches from the first device out to the source's own port. */ leg?: PathL2Step[] } | null;
  paths: CollectedPath[]; warnings: string[]; truncated: boolean;
};
export type PathAsymmetry = { symmetric: boolean; onlyForward: string[]; onlyReverse: string[]; notes: string[] };
export type PathVerify = { path: number; matchPercent: number; rows: { n: number; traceroute: string | null; tracerouteDevice: string | null; modeled: string | null; agrees: boolean }[] };
export type PathOutcome = { forward: PathTrace; reverse: PathTrace | null; asymmetry: PathAsymmetry | null; verify: PathVerify | null };
export type LiveAnswer = { id: string; command: string; status: string; rows: Record<string, unknown>[]; raw: string; reason: string | null; verified: string };
export type LiveHop = {
  device: string; host: string | null; os: string | null;
  run: { host: string; answers: LiveAnswer[]; hostKey: string | null; hostKeyFirstSeen: boolean; failure: string | null; log: string[] } | null;
  check: { agrees: boolean | null; detail: string };
};
export type LiveReport = { path: number; hops: LiveHop[] };
/** Two collection runs compared. */
export type RunChange = { kind: 'device' | 'link' | 'neighbor' | 'routing_neighbor' | 'route' | 'overlay'; change: 'new' | 'lost' | 'changed'; subject: string; before: string; after: string };
/** One fact of one device's table that appeared, went, or changed between two runs. */
export type FactChange = { device: string; table: string; key: string; change: 'new' | 'lost' | 'changed'; columns: { column: string; before: string; after: string }[] };
export type CollectionDiff = { changes: RunChange[]; counts: { kind: RunChange['kind']; new: number; lost: number; changed: number }[]; facts: FactChange[] };
export type PathLiveInput = { runId: string; request: PathRequest; credentialId?: string; /** For the devices on the path that keep no port of their own; absent, the one the run logged in to each on. */ port?: number; path?: number };
/** The command one side of a fact was read from, and when its reply arrived (or, for an import, when it was imported). */
export type CommandCite = { run: string; deviceId: string; command: string; seq: number; at: number | null };
/** A fact change with its sources; `noneFound` and `notCollected` say why the side without it is empty. */
export type SourcedFact = Omit<FactChange, 'change'> & {
  change: FactChange['change'] | 'noneFound' | 'notCollected';
  beforeCite: CommandCite[];
  afterCite: CommandCite[];
};
/** Two collection runs compared, each fact cited to its command on each side. */
export type SourcedDiff = {
  before: { id: string; source: string; atKind: CiteAtKind };
  after: { id: string; source: string; atKind: CiteAtKind };
  citedTo: 'command';
  changes: (Omit<RunChange, 'change'> & { change: RunChange['change'] | 'notVisited' })[];
  counts: CollectionDiff['counts'];
  facts: SourcedFact[];
  notVisited: { device: string; run: string; side: 'before' | 'after'; address: string; reason: string }[];
  coverage: { device: string; table: string; before: Coverage; after: Coverage }[];
  withheld: string[];
};

/** What the engineer marked a run: working when it was taken, its replies kept, and a note. */
export type RunMark = { knownGood: boolean; pinned: boolean; note: string; markedAt: number };
/** A run's changes against the newest older run that collected something. */
/** `scope`: whether the run compared with was pointed at the same devices;
 *  absent where one of the two kept no scope. */
export type RunChangeCounts = { previous: string; scope?: 'same' | 'other'; counts: CollectionDiff['counts']; facts: Partial<Record<SourcedFact['change'], number>> };
/** One run on the timeline. */
export type TimelineRun = {
  id: string;
  startedMs: number;
  finishedMs: number | null;
  status: string;
  source: string;
  planOnly: boolean;
  /** The devices it read anything from. */
  devices: number;
  /** Every device of the run once: read to its end, failed, or stopped on. */
  read?: number;
  failed?: number;
  stopped?: number;
  mark: RunMark | null;
  changes: RunChangeCounts | null;
  /** Its changes are still to be counted. */
  pending?: boolean;
};
/** The timeline while it is counted: as far as it is known, or one more run counted. */
export type RunTimelineTold = { projectId: string; timeline?: RunTimeline; run?: TimelineRun };
/** A project's runs, newest first; `pinned` of at most `maxPinned` keep their replies beside the newest `keptRuns`. */
export type RunTimeline = { runs: TimelineRun[]; pinned: number; maxPinned: number; keptRuns: number };

/** One side of a "what changed" answer: the run, what its times are, and, for the baseline, how it was chosen. */
export type HistorySide = { run: string; source: string; started: string; times: string; chosen?: 'named' | 'knownGood'; note?: string };
/** Where one side of a fact was read: the device, the command and when. */
export type HistoryCite = { device: string; command: string; at: number | null; when: string | null };
export type HistoryFact = { device: string; table: string; key: string; change: SourcedFact['change']; columns: { column: string; before: string; after: string }[]; before: HistoryCite[]; after: HistoryCite[] };
/** Facts and changes of one relevance, labelled. */
export type HistoryGroup = { rank: string; label: string; devices: string[]; facts: HistoryFact[]; changes: SourcedDiff['changes'] };
/** What changed in a run since the run it is compared with, which is named in `before` and never guessed. */
export type WhatChanged = {
  op: string;
  before: HistorySide;
  after: HistorySide;
  scope: string;
  citedTo: 'command';
  counts: SourcedDiff['counts'];
  groups: HistoryGroup[];
  notVisited: SourcedDiff['notVisited'];
  coverage: SourcedDiff['coverage'];
  withheld: string[];
  shown: number;
  total: number;
  more?: string;
};

/** Where a what-if's claim was read: the device, the command as sent, and the time (see the run's `times`).
 *  A row a proposed change adds is `proposed`: its command is the proposed line, with no time. */
export type WhatIfCite = { device: string; command: string; at: number | null; when: string; proposed?: true };
/** A prefix a device would hold with no way left once the failure is modelled. */
export type WhatIfPrefix = {
  device: string; vrf: string; vlan: string | null; prefix: string;
  loss: 'no_next_hop' | 'connected_down' | 'behind_cut'; protocol: string | null; nextHops: number; cites: WhatIfCite[];
};
export type WhatIfHop = {
  device: string; inInterface?: string; outInterface?: string; nextHop?: string; nextDevice?: string; route?: string;
  l2?: { device: string; inPort: string | null; outPort: string | null; vlan: string | null }[]; nat?: PathRewrite[];
  /** A firewall's verdict on the flow and the rule that decided it. */
  firewall?: { verdict: 'allow' | 'deny' | 'undetermined'; policy: string | null; action: string | null; reason: string };
  cites: WhatIfCite[];
};
/** A firewall of a run whose policy can be translated. */
export interface MigrateSource {
  device: string;
  name: string;
  vendor: string;
  os: string | null;
  /** The zones (or interfaces) its rules and NAT name. */
  zones: string[];
  rules: number;
  /** `asa`, `fortios`. */
  targets: string[];
}
/** A row a migration item rests on, by its evidence handle. */
export interface MigrationCite {
  handle: string;
  device: string;
  table: string;
  command: string;
  at: number | null;
  when: string | null;
}
export interface MigrationGap {
  subject: string;
  code: string;
  reason: string;
  cites: MigrationCite[];
}
export interface MigrationFlow {
  from: string;
  to: string;
  src: string;
  dst: string;
  protocol: number;
  port: number | null;
}
export interface MigrationDecision {
  verdict: 'allow' | 'deny' | 'undetermined';
  rule: string | null;
  reason: string;
}
/** The comparison of a translation with its source, in Corelens's model only. */
export interface MigrationEquivalence {
  statement: string;
  cap: number;
  compared: number;
  capped: boolean;
  notAllCompared: string[];
  notSampled: string[];
  equal: number;
  differences: { flow: MigrationFlow; source: MigrationDecision; target: MigrationDecision; sourceRule: string | null; cites: MigrationCite[] }[];
  byRule: { rule: string | null; flows: MigrationFlow[]; cites: MigrationCite[] }[];
  undetermined: number;
  unjudged: { flow: MigrationFlow; source: MigrationDecision; target: MigrationDecision }[];
  shadowed: { rule: string; kind: 'shadowed' | 'redundant'; by: string[]; reason: string; cites: MigrationCite[] }[];
  nat: { subject: string; outcome: 'carried' | 'model_only' | 'not_carried' | 'differs'; detail: string; cites: MigrationCite[] }[];
  unread: string[];
  limits: string[];
}
/** A firewall's policy translated for another vendor: text for review, never sent anywhere. */
export interface Migration {
  run: { id: string; source: string; times: string };
  device: string;
  name: string;
  vendor: string;
  target: string;
  targetLabel: string;
  map: Record<string, string>;
  /** Untested on a device; said wherever the text is shown. */
  untested: string;
  statement: string;
  /** Empty when withheld. */
  text: string;
  notMapped: MigrationGap[];
  assumptions: { text: string; cites: MigrationCite[] }[];
  /** `null` when withheld. */
  equivalence: MigrationEquivalence | null;
  withheld: string[];
  markdown: string;
}
export type WhatIfResult =
  | { kind: 'no_path_in_collected_routes' | 'rerouted' | 'ecmp_narrowed' | 'verdict_changed' | 'nat_changed' | 'unchanged' }
  | { kind: 'unjudged'; reason: string };
export type WhatIfFlow = {
  from: string; to: string; vrf: string | null; protocol: string | null; port: number | null;
  origin: 'proposal' | 'diagnose_scope' | 'check_target'; result: WhatIfResult;
  before: { hops: WhatIfHop[]; ending: PathEnding }[]; after: { hops: WhatIfHop[]; ending: PathEnding }[];
  narrowed: { device: string; before: number; after: number; cite: WhatIfCite | null }[]; warnings: string[];
};
/** One model edit a proposed line makes, or why the line is not modelled. */
export type WhatIfEdit =
  | { kind: 'interface_shutdown'; interface: string }
  | { kind: 'trunk_vlan_add' | 'trunk_vlan_remove'; interface: string; vlan: number }
  | { kind: 'static_route_add'; vrf: string; prefix: string; nextHop: string | null; interface: string | null; distance: number | null }
  | { kind: 'static_route_remove'; vrf: string; prefix: string; nextHop: string | null; interface: string | null }
  | { kind: 'acl_entry_add'; acl: string; at: number | null; entry: string }
  | { kind: 'acl_entry_remove'; acl: string; entry: string }
  | { kind: 'acl_remark'; acl: string; at: number | null; removed: boolean }
  | { kind: 'policy_bind' | 'policy_unbind'; policy: string; interface: string | null; direction: string }
  | { kind: 'nat_rule_add' | 'nat_rule_remove'; rule: WhatIfNatRule }
  | { kind: 'unknown'; reason: string };
/** An ASA NAT rule as typed: `section` 1 manual, 2 object, 3 after-auto; `destination` is [arrives as, leaves as]. */
export type WhatIfNatRule = {
  realIf: string; mappedIf: string; kind: string; sourceReal: string; sourceMapped: string;
  destination: [string, string] | null; service: string | null; section: number; at: number | null;
};
/** A flow of interest named on a what-if: `service` as `tcp/443`, `udp/53` or `icmp`, for a firewall's rules. */
export type WhatIfFlowArg = { from: string; to: string; service?: string };
/** A proposed change applied to the model: `summary` ("k of n lines modelled") is shown with the limits, first. */
export type WhatIfChange = {
  device: string; summary: string; modelled: number; lines: number;
  edits: { block: string | null; line: string; edits: WhatIfEdit[]; modelled: boolean; note: string | null }[];
  routes: { vrf: string; prefix: string; change: 'added' | 'removed'; line: string; cites: WhatIfCite[] }[];
};
/** A device or link failure, or a proposed change, modelled over a run; `limits` (and a change's summary) are always to be shown first. */
export type WhatIfAnswer = {
  op: 'failure' | 'change'; limits: string[]; change?: WhatIfChange; run: { id: string; source: string; times: string }; citedTo: 'command';
  down: { devices: string[]; links: { device: string; interface: string }[] };
  prefixes: WhatIfPrefix[]; flows: WhatIfFlow[]; withheld: string[];
};

/** Where a fact came from: what `cite_resolve` answers for an evidence handle. */
export type CiteAtKind = 'reply' | 'import';
export type Cite = {
  run: string;
  runSource: string;
  device: string;
  table: string;
  command: string | null;
  seq: number | null;
  at: number | null;
  atKind: CiteAtKind;
  handle: string;
};
export type RawReply = { state: 'kept'; text: string } | { state: 'notKept'; keptRuns: number } | { state: 'none' };
/**
 * One row a link was derived from: the device, the step (`command`) and the
 * builder's note, with the command as sent, its command log line and its
 * time where the run's log has that step.
 */
export type CiteDerivedFrom = { device: string; command: string; note: string; cmd?: string; seq?: number; at?: number | null };
export type CiteResolved =
  | { state: 'found'; cite: Cite; row: Record<string, unknown>; raw: RawReply; derivedFrom: CiteDerivedFrom[] }
  | { state: 'changed'; handle: string };
/** Why a table holds what it does for one device of one run. */
export type Coverage =
  | { state: 'collected'; rows: number }
  | { state: 'ranEmpty'; command: string; at: number | null; atKind: CiteAtKind }
  | { state: 'failed'; command: string; status: string; error: string | null }
  | { state: 'notRun'; command: string | null; status: string; reason: string | null }
  | { state: 'notPlanned' };

/** How a run saw a MAC: on an access port, on a port leading to another device, or in a controller's client list. */
export type EndpointSeen = 'edge' | 'onward' | 'recorded';
/** What the newest run says of a MAC against the runs before it. */
export type EndpointStatus = 'new' | 'moved' | 'gone' | 'notRecollected' | 'firstRead' | 'steady';
export type EndpointFilter = 'all' | 'unknown' | EndpointStatus;
export type EndpointSighting = {
  run: string; startedMs: number; device: string; port: string; vlan: string; ip: string;
  seen: EndpointSeen; wireless: boolean;
};
/** What a connected-devices list is narrowed to (`ConnectedScope`). Empty means everything. */
export interface ConnectedScope {
  switches?: string[];
  vlans?: string[];
  kinds?: string[];
  text?: string;
  needsReview?: boolean;
  includeGone?: boolean;
}

/** The engineer's word about one connected device, kept by MAC. */
export interface DeviceNote {
  kind: string;
  owner: string;
  location: string;
  notes: string;
}

export type ConnectedKind =
  | 'ip_phone' | 'access_point' | 'camera' | 'printer' | 'workstation' | 'mobile' | 'server' | 'iot'
  | 'building_control' | 'audio_visual' | 'ups' | 'network_device' | 'powered_device' | 'unknown';

export type ConnectedConfidence = 'unknown' | 'low' | 'medium' | 'high' | 'confirmed';

/** One connected device (`ConnectedDevice` in corelens-endpoints). */
export interface ConnectedDevice {
  switch: string;
  switchAddress: string;
  port: string;
  mac: string;
  ip: string | null;
  otherIps: string[];
  vlan: string | null;
  randomized: boolean;
  vendor: string | null;
  dhcpHost: string | null;
  dhcpClass: string | null;
  dnsName: string | null;
  localName: string | null;
  neighbour: { name: string; platform: string; description: string; capabilities: string[]; protocol: string } | null;
  power: { watts: number | null; class: string; device: string } | null;
  auth: { method: string; status: string; domain: string; username: string } | null;
  portConfig: {
    mode: string; accessVlan: string | null; voiceVlan: string | null; dot1x: boolean | null; mab: boolean | null;
    portSecurity: boolean | null; status: string; speed: string; duplex: string; media: string; description: string;
  } | null;
  confirmedKind: string | null;
  owner: string;
  location: string;
  notes: string;
  firstSeen: number | null;
  lastSeen: number | null;
  status: 'same' | 'new' | 'moved' | 'gone' | 'unknown';
  was: string;
  name: string;
  nameSource: string;
  profile: {
    kind: ConnectedKind;
    kindLabel: string;
    confidence: ConnectedConfidence;
    os: string;
    evidence: { kind: ConnectedKind; weight: number; reason: string }[];
    notes: string[];
    suggestedAuth: string;
    mabCandidate: boolean;
    dot1xSeen: boolean;
  };
}

/** A page of the connected devices of the project's newest collection run. */
export interface ConnectedPage {
  runId: string;
  runStartedMs: number;
  runFinishedMs: number | null;
  total: number;
  shown: number;
  devices: ConnectedDevice[];
  switches: string[];
  vlans: string[];
  kinds: [ConnectedKind, string, number][];
  ports: number;
  freePorts: number;
  unplaced: number;
  history: boolean;
  dnsNames: boolean;
  localNames: boolean;
}

/** One MAC across the project's kept collection runs (`endpoint_history`). */
export type EndpointTrack = {
  mac: string; key: string; randomized: boolean; status: EndpointStatus;
  runsSeen: number; firstSeenMs: number; lastSeenMs: number; moves: number;
  ips: string[]; sightings: EndpointSighting[];
  /** The known-list entry it matched, as hex digits. */
  known: string | null;
};
export type HistoryRunRef = { id: string; startedMs: number };
export type EndpointPage = {
  runs: HistoryRunRef[];
  /** Runs as new as those that were stopped or broke off, and were passed over. */
  passedOver?: number;
  counts: Record<EndpointFilter, number>;
  knownList: number;
  total: number;
  offset: number;
  endpoints: EndpointTrack[];
};
/** An access port of the newest run and how long it has gone unused (`unused_ports`). */
export type PortUse = {
  device: string; port: string; status: string; description: string;
  unusedRuns: number; unusedSinceMs: number | null; lastUsedMs: number | null;
};
export type PortPage = { runs: HistoryRunRef[]; passedOver?: number; atLeast: number; portsRead: number; total: number; offset: number; ports: PortUse[] };

/**
 * One device's CDP and LLDP neighbours (`device_neighbours`,
 * `device_neighbours_live`): as the newest collection run holds them
 * (`run`), or as the device answered now (`live`). `noRun`: the project
 * has no collection run; `notInRun`: its newest run did not collect the
 * device; `failed`: the device was dialled and could not be read.
 */
export type DeviceNeighbours = {
  state: 'run' | 'live' | 'noRun' | 'notInRun' | 'failed';
  runId: string | null;
  /** When it was read: the run's end, or now. */
  readMs: number | null;
  /** What the device calls itself. */
  hostname: string | null;
  os: string | null;
  neighbors: Neighbor[];
  /** Its bundles whose members are among the neighbours' ports. */
  portChannels: { name: string; protocol: string; members: string[] }[];
  /** Every neighbour command a live reading sent, and how each was answered. */
  commands: { command: string; status: string }[];
  /** Why a live reading ended early, as a collection names it. */
  failure: string | null;
};

/** A question asked of a collection run (`query_run`): its facts, each cited, and why a table in its scope is empty. */
export type QueryName = 'locate' | 'ports_in_vlan' | 'trunk_vlan_not_on_far_side' | 'who_routes' | 'devices' | 'neighbors_of' | 'interfaces';
export type QueryFact = { device: string; says: string; fields: Record<string, string>; cites: Cite[]; likeliest?: boolean };
export type QueryGap = { device: string; table: string; says: string; coverage: Coverage };
export type QueryAnswer = {
  query: QueryName;
  run: string;
  runSource: string;
  runStarted: string;
  runStartedMs: number;
  /** What the facts' times are: Corelens's clock when each reply arrived, or when the files were imported. */
  times: string;
  facts: QueryFact[];
  coverage: QueryGap[];
  notes: string[];
  shown: number;
  total: number;
  more?: string;
};

/** Who an incident report is written for: the engineer has everything; the customer's has no reply or configuration line, internal id or address. */
export type IncidentAudience = 'engineer' | 'customer';

/**
 * A model's summary of an investigation, as `incident_summary` returns it:
 * only the sentences that cite the investigation's facts (each ending with
 * the handles it rests on) and name nothing those facts do not hold.
 */
export interface IncidentSummary {
  investigationId: string;
  /** The provider and model that wrote it. */
  model: string;
  sentences: string[];
  /** Sentences the model wrote that were left out. */
  dropped: number;
  /** Facts not sent because they still looked as if they held a secret. */
  withheldFacts: number;
}

/** A collection run's as-built, as `asbuilt_data` returns it: every row with the facts it rests on, every empty table with why. */
export type AsBuiltGroup = 'inventory' | 'addressing' | 'configuration' | 'citations';
export type AsBuiltRow = { cells: string[]; cites: Cite[] };
export type AsBuiltGap = { device: string; table: string; coverage: Coverage };
export type AsBuiltPart = {
  key: string;
  group: AsBuiltGroup;
  title: string;
  device: string | null;
  columns: string[];
  rows: AsBuiltRow[];
  gaps: AsBuiltGap[];
  /** It still looked as if it held a secret once cleaned: rows and gaps left out. */
  withheld: boolean;
};
export type AsBuilt = {
  run: { id: string; source: string; seed: string; startedMs: number; finishedMs: number | null; status: string; atKind: CiteAtKind };
  parts: AsBuiltPart[];
  totals: { devices: number; reached: number; addresses: number; subnets: number; conflicts: number; gaps: number; withheld: number };
};

/**
 * A model's summary of a run's as-built, as `asbuilt_summary` returns it:
 * only the sentences that cite the as-built's own facts by their handles
 * and name nothing those facts do not hold.
 */
export type AsBuiltSummary = {
  runId: string;
  /** The provider and model that wrote it, for its label. */
  model: string;
  sentences: { text: string; handles: string[] }[];
  /** Sentences the model wrote that were left out. */
  dropped: number;
  withheldFacts: number;
  leftOutFacts: number;
};

export type CollectionRunDetail = { run: CollectionRunSummary | null; devices: CollectionDevice[]; log: CollectionLogEntry[]; tables: [string, number][] };

export type CollectionEvent =
  /** `planOnly`: the run only plans; it reads nothing from its devices.
   *  `startedMs`: when the run began, as it is kept: what it is named by. */
  | { kind: 'started'; runId: string; targets: number; planOnly?: boolean; startedMs?: number }
  /** `name`: what a neighbour called the device, where one named it. */
  | { kind: 'device'; runId: string; deviceId: string; host: string; phase: string; name?: string | null }
  | { kind: 'identified'; runId: string; deviceId: string; os: string; probe: string }
  | { kind: 'probe'; runId: string; deviceId: string; id: string; cmd: string; status: string; flags: string[] }
  | { kind: 'planned'; runId: string; deviceId: string; steps: number; skipped: number }
  | { kind: 'step'; runId: string; deviceId: string; stepId: string; cmd: string; status: string; rows: number; durationMs: number; context: string | null }
  /** `name`: what the device is called, as far as its session showed;
   *  `answered`: whether it answered anything before it ended;
   *  `unread`: the commands it answered and nothing was read from;
   *  `refused`: what nothing was read of because it refused every command
   *  for it, in words. */
  | { kind: 'deviceDone'; runId: string; deviceId: string; host: string; os: string | null; failure: string | null; commands: number; name?: string | null; answered?: boolean; unread?: string[]; refused?: string[] }
  /** `devices`: every address the run went to, the ones that failed and
   *  the ones it was stopped on among them; `stopped`: devices the run was
   *  stopped on, kept with what they had answered (their `deviceDone` says
   *  `stopped`); `notVisited`: addresses devices named that the run did not
   *  go to; `deviceLimit`: the limit, when it ended the run with addresses left;
   *  `finishedMs`: when the run ended, as it is kept: how old its tables are;
   *  `others`: addresses that did not answer and are another address of a
   *  device the run read (`of`), counted in none of the above. */
  | { kind: 'finished'; runId: string; devices: number; failed: number; stopped?: number; cancelled: boolean; notVisited?: number; deviceLimit?: number | null; finishedMs?: number; others?: { deviceId: string; host: string; of: string }[] }
  | { kind: 'failed'; runId: string; error: string }
  /** One ticked subnet has been swept for the login port. */
  | { kind: 'scanned'; runId: string; subnet: string; tried: number; answered: number };

export type CrawlInput = {
  seed: string;
  subnets: string[];
  crawlClasses: DeviceClassName[];
  /** "Discover everything": follow a neighbour of a ticked kind wherever its
   *  private address is; `subnets` then only add public ranges. Off, the
   *  subnets are a boundary. */
  followAnywhere?: boolean;
  maxHops: number;
  maxDevices: number;
  secondFactor: boolean;
  addressPreference: 'loopback' | 'management' | 'first' | 'interface';
  interfaceName?: string;
  port: number;
  /** Telnet is never chosen for you: absent means SSH. */
  transport?: 'ssh' | 'telnet' | 'sshThenTelnet';
  /** SNMP credentials typed for this run — a list, so v2c and
   *  v3 can be mixed and each is tried in turn. */
  snmp?: SnmpInput[];
  /** A saved credential to use instead of typed ones. Only the id travels. */
  credentialId?: string;
  /** Saved SNMP credentials, by id. Tried before the typed ones. */
  snmpCredentialIds?: string[];
  /** Which extra tables to read from each device. Absent reads
   *  all of them. */
  details?: CrawlDetails;
  /** Look up reverse DNS names for what was found. Absent means yes. */
  reverseDns?: boolean;
  /** Devices at once (1–32), seconds before giving up on one
   *  (30–1800), and retries for a device that did not answer (0–3). */
  concurrency?: number;
  perHostTimeoutSecs?: number;
  retries?: number;
  /** Write a debug log of this run. Off unless asked for. */
  debugLog?: boolean;
  /** The project's other saved SSH logins, tried after the first. */
  fallbackCredentialIds?: string[];
  /** Subnets whose scan box is ticked. */
  scanSubnets?: string[];
  /** Keep every identity command's reply, redacted, for support. */
  supportCapture?: boolean;
  /** How each device past the seeds is reached — straight from this
   *  machine ('direct', the default), or by logging in to the device that
   *  found it and running that device's own ssh to the next
   *  ('throughParent'), falling back to direct when a hop does not land
   *  ('throughParentThenDirect'). */
  reach?: 'direct' | 'throughParent' | 'throughParentThenDirect';
  /** The project the run is kept under. Without one, nothing is kept. */
  projectId?: string;
  /** Saved credentials bound to devices, subnets or vendors,
   *  by vault id. */
  bindings?: { scope: 'device' | 'subnet' | 'vendor'; value: string; credentialId: string }[];
};

export type CrawlDetails = {
  routes: boolean;
  spanningTree: boolean;
  vlans: boolean;
  /** Each VRF's own routing table. Off by default — the parsers were
   *  built from documentation and have met no hardware. */
  vrfs: boolean;
  /** VTEPs, VNIs and EVPN routes. Off by default, same reason. */
  overlay: boolean;
};

export type SshProgress =
  | { kind: 'connecting'; host: string }
  | { kind: 'checkingHostKey'; host: string }
  | { kind: 'authenticating'; host: string }
  | { kind: 'awaitingSecondFactor'; host: string; message: string }
  /** Logged in, waiting for the device to draw a prompt. */
  | { kind: 'openingShell'; host: string }
  | { kind: 'ready'; host: string; hostname: string }
  | { kind: 'running'; host: string; command: string };

/** What happened when a saved credential was tried on one device.
 *  Three outcomes, not two: `refused` is a password problem, `unreachable`
 *  means the login was never tested at all. */
export interface CredentialTestResult {
  outcome: 'reached' | 'refused' | 'unreachable';
  detail: string;
  millis: number;
}

/** Part of a session's output, cleaned of secrets, with where it came from. */
export interface TerminalExcerpt {
  sessionId: string;
  /** The project device the session was opened from, if any. */
  deviceId: string | null;
  device: string | null;
  /** Always "as opened by the engineer": nobody checked which device answered. */
  identity: string;
  address: string;
  platform: string | null;
  /** Where the platform comes from: the project inventory. */
  platformSource: string | null;
  fromLine: number;
  toLine: number;
  /** When the first and last lines arrived, by Corelens's clock (ms). */
  firstAt: number;
  lastAt: number;
  header: string;
  /** The lines, or null when they were withheld. */
  text: string | null;
  withheld: string | null;
  truncated: boolean;
  warnings: string[];
}

/** What a live session reports. `bytes` is base64: a chunk can end in the
 *  middle of a multi-byte character, and decoding is the terminal's job. */
export type SshEvent =
  | { kind: 'data'; id: string; bytes: string }
  | { kind: 'closed'; id: string; reason: string }
  /** A keepalive went out and the connection was there to take it. */
  | { kind: 'alive'; id: string; at: number }
  /** Where the transcript is being written, or that it has stopped. */
  | { kind: 'logging'; id: string; path: string | null }
  /** Something went wrong that did not end the session. */
  | { kind: 'warning'; id: string; message: string }
  /** A login stage, before a session id exists, keyed by address. */
  | { kind: 'progress'; address: string; stage: 'connecting' | 'hostKey' | 'authenticating' | 'secondFactor' | 'openingShell' };

export type CrawlEvent =
  | { kind: 'started'; seed: string }
  /** The progress is nested — it has a `kind` of its own. */
  | { kind: 'ssh'; progress: SshProgress }
  | { kind: 'reached'; hostname: string; address: string; probeTarget: string; class: DeviceClassName; platform: string | null; hops: number; reachedBy: 'ssh' | 'snmp' | 'reported' }
  | { kind: 'skipped'; name: string; reason: string }
  /** Nested for the same reason. */
  | { kind: 'failed'; failure: CrawlFailure }
  | { kind: 'queued'; address: string; hops: number }
  | { kind: 'visiting'; address: string; hops: number }
  | { kind: 'retrying'; address: string; attempt: number }
  | { kind: 'finished'; reached: number; failed: number; cancelled: boolean }
  /** One ticked subnet has been swept for the login port. */
  | { kind: 'scanned'; subnet: string; tried: number; answered: number };

/** Why a device could not be reached.
 *
 *  `reachable-no-ssh` and `unreachable` are the two the operator most needs
 *  told apart, and they used to be the same message: a dropped SYN and a host
 *  that is switched off both time out. The crawl pings on failure to settle
 *  it. */
export type FailureKind =
  | 'reachable-no-ssh'
  | 'unreachable'
  | 'refused'
  | 'auth-rejected'
  /** The login was taken and the enable password was not. */
  | 'enable-refused'
  /** The login was taken, and it asks for an enable password none gave. */
  | 'enable-missing'
  | 'auth-timed-out'
  | 'no-prompt'
  | 'host-key-changed'
  | 'command-timed-out'
  | 'output-too-large'
  /** A Windows computer: a discovery sends no login to one. */
  | 'windows-host'
  | 'other';

export type CrawlFailure = {
  address: string;
  reason: string;
  kind?: FailureKind;
  /** Where the login stream was written, for a device that never
   *  reached a prompt. Absent when there was nothing to write — a device that
   *  refused the connection outright never said anything to record. */
  transcriptPath?: string;
};

/** One change to one device in one crawl. */
export type TimelineEntry = {
  runId: string;
  takenAt: number;
  device: string;
  field: 'appeared' | 'disappeared' | 'class' | 'platform' | 'version' | 'serial' | 'address' | 'neighbour' | 'restarted' | string;
  was: string | null;
  now: string | null;
  source: string | null;
};
export type CrawlTimeline = {
  entries: TimelineEntry[];
  newestRun: string | null;
  runs: number;
  sinceLast: Record<string, number>;
};

/** Where a fact about a device came from. */
export type Evidence = {
  /** A short fixed name for the mechanism: `prompt`, `ssh:show version`,
   *  `snmp:sysDescr`, `neighbour-report`, `oui`, `fortigate:wtp`, `typed`. */
  source: string;
  /** The device that reported it, where it was a neighbour and not the device itself. */
  seenBy?: string | null;
  seenAtMs?: number | null;
  /** What was read, clipped. */
  detail?: string;
};

/** One running job as `jobs.rs` reports it. */
export type JobKind = 'crawl' | 'backup' | 'sweep' | 'meraki' | 'icon-scan' | 'collect' | 'sweep-identify' | 'traceroute' | 'trace-here' | 'compare-live';
export type JobState = 'running' | 'stopping' | 'complete' | 'cancelled';
export type JobSnapshot = {
  id: number;
  kind: JobKind;
  state: JobState;
  phase: string;
  done: number;
  total: number | null;
  startedMs: number;
};

/** How a kept crawl ended — or that it has not, or that the process did. */
export type CrawlRunStatus = 'running' | 'complete' | 'cancelled' | 'aborted';

export type CrawlResult = {
  devices: CrawledDevice[];
  notVisited: Neighbor[];
  failures: CrawlFailure[];
  cancelled: boolean;
  /** Where the debug log went, when the run was asked to write one. */
  debugLogPath?: string | null;
  /** Where the support capture went, and how many replies it holds. */
  supportCapture?: { folder: string; files: number; problem?: string | null } | null;
  /** Host keys trusted on first contact during this crawl. */
  firstSeenKeys?: { host: string; port: number; fingerprint: string }[];
  /** The kept run this result was written to, when the crawl had a project. */
  runId?: string | null;
  status?: CrawlRunStatus;
};

/** `commands` are this device's own show commands, run after the
 *  global list. Absent or empty when none were asked for. */
/** `sshPort` and `telnetPort` are the device's own, where it has any; without, the run's are dialled. */
export type BackupTarget = { address: string; name: string; commands?: string[]; site?: string; sshPort?: number; telnetPort?: number };

/** A login as it is called to a person: the name it is saved under, or null
 *  for one typed, and the user it logs in as. */
export type LoginName = { label: string | null; user: string };
/** A device that refused the login chosen or typed, and took another one the
 *  project keeps. */
export type LoginRefused = { address: string; name: string; refused: LoginName; used: LoginName };

export type BackupEvent =
  | { kind: 'started'; devices: number }
  | ({ kind: 'ssh' } & { [k: string]: unknown })
  // `endsEarly`: a configuration whose kind closes with one fixed line,
  // filed without it — possibly cut short.
  // `refused`: the show commands the device did not accept.
  // `port`: where another device of the run shares its address.
  | { kind: 'saved'; name: string; address: string; port?: number; path: string; bytes: number; unchanged: boolean; endsEarly?: boolean; refused?: string[] }
  | { kind: 'note'; address: string; text: string }
  | ({ kind: 'loginRefused' } & LoginRefused)
  | { kind: 'failed'; name: string; address: string; port?: number; reason: string }
  | { kind: 'finished'; saved: number; failed: number; cancelled: boolean };

export type HostKeyRow = { host: string; fingerprint: string };

/** One line of the credential use log — uses within an hour of each
 *  other for the same purpose and device are one line. */
export type CredentialUse = { credentialId: string; label: string; purpose: string; target: string; firstMs: number; lastMs: number; uses: number };

export type VaultStatus = {
  exists: boolean;
  unlocked: boolean;
  /** How many logins the open project has. */
  credentials: number;
  /** Every login on this machine, as a number only. */
  allCredentials?: number;
  /** Logins left belonging to no project; nothing can list or use them. */
  unownedCredentials?: number;
  /** Every project's FMC and ISE connections: discarded with the vault. */
  managerConnections?: number;
  /** The application's Meraki API key is one of `allCredentials`. */
  merakiKey?: boolean;
  minimumPassphrase: number;
  /** This machine keeps the vault key in its system keychain. */
  keptInKeychain?: boolean;
  /** Keeping it there was turned off, and has not been turned on since. */
  keychainDeclined?: boolean;
};

/** One entry of a gateway's ARP table. */
export type GatewayArpEntry = { ip: string; mac: string; vendor: string | null };

/** What one host's SNMP system group says it is: its own name, who made it
 *  (from the enterprise number in its `sysObjectID`), the model and serial
 *  ENTITY-MIB gives, and its class. Mirrors `snmp::SweepIdentity`. */
export type SweepSnmpIdentity = {
  ip: string;
  name: string | null;
  description: string | null;
  objectId: string | null;
  vendor: string | null;
  model: string | null;
  serial: string | null;
  class: DeviceClassName;
};
/** What asking a sweep's hosts over SNMP came to. `refused` answered but
 *  would not identify with the credential; `silent` gave no answer;
 *  `stopped`: Stop was pressed before every host had been asked. */
export type SweepSnmpResult = { identified: SweepSnmpIdentity[]; refused: number; silent: number; stopped?: boolean };

/** A device's own traceroute. */
export type MeasuredTrace = {
  hops: { ttl: number; address: string | null; rttsMs: number[] }[];
  command: string;
  platform: string;
  /** False when the device was still tracing at the time limit, or when
   *  it was stopped. */
  complete: boolean;
  /** Ended by a Stop, wherever it was pressed, not by the time limit. */
  stopped?: boolean;
  elapsedMs: number;
};

/** A device's trace so far, as it prints it. */
export type TracertProgress = { device: string; target: string; hops: MeasuredTrace['hops']; elapsedMs: number };

/** The leg a device hashes a flow onto. */
export type MeasuredLeg = { nextHop: string; interface: string | null; command: string };

/** An FMC, cloud-delivered FMC or ISE the application reads from. Never its secret. */
export type ManagerConnection = {
  id: string;
  kind: 'fmc' | 'cdfmc' | 'ise';
  label: string;
  host: string;
  username: string;
  /** A certificate was seen and is now required. */
  pinned: boolean;
};

/** The certificate a manager presented to a connection test. */
export type ManagerCertificate = {
  fingerprint: string;
  subject: string;
  issuer: string;
  validFrom: string;
  validUntil: string;
  expired: boolean;
};

/** What a connection test found. Never the login. */
export type ManagerConnectionTest = {
  id: string;
  reachable: boolean;
  failedAt: 'dns' | 'tcp' | 'tls' | null;
  reachMessage: string | null;
  certificate: ManagerCertificate | null;
  certificateState: 'kept' | 'trusted' | 'new' | 'changed' | null;
  keptFingerprint: string | null;
  /** The login waits until the certificate shown is trusted. */
  needsTrust: boolean;
  /** null where no login was sent. */
  signedIn: boolean | null;
  signInMessage: string | null;
  version: string | null;
  domains: string[];
  node: string | null;
  notes: string[];
  testedMs: number;
  pinned: boolean;
};

export type CredentialSummary = {
  id: string;
  label: string;
  kind: string;
  username: string;
  detail: string;
  hasSecondSecret: boolean;
  /** Kept for every project of the open project's workspace, not this project alone. */
  forWorkspace?: boolean;
};

/* ── Meraki. What the Dashboard answers with, as Rust hands it
 *    on. Every one of these is read-only data; nothing here can change a
 *    customer's configuration, because nothing in the Rust client can. */

/** An organisation — what the Meraki tab calls a customer. */
export type MerakiOrganization = { id: string; name: string; url?: string | null };

export type MerakiNetwork = {
  id: string;
  name: string;
  productTypes: string[];
  organizationId?: string | null;
  timeZone?: string | null;
  tags: string[];
};

/** The organisation a project is limited to for Meraki, and the networks
 *  in it when some are named (none named: all of them). */
/** One organisation a project may reach, and its networks ticked (none: all of them). */
export type MerakiScopeOrganization = {
  organizationId: string;
  organizationName: string;
  networks: { id: string; name: string }[];
};

/** The organisations a project's assistant and Diagnose may reach. */
export type MerakiScope = {
  organizations: MerakiScopeOrganization[];
};

/** One organisation of a scope as the page sends it. */
export type MerakiScopeChoice = { organizationId: string; networkIds: string[] };

/** An organisation a device of the project is in that the project has not been allowed to use. */
export type MerakiScopeAsked = { organizationId: string; organizationName: string; devices: string[] };

/** The bars a profile judges against. */
export type MerakiThresholds = {
  latencyMs: number;
  lossPct: number;
  chanUtilPct: number;
  nonWifiPct: number;
  wifiFailPct: number;
  clientFailCount: number;
  licenceDays: number;
  stpEventCount: number;
};

/** The same facts, graded for the environment they live in. */
export type MerakiProfile = {
  id: string;
  label: string;
  summary: string;
  thresholds: MerakiThresholds;
  defaultSeverity: 'action' | 'advisory';
  actions: string[];
};

export type MerakiFinding = { code: string; severity: 'action' | 'advisory' };

/** `client`, where present, names the columns that identify a client (its
 *  name and its MAC), so a report shared further can mask them. */
export type MerakiDetail = {
  label: string;
  columns: string[];
  rows: string[][];
  client?: { name: number; mac: number };
};

/** `manual` means the API returned nothing for this item — a statement about
 *  what could be read, never a task handed back to the reader. */
export type MerakiStatus = 'attention' | 'advisory' | 'manual' | 'pass' | 'na';

/** Which of the three checklists an item belongs to. */
export type MerakiSection = 'firewall' | 'wireless' | 'switching';

export type MerakiCheck = {
  id: string;
  section: MerakiSection;
  num: string;
  title: string;
  navigation: string;
  /** What the item covers, shown before the verdict. */
  checklist: string[];
  status: MerakiStatus;
  summary: string;
  observations: string[];
  details: MerakiDetail[];
  /** What to do about it, numbered. */
  steps: string[];
  findings: MerakiFinding[];
};

export type MerakiReport = {
  takenAt: string;
  organization: string;
  network: string;
  profile: MerakiProfile;
  checks: MerakiCheck[];
  dataWindows: string;
  /** What the run could not read, and why, in its own words. Absent in a
   *  report made before these were kept. */
  notes?: string[];
};

/** What a Meraki discovery found. `devices` is the same shape a crawl's are,
 *  which is what lets them go through the same review and reconcile path. */
export type MerakiDiscovered = {
  devices: CrawledDevice[];
  /** How many cables the estate itself reported. */
  links: number;
  /** What could not be read — a thin estate and an unreadable one look the
   *  same without this. */
  notes: string[];
};

export type MerakiBackupWritten = {
  path: string;
  networks: number;
  /** Sections read, against sections asked for. */
  read: number;
  asked: number;
};


export type BackupDevice = { name: string; captures: number; latest: string | null; changedAtLatest: boolean | null };
/** One capture in a device's history, flagged against the previous of its kind. */
export type CaptureHistoryRow = {
  file: string;
  stamp: string | null;
  kind: string | null;
  bytes: number;
  previous: string | null;
  changed: boolean | null;
  /** The newest capture of its kind and device, where that is another capture than this one. */
  newest?: string | null;
  /** Why the device cannot be asked for this capture again; absent where it can. */
  notAgain?: 'session' | 'unnamed' | 'noCommands' | 'tooManyCommands' | null;
  /** The address the capture's own record names for its device, where it names one. */
  address?: string | null;
};
/** One capture and how its device is reached, for comparing the two now. */
export type CompareLiveInput = {
  device: string;
  filename: string;
  address: string;
  site?: string;
  credentialId?: string;
  port: number;
  /** The device's own telnet port, where it has one. */
  telnetPort?: number;
  transport?: 'ssh' | 'telnet' | 'sshThenTelnet';
  paging?: PagingMode;
  filePattern?: string;
};
/** A capture against what its device answered now. The answer itself is
 *  held by the backend, in memory, under `id`, until kept or let go. */
export type LiveComparison = {
  id: string;
  device: string;
  filename: string;
  /** What the device calls itself now. */
  name: string;
  address: string;
  kind: string;
  /** What the device was sent, in order. */
  commands: string[];
  stamp: string;
  endsEarly: boolean;
  /** How the device was reached. Over Telnet the login and the answer crossed in clear text. */
  over: 'ssh' | 'telnet';
  /** What the login said of itself on the way, as a backup's notes say it. */
  notes: string[];
  /** The login chosen or typed was refused, and the one used instead. */
  loginRefused?: LoginRefused | null;
  diff: ConfigDiff;
};
/** The capture a kept answer was written as. */
export type KeptCapture = { device: string; file: string; path: string; bytes: number; unchanged: boolean; endsEarly: boolean };
/** One line of a configuration search, with the stanzas it sits in. */
export type ConfigSearchHit = { device: string; folder: string; file: string; line: number; text: string; section: string[] };
/** One device searched: its newest capture of the kind and how many lines matched. */
export type ConfigSearchDevice = { device: string; folder: string; file: string; address: string | null; count: number };
/** Every device's newest configuration searched at once. */
export type ConfigSearchResult = {
  hits: ConfigSearchHit[];
  devices: ConfigSearchDevice[];
  /** Devices with backups but none of the kind searched. */
  noCapture: string[];
  leftOut: { device: string; reason: string }[];
  truncated: boolean;
};
/** Which devices a golden configuration is for. */
export type BaselineGroupKind = 'all' | 'site' | 'role' | 'vendor' | 'tag' | 'device';
/** A golden configuration as it is kept: its text scrubbed of secrets. */
export type Baseline = { id: string; name: string; groupKind: BaselineGroupKind; groupValue: string; ignore: string[]; text: string; updatedMs: number };
/** A golden configuration as it is sent to be kept; no id is a new one. */
export type BaselineDraft = { id?: string; name: string; groupKind: BaselineGroupKind; groupValue: string; ignore: string[]; text: string };
/** What the diagram says of one device, for matching a golden configuration's group. */
export type DeviceKeys = { site: string; role: string; vendor: string; tags: string[] };
/** A line one side has and the other lacks, with the stanzas it sits in. */
export type BaselineLine = { line: number; text: string; section: string[] };
/** One device's newest configuration against one golden configuration. */
export type BaselineVerdict = {
  baselineId: string;
  baselineName: string;
  device: string;
  address: string | null;
  source: 'backup' | 'collection';
  /** The backup's folder and file, for opening it; null for a collection. */
  folder: string | null;
  file: string | null;
  /** A backup's stamp, or a collection's time in milliseconds as text. */
  taken: string;
  missing: BaselineLine[];
  extra: BaselineLine[];
  missingCount: number;
  extraCount: number;
  ignored: number;
  truncated: boolean;
  /** Lines that match with a secret taken out of them: the secret itself
   *  was not compared. */
  secrets: number;
  /** Lines the run kept only the first word of, which hold no secret: what
   *  the device has there is not known. */
  cut: number;
};
/** Mirrors the Rust DiffLine, which is tagged with `kind`. */
export type DiffLine =
  | { kind: 'same'; value: string }
  | { kind: 'added'; value: string }
  | { kind: 'removed'; value: string };

/** One line of a hunk, numbered as it is in each file; a line on one side
 *  only has no number on the other. Mirrors the Rust HunkLine. */
export type HunkLine = {
  kind: 'same' | 'added' | 'removed';
  value: string;
  old: number | null;
  new: number | null;
};
/** Changes with a few unchanged lines around them, under the sections the
 *  first change sits in (outermost first; empty at the top level). */
export type DiffHunk = {
  path: string[];
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  /** Unchanged lines left out between the hunk before, or the start, and this one. */
  skippedBefore: number;
  lines: HunkLine[];
};
/** Two captures compared, in hunks. */
export type ConfigDiff = {
  added: number;
  removed: number;
  /** Part of it could not be lined up, and is given as taken out and put in whole. */
  approximate: boolean;
  hunks: DiffHunk[];
};

/** One backup run — every device backed up with one stamp. */
export type BackupRunSummary = {
  stamp: string;
  devices: number;
  kinds: CaptureKindSlug[];
  /** The run before it that it is compared with: the newest that took a
   *  capture of the same kind of all its devices, or of the most of them. */
  previous: string | null;
  /** How many of its devices `previous` has a like capture of. */
  shared: number;
};
export type CaptureKindSlug = 'running' | 'startup' | 'show-commands';
export type ComparedPart = {
  /** The command, or the kind's slug for a configuration. */
  name: string;
  status: 'same' | 'changed' | 'onlyBefore' | 'onlyAfter';
  added: number;
  removed: number;
  /** Changed lines only, capped. */
  lines: DiffLine[];
  /** The same changes in hunks, capped alike. */
  hunks: DiffHunk[];
  truncated: boolean;
  /** Part of it could not be lined up, and is given as taken out and put in whole. */
  approximate: boolean;
};
export type ComparedDevice = {
  device: string;
  kind: CaptureKindSlug;
  before: string | null;
  after: string | null;
  parts: ComparedPart[];
  changed: number;
};

/** What a library folder's `corelens-stencils.json` says about one shape.
 *  Validated in Rust before it gets here. */
export type StencilMeta = {
  class?: string;
  vendor?: string;
  model?: string;
  ports?: number;
  portNaming?: string;
  rackUnits?: number;
  /** The folder's licence statement — the operator's responsibility. */
  licence: string;
};
export type IconLibEntry = {
  id: string;
  name: string;
  category: string;
  svg: string;
  meta?: StencilMeta;
  /** Corelens's own artwork — a shape captured from a built-in glyph,
   *  never counted as third-party. */
  own?: boolean;
};
/** What to do about a converter that is not there. */
export type IconScanAdvice =
  | 'installLibreofficeDraw'
  | 'installLibreoffice'
  | 'installLibvisioTools'
  | 'brewLibvisio'
  | 'reinstallCorelens';
/** What a scan of an icon folder says about the folder as a whole. */
export type IconScanNote =
  | { kind: 'visioConverted'; files: number; icons: number }
  | { kind: 'zipsOpened'; zips: number; files: number }
  | { kind: 'notShapes'; files: number; extensions: string[] }
  | { kind: 'lucidStencils'; files: number }
  | { kind: 'converterMissing'; converter: 'libvisio' | 'libreoffice'; files: number; advice: IconScanAdvice }
  | { kind: 'metafilePictures'; icons: number; advice: IconScanAdvice }
  | { kind: 'nestedZips'; zips: number }
  | { kind: 'limit'; icons: number };
/** One file that did not become an icon. */
export type IconScanProblem = {
  file: string;
  why:
    | 'tooLarge'
    | 'notAnSvg'
    | 'notAPicture'
    | 'unreadable'
    | 'conversionFailed'
    | 'nothingDrawn'
    | 'archiveUnreadable'
    | 'archiveEntriesRefused'
    | 'archiveTooLarge'
    | 'archiveTooManyFiles'
    | 'manifest';
  detail?: string;
};
export type IconLibrary = {
  dir: string;
  icons: IconLibEntry[];
  /** The problems in a line of English each, for a log. */
  skipped: string[];
  problems?: IconScanProblem[];
  notes?: IconScanNote[];
};

/** Preferences that outlive a restart. Paths only — nothing secret. */
export type StoredSettings = Partial<{
  backupFolder: string;
  exportFolder: string;
  iconLibraryDir: string;
  /** What each imported icon stands for: a device class per icon id, as
   *  one JSON object. */
  iconClasses: string;
  // How the last discovery run was set up, so it can be repeated
  // without retyping. None of these is a secret — the passwords behind
  // `scanCredentialId` and `scanSnmpCredentialId` stay in the vault.
  scanSeed: string;
  /** Comma-separated, because a setting is one string. */
  scanSubnets: string;
  /** The company folder projects are kept in; this computer's. */
  sharedProjectsFolder: string;
  /** Where this project is kept for other engineers; the project's. */
  projectFolder: string;
  /** The subnets whose scan box is ticked, comma-separated. */
  scanSweep: string;
  /** "true" when Discover everything is ticked. */
  scanFollowAnywhere: string;
  scanPort: string;
  scanMaxHops: string;
  /** The most devices one run may visit; absent for the default, 500. */
  scanMaxDevices: string;
  scanCredentialId: string;
  /** What the run may log in to and how, kept with the project like the
   *  rest of the scan: the kinds of device (a JSON list), the engine, the
   *  transport, and "true" for hopping through and for the second factor. */
  scanLoginKinds: string;
  scanEngine: string;
  scanTransport: string;
  scanHopThrough: string;
  scanSecondFactor: string;
  /** "true" when a device that agrees on none of the newer SSH algorithms
   *  is not to be connected to a second time with the older ones. */
  scanForbidOlderSsh: string;
  /** The addresses offered the older SSH algorithms at the first
   *  connection, as typed. */
  scanLegacySsh: string;
  /** The jump server as JSON (`scanMemory.ts`): ticked or not, its address
   *  and port, its saved login by vault id and the addresses reached
   *  through it. Never a user name or a password. */
  scanJumpServer: string;
  /** The API login the collector uses, by vault id. */
  scanApiCredentialId: string;
  /** The collector's options under Advanced: the platform and role a
   *  run's devices are given, "true" for light commands only, and the
   *  address of the FMC that manages the FTDs. */
  scanOsHint: string;
  scanRole: string;
  scanLightOnly: string;
  scanFmcHost: string;
  /** The ping sweep's subnets, comma-separated, and its options as JSON
   *  (`sweepForm.ts`): timeout, at once, Identify, Ports and the port list.
   *  The sweep takes no login, so neither holds one. */
  sweepSubnets: string;
  sweepOptions: string;
  /** The addresses the terminal's Connect form opened a session to, as a
   *  JSON list, newest first, at most twenty (`connectAddresses.ts`).
   *  Addresses only: never a user name, a password or a port. */
  sshRecentAddresses: string;
  /** How hard a run pushes, as JSON (`runPace.ts`): devices at once, each
   *  device's time, the retries, the gaps and the pause. Numbers only. */
  scanPace: string;
  /** The SNMP credentials' *shape* as JSON: version, v3 user name,
   *  algorithms and any saved-credential id. Never a community string and
   *  never a passphrase — those are secrets and live in the vault. */
  scanSnmpRows: string;
  /** The Backups tab's global show commands, one per line, and the
   *  paging choice. The user's own — nothing ships pre-filled. */
  backupShowCommands: string;
  backupPaging: string;
  /** 'off' when the device tables are left out of a backup; on otherwise. */
  backupTables: string;
  /** The configurations a backup takes, `running,startup`, or `none`. */
  backupKinds: string;
  /** 'on' when a backup runs the show commands. */
  backupShowOn: string;
  /** Named command sets applied by role or tag, as JSON. */
  backupCommandSets: string;
  /** How capture files are named, e.g. `{site}_{device}_{stamp}_{kind}`. */
  backupFilePattern: string;
  /** Checks against captured output, as JSON. None ship built in. */
  backupChecks: string;
  /** Ordered collection groups, as JSON. None ship built in. */
  backupGroups: string;
  /** How the terminal behaves. How somebody likes to read
   *  and work, so these are settings on the machine rather than facts about
   *  the estate — a project carries none of them. */
  // The SFTP server a Cisco device sends its configuration to under a
  // backup over SNMP, and the saved login it is given, by id.
  sftpHost: string;
  sftpPort: string;
  sftpFolder: string;
  sftpCredentialId: string;
  /** A regular expression with `device` and `port` groups that reads the
   *  far end of a link from an interface description; the project's. */
  linkDescriptionPattern: string;
  /** The links entered by hand, as a JSON list of `ManualLink`; the project's. */
  manualLinks: string;
  /** The devices that belong on the network, by MAC or maker prefix, as a JSON list of `{ value, note }`; the project's. */
  knownEndpoints: string;
  /** The Windows servers that may be reached over unencrypted HTTP, as a
   *  JSON list of addresses (`windowsHttp.ts`); the project's. */
  windowsHttpServers: string;
  /** Connected devices: "0" when names are not looked up in DNS (they are by default). */
  connectedDnsNames: string;
  /** Connected devices: "1" when names are also asked over NetBIOS/mDNS. */
  connectedLocalNames: string;
  sshFontFamily: string;
  sshFontSize: string;
  sshColourise: string;
  sshKeepaliveSeconds: string;
  /** "false" when the command line is not to be kept awake. */
  sshKeepAwake: string;
  consoleBaud: string;
  sshLogByDefault: string;
  /** Where a plain **SSH to this device** goes: `panel` or `external`. */
  sshOpenWith: string;
  /** The command that opens a session elsewhere, with {user} {host} {port}. */
  sshExternalCommand: string;
  /** Clipboard manners in the terminal, both off until asked for. */
  sshCopyOnSelect: string;
  sshPasteOnRight: string;
  /** Whether to ask the update address for a newer release when the app starts: "1"
   *  when switched on, absent otherwise. Off until somebody turns it on. */
  updateCheckOnStart: string;
  /** How long a slow device is waited for, in seconds (`deviceWait.ts`). */
  deviceWaitSecs: string;
  /** "1" once the welcome has been seen on this computer. */
  welcomeSeen: string;
  /** The last version whose release notes were offered; "0" for a copy
   *  installed before this was kept, so its next start offers them. */
  lastSeenVersion: string;
}>;

/** One key of an administrator's policy as it holds, and where it was read. */
export interface AdminPolicyEntry {
  key: string;
  value: string;
  origin: string;
}

/** An administrator's policy, merged from the machine's and the account's
 *  layers. Every key absent is the person's to decide. */
export interface AdminPolicy {
  aiMode: 'off' | 'local-only' | 'allowed' | null;
  aiProviders: string[] | null;
  updateCheckOff: boolean;
  telnetOff: boolean;
  changesOff: boolean;
  requireApprover: boolean;
  auditSyslog: { host: string; port: number; transport: string } | null;
  sharedProjectsOff: boolean;
  mcpBridgeOff: boolean;
  entries: AdminPolicyEntry[];
  problems: string[];
  looked: string[];
}

/** What a check for a newer release found. */
export interface UpdateCheck {
  /** The version running now. */
  current: string;
  /** The newer release, when there is one. */
  available: { version: string; notes: string | null; date: string | null } | null;
}

/** How far a download has got, for the bar. */
export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

/** The copy of the data kept before a version first opened it. */
export interface KeptCopy {
  file: string;
  /** The version that was about to open the data when the copy was made. */
  openedBy: string;
  /** The version that had the data before, where the data said. */
  leftBy: string | null;
  atMs: number;
  bytes: number;
  schema: number;
  /** Its full path, for showing the folder it is in. */
  path: string;
  /** Whether it was taken as the running version first opened the data. */
  restorable: boolean;
  /** Why it is not put back, when it is not. */
  whyNot: string | null;
}

/** What a start did about a going-back that had not finished, or about
 *  data set aside that was asked to be put back. */
export interface KeptNote {
  atMs: number;
  what: 'dataPutBack' | 'dataAsItWas' | 'notPutBack' | 'putBackAsAsked' | 'notPutBackAsAsked';
  /** The version that was going back, and the one it was going back to. */
  from: string | null;
  to: string | null;
  /** The file of data set aside that was put back, or was to be. */
  file: string | null;
  /** The file the data as it was until that start is set aside in. */
  setAside: string | null;
  /** Why it could not be done, when it could not. */
  why: string | null;
}

/** Data set aside when a copy was put back in its place. */
export interface SetAsideData {
  file: string;
  path: string;
  atMs: number;
  bytes: number;
}

/** What is kept on this computer for going back to the version before. */
export interface KeptData {
  /** The version running now. */
  current: string;
  folder: string;
  copy: KeptCopy | null;
  /** A copy that could not be made, and why. */
  missed: { openedBy: string; atMs: number; why: string } | null;
  setAside: SetAsideData[];
  /** The name the data would be set aside under by a restore now. */
  setAsideAs: string;
  /** The file of data set aside that becomes the data at the next start,
   *  when one was asked for. */
  putBack: string | null;
  /** What the last start had to say, until it is read. */
  note: KeptNote | null;
  /** Why the copy cannot be put back now, when it cannot. */
  restoreRefused: string | null;
}

/** The version before this one, as the update address offers it. */
export interface PreviousVersion {
  version: string;
  notes: string | null;
  date: string | null;
  /** Why it cannot be given the data as it is now, when it cannot. */
  keepRefused: string | null;
  /** Why it cannot be given the copy from before, when it cannot. */
  restoreRefused: string | null;
  /** Whether that version shows and deletes what is kept here. */
  listsWhatIsKept: boolean;
}

export interface PreviousCheck {
  current: string;
  /** Null when the address offers no version older than this one. */
  previous: PreviousVersion | null;
  /** What is kept of the data, read at the same moment. */
  kept: KeptData;
}

/** What is done with the data when going back. */
export type GoBackData = 'keep' | 'restore';

/** A step of a going-back: the download, then what follows it. */
export interface GoBackStep {
  phase: 'download' | 'stop' | 'data' | 'install';
  downloaded: number;
  total: number | null;
}

/**
 * Which project is open, for the calls that belong to one.
 *
 * Settings and backups are a property of the work, not of the computer — a
 * customer's backup folder, the commands a run sends, the addresses a
 * discovery was pointed at. Rather than thread a project id through forty call
 * sites and rely on nobody forgetting one, the layer that talks to the backend
 * knows which project is open and says so on every call that needs it.
 *
 * `null` when no project is open, and the backend refuses those calls rather
 * than falling back to a shared value — falling back is the bug.
 */
let currentProjectId: string | null = null;

/** Told by the store when a project opens or closes — and
 *  told to Rust too, which opens every secret against it. Awaited by the
 *  store, so nothing lists or opens a credential before Rust knows. */
export async function setCurrentProject(id: string | null): Promise<void> {
  currentProjectId = id?.trim() || null;
  if (isDesktop) await invoke('set_open_project', { projectId: currentProjectId });
}

export function currentProject(): string | null {
  return currentProjectId;
}

/**
 * Which project the backend has open, asked by a page as it starts.
 *
 * The application starts with none, so a page that is told of one is a page
 * started again in a window already at work: its web content process ended
 * and the page was loaded afresh. Anything but the backend's own answer (a
 * browser, which has no backend; an answer of another shape) is none.
 */
export async function projectOpenInBackend(): Promise<string | null> {
  if (!isDesktop) return null;
  const answer = await invoke<unknown>('get_open_project');
  const id = (answer as { project?: unknown } | null)?.project;
  return typeof id === 'string' && id.trim() ? id : null;
}

/** The project a call belongs to, or an empty string so the backend gives the
 *  proper refusal rather than this throwing somewhere less explicable. */
const forProject = () => currentProjectId ?? '';

/** Every stored preference is written through this, so a form kept at every
 *  key ends as it was typed last, whichever write is answered first. */
const settingWrites = orderedWrites<string, string | null>((key, value, projectId) => invoke('set_setting', { key, value, projectId }));

export const ipc = {
  /** Every stored preference. Browser mode has no backend, so none. Read
   *  after the writes already on their way, so a form left and opened again
   *  at once reads what was typed in it. */
  async getSettings(): Promise<StoredSettings> {
    if (!isDesktop) return {};
    if (settingWrites.busy()) await settingWrites.settled();
    return invoke<StoredSettings>('get_settings', { projectId: forProject() });
  },

  /** Stores a preference, or clears it when value is null. A write that
   *  finishes work started in one project names that project, so the
   *  backend refuses it once another is open instead of writing it there.
   *  One preference's writes go one at a time, in order. */
  async setSetting(key: keyof StoredSettings, value: string | null, projectId?: string): Promise<void> {
    if (!isDesktop) return;
    await settingWrites.write(key, value, projectId ?? forProject());
  },

  /** Picking a folder is not the same as being able to write into it: a
   *  read-only mount picks cleanly and fails at the first backup. */
  async checkFolderWritable(path: string): Promise<void> {
    if (!isDesktop) return;
    await invoke('check_folder_writable', { path });
  },

  /** `project.corelens` and `project.yaml` in `folder/name`. */
  /** Where an export goes — the chosen folder, or a native save
   *  dialog shown in Rust — as a one-shot token and the path to tell the
   *  person. Null when the dialog was cancelled. */
  async pickExportTarget(filename: string, folder?: string | null): Promise<{ token: string; path: string } | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing where to save');
    return invoke('pick_export_target', { filename, folder: folder ?? null });
  },
  async pickExportFolder(folder?: string | null): Promise<{ token: string; path: string } | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a folder');
    return invoke('pick_export_folder', { folder: folder ?? null });
  },
  /** A folder chosen for several files, each then written through its own
   *  target: no token is kept behind it. Null when the dialog was cancelled. */
  async pickExportFolderPath(): Promise<string | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a folder');
    return (await invoke<{ token: string; path: string } | null>('pick_export_folder', { folder: null, onlyPath: true }))?.path ?? null;
  },
  /** Writes several projects into the folder behind `token` (from
   *  `pickExportFolder`), none over another; returns where each went. */
  saveProjects(token: string, projects: { name: string; json: string; yaml: string | null }[]) {
    return invoke<string[]>('save_projects', { token, projects: projects.map((p) => ({ name: p.name, json: p.json, yaml: p.yaml })) });
  },
  saveProjectFolder(token: string, name: string, json: string, yaml: string) {
    return invoke<string>('save_project_folder', { token, name, json, yaml });
  },

  // Projects kept in the company folder (`shared.rs`). The folder a save
  // goes to is read in Rust from the project's own setting; the page
  // never names it.
  async listSharedProjects(): Promise<SharedEntry[]> {
    if (!isDesktop) return [];
    return camel<SharedEntry[]>(await invoke('list_shared_projects'));
  },
  async linkProjectFolder(projectId: string, name: string): Promise<string> {
    if (!isDesktop) throw new BackendUnavailable('Keeping a project in a shared folder');
    return invoke<string>('link_project_folder', { projectId, name });
  },
  async unlinkProjectFolder(projectId: string): Promise<void> {
    if (!isDesktop) return;
    await invoke('unlink_project_folder', { projectId });
  },
  /** The shared copy's text, and the folder remembered as that project's. */
  /** A shared copy brought onto this machine into the workspace the
   *  person chose, which is made at least as strict as the one the copy
   *  says it was kept from. */
  async adoptSharedProject(folder: string, target: ImportTarget): Promise<{ text: string; placed: Placed }> {
    if (!isDesktop) throw new BackendUnavailable('Opening a shared project');
    return camel<{ text: string; placed: Placed }>(await invoke('adopt_shared_project', { folder, ...targetArgs(target) }));
  },
  /** What a stored project's export says of its workspace; null in the
   *  browser build, which has no workspaces. */
  async projectWorkspaceStamp(projectId: string): Promise<WorkspaceStamp | null> {
    if (!isDesktop) return null;
    return readStamp(await invoke('project_workspace_stamp', { projectId }));
  },
  /** Makes ready the workspace a project from a file joins, as the person
   *  chose it, at least as strict as the file's stamp says it came from. */
  async placeImportedProject(target: ImportTarget, from: WorkspaceStamp | null): Promise<Placed> {
    if (!isDesktop) throw new BackendUnavailable('Workspaces');
    const out = camel<Placed>(
      await invoke('place_imported_project', { ...targetArgs(target), fromLocalOnly: from ? from.localOnly : null, fromAssistants: from ? from.assistants : null }),
    );
    privacyChanged();
    return out;
  },
  async keptProjectStatus(projectId: string): Promise<KeptStatus | null> {
    if (!isDesktop) return null;
    return camel<KeptStatus | null>(await invoke('kept_project_status', { projectId }));
  },

  /** This machine has opened the shared copy with this stamp. */
  async noteKeptSeen(projectId: string, updatedAt: number): Promise<void> {
    if (!isDesktop) return;
    await invoke('note_kept_seen', { projectId, updatedAt });
  },
  /** The shared copy of a kept project. Reading it first makes the
   *  project's workspace here at least as strict as the copy says the
   *  workspace it was kept from was; `placed` says what that changed. */
  async readKeptProject(projectId: string): Promise<{ text: string; placed: Placed }> {
    if (!isDesktop) throw new BackendUnavailable('Reading a shared project');
    const out = camel<{ text: string; placed: Placed }>(await invoke('read_kept_project', { projectId }));
    if (out.placed.madeLocalOnly || out.placed.keptAssistantsOut) privacyChanged();
    return out;
  },
  /** Writes the shared copy over the one with the stamp named, and over no
   *  other. `chosen`: that one is a colleague's, set aside for this. */
  async keepProject(projectId: string, json: string, yaml: string, knownUpdatedAt: number | null, chosen: boolean): Promise<KeptWritten> {
    if (!isDesktop) return { folder: '', lock: null };
    return camel<KeptWritten>(await invoke('keep_project', { projectId, json, yaml, knownUpdatedAt, chosen }));
  },
  async keepProjectLock(projectId: string): Promise<LockView | null> {
    if (!isDesktop) return null;
    return camel<LockView | null>(await invoke('keep_project_lock', { projectId }));
  },
  async releaseProjectLock(projectId: string): Promise<void> {
    if (!isDesktop) return;
    await invoke('release_project_lock', { projectId });
  },

  /** Native folder picker. Returns null if the user cancelled. */
  async pickFolder(title: string, defaultPath?: string): Promise<string | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a folder');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ directory: true, multiple: false, title, defaultPath });
    return typeof picked === 'string' ? picked : null;
  },

  /** Index a user-chosen folder of icons. Desktop only. */
  /** The diagram as a PDF. Vector, at the chosen paper size. */
  async diagramPdf(svg: string): Promise<Uint8Array> {
    if (!isDesktop) throw new BackendUnavailable('Exporting a PDF');
    return Uint8Array.from(await invoke<number[]>('diagram_pdf', { svg }));
  },
  /** Several drawings as one PDF, a page each. */
  async diagramPdfPages(svgs: string[]): Promise<Uint8Array> {
    if (!isDesktop) throw new BackendUnavailable('Exporting a PDF');
    return Uint8Array.from(await invoke<number[]>('diagram_pdf_pages', { svgs }));
  },

  /** A draw.io drawing, read like a Visio one. */
  importDrawio(path: string) {
    return invoke<VisioImport>('import_drawio', { path });
  },

  /** The diagram as a Visio drawing: shapes and connectors a
   *  colleague can edit, not a picture. */
  async diagramVsdx(drawing: VisioDrawing): Promise<Uint8Array> {
    if (!isDesktop) throw new BackendUnavailable('Exporting to Visio');
    return Uint8Array.from(await invoke<number[]>('diagram_vsdx', { drawing: visioDrawing(drawing) }));
  },

  /** Stencils bundled in the installer. None ship. */
  listBundledIcons(): Promise<IconLibrary> {
    if (!isDesktop) return Promise.resolve({ dir: '', icons: [], skipped: [] });
    return invoke<IconLibrary>('list_bundled_icons');
  },

  /** The bundled stencil packs — none ship — each
   *  removable to free space. */
  listStencilPacks(): Promise<{ name: string }[]> {
    if (!isDesktop) return Promise.resolve([]);
    return invoke<{ name: string }[]>('list_stencil_packs');
  },

  /** Permanent — restored only by reinstalling the app. `deleted` says whether
   *  the files actually went: on a read-only install the pack is hidden and
   *  the space stays used, and the interface has to say so rather than claim
   *  otherwise. */
  removeStencilPack(name: string): Promise<PackRemoval> {
    if (!isDesktop) throw new BackendUnavailable('Removing a stencil pack');
    return invoke<PackRemoval>('remove_stencil_pack', { name });
  },

  listIconLibrary(dir: string) {
    return invoke<IconLibrary>('list_icon_library', { dir });
  },

  async listProjects(): Promise<ProjectMeta[]> {
    if (!isDesktop) {
      return Object.values(lsAll())
        .map((p) => p.meta)
        .sort((a, b) => b.updatedAt - a.updatedAt);
    }
    return camel<ProjectMeta[]>(await invoke('list_projects'));
  },

  /**
   * Saves a project. With `known`, the stamp of the copy this window last
   * read or wrote, the save is made only over that copy: when something
   * else has saved since (another window on the same data), nothing is
   * written and the stamp of what is stored comes back. `null` is saved.
   * `workspaceId` is where a project this save makes goes (Unassigned
   * when none); a project already stored stays in its workspace.
   */
  async saveProject(pkg: ProjectPackage, known?: number | null, workspaceId?: string | null): Promise<number | null> {
    if (!isDesktop) {
      const all = lsAll();
      const stored = all[pkg.meta.id]?.meta.updatedAt;
      if (known != null && stored !== undefined && stored !== known) return stored;
      all[pkg.meta.id] = pkg;
      lsWrite(all);
      return null;
    }
    return refusedBy(await invoke<unknown>('save_project', saveProjectArgs(pkg, known, workspaceId)));
  },

  async loadProject(id: string): Promise<ProjectPackage | null> {
    if (!isDesktop) return lsAll()[id] ?? null;
    return camel<ProjectPackage | null>(await invoke('load_project', { id }));
  },

  async deleteProject(id: string): Promise<void> {
    if (!isDesktop) {
      const all = lsAll();
      delete all[id];
      lsWrite(all);
      return;
    }
    await invoke('delete_project', { id });
  },

  async setArchived(id: string, archived: boolean): Promise<void> {
    if (!isDesktop) {
      const all = lsAll();
      const p = all[id];
      if (p) {
        p.meta.archived = archived;
        lsWrite(all);
      }
      return;
    }
    await invoke('set_project_archived', { id, archived });
  },

  // Folders on the project screen. The desktop app keeps them in its
  // database; the browser build has none, and says so where it matters.
  async listProjectFolders(): Promise<FolderTree> {
    if (!isDesktop) return EMPTY_TREE;
    return readTree(await invoke('list_project_folders'));
  },
  async createProjectFolder(name: string, parentId: string | null): Promise<void> {
    await invoke('create_project_folder', { name, parentId });
  },
  async renameProjectFolder(id: string, name: string): Promise<void> {
    await invoke('rename_project_folder', { id, name });
  },
  async moveProjectFolder(id: string, parentId: string | null): Promise<void> {
    await invoke('move_project_folder', { id, parentId });
  },
  async deleteProjectFolder(id: string): Promise<void> {
    await invoke('delete_project_folder', { id });
  },
  async moveProjectToFolder(id: string, folderId: string | null): Promise<void> {
    if (!isDesktop) return;
    await invoke('move_project_to_folder', { id, folderId });
  },

  // Customer workspaces, which own projects. The browser build has only
  // Unassigned.
  async listWorkspaces(): Promise<WorkspaceTree> {
    if (!isDesktop) return EMPTY_WORKSPACES;
    return readWorkspaces(await invoke('list_workspaces'));
  },
  async createWorkspace(name: string): Promise<Workspace> {
    if (!isDesktop) throw new BackendUnavailable('Workspaces');
    return readWorkspaces({ workspaces: [await invoke('create_workspace', { name })] }).workspaces.find((w) => !w.unassigned)!;
  },
  async renameWorkspace(id: string, name: string): Promise<void> {
    await invoke('rename_workspace', { id, name });
  },
  /** Deletes the workspace and every project in it; how many went. */
  async deleteWorkspace(id: string): Promise<number> {
    return Number(await invoke('delete_workspace', { id }));
  },
  async moveProjectToWorkspace(id: string, workspaceId: string): Promise<void> {
    if (!isDesktop) return;
    await invoke('move_project_to_workspace', { id, workspaceId });
    privacyChanged();
  },

  /** A workspace's own settings, apart from the application's. While a
   *  project is open only its workspace's are reachable. */
  async getWorkspaceSettings(workspaceId: string): Promise<WorkspaceSettings> {
    if (!isDesktop) return {};
    return readWorkspaceSettings(await invoke('get_workspace_settings', { workspaceId }));
  },
  /** How many logins a workspace keeps for all its projects: the number
   *  alone, no label and no secret. */
  async workspaceLoginCount(workspaceId: string): Promise<number> {
    if (!isDesktop) return 0;
    return invoke<number>('workspace_login_count', { workspaceId });
  },
  /** Stores one of a workspace's settings, or clears it when value is
   *  null; the workspace's settings as they now are. */
  async setWorkspaceSetting(workspaceId: string, key: WorkspaceKey, value: string | null): Promise<WorkspaceSettings> {
    if (!isDesktop) throw new BackendUnavailable('Workspace settings');
    const out = readWorkspaceSettings(await invoke('set_workspace_setting', { workspaceId, key, value }));
    privacyChanged();
    return out;
  },

  /** Opens a device attachment (documents only), or its folder. */
  async openAttachment(path: string, reveal: boolean): Promise<void> {
    if (!isDesktop) throw new BackendUnavailable('Opening a file');
    return invoke('open_attachment', { path, reveal });
  },
  /** A file to attach, chosen with the system dialog. */
  async chooseAttachment(): Promise<string | null> {
    if (!isDesktop) return null;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, directory: false });
    return typeof picked === 'string' ? picked : null;
  },

  /** The port a run last logged in to the drawn device `nodeId` on at
   *  `address`, whether or not the device keeps one itself: what one that
   *  keeps none is dialled on. Null where no run logged in to it. */
  async deviceRunPort(projectId: string, address: string, telnet: boolean, nodeId: string): Promise<number | null> {
    if (!isDesktop) return null;
    return invoke('device_run_port', { projectId, address, telnet, nodeId });
  },
  /** `device`'s own traceroute to `target`. Measured, not calculated. */
  /** `port` is the one typed or the device's own; without it, its run's, else 22. */
  async tracerouteFromDevice(device: string, credentialId: string, target: string, port?: number): Promise<MeasuredTrace> {
    return invoke('traceroute_from_device', { device, credentialId, target, port: port ?? null });
  },
  /** Which equal-cost leg `device` hashes this flow onto, from its own answer.
   *  `port` is the one typed or the device's own; without it, its run's, else 22. */
  async ecmpLegFromDevice(device: string, credentialId: string, source: string, destination: string, protocol?: number | null, sourcePort?: number | null, destinationPort?: number | null, port?: number | null): Promise<MeasuredLeg> {
    return invoke('ecmp_leg_from_device', { device, credentialId, source, destination, protocol: protocol ?? null, sourcePort: sourcePort ?? null, destinationPort: destinationPort ?? null, port: port ?? null });
  },
  /** `device`'s own ping to `target`, over SSH with a saved
   *  credential by id. `port` is the one typed or the device's own; without it, its run's, else 22. */
  async pingFromDevice(device: string, credentialId: string, target: string, count = 3, port?: number | null): Promise<{ sent: number; received: number; minMs: number | null; avgMs: number | null; maxMs: number | null; output: string }> {
    if (!isDesktop) throw new BackendUnavailable('Pinging from a device');
    return invoke('ping_from_device', { device, credentialId, target, count, port: port ?? null });
  },

  /** One device asked what it is, over SSH with a saved login by id. Not a
   *  crawl: the one address, identity questions only. */
  async getDeviceInfo(device: string, credentialId: string, port?: number): Promise<DeviceInfo> {
    if (!isDesktop) throw new BackendUnavailable('Reading a device');
    return invoke('get_device_info', { device, credentialId, port });
  },

  /** One device asked who is on its ports — its neighbour tables and its
   *  own port table — and nobody gone to. For checking a drawn diagram. */
  async getDeviceLinks(device: string, credentialId: string, port?: number): Promise<DeviceLinks> {
    if (!isDesktop) throw new BackendUnavailable('Reading a device');
    return invoke('get_device_links', { device, credentialId, port });
  },

  /** A saved snmpwalk of one device, read into what an SNMP crawl
   *  would have found. `address` is where it is managed from, when the walk
   *  does not say. */
  async readSnmpWalk(text: string, address?: string): Promise<{ device: CrawledDevice | null; rows: number; unknownNames: string[]; unknownRows: number; problems: string[] }> {
    if (!isDesktop) throw new BackendUnavailable('Reading an SNMP walk');
    return invoke('read_snmp_walk', { text, address: address ?? null });
  },

  /** An `nmap -oX` report, as ping-sweep rows. */
  async readNmapXml(text: string): Promise<{ hosts: SweepHit[]; scanned: number | null; up: number | null; args: string | null }> {
    if (!isDesktop) throw new BackendUnavailable('Reading an Nmap report');
    return invoke('read_nmap_xml', { text });
  },

  /** A project's validation sessions, and what each probe did in one. */
  async listSessions(projectId: string): Promise<{ id: string; startedAt: number; stoppedAt: number | null; lastSampleAt?: number | null; samples: number; transitions: number }[]> {
    if (!isDesktop) return [];
    return invoke('list_sessions', { projectId });
  },
  async sessionSummary(sessionId: string): Promise<import('./runDiff').ProbeSummary[]> {
    if (!isDesktop) return [];
    return invoke('session_summary', { sessionId });
  },
  /** Stored crawl results, to compare two. Written by the crawl
   *  itself as it goes; `status` is running, complete, cancelled or
   *  aborted. */
  async listCrawlRuns(projectId: string): Promise<{ id: string; takenAt: number; seed: string; devices: number; status: CrawlRunStatus }[]> {
    if (!isDesktop) return [];
    return invoke('list_crawl_runs', { projectId });
  },
  /** What changed across every kept crawl, oldest first. */
  async crawlTimeline(projectId: string, device?: string): Promise<CrawlTimeline> {
    if (!isDesktop) throw new BackendUnavailable('Stored crawls');
    return invoke('crawl_timeline', { projectId, device: device?.trim() || null });
  },
  async crawlRunResult(id: string): Promise<CrawlResult> {
    if (!isDesktop) throw new BackendUnavailable('Stored crawls');
    // A run is read only from the project it belongs to.
    return invoke('crawl_run_result', { id, projectId: forProject() });
  },
  /** The project's kept ping sweeps, newest first. Written by the sweep
   *  itself when it ends; nothing on the page saves one. */
  async listSweepRuns(projectId: string): Promise<SweepRunSummary[]> {
    if (!isDesktop) return [];
    return invoke('list_sweep_runs', { projectId });
  },
  /** What answered one kept sweep, in address order. */
  async sweepRunHosts(id: string): Promise<KeptSweepHost[]> {
    if (!isDesktop) throw new BackendUnavailable('Kept sweeps');
    // A sweep is read only from the project it belongs to.
    return invoke('sweep_run_hosts', { id, projectId: forProject() });
  },

  /** A probe's recorded results since `sinceMs`, oldest first. */
  async probeHistory(probeId: string, sinceMs: number, limit = 2000): Promise<{ timestampMs: number; status: string; outcome: string; rttMs: number | null }[]> {
    if (!isDesktop) return [];
    // A probe's history is read only from this project's sessions.
    return invoke('probe_history', { probeId, projectId: forProject(), sinceMs, limit });
  },

  async testProbeNow(probe: Probe): Promise<ProbeResultDto> {
    if (!isDesktop) throw new BackendUnavailable('Testing a target');
    return camel<ProbeResultDto>(await invoke('test_probe_now', { config: probeConfig(probe) }));
  },

  /** An on-demand path snapshot, not a scheduled probe. */
  async traceroute(target: string): Promise<TracerouteResultDto> {
    if (!isDesktop) throw new BackendUnavailable('Traceroute');
    return camel<TracerouteResultDto>(await invoke('traceroute_now', { target }));
  },

  /** Opens a device/note link in the OS's own browser. There is no
   *  shell plugin here by design — this is the one narrow door for it. */
  async openExternalUrl(url: string): Promise<void> {
    if (!isDesktop) throw new BackendUnavailable('Opening a link');
    await invoke('open_external_url', { url });
  },

  async startValidation(
    projectId: string,
    operator: string,
    probes: Probe[],
  ): Promise<SessionInfo> {
    if (!isDesktop) throw new BackendUnavailable('Starting validation');
    return camel<SessionInfo>(
      await invoke('start_validation', { projectId, operator, probes: probes.map(probeConfig) }),
    );
  },

  /** Bring a running session's targets in line with the document. */
  async updateValidation(probes: Probe[]): Promise<SessionInfo> {
    if (!isDesktop) return { sessionId: null, projectId: null, state: 'stopped', probeCount: 0 };
    return camel<SessionInfo>(await invoke('update_validation', { probes: probes.map(probeConfig) }));
  },

  async stopValidation(): Promise<SessionInfo> {
    if (!isDesktop) return { sessionId: null, projectId: null, state: 'stopped', probeCount: 0 };
    return camel<SessionInfo>(await invoke('stop_validation'));
  },

  async sessionStatus(): Promise<SessionInfo> {
    if (!isDesktop) return { sessionId: null, projectId: null, state: 'stopped', probeCount: 0 };
    return camel<SessionInfo>(await invoke('session_status'));
  },

  async listEvents(projectId: string, limit = 2000): Promise<EventRow[]> {
    if (!isDesktop) return [];
    return camel<EventRow[]>(await invoke('list_events', { projectId, limit }));
  },

  async recordEvent(event: EventRow): Promise<void> {
    if (!isDesktop) return;
    await invoke('record_event', { event: eventRow(event) });
  },

  /** `os`: the operating system the backend runs on, as Rust names it
   *  (`macos`, `windows`, `linux`). */
  async appInfo(): Promise<{ version: string; dataDir: string; documentVersion: number; os?: string }> {
    if (!isDesktop) {
      return { version: 'dev (browser)', dataDir: 'browser localStorage', documentVersion: 1 };
    }
    return camel(await invoke('app_info'));
  },

  /** The licence state: worked out in Rust from the licence file and the
   *  trial, never from anything the page sends. */
  async licenceStatus(): Promise<LicenceView | null> {
    if (!isDesktop) return null;
    return invoke<LicenceView>('licence_status');
  },
  /** Asks for a licence file with the system's dialog and loads it; null
   *  when the dialog was closed without one. */
  async licenceLoad(): Promise<LicenceView | null> {
    if (!isDesktop) return null;
    return invoke<LicenceView | null>('licence_load');
  },
  /** Saves a request file for this computer where the person chooses, with
   *  the system's save dialog; the path, or null when the dialog was closed.
   *  Nothing is sent: the person sends the file. */
  async licenceSaveRequest(label: string | null): Promise<string | null> {
    if (!isDesktop) return null;
    return invoke<string | null>('licence_save_request', { label });
  },
  /** The window is about to go, and asks whether it may: see
   *  `state/leaving.ts`. */
  async onLeaving(handler: (ask: LeavingAsk) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://leaving', (e) => handler(e.payload as LeavingAsk));
  },
  /** This page answers that question, and has unsaved work or none. */
  async leavingNote(unsaved: boolean): Promise<void> {
    if (!isDesktop) return;
    await invoke('leaving_note', { unsaved });
  },
  async leavingAnswer(turn: number, said: 'go' | 'stay' | 'asking'): Promise<void> {
    if (!isDesktop) return;
    await invoke('leaving_answer', { turn, said });
  },
  async onLicence(handler: (v: LicenceView) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://licence', (e) => handler(e.payload as LicenceView));
  },

  /** Asks the update address whether a newer release exists: one GET of the release
   *  manifest, sent only when this is called — by the button in Settings or,
   *  with the setting on, at start. The browser has no installer to update. */
  /** The administrator's policy, read again from the registry, managed
   *  preferences or policy files. The browser has none. */
  async adminPolicy(): Promise<unknown> {
    if (!isDesktop) return null;
    return invoke<unknown>('admin_policy');
  },

  async checkForUpdate(): Promise<UpdateCheck> {
    if (!isDesktop) return { current: 'dev (browser)', available: null };
    return invoke<UpdateCheck>('check_for_update');
  },

  /** Downloads the release the last check found, verifies its signature,
   *  runs the installer and restarts. Resolves only on failure: success
   *  ends this process. */
  async installUpdate(): Promise<void> {
    if (!isDesktop) throw new Error('There is no installer to update in the browser.');
    await invoke('install_update');
  },
  /** Asks the update address which version came before this one. One
   *  request, sent only when the person asks. */
  async previousVersionCheck(): Promise<PreviousCheck> {
    if (!isDesktop) throw new Error('There is no earlier version to go back to in the browser.');
    return invoke<PreviousCheck>('previous_version_check');
  },

  /** Goes back to `version`, the one the person was shown, with the data
   *  kept as it is or the copy from before this version put back.
   *  Resolves only on failure: success ends this process. */
  async goBack(version: string, data: GoBackData): Promise<void> {
    if (!isDesktop) throw new Error('There is no installer to go back to in the browser.');
    await invoke('go_back', { version, data });
  },

  /** Calls off a going-back while it is still asking or downloading:
   *  nothing has been changed by then. Refused once it is past that. */
  goBackCancel() {
    return invoke<void>('go_back_cancel');
  },

  /** What is kept on this computer for going back; nothing is asked of
   *  anyone. Null in the browser, which keeps nothing. */
  async keptData(): Promise<KeptData | null> {
    if (!isDesktop) return null;
    const r = await invoke<Partial<KeptData> | null>('kept_data');
    // An answer that is not the list is no list: nothing is shown as kept.
    return r && Array.isArray(r.setAside) ? (r as KeptData) : null;
  },

  /** Deletes the copy kept before an update, and says what is kept then. */
  keptCopyDelete() {
    return invoke<KeptData>('kept_copy_delete');
  },

  /** Deletes one file of data set aside, and says what is kept then. */
  setAsideDelete(file: string) {
    return invoke<KeptData>('set_aside_delete', { file });
  },

  /** Asks for one file of data set aside to be made the data again when
   *  the application next starts. Nothing is changed until then. */
  setAsidePutBack(file: string) {
    return invoke<KeptData>('set_aside_put_back', { file });
  },

  /** Calls off what `setAsidePutBack` asked for. */
  setAsidePutBackCancel() {
    return invoke<KeptData>('set_aside_put_back_cancel');
  },

  /** What the last start had to say has been read. */
  keptNoteRead() {
    return invoke<KeptData>('kept_note_read');
  },

  async onGoBackStep(handler: (e: GoBackStep) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://go-back', (e) => handler(e.payload as GoBackStep));
  },

  /** Closes the dock's own window from the application's side, for the
   *  engines that do not let a page close a window it opened. */
  async closeDockWindows(): Promise<void> {
    if (isDesktop) await invoke('close_dock_windows');
  },

  // Claude and other MCP clients using Corelens (`src-tauri/src/mcp`).
  // Off until switched on; the page only ever sees the status, the setup
  // text and the audit log, never the bridge's key.
  async mcpStatus(): Promise<McpStatus | null> {
    if (!isDesktop) return null;
    return invoke<McpStatus>('mcp_status');
  },
  async mcpSetEnabled(enabled: boolean): Promise<McpStatus> {
    return invoke<McpStatus>('mcp_set_enabled', { enabled });
  },
  /** The notice naming the workspaces that let assistants in, read. */
  async mcpAllowedNoticeDismiss(): Promise<McpStatus> {
    return invoke<McpStatus>('mcp_allowed_notice_dismiss');
  },
  async mcpActivity(allProjects = false, limit = 200): Promise<McpActivity[]> {
    if (!isDesktop) return [];
    return invoke<McpActivity[]>('mcp_activity', { allProjects, limit });
  },
  mcpClearActivity(allProjects = false) {
    return invoke<number>('mcp_clear_activity', { allProjects });
  },
  mcpChangeRecord() {
    return invoke<string>('mcp_change_record');
  },
  /** The open project's activity for a program to read: JSON lines or CSV. */
  mcpActivityExport(format: 'jsonl' | 'csv') {
    return invoke<string>('mcp_activity_export', { format });
  },
  // The ledger: checked against a pinned key, and exported as JSON lines
  // for `--verify-audit` to check elsewhere. With no scope, the open
  // project's chain and the application's.
  auditVerify(key: string | null = null, scope: AuditScope | null = null) {
    return invoke<AuditCheck>('audit_verify', { key, scope: scope?.kind ?? null, id: scope?.id ?? null });
  },
  /** Signs the scope's chains that are whole and not signed yet, and
   *  verifies the scope again. */
  auditSign(scope: AuditScope) {
    return invoke<AuditCheck>('audit_sign', { scope: scope.kind, id: scope.id ?? null });
  },
  /** Signs the scope's chains that are missing signatures from here on, each
   *  with a record in it that says so, and verifies the scope again. */
  auditSignFromHere(scope: AuditScope) {
    return invoke<AuditCheck>('audit_sign_from_here', { scope: scope.kind, id: scope.id ?? null });
  },
  /** The open project's chain and the application's; or, named, another
   * project's, which deleting it offers to save first; or, with `app`,
   * the application's chain alone. */
  auditExport(projectId: string | null = null, scope: 'app' | 'project' | null = null) {
    return invoke<string>('audit_export', { projectId, scope });
  },
  /** The ledger's records at a scope, filtered, newest first. */
  auditRecords(scope: AuditScope, filter: AuditFilter = {}, limit = 500) {
    return invoke<AuditListing>('audit_records', { scope: scope.kind, id: scope.id ?? null, kind: filter.kind ?? null, device: filter.device ?? null, fromMs: filter.fromMs ?? null, toMs: filter.toMs ?? null, limit });
  },
  /** Every record at a scope that matches, oldest first, as CSV. */
  auditRecordsCsv(scope: AuditScope, filter: AuditFilter = {}) {
    return invoke<string>('audit_records_csv', { scope: scope.kind, id: scope.id ?? null, kind: filter.kind ?? null, device: filter.device ?? null, fromMs: filter.fromMs ?? null, toMs: filter.toMs ?? null });
  },
  /** A project's forwarding of its ledger to a syslog server; refused
   * unless the project is the open one. */
  forwardStatus(projectId: string) {
    return invoke<ForwardStatus>('forward_status', { projectId });
  },
  /** Turns it on to a server, or off; each is a record in the project's
   * chain. Refused unless the project is the open one. */
  forwardSet(projectId: string, enabled: boolean, target: ForwardTarget | null = null) {
    return invoke<ForwardStatus>('forward_set', {
      projectId,
      enabled,
      host: target?.host ?? null,
      port: target?.port ?? null,
      transport: target?.transport ?? null,
      caPem: target?.caPem ?? null,
    });
  },
  /** One workspace's ledger: its projects' chains and the application's
   * records that name them, other workspaces' names replaced. */
  auditExportWorkspace(workspaceId: string) {
    return invoke<string>('audit_export_workspace', { workspaceId });
  },
  // Configuration changes (tier 2). Approving is a command only the page
  // sends; no tool can reach it.
  async changeList(limit = 200): Promise<Change[]> {
    if (!isDesktop) return [];
    return invoke<Change[]>('change_list', { limit });
  },
  /** `values` are secrets the engineer typed for the lines that wait for one: sent to Rust alone, never kept here. `irreversible` names the devices whose change Corelens cannot undo, ticked as accepted. */
  changeDecide(id: string, approve: number[], typed: string[], note: string | null = null, request: ChangeRequestEdit | null = null, values: ChangeSlotValue[] = [], irreversible: number[] = []) {
    return invoke<void>('change_decide', { id, approve, typed, note, request, values, irreversible });
  },
  /** The change as the record a change board accepts, made from the ledger: JSON or a PDF. Reads only. */
  async changeRecordExport(id: string, format: 'json' | 'pdf'): Promise<Uint8Array> {
    return new Uint8Array(await invoke<number[]>('change_record_export', { id, format }));
  },
  /** Plans a rollback of one device of a change and returns that proposal, which waits for approval like any other; it reads and sends nothing. */
  changePlanRollback(id: string, seq: number) {
    return invoke<Change>('change_plan_rollback', { id, seq });
  },
  /** Reads a device waiting on its confirm timer: its timer status and running configuration, nothing else. */
  changeReadBack(id: string, seq: number) {
    return invoke<Change>('change_read_back', { id, seq });
  },
  changeExport(format: 'md' | 'csv', id: string | null = null) {
    return invoke<string>('change_export', { format, id });
  },
  // API changes (Meraki Dashboard, FMC): proposed by a tool or a fix plan,
  // approved, downloaded or denied only here.
  async apiChangeList(limit = 200): Promise<ApiChange[]> {
    if (!isDesktop) return [];
    return invoke<ApiChange[]>('api_change_list', { limit });
  },
  /** Approve with the name typed, and a value for each secret slot, or deny. Approving starts the apply; the record follows on `corelens://api-change`. */
  apiChangeDecide(id: string, approve: boolean, typed: string | null, note: string | null = null, values: ApiSecretValue[] | null = null, approver: string | null = null) {
    return invoke<ApiChange>('api_change_decide', { id, approve, typed, note, values, ...(approver ? { approver } : {}) });
  },
  /** Puts back the state read before a change that went through, with the name typed, and a second approver where the policy asks for one. */
  apiChangeRollback(id: string, typed: string, approver: string | null = null) {
    return invoke<ApiChange>('api_change_rollback', { id, typed, ...(approver ? { approver } : {}) });
  },
  /** For an FMC change waiting for its decision: each device it deploys to as the FMC names it, and what already waits there. Reads only. */
  async apiChangePreflight(id: string): Promise<ApiDeployCheck[]> {
    if (!isDesktop) return [];
    return invoke<ApiDeployCheck[]>('api_change_preflight', { id });
  },
  /** A proposal (API or command line) as a document to carry out by hand. Sends nothing; the ledger records the download. */
  async proposalDownload(id: string, format: 'md' | 'pdf'): Promise<Uint8Array> {
    return new Uint8Array(await invoke<number[]>('proposal_download', { id, format }));
  },
  // Plans: a whole job over several devices, decided once and only here.
  async planList(limit = 20): Promise<Plan[]> {
    if (!isDesktop) return [];
    return invoke<Plan[]>('plan_list', { limit });
  },
  planDecide(id: string, approve: boolean, typed: string[], values: { name: string; value: string }[], pause: boolean, note: string | null = null, approver: string | null = null) {
    return invoke<Plan>('plan_decide', { id, approve, typed, values, pause, note, ...(approver ? { approver } : {}) });
  },
  /** Goes on with the next part after the review of the one that ended. */
  planContinue(id: string, note: string | null) {
    return invoke<void>('plan_continue', { id, note });
  },
  planStop(id: string) {
    return invoke<void>('plan_stop', { id });
  },
  /** Takes back what the plan did, last step first. */
  planUndo(id: string) {
    return invoke<void>('plan_undo', { id });
  },
  async onPlan(handler: (p: Plan) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://plan', (e) => handler(e.payload as Plan));
  },
  async jobState(): Promise<ChatJob | null> {
    if (!isDesktop) return null;
    return invoke<ChatJob | null>('job_state_get');
  },
  jobStateClear() {
    return invoke<void>('job_state_clear');
  },
  async onApiChange(handler: (c: ApiChange) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://api-change', (e) => handler(e.payload as ApiChange));
  },
  async onChange(handler: (c: Change) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://change', (e) => handler(e.payload as Change));
  },

  // Investigations: an assistant reaches a device only inside one the
  // engineer approved here. Deciding, closing and the live session are
  // commands only the page sends; no tool can reach them.
  async investigationList(): Promise<InvestigationsView> {
    if (!isDesktop) return NO_INVESTIGATIONS;
    return investigationsView(await invoke<InvestigationsView>('investigation_list'));
  },
  async investigationDecide(id: string, approve: boolean, note: string | null = null): Promise<InvestigationsView> {
    return investigationsView(await invoke<InvestigationsView>('investigation_decide', { id, approve, note }));
  },
  async investigationClose(id: string): Promise<InvestigationsView> {
    return investigationsView(await invoke<InvestigationsView>('investigation_close', { id }));
  },
  async liveSessionStart(devices: string[], minutes: number | null): Promise<InvestigationsView> {
    return investigationsView(await invoke<InvestigationsView>('live_session_start', { devices, minutes }));
  },
  async liveSessionStop(): Promise<InvestigationsView> {
    return investigationsView(await invoke<InvestigationsView>('live_session_stop'));
  },
  /** Every change to an investigation or the live session, whoever made
   *  it: the bridge, the chat, the clock, or this window. */
  discoveryProposals() {
    if (!isDesktop) return Promise.resolve([] as DiscoveryProposal[]);
    return invoke<DiscoveryProposal[]>('discovery_proposals');
  },
  discoveryDecide(id: string, approve: boolean, runId: string | null, problem: string | null, note: string | null) {
    return invoke<void>('discovery_decide', { id, approve, runId, problem, note });
  },
  /** The diagram changes the assistant's tools are waiting on. */
  diagramRequests() {
    if (!isDesktop) return Promise.resolve([] as DiagramRequest[]);
    return invoke<DiagramRequest[]>('diagram_requests');
  },
  /** What came of one: done, or why not, in words for the assistant. */
  diagramDone(id: string, ok: boolean, text: string) {
    return invoke<void>('diagram_done', { id, ok, text });
  },
  async onDiagramRequests(handler: (list: DiagramRequest[]) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://diagram-requests', (e) => handler(e.payload as DiagramRequest[]));
  },
  merakiLiveProposals() {
    if (!isDesktop) return Promise.resolve([] as MerakiLiveProposal[]);
    return invoke<MerakiLiveProposal[]>('meraki_live_proposals');
  },
  merakiLiveDecide(id: string, approve: boolean, note: string | null) {
    return invoke<void>('meraki_live_decide', { id, approve, note });
  },
  async onMerakiLiveProposals(handler: (list: MerakiLiveProposal[]) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://meraki-live-proposals', (e) => handler(e.payload as MerakiLiveProposal[]));
  },
  async onDiscoveryProposals(handler: (list: DiscoveryProposal[]) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://discovery-proposals', (e) => handler(e.payload as DiscoveryProposal[]));
  },
  async onInvestigationsChanged(handler: (c: InvestigationsChanged) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://investigations-changed', (e) => handler(e.payload as InvestigationsChanged));
  },

  // Diagnose network.
  /** Diagnoses the chosen Meraki networks with a saved Meraki key; progress arrives as Diagnose's events. */
  diagnoseMerakiStart(credentialId: string, networkIds: string[], depth: 'quick' | 'full', symptom: string | null) {
    return invoke<string>('diagnose_meraki_start', { credentialId, networkIds, depth, symptom });
  },
  diagnoseStart(a: DiagnoseArgs) {
    return invoke<string>('diagnose_start', {
      scope: a.scope,
      site: a.site ?? null,
      targets: a.targets ?? null,
      src: a.src ?? null,
      dst: a.dst ?? null,
      port: a.port ?? null,
      depth: a.depth ?? 'auto',
      symptom: a.symptom ?? null,
      budget: a.budget ?? null,
      specialists: a.specialists?.length ? a.specialists : null,
      client: a.client?.trim() ? a.client.trim() : null,
      advisoryApproval: a.advisoryApproval ?? null,
    });
  },
  /** The open project's FMC and ISE connections: a project reaches its own only. */
  async managerConnections(): Promise<ManagerConnection[]> {
    return isDesktop ? invoke<ManagerConnection[]>('manager_connections', { projectId: forProject() }) : [];
  },
  /** Connections saved before they belonged to a project, offered to the
   *  open project to copy in or delete. */
  async managerConnectionsBefore(): Promise<ManagerConnection[]> {
    return isDesktop ? invoke<ManagerConnection[]>('manager_connections_before', { projectId: forProject() }) : [];
  },
  /** Copies one saved before into the open project, its sealed secret and
   *  kept certificate with it; the id of the copy. */
  managerConnectionAdopt(id: string) {
    return invoke<string>('manager_connection_adopt', { projectId: forProject(), id });
  },
  managerConnectionDeleteBefore(id: string) {
    return invoke<void>('manager_connection_delete_before', { projectId: forProject(), id });
  },
  managerConnectionSave(c: { id?: string; kind: ManagerConnection['kind']; label: string; host: string; username: string; secret?: string }) {
    return invoke<string>('manager_connection_save', {
      projectId: forProject(),
      id: c.id ?? null,
      kind: c.kind,
      label: c.label,
      host: c.host,
      username: c.username,
      secret: c.secret ? c.secret : null,
    });
  },
  managerConnectionDelete(id: string) {
    return invoke<void>('manager_connection_delete', { projectId: forProject(), id });
  },
  managerConnectionForgetPin(id: string) {
    return invoke<void>('manager_connection_forget_pin', { projectId: forProject(), id });
  },
  /** Tests a saved connection once. `trust` is the fingerprint the person
   *  accepted after it was shown; without it a new or changed certificate
   *  stops the test before the login is sent. */
  managerConnectionTest(id: string, trust?: string) {
    return invoke<ManagerConnectionTest>('manager_connection_test', { projectId: forProject(), id, trust: trust ?? null });
  },
  diagnosePatternSave(runId: string, seq: number) {
    return invoke<DiagnosePattern[]>('diagnose_pattern_save', { runId, seq });
  },
  async diagnosePatterns(): Promise<DiagnosePattern[]> {
    if (!isDesktop) return [];
    return invoke<DiagnosePattern[]>('diagnose_patterns');
  },
  diagnosePatternDelete(id: number) {
    return invoke<DiagnosePattern[]>('diagnose_pattern_delete', { id });
  },
  async diagnosePreview(depth: 'auto' | 'quick' | 'full', specialists: string[] | null = null): Promise<DiagnosePreview[]> {
    if (!isDesktop) return [];
    return invoke<DiagnosePreview[]>('diagnose_preview', { depth, specialists: specialists?.length ? specialists : null });
  },
  async diagnoseSpecialists(): Promise<DiagnoseSpecialist[]> {
    if (!isDesktop) return [];
    const got = await invoke<DiagnoseSpecialist[]>('diagnose_specialists');
    return Array.isArray(got) ? got : [];
  },
  diagnoseCancel(runId: string) {
    return invoke<boolean>('diagnose_cancel', { runId });
  },
  async diagnoseList(limit = 50): Promise<DiagnoseSummary[]> {
    if (!isDesktop) return [];
    return invoke<DiagnoseSummary[]>('diagnose_list', { limit });
  },
  diagnoseGet(runId: string) {
    return invoke<DiagnoseReport>('diagnose_get', { runId });
  },
  diagnoseExportMd(runId: string) {
    return invoke<string>('diagnose_export_md', { runId });
  },
  /** The report as a PDF; `mapSvg`, where given, is drawn as its map page. */
  async diagnoseExportPdf(runId: string, mapSvg: string | null = null): Promise<Uint8Array> {
    return new Uint8Array(await invoke<number[]>('diagnose_export_pdf', { runId, mapSvg }));
  },
  diagnosePropose(runId: string, seq: number) {
    return invoke<void>('diagnose_propose', { runId, seq });
  },
  diagnoseClear() {
    return invoke<number>('diagnose_clear');
  },
  async onDiagnose(handler: (p: DiagnoseProgress) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://diagnose', (e) => handler(e.payload as DiagnoseProgress));
  },

  // The in-app chat and its providers.
  async aiSettings(): Promise<AiSettingsDto | null> {
    if (!isDesktop) return null;
    return readAiSettings(await invoke<unknown>('ai_settings'));
  },
  async aiSettingSet(key: string, value: string | null): Promise<AiSettingsDto | null> {
    const out = readAiSettings(await invoke<unknown>('ai_setting_set', { key, value }));
    if (key === 'aiLocalOnly') privacyChanged();
    return out;
  },
  advisoriesSettings() {
    return invoke<AdvisorySettings>('advisories_settings');
  },
  advisoriesSettingSet(source: AdvisoryToggle, on: boolean) {
    return invoke<AdvisorySettings>('advisories_setting_set', { source, on });
  },
  /** Rust reads the value from the clipboard into the keychain and empties
   *  the clipboard; it never passes through here. */
  advisoriesKeyImport(which: AdvisoryKey) {
    return invoke<AdvisorySettings>('advisories_key_import', { which });
  },
  advisoriesKeyForget(which: AdvisoryKey) {
    return invoke<AdvisorySettings>('advisories_key_forget', { which });
  },
  /** What a check would send, before anything is. */
  advisoriesPlan(devices: AdvisoryDevice[]) {
    return invoke<AdvisoryPlanOut>('advisories_plan', { devices: devices.map(advisoryDevice) });
  },
  advisoriesDecline(approval: string) {
    return invoke<void>('advisories_decline', { approval });
  },
  /** The built-in list alone with no approval; the online sources too with one. */
  advisoriesCheck(devices: AdvisoryDevice[], approval: string | null) {
    return invoke<{ results: AdvisoryDeviceResult[]; online: boolean }>('advisories_check', { devices: devices.map(advisoryDevice), approval });
  },
  /** Rust reads the key from the clipboard, keeps it in the keychain and
   *  empties the clipboard; the key never passes through here. */
  aiKeyImport(provider: AiProviderId) {
    return invoke<AiSettingsDto>('ai_key_import', { provider });
  },
  aiKeyForget(provider: AiProviderId) {
    return invoke<AiSettingsDto>('ai_key_forget', { provider });
  },
  aiModels(provider: AiProviderId) {
    return invoke<AiModel[]>('ai_models', { provider });
  },
  aiTestConnection(provider: AiProviderId) {
    return invoke<string>('ai_test_connection', { provider });
  },
  /** With `read`, and only then, the local AI server is asked what its model
   *  is loaded with (a model list, nothing of a question). */
  aiContextCheck(provider: AiProviderId, read: boolean) {
    return invoke<AiContextCheck>('ai_context_check', { provider, read });
  },
  /** Has LM Studio load the chosen model with the context length set. */
  aiContextLoad() {
    return invoke<AiContextCheck>('ai_context_load');
  },
  async aiChatHistory(limit = 500): Promise<AiChatHistory> {
    if (!isDesktop) return { rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false, notes: [], streaming: '', waiting: null };
    return invoke<AiChatHistory>('ai_chat_history', { limit });
  },
  aiChatClear(allProjects: boolean) {
    return invoke<number>('ai_chat_clear', { allProjects });
  },
  /** The conversation as Markdown, or one answer when given its text;
   *  Rust masks secrets in it as in every export. */
  aiChatExport(answer: string | null) {
    return invoke<string>('ai_chat_export', { answer });
  },
  /** `attachment` names lines of an open terminal session by their
   *  numbers; Rust reads them from the session, never from the page. */
  aiChatSend(text: string, context: string | null, attachment: TerminalAttachment | null = null) {
    return invoke<void>('ai_chat_send', { text, context, attachment: attachment ? attachmentPayload(attachment) : null });
  },
  aiChatStop() {
    return invoke<boolean>('ai_chat_stop');
  },
  /** Goes on with the conversation from where its last turn stopped, after
   *  an error or a Stop. Nothing is added as a question. */
  aiChatResume() {
    return invoke<void>('ai_chat_resume');
  },
  /** The documents folders and what is in them. Read by Rust, on this
   *  computer; nothing is sent anywhere. */
  async libraryStatus(): Promise<LibraryStatusDto | null> {
    if (!isDesktop) return null;
    return readLibraryStatus(await invoke<unknown>('library_status'));
  },
  async libraryFolderSet(scope: 'library' | 'project', path: string | null): Promise<LibraryStatusDto | null> {
    return readLibraryStatus(await invoke<unknown>('library_folder_set', { scope, path }));
  },
  /** Asks Rust to open the system's file dialog and attach the document
   *  chosen to the open project: the path never passes through here. Null
   *  when the dialog was closed without one. Nothing is sent anywhere. */
  async libraryAttach(): Promise<LibraryStatusDto | null> {
    if (!isDesktop) throw new BackendUnavailable('Attaching a document');
    return readLibraryStatus(await invoke<unknown>('library_attach'));
  },
  /** Takes an attached document, by its listed name, out of the open
   *  project's documents; the file itself is left where it is. */
  async libraryDetach(name: string): Promise<LibraryStatusDto | null> {
    return readLibraryStatus(await invoke<unknown>('library_detach', { name }));
  },
  /** Marks a runbook step, or with no step and `pending` starts the Part over. */
  async runbookStepSet(document: string, part: string, step: string | null, status: 'done' | 'skipped' | 'failed' | 'pending'): Promise<LibraryStatusDto | null> {
    return readLibraryStatus(await invoke<unknown>('runbook_step_set', { document, part, step, status }));
  },
  aiLastRequest(provider: AiProviderId) {
    return invoke<string>('ai_last_request', { provider });
  },
  async onAiChat(handler: (e: AiChatEvent) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://ai-chat', (e) => handler(e.payload as AiChatEvent));
  },
  async appLogInfo(): Promise<AppLogInfo | null> {
    if (!isDesktop) return null;
    return invoke<AppLogInfo>('app_log_info');
  },
  /** An error in the page, written to the app's log as one scrubbed line.
   *  Never rejects: a report that cannot be written is let go. */
  async logClientError(error: { where: string; kind: string; message: string; stack: string }): Promise<void> {
    if (!isDesktop) return;
    try {
      await invoke<void>('log_client_error', { error: clientError(error) });
    } catch {
      // Refused past the limit, or the backend is gone: nothing to do.
    }
  },
  /** What the page before had noted about itself when its process ended,
   *  written to the app's log as one line of numbers. Never rejects. */
  async logPageNote(note: PageNote): Promise<void> {
    if (!isDesktop) return;
    try {
      await invoke<void>('log_page_note', { note: pageNote(note) });
    } catch {
      // Refused past the limit, or the backend is gone: nothing to do.
    }
  },
  appLogVerbose(on: boolean) {
    return invoke<AppLogInfo>('app_log_verbose', { on });
  },
  /** Prepares the diagnostic bundle, redacted, and lists what it holds.
   *  Nothing is written and nothing leaves the computer. */
  async diagnosticBundlePreview(): Promise<DiagnosticBundlePreview> {
    if (!isDesktop) throw new BackendUnavailable('A diagnostic bundle');
    return invoke<DiagnosticBundlePreview>('diagnostic_bundle_preview');
  },
  /** Writes the bundle the preview `id` showed where the save dialog behind `token` pointed. */
  diagnosticBundleSave(token: string, id: string) {
    return invoke<{ path: string; files: number; bytes: number }>('diagnostic_bundle_save', { token, id });
  },
  /** The crash report this start offers, or null. */
  async crashReportPending(): Promise<PendingCrash | null> {
    if (!isDesktop) return null;
    const p = await invoke<PendingCrash | null>('crash_report_pending');
    // Only a report with a name is one to offer.
    return p && typeof p === 'object' && typeof p.name === 'string' && p.name ? p : null;
  },
  /** A crash report made safe and, with `mask`, with addresses and `names` masked. */
  crashReportPreview(name: string, mask: boolean, names: string[]) {
    return invoke<TextReport>('crash_report_preview', { name, mask, names });
  },
  crashReportDelete(name: string) {
    return invoke<void>('crash_report_delete', { name });
  },
  /** This report and every one before it are not offered at a start again. */
  crashReportDismiss(name: string) {
    return invoke<void>('crash_report_dismiss', { name });
  },
  /** A problem report made safe and, with `mask`, with addresses and `names` masked. */
  async problemReportPreview(mask: boolean, names: string[]): Promise<TextReport> {
    if (!isDesktop) throw new BackendUnavailable('A problem report');
    return invoke<TextReport>('problem_report_preview', { mask, names });
  },
  /** Writes the report the preview `id` showed where the save dialog behind `token` pointed. */
  textReportSave(token: string, id: string) {
    return invoke<{ path: string; files: number; bytes: number }>('text_report_save', { token, id });
  },
  async openLogFolder(): Promise<void> {
    if (!isDesktop) throw new BackendUnavailable('Opening the log folder');
    return invoke<void>('open_log_folder');
  },

  async onMcpActivity(handler: (e: McpCall) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://mcp-activity', (e) => handler(e.payload as McpCall));
  },

  async onUpdateProgress(handler: (e: UpdateProgress) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://update', (e) => handler(e.payload as UpdateProgress));
  },

  /** Validate a subnet and say how big it is, without starting anything. */
  describeSubnet(subnet: string) {
    return invoke<SubnetInfo>('describe_subnet', { subnet });
  },

  /** This machine's own subnets and default gateway, read from the system.
   *  Nothing is sent; empty where the system would not say. */
  async localNetworks(): Promise<LocalNetworks> {
    if (!isDesktop) return { interfaces: [], gateway: null };
    const r = await invoke<Partial<LocalNetworks> | null>('local_networks');
    return {
      interfaces: Array.isArray(r?.interfaces) ? r.interfaces : [],
      gateway: typeof r?.gateway === 'string' ? r.gateway : null,
    };
  },

  /** Begin a ping sweep. Resolves with the number of addresses to be tried;
   *  results arrive on the sweep event. */
  startSweep(subnets: string[], options: SweepOptions) {
    return invoke<number>('start_sweep', { subnets, options: sweepOptions(options) });
  },

  /** Stop the running sweep. Safe to call when none is running. */
  cancelSweep() {
    return invoke<void>('cancel_sweep');
  },

  /** Every job running or stopping right now. */
  async listJobs(): Promise<JobSnapshot[]> {
    if (!isDesktop) return [];
    return invoke('job_list');
  },
  /** Stop one job by its id; says whether there was one. */
  async cancelJob(id: number): Promise<boolean> {
    if (!isDesktop) return false;
    return invoke('job_cancel', { id });
  },
  /** One event for every change to any job. */
  async onJob(handler: (j: JobSnapshot) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://job', (e) => handler(e.payload as JobSnapshot));
  },

  /** Subscribe to sweep progress and hits. */
  async onSweepEvent(handler: (e: SweepEvent) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://sweep', (e) => handler(e.payload as SweepEvent));
  },

  /** Walk the network from a seed address. Credentials are used for this run
   *  and never stored. */
  /** `fallbackCredentials` are tried in order when the first is rejected. */
  startCrawl(
    input: CrawlInput,
    credentials: CredentialInput,
    fallbackCredentials?: CredentialInput[],
  ) {
    return invoke<void>('start_crawl', { input: crawlInput(input), credentials: credentialInput(credentials), fallbackCredentials: fallbackCredentials?.map(credentialInput) });
  },
  cancelCrawl() {
    return invoke<void>('cancel_crawl');
  },
  // The catalog-driven collection.
  startCollection(input: CollectionInput, credentials?: CredentialInput, backup?: CredentialInput) {
    // The second login, typed, tried where the first is refused.
    return invoke<string>('start_collection', { input: collectionInput(input), credentials: credentials ? credentialInput(credentials) : undefined, backup: backup ? credentialInput(backup) : undefined });
  },
  cancelCollection() {
    return invoke<void>('cancel_collection');
  },
  listCollectionRuns(projectId: string) {
    return invoke<CollectionRunSummary[]>('list_collection_runs', { projectId });
  },
  collectionRun(id: string) {
    return invoke<CollectionRunDetail>('collection_run', { id });
  },
  collectionTopology(runId: string, options: TopologyViewOptions) {
    return invoke<TopologyBuilt>('collection_topology', { runId, options: topologyViewOptions(options) });
  },
  /** A device's CDP and LLDP neighbours as the project's newest collection
   *  run holds them, by its address or its name. No device is asked. */
  async deviceNeighbours(projectId: string, address: string, name: string): Promise<DeviceNeighbours> {
    if (!isDesktop) throw new BackendUnavailable('Reading a device\'s neighbours');
    return invoke('device_neighbours', { projectId, address, name });
  },
  /** One device asked now who CDP and LLDP say is on its ports, over SSH
   *  with a saved login by id. One login to the one address; no neighbour
   *  is contacted. */
  async deviceNeighboursLive(input: { projectId: string; address: string; credentialId: string; port?: number }): Promise<DeviceNeighbours> {
    if (!isDesktop) throw new BackendUnavailable('Reading a device\'s neighbours');
    return invoke('device_neighbours_live', { input: neighboursInput(input) });
  },
  /** Two runs of the open project compared, with the command and time behind each side of every fact. */
  runDiff(before: string, after: string) {
    return invoke<SourcedDiff>('run_diff', { before, after });
  },
  /** Marks a run known-good, pinned, or neither; a mark that says nothing is removed. */
  runMarkSet(runId: string, knownGood: boolean, pinned: boolean, note: string) {
    return invoke<RunMark | null>('run_mark_set', { runId, knownGood, pinned, note });
  },
  /** The open project's runs with their marks and what changed in each. */
  runTimeline(projectId: string) {
    return invoke<RunTimeline>('run_timeline', { projectId });
  },
  /** What changed in a run of the open project since the newest earlier run marked working (or `since`); refused when none is marked. */
  whatChanged(projectId: string, runId: string, since?: string | null) {
    return invoke<WhatChanged>('what_changed', { projectId, runId, since: since ?? null });
  },
  /** The page's assertions judged over a run of the open project; with `against`, what changed since that earlier run. */
  intentEvaluate(projectId: string, runId: string, assertions: AssertionSet, against?: string | null) {
    return invoke<IntentJudged>('intent_evaluate', { projectId, runId, assertions, against: against ?? null });
  },
  /** The assertions assistants drafted in the open project, not yet added or discarded. */
  intentDrafts(projectId: string) {
    return invoke<IntentDraft[]>('intent_drafts', { projectId });
  },
  /** A draft no longer offered: added to the document, or discarded. */
  intentDraftDiscard(projectId: string, id: string) {
    return invoke<null>('intent_draft_discard', { projectId, id });
  },
  /** A run finished and is to be checked against the one before it. */
  async onIntentsRun(handler: (e: { projectId: string; runId: string; previous: string | null }) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://intents', (e) => handler(e.payload as { projectId: string; runId: string; previous: string | null }));
  },
  /** An assistant offered a draft. */
  async onIntentDraft(handler: (e: { projectId: string; id: string }) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://intent-drafts', (e) => handler(e.payload as { projectId: string; id: string }));
  },
  /** The firewalls of a run of the open project (the newest when none is named) whose policy can be translated. */
  migrateSources(runId?: string | null) {
    return invoke<MigrateSource[]>('migrate_sources', { projectId: forProject(), runId: runId ?? null });
  },
  /** A firewall's policy translated for another vendor under the engineer's map, for review: never sent anywhere. */
  migrateTranslate(runId: string | null, device: string, target: string, map: Record<string, string>) {
    return invoke<Migration>('migrate_translate', { projectId: forProject(), runId, device, target, map });
  },
  /** Devices and links taken down over a run of the open project (the newest when none is named): what loses its way, and the flows of interest re-traced. */
  whatIfFailure(downDevices: string[], downLinks: { device: string; interface: string }[], runId?: string, flows?: WhatIfFlowArg[]) {
    return invoke<WhatIfAnswer>('whatif_failure', { projectId: forProject(), runId: runId ?? null, downDevices, downLinks, flows: flows ?? null });
  },
  /** A proposed change's lines for one device applied to the model of a run of the open project (the newest when none is named); nothing is sent to the device. */
  whatIfChange(device: string, lines: string[], runId?: string, flows?: WhatIfFlowArg[]) {
    return invoke<WhatIfAnswer>('whatif_change', { projectId: forProject(), runId: runId ?? null, device, lines, flows: flows ?? null });
  },
  collectionPath(runId: string, request: PathRequest) {
    return invoke<PathOutcome>('collection_path', { runId, request: pathRequest(request) });
  },
  collectionLive(input: PathLiveInput, credentials?: CredentialInput) {
    return invoke<LiveReport>('collection_live', { input: pathLiveInput(input), credentials: credentials ? credentialInput(credentials) : undefined });
  },
  collectionTable(runId: string, table: string, deviceId?: string) {
    return invoke<Record<string, unknown>[]>('collection_table', { runId, table, deviceId });
  },
  collectionRaw(runId: string, rawRef: string) {
    return invoke<string>('collection_raw', { runId, rawRef });
  },
  /** What an evidence handle names in the open project. */
  citeResolve(projectId: string, handle: string) {
    return invoke<CiteResolved>('cite_resolve', { projectId, handle });
  },
  /** A question asked of one of the open project's collection runs (its newest when none is named). */
  queryRun(projectId: string, query: QueryName, args: Record<string, string | number>, runId?: string) {
    return invoke<QueryAnswer>('query_run', { projectId, runId, query, args });
  },
  /** Where each MAC was seen across the open project's newest kept collection runs, a page at a time. */
  endpointHistory(projectId: string, q: { runs?: number; filter?: EndpointFilter; text?: string; offset?: number; limit?: number }) {
    return invoke<EndpointPage>('endpoint_history', { projectId, ...q });
  },
  /** What is plugged into the switches of the open project's newest collection run, a page at a time. */
  connectedDevices(projectId: string, scope: ConnectedScope, offset = 0, limit = 500) {
    return invoke<ConnectedPage>('connected_devices', { projectId, scope: connectedScope(scope), offset, limit });
  },
  /** The connected-devices workbook (.xlsx bytes); usernames only when asked for. */
  async connectedDevicesWorkbook(projectId: string, scope: ConnectedScope, includeUsernames: boolean) {
    const bytes = await invoke<number[]>('connected_devices_workbook', { projectId, scope: connectedScope(scope), includeUsernames });
    return new Uint8Array(bytes);
  },
  /** Keeps (or, all empty, forgets) the engineer's word about one connected device. */
  connectedDeviceNoteSet(projectId: string, mac: string, note: DeviceNote) {
    return invoke<void>('connected_device_note_set', { projectId, mac, note: deviceNote(note) });
  },
  /** The open project's access ports unused in at least `atLeast` of its newest runs in a row. */
  unusedPorts(projectId: string, q: { runs?: number; atLeast?: number; offset?: number; limit?: number }) {
    return invoke<PortPage>('unused_ports', { projectId, ...q });
  },
  /** The as-built of one of the open project's collection runs. */
  asbuiltData(runId: string) {
    return invoke<AsBuilt>('asbuilt_data', { runId });
  },
  /** A model's summary of that as-built, for the engineer to read before it goes into a report. */
  asbuiltSummary(runId: string) {
    return invoke<AsBuiltSummary>('asbuilt_summary', { runId });
  },
  /**
   * One of the open project's investigations as an incident report, Markdown or PDF, for the engineer or the customer.
   * A model's summary goes in only with `read` true, and only while every sentence still holds to the investigation's facts.
   */
  async incidentReport(investigationId: string, audience: IncidentAudience, format: 'md' | 'pdf', summary: IncidentSummary | null = null, read = false): Promise<Uint8Array> {
    return new Uint8Array(await invoke<number[]>('incident_report', { investigationId, audience, format, summary, read }));
  },
  /** A model's summary of an investigation, for the engineer to read before it goes into a report. */
  incidentSummary(investigationId: string) {
    return invoke<IncidentSummary>('incident_summary', { investigationId });
  },
  importCaptures(projectId: string, folder: string) {
    return invoke<string>('import_captures', { projectId, folder });
  },
  /** A device's traceroute hops as they arrive. */
  async onTracertProgress(handler: (e: TracertProgress) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://tracert', (e) => handler(e.payload as TracertProgress));
  },
  /** The run timeline while its changes are counted. */
  async onRunTimeline(handler: (e: RunTimelineTold) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://run-timeline', (e) => handler(e.payload as RunTimelineTold));
  },
  async onCollectionEvent(handler: (e: CollectionEvent) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://collection', (e) => handler(e.payload as CollectionEvent));
  },
  async onCrawlEvent(handler: (e: CrawlEvent) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://crawl', (e) => handler(e.payload as CrawlEvent));
  },
  async onCrawlResult(handler: (r: CrawlResult) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://crawl-result', (e) => handler(e.payload as CrawlResult));
  },

  // ---------------------------------------------------- SSH sessions

  /** Opens a shell on a device and returns the session's id. A saved
   *  login is named by its vault id and its password never crosses this
   *  boundary. A login typed in the Connect form crosses once, in `login`,
   *  for this session: it is offered to the device alone and kept nowhere.
   *  One or the other, never both. */
  sshOpen(
    address: string,
    credentialId: string | undefined,
    size: { cols: number; rows: number },
    port?: number,
    keepaliveSeconds?: number,
    /** A neighbour's address to go through, for a device this machine
     *  cannot reach itself. */
    via?: string,
    /** On each keepalive, a space and a backspace at a bare prompt, so the
     *  device's own idle timer does not log the session out. */
    keepAwake?: boolean,
    /** The project device the session is opened from, so that what it
     *  says can be quoted as that device's. */
    deviceId?: string,
    /** A user name and password typed for this session, in place of a
     *  saved login. */
    login?: { username: string; password: string },
    /** The neighbour's own SSH port, for a session through it; `port` is
     *  the device's. */
    viaPort?: number,
  ) {
    if (!isDesktop) throw new BackendUnavailable('An SSH session');
    return invoke<string>('ssh_open', {
      address,
      // A typed login goes without the id, and a saved one without a
      // `login` key at all.
      ...(login ? { login: terminalLogin(login) } : { credentialId }),
      port, cols: size.cols, rows: size.rows, keepaliveSeconds, keepAwake,
      // Left out, not null, when the session is direct.
      ...(via ? { via, ...(viaPort ? { viaPort } : {}) } : {}),
      ...(deviceId ? { deviceId } : {}),
    });
  },
  /** Opens a telnet session on a device and returns the session's id. With
   *  a saved login (its vault id, never the password) the session logs in
   *  with it; with a login typed in the Connect form, in `login`, with
   *  that, once, and it is kept nowhere; with neither, the device asks on
   *  the screen. Typed into, logged and closed as an SSH session is. */
  telnetOpen(
    address: string,
    credentialId: string | undefined,
    size: { cols: number; rows: number },
    keepaliveSeconds?: number,
    keepAwake?: boolean,
    deviceId?: string,
    /** Left out for telnet's own, 23. */
    port?: number,
    /** A login typed for this session, in place of a saved one: a user
     *  name and password, or a password alone for a line password. */
    login?: { username: string; password: string },
  ) {
    if (!isDesktop) throw new BackendUnavailable('A telnet session');
    return invoke<string>('telnet_open', {
      address, cols: size.cols, rows: size.rows, keepaliveSeconds, keepAwake,
      ...(login ? { login: terminalLogin(login) } : credentialId ? { credentialId } : {}),
      ...(deviceId ? { deviceId } : {}),
      ...(port ? { port } : {}),
    });
  },
  /** Append this session's transcript beside the device's backups.
   *  Returns the path it is writing to. */
  sshLogStart(id: string, where: {
    folder: string; device: string; address: string; site?: string; pattern?: string; began?: string;
  }) {
    return invoke<string>('ssh_log_start', { id, ...where });
  },
  sshLogStop(id: string) {
    return invoke<void>('ssh_log_stop', { id });
  },
  /** How often this session says it is still there. 0 or undefined
   *  turns it off. */
  sshKeepalive(id: string, seconds: number | undefined, keepAwake?: boolean) {
    return invoke<void>('ssh_keepalive', { id, seconds, keepAwake });
  },
  /** Try a saved credential against one device and say what happened.
   *  Opens a shell and closes it — nothing is typed and no command is run. */
  sshTestCredential(address: string, credentialId: string, port?: number) {
    if (!isDesktop) throw new BackendUnavailable('Testing a login');
    return invoke<CredentialTestResult>('ssh_test_credential', { address, credentialId, port });
  },
  /** Hand the connection to the terminal the machine already has.
   *  The password is deliberately not passed — the client asks for it.
   *  Returns what was actually run, so the window can say so. */
  sshExternal(address: string, username: string, port?: number, command?: string) {
    if (!isDesktop) throw new BackendUnavailable('An external terminal');
    return invoke<string[]>('ssh_external', { address, username, port, command });
  },
  /** The machine's serial ports, the likely console cable first, and the
   *  one that would be opened without asking. Nothing is opened or sent. */
  consolePorts() {
    if (!isDesktop) throw new BackendUnavailable('A console session');
    return invoke<ConsolePorts>('console_ports');
  },
  /** Opens a serial console; the session is typed into, logged and closed
   *  like any other in the terminal. 8N1 with no flow control unless told. */
  consoleOpen(port: string, baud: number, deviceId?: string, keep?: { keepaliveSeconds: number; keepAwake: boolean }) {
    if (!isDesktop) throw new BackendUnavailable('A console session');
    return invoke<string>('console_open', { port, baud, ...(deviceId ? { deviceId } : {}), ...(keep ?? {}) });
  },
  /** A break on a console session — what a boot loader waits for. */
  consoleBreak(id: string) {
    return invoke<void>('console_break', { id });
  },
  /** Keystrokes, base64 as they came off the terminal. */
  sshSend(id: string, bytes: string) {
    return invoke<void>('ssh_send', { id, bytes });
  },
  /** The clipboard's text, read by Rust for the terminal's right-click
   *  paste; empty when the clipboard holds no text. */
  async terminalClipboardText(): Promise<string> {
    if (!isDesktop) throw new BackendUnavailable('Reading the clipboard');
    return invoke<string>('terminal_clipboard_text');
  },
  sshResize(id: string, cols: number, rows: number) {
    return invoke<void>('ssh_resize', { id, cols, rows });
  },
  sshClose(id: string) {
    return invoke<void>('ssh_close', { id });
  },
  /** Ends every session. Closing a project must not leave a shell logged in. */
  sshCloseAll() {
    if (!isDesktop) return Promise.resolve(0);
    return invoke<number>('ssh_close_all');
  },
  /** Lines of a session's output by their numbers, cleaned of secrets and
   *  stamped with the device and when they arrived. Only line numbers go
   *  over: what is quoted is what the device sent, never text from the page. */
  terminalExcerpt(id: string, fromLine?: number, toLine?: number) {
    if (!isDesktop) throw new BackendUnavailable('A terminal excerpt');
    return invoke<TerminalExcerpt>('terminal_excerpt', { id, fromLine, toLine });
  },
  async onSshEvent(handler: (e: SshEvent) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    return listen('corelens://ssh', (e) => handler(e.payload as SshEvent));
  },

  /** Capture configurations into the chosen backup folder. */
  startBackup(
    input: {
      targets: BackupTarget[];
      kinds: ('running' | 'startup')[];
      secondFactor: boolean;
      port: number;
      credentialId?: string;
      /** Run on every selected device. Only commands that read are
       *  allowed; the backend refuses the whole run otherwise. */
      showCommands?: string[];
      paging?: PagingMode;
      /** Capture filename pattern; absent is the default. */
      filePattern?: string;
      /** Ask Cisco devices to send their configuration over SNMP to the
       *  project's SFTP server, with this saved read-write credential. */
      snmpCopy?: { credentialId: string; port?: number };
      /** Also file each device's interface, ARP, MAC and routing tables. */
      tables?: boolean;
      /** How each device is reached; absent is SSH. Telnet only when chosen. */
      transport?: 'ssh' | 'telnet' | 'sshThenTelnet';
    },
    credentials: CredentialInput,
    stamp: string,
  ) {
    return invoke<void>('start_backup', { input: backupInput(input), credentials: credentialInput(credentials), stamp, projectId: forProject() });
  },
  cancelBackup() {
    return invoke<void>('cancel_backup');
  },
  async onBackupEvent(handler: (e: BackupEvent) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    // The backend tags its enum adjacently; flatten before anyone
    // reads it, or every payload field is undefined.
    const { normaliseBackupEvent } = await import('./backupEvent');
    return listen('corelens://backup', (e) => {
      const event = normaliseBackupEvent(e.payload);
      if (event) handler(event);
    });
  },

  /** The credential vault. Every call here takes secrets in and none hands
   *  one back: a saved secret never returns to the page. */
  vaultStatus() {
    return isDesktop
      ? invoke<VaultStatus>('vault_status')
      : Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
  },
  createVault(passphrase: string) {
    return invoke<void>('create_vault', { passphrase });
  },
  unlockVault(passphrase: string) {
    return invoke<void>('unlock_vault', { passphrase });
  },
  lockVault() {
    return invoke<void>('lock_vault');
  },
  /** Keep the open vault's key in the system keychain, or stop. */
  rememberVaultKey() {
    return invoke<void>('remember_vault_key');
  },
  forgetVaultKey() {
    return invoke<void>('forget_vault_key');
  },
  /** Open the vault with a kept key, where this machine keeps one. */
  unlockVaultFromKeychain() {
    return isDesktop ? invoke<'opened' | 'off' | 'stale'>('unlock_vault_from_keychain') : Promise.resolve('off' as const);
  },
  discardVault() {
    return invoke<number>('discard_vault');
  },
  saveCredential(credential: {
    id?: string;
    label: string;
    kind: string;
    username: string;
    secret: string;
    secondSecret?: string;
    detail?: string;
    /** For every project of the open project's workspace; absent keeps whose a changed login was. */
    forWorkspace?: boolean;
  }) {
    return invoke<string>('save_credential', { credential: saveCredential(credential) });
  },
  /** Removes the logins that belong to no project. */
  deleteUnownedCredentials() {
    return invoke<number>('delete_unowned_credentials');
  },
  listCredentials() {
    return isDesktop ? invoke<CredentialSummary[]>('list_credentials') : Promise.resolve([]);
  },

  // ── Meraki. Read-only, and every call carries the
  // id of a vault credential rather than a key: the key never reaches the
  // page, in either direction.
  /** The application's Meraki key: set or not and its label, never the key. */
  merakiAppKey() {
    return invoke<MerakiAppKey>('meraki_app_key');
  },
  /** Seals the key on the clipboard as the application's Meraki key and empties the clipboard. */
  merakiAppKeySave(label: string | null) {
    return invoke<void>('meraki_app_key_save', { label });
  },
  merakiAppKeyForget() {
    return invoke<void>('meraki_app_key_forget');
  },
  merakiOrganizations(credentialId: string) {
    return invoke<MerakiOrganization[]>('meraki_organizations', { credentialId });
  },
  merakiNetworks(credentialId: string, organizationId: string) {
    return invoke<MerakiNetwork[]>('meraki_networks', { credentialId, organizationId });
  },
  merakiProfiles() {
    return isDesktop ? invoke<MerakiProfile[]>('meraki_profiles') : Promise.resolve([]);
  },
  merakiBackup(credentialId: string, organizationId: string, networkIds: string[], stamp: string) {
    return invoke<MerakiBackupWritten>('meraki_backup', { credentialId, organizationId, networkIds, stamp, projectId: forProject() });
  },
  merakiHealthCheck(credentialId: string, organizationId: string, networkId: string, profile: string) {
    return invoke<MerakiReport>('meraki_health_check', { credentialId, organizationId, networkId, profile, projectId: forProject() });
  },
  /** The estate as devices the diagram can take, in the same shape a
   *  crawl returns so the merge path is shared. */
  merakiDiscover(credentialId: string, organizationId: string, networkIds: string[]) {
    return invoke<MerakiDiscovered>('meraki_discover', { credentialId, organizationId, networkIds });
  },
  /** The organisation (and networks) the open project is limited to, or null. */
  merakiScope() {
    return isDesktop ? invoke<MerakiScope | null>('meraki_scope', { projectId: forProject() }) : Promise.resolve(null);
  },
  /** Sets the organisations the open project may reach and, for each,
   *  optionally some of its networks (none: all). Rust reads them from the
   *  Dashboard first; an empty list takes the scope away. */
  merakiScopeSet(organizations: MerakiScopeChoice[]) {
    return invoke<MerakiScope | null>('meraki_scope_set', { projectId: forProject(), organizations });
  },
  /** Organisations devices of the open project were found in, not yet allowed. */
  merakiScopeAsked() {
    return isDesktop ? invoke<MerakiScopeAsked[]>('meraki_scope_asked', { projectId: forProject() }) : Promise.resolve([] as MerakiScopeAsked[]);
  },
  /** The person allows one more organisation for the open project. */
  merakiScopeAllow(organizationId: string) {
    return invoke<MerakiScope>('meraki_scope_allow', { projectId: forProject(), organizationId });
  },
  /** The networks in the open project's scope, as the Dashboard lists them now. */
  merakiScopeNetworks() {
    return invoke<MerakiNetwork[]>('meraki_scope_networks', { projectId: forProject() });
  },
  /** The vault as ciphertext, for moving it to another machine. Opening it
   *  elsewhere still needs the passphrase. */
  /** The sealed credentials a package carries: those the project refers
   *  to, by id, and no other. */
  exportVault(ids: string[]) {
    return invoke<unknown>('export_vault', { ids });
  },
  /** Takes the credentials out of an exported package. Needs the passphrase
   *  of the vault they were exported from, and this vault unlocked.
   *  Returns how many were imported and, for each, the id it was exported
   *  under → the id it has here. With `checkOnly`, only tries the
   *  passphrase and the package: nothing is written and no project is
   *  needed. */
  importVault(vault: unknown, passphrase: string, checkOnly = false) {
    return invoke<{ count: number; ids: Record<string, string> }>('import_vault', checkOnly ? { vault, passphrase, checkOnly } : { vault, passphrase });
  },
  /** Whether this is the vault's passphrase: asked before a file is chosen
   *  for an export, which checks it again. Rejects with why when not. */
  checkVaultPassphrase(passphrase: string) {
    return invoke<void>('check_vault_passphrase', { passphrase });
  },
  /** Writes the logins kept for every project of the open project's
   *  workspace, sealed under `passphrase`, which is not the vault's, where
   *  the save dialog behind `token` (from `pickExportTarget`) pointed.
   *  `vaultPassphrase` is this vault's, asked again even while the vault
   *  is open; a wrong one exports nothing and leaves the token unspent.
   *  No project's own login and nothing of another workspace goes, and the
   *  sealed text stays in Rust. Returns how many logins went. */
  exportWorkspaceVault(vaultPassphrase: string, passphrase: string, token: string) {
    return invoke<number>('export_workspace_vault', { vaultPassphrase, passphrase, token });
  },
  /** Brings a file `exportWorkspaceVault` wrote into the open project's
   *  workspace, with the passphrase it was exported under. A wrong
   *  passphrase or a changed file imports nothing; `already` counts the
   *  logins that were there and `differ` names the ones there with another
   *  secret, neither of which is added. `beside` names those added under
   *  the file's id although the same login was there under another. */
  importWorkspaceVault(contents: string, passphrase: string) {
    return invoke<{ count: number; ids: Record<string, string>; already?: number; differ?: string[]; beside?: string[] }>('import_workspace_vault', { contents, passphrase });
  },
  /** Native open dialog for a file of a workspace's logins. Null if
   *  cancelled. */
  async pickWorkspaceLoginsFile(): Promise<string | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a file');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: false,
      title: 'Import a workspace\'s logins',
      filters: [{ name: 'Workspace logins', extensions: ['json'] }],
    });
    return typeof picked === 'string' ? picked : null;
  },
  deleteCredential(id: string) {
    return invoke<void>('delete_credential', { id });
  },
  /** Where saved credentials were offered, newest first. Local only.
   *  With `workspace`, the open project's workspace's log: every use of
   *  its logins, from any of its projects or from none. */
  listCredentialUse(credentialId?: string, limit = 500, workspace = false) {
    if (!isDesktop) return Promise.resolve([] as CredentialUse[]);
    return invoke<CredentialUse[]>('list_credential_use', { credentialId: credentialId ?? null, limit, workspace });
  },
  clearCredentialUse(workspace = false) {
    return invoke<number>('clear_credential_use', { workspace });
  },
  /** The open project's use log, or its workspace's, as CSV or JSON. It
   *  holds no secret. */
  exportCredentialUse(format: 'csv' | 'json', workspace = false) {
    return invoke<string>('export_credential_use', { format, workspace });
  },

  /** Native open dialog for a project package. Returns null if cancelled. */
  async pickProjectFile(): Promise<string | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a file');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: false,
      title: 'Import a Corelens project',
      filters: [{ name: 'Corelens project', extensions: ['corelens', 'coreview', 'livetopo', 'json'] }],
    });
    return typeof picked === 'string' ? picked : null;
  },

  /** Native open dialog for one or more project packages. Empty if cancelled. */
  async pickProjectFiles(): Promise<string[]> {
    if (!isDesktop) throw new BackendUnavailable('Choosing files');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: true,
      title: 'Import Corelens projects',
      filters: [{ name: 'Corelens project', extensions: ['corelens', 'coreview', 'livetopo', 'json'] }],
    });
    if (Array.isArray(picked)) return picked.filter((p): p is string => typeof p === 'string');
    return typeof picked === 'string' ? [picked] : [];
  },

  /** A device or link list — CSV or Excel — or a NetBox
   *  export. */
  async pickImportFile(): Promise<string | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a file');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: false,
      title: 'Import devices or links',
      filters: [
        { name: 'Spreadsheet or NetBox export', extensions: ['csv', 'txt', 'xlsx', 'xlsm', 'json', 'yaml', 'yml'] },
        { name: 'CSV', extensions: ['csv', 'txt'] },
        { name: 'Excel workbook', extensions: ['xlsx', 'xlsm'] },
        { name: 'NetBox export', extensions: ['json', 'yaml', 'yml'] },
      ],
    });
    return typeof picked === 'string' ? picked : null;
  },

  /** Every sheet of a workbook, as rows of text. */
  readSpreadsheet(path: string) {
    return invoke<{ name: string; rows: string[][] }[]>('read_spreadsheet', { path });
  },

  /** Reads a file the user chose in the open dialog. */
  readImport(path: string) {
    return invoke<string>('read_import', { path });
  },

  /** Native open dialog for a Visio drawing. Null if cancelled. */
  async pickVisioFile(): Promise<string | null> {
    if (!isDesktop) throw new BackendUnavailable('Choosing a file');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: false,
      title: 'Import a Visio or draw.io drawing',
      filters: [
        { name: 'Visio or draw.io drawing', extensions: ['vsdx', 'VSDX', 'drawio', 'xml'] },
        { name: 'Visio drawing', extensions: ['vsdx', 'VSDX'] },
        { name: 'draw.io drawing', extensions: ['drawio', 'xml'] },
      ],
    });
    return typeof picked === 'string' ? picked : null;
  },

  /** Reads a Visio drawing as devices and links. */
  importVisio(path: string) {
    return invoke<VisioImport>('import_visio', { path });
  },

  /** Devices with backups on disk. */
  listBackupDevices() {
    return isDesktop ? invoke<BackupDevice[]>('list_backup_devices', { projectId: forProject() }) : Promise.resolve([]);
  },
  /** Every capture of one device, newest first, with what changed. */
  deviceCaptureHistory(device: string) {
    return invoke<CaptureHistoryRow[]>('device_capture_history', { device, projectId: forProject() });
  },
  readCapture(device: string, filename: string) {
    return invoke<string>('read_capture', { device, filename, projectId: forProject() });
  },
  /** One capture compared with what its device answers now: the device is
   *  logged in to as a backup logs in and asked the command the capture
   *  was taken with. Nothing is written; the answer is held in memory. */
  compareCaptureLive(input: CompareLiveInput, credentials: CredentialInput, stamp: string) {
    return invoke<LiveComparison>('compare_capture_live', {
      input: compareLiveInput(input), credentials: credentialInput(credentials), stamp, projectId: forProject(),
    });
  },
  /** Writes the answer a comparison holds as an ordinary capture. */
  keepLiveCapture(id: string) {
    return invoke<KeptCapture>('keep_live_capture', { id, projectId: forProject() });
  },
  /** Lets go of the answer a comparison holds; nothing was written. */
  discardLiveCapture(id: string) {
    return invoke<void>('discard_live_capture', { id });
  },
  /** Every device's newest running or startup configuration searched for
   *  a line. Reads the backup folder only. */
  searchBackups(pattern: string, regex: boolean, ignoreCase: boolean, kind: 'running' | 'startup') {
    return invoke<ConfigSearchResult>('search_backups', { pattern, regex, ignoreCase, kind, projectId: forProject() });
  },
  /** The project's golden configurations. */
  listBaselines() {
    return isDesktop ? invoke<Baseline[]>('list_baselines', { projectId: forProject() }) : Promise.resolve([] as Baseline[]);
  },
  /** Keeps a golden configuration, scrubbed of secrets, and gives it back as kept. */
  saveBaseline(b: BaselineDraft) {
    return invoke<Baseline>('save_baseline', { baseline: baselineInput(b), projectId: forProject() });
  },
  deleteBaseline(id: string) {
    return invoke<void>('delete_baseline', { id, projectId: forProject() });
  },
  /** A backup, scrubbed of secrets, to start a golden configuration from. */
  baselineFromCapture(device: string, filename: string) {
    return invoke<string>('baseline_from_capture', { device, filename, projectId: forProject() });
  },
  /** Every device's newest configuration against its group's golden
   *  configurations. `devices` is keyed by drawn name and by address. */
  judgeBaselines(devices: Record<string, DeviceKeys>) {
    const sent = Object.fromEntries(Object.entries(devices).map(([k, v]) => [k, deviceKeys(v)]));
    return isDesktop ? invoke<BaselineVerdict[]>('judge_baselines', { devices: sent, projectId: forProject() }) : Promise.resolve([] as BaselineVerdict[]);
  },
  diffCaptures(device: string, before: string, after: string) {
    return invoke<ConfigDiff>('diff_captures', { device, before, after, projectId: forProject() });
  },
  /** Every run in the backup folder, newest first. */
  listBackupRuns() {
    return isDesktop ? invoke<BackupRunSummary[]>('list_backup_runs', { projectId: forProject() }) : Promise.resolve([]);
  },
  /** Two runs compared per device, and per command for show commands.
   *  `masked`: every line through the scrub every export goes through, for
   *  a document of the comparison; what differs is decided all the same. */
  compareBackupRuns(before: string, after: string, masked = false) {
    return invoke<ComparedDevice[]>('compare_backup_runs', { before, after, projectId: forProject(), masked });
  },
  /** Checks against one run's show-command captures. Reads files only.
   *  `masked`: the lines quoted from the captures scrubbed, for a report. */
  runBackupChecks(stamp: string, checks: BackupCheck[], roles: Record<string, string> = {}, masked = false) {
    return invoke<CheckResult[]>('run_backup_checks', { stamp, checks: checks.map(backupCheck), projectId: forProject(), roles, masked });
  },
  /** A gateway's ARP table over SNMP, with a saved credential. The
   *  optional step after a sweep; the sweep itself stays credential-free. */
  readGatewayArp(gateway: string, credentialId: string) {
    return invoke<GatewayArpEntry[]>('read_gateway_arp', { gateway, credentialId });
  },
  /** Asks the given hosts over SNMP what they are, with a saved
   *  credential. The other optional step after a sweep. */
  identifySweepHosts(hosts: string[], credentialId: string) {
    return invoke<SweepSnmpResult>('identify_sweep_hosts', { hosts, credentialId });
  },

  /** Remembered SSH host keys, and the ways to forget them. */
  listHostKeys() {
    return isDesktop ? invoke<HostKeyRow[]>('list_host_keys') : Promise.resolve([]);
  },
  clearHostKeys() {
    return invoke<number>('clear_host_keys');
  },
  forgetHostKey(host: string, port: number) {
    return invoke<boolean>('forget_host_key', { host, port });
  },

  /** Subscribe to engine samples and transitions. */
  async onEngineEvent(handler: (payload: unknown) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    const { listen } = await import('@tauri-apps/api/event');
    const un = await listen('corelens://engine', (e) => handler(camel(e.payload)));
    return un;
  },
};

/** One serial port of this machine. */
export interface ConsolePort {
  /** What it is opened by: `COM3`, `/dev/ttyUSB0`. */
  name: string;
  kind: 'usb' | 'bluetooth' | 'builtIn' | 'unknown';
  /** What the adapter says it is. */
  description: string;
  /** A USB serial adapter, so in all likelihood the console cable. */
  likelyConsole: boolean;
}
export interface ConsolePorts {
  ports: ConsolePort[];
  /** The port to open without asking: the only likely one, or none. */
  chosen: string | null;
}

/** What one device said about who is on its ports. */
export interface DeviceLinks {
  hostname: string;
  family: string;
  serials: string[];
  neighbors: Neighbor[];
  /** What each of its ports is made of, as the device words it. */
  ports: { port: string; media: string; speed: string }[];
  /** Its MAC address table: which port learned which address. */
  macs?: { mac: string; port: string; vlan?: string | null }[];
  /** Its own interfaces' MAC addresses. */
  own?: { port: string; mac: string }[];
  commands: string[];
  unverified: boolean;
}

/** The pair or cluster a box is one of: an HA cluster, or a vPC, MLAG or VSX pair; the other boxes by name. */
export type HaPair = { kind: 'ha_cluster' | 'mlag'; name?: string | null; peers: string[] };
