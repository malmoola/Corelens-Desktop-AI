import { moveSession, nudgeSession } from '../lib/sshOrder';
import { planLinkText, planPasteStyle, planResize, planText, sampleStyle, type ResizeOp, type StyleSample, type TextPatch } from '../lib/bulkEdit';
import { BASE_MINOR } from '../lib/gridScale';
import { consoleSpeed, DEFAULT_CONSOLE_SPEED } from '../lib/consolePort';
import { useEffect, useState } from 'react';
import { usePolicy } from './policy';
import { projectLeft } from '../lib/projectLeft';
import { EMPTY_TREE, type FolderTree } from '../lib/projectFolders';
import { mapProjectName } from '../lib/startScreen';
import { EMPTY_WORKSPACES, privacyChanged, type WorkspaceTree } from '../lib/workspaces';
import { create, type StateCreator } from 'zustand';
import type { Edge, Node } from '@xyflow/react';
import { applyEdgeChanges, applyNodeChanges, type EdgeChange, type NodeChange } from '@xyflow/react';

import { applyChange as applyInvestigationChangeTo } from '../lib/investigations';
import { ipc, isDesktop, type ProbeResultDto, type IconLibEntry, type StoredSettings, type JobSnapshot, type CrawledDevice, type Neighbor, type LeftOut, type ProjectPackage, type SharedEntry, type ImportTarget, type Change as ConfigChange, type DiagnoseArgs, type DiagnoseReport, type InvestigationsChanged, type InvestigationsView, NO_INVESTIGATIONS, setCurrentProject } from '../lib/ipc';
import type { DiscoverDevices } from '../lib/discoverDevices';
import { projectFolderFiles } from '../lib/projectFolder';
import { asideName, copyToOpen, folderName, heldBy, overwroteNotice, refusedBy } from '../lib/sharedProjects';
import { describeRejection, reportBoundaryError } from '../lib/unhandled';
import { applyJob, leavesRun } from '../lib/jobs';
import { libraryReport } from '../lib/iconLibraryReport';
import { forgetSummary, rememberSummary, summarise } from '../lib/projectSummary';
import { staleCredentials, withCredentialIds, withoutStaleCredentials } from '../lib/credentialScope';
import { uid } from '../lib/id';
import { newProbe } from '../lib/probes';
import { migrateDocument } from '../lib/migrate';
import { withImportedPages } from '../lib/importPages';
import type { TimeFormat } from '../lib/timeFormat';
import { linkStyleDefaults, type LinkStyleDefaults } from '../lib/linkDefaults';
import { groupBySubnet as bucketBySubnet } from '../lib/subnetGroups';
import {
  DEFAULT_VRF, entriesOf, ipamModelOf, normaliseCidr, parseCidr as parseCidrOf, rangeProblem, subnetProblem,
  toAddress as addressOf, toValue,
  type IpamContainer, type IpamEntry, type IpamRange, type IpamState, type IpamVrf,
} from '../lib/ipam';
import { diffOf, noteChange } from '../lib/ipamAudit';
import {
  agreedBy, auditView, carriedBy, customFieldProblem, nameProblem, withoutField, withoutReference,
  type CustomFieldDraft,
} from '../lib/ipamMeta';
import { tidyLayout as evenOutSpacing } from '../lib/tidyLayout';
import { t } from '../i18n';
import { readDockPlacements } from '../lib/dockPlacement';
import { hierarchicalLayout } from '../lib/hierarchyLayout';
import { routeLinks as chooseLinkSides } from '../lib/routeLinks';
import { isZone, laidOut, refitZones, standingFree, zoneDeltas } from '../lib/zones';
import { isCollapsed } from '../lib/collapse';
import { alignTo, distribute } from '../lib/alignment';
import { copySelection, pasteClipping, type Clipping } from '../lib/clipboard';
import { layersOf, standardLayers, withNewLayer, withoutLayer, withStandardLayers, type Layer } from '../lib/layers';
import { svgForDevice } from '../lib/customShapes';
import { deleteHistory, loadHistory, saveHistory } from '../lib/historyStore';
import { keptJson, parseKept } from '../lib/longStrings';
import { RECOVERY_TIMES, whenQuiet, windowHands } from '../lib/quietSave';
import { arrangementMark, forceLayout, orthogonalLayout, radialLayout } from '../lib/autoLayout';
import { distinctLinks } from '../lib/sameLinks';
import { ELK_LIMIT, ELK_TIMEOUT_MS, elkArrangement, type ElkLayoutInput } from '../lib/elkLayout';
import { ElkStopped, runElk } from '../lib/elkRunner';
import type { CredentialRule } from '../lib/credentialBindings';
import { readProfile, withProfile, type CrawlProfile } from '../lib/crawlProfiles';
import type { IntentRule } from '../lib/intentChecks';
import type { AssertionSet } from '../lib/assertions';
import type { LifecycleRow } from '../lib/lifecycle';
import type { DrawerContent } from '../components/Drawer';
import { pagesFor, reportLegs, type HopAt } from '../lib/diagnosisOverlay';
import { crawlChangesOn } from '../lib/crawlApply';
import { type Change } from '../lib/reconcile';
import { probeFromTemplate, targetOf, withTemplate, type ProbeTemplate } from '../lib/probeTemplates';
import type { Sample } from '../lib/sparkline';
import type { CanvasFilter } from '../lib/canvasFilter';
import type { InkStroke } from '../lib/ink';
import type { CommentThread } from '../lib/comments';
import { MAX_RACK_UNITS, furnitureRackables, placementProblem, rackableOf, racksFromDevices, spanOf, type Airflow, type Rack, type RackFace, type RackFurniture, type Rackable } from '../lib/rack';
import { furnitureProblem, newFurniture, type FurnitureKind } from '../lib/rackFurniture';
import { closeGapsPlan, pastePlan, shiftPlan, type RackLayout } from '../lib/rackLayout';
import { stackPreset, stackProblem, type Stack } from '../lib/stacking';
import { deviceFieldsFrom, planTemplateFill, type DeviceTemplate } from '../lib/deviceTemplates';
import { deviceColor as computeDeviceColor } from '../theme';
import { activePage, allEdges, allNodes, duplicatePage as duplicatePageIn, newPage, renamePage as renamePageIn, reorderPages as reorderPagesIn, setActivePage as setActivePageIn, withNewPage, withoutPage, withPage, nodeById, edgeById } from '../lib/pages';
import { pageForContent } from '../lib/pageRect';
import { answered, missesAfter, wasCarriedOut } from '../lib/probeOutcome';
import { maintenanceKey, probesForEngine } from '../lib/enginePlan';
import { guideSteps, type GuideKind } from '../lib/guide';
import { hangsOffLinks } from '../lib/hangsOff';
import type { ColourBy } from '../lib/tinting';
import type { PortLabelMode } from '../lib/portLabels';
import type { TerminalAttachment } from '../lib/copilot';
import {
  linkStatus as computeLinkStatus,
  nodeStatus as computeNodeStatus,
} from '../health/evaluate';
import { setExportGuard } from '../lib/exports';
import { iconArtwork, parseIconClasses } from '../lib/paletteDrop';
import { readCanvasTheme, readTitleBlock, THEME_KEY, type CanvasTheme } from '../themes/blueprint-classic';
import type {
  DeviceNodeData,
  DeviceType,
  EventRow,
  HealthStatus,
  LinkData,
  NoteNodeData,
  Probe,
  ProbeRuntime,
  ProjectMeta,
  SessionState,
} from '../types/domain';

export type TopoNode = Node<DeviceNodeData, 'device'> | Node<NoteNodeData, 'note'>;
export type TopoEdge = Edge<LinkData>;

/** Who lit the canvas's highlight. */
export type HighlightOwner = 'diagnosis' | 'path' | 'filter';

/** A diagnosis on the map: the report, a counter bumped to ask the canvas
 *  to fit it, and the hop a pointer is on in the report. */
export interface DiagnosisShown {
  report: DiagnoseReport;
  fit: number;
  hover: HopAt | null;
}

/**
 * One independent drawing. Its own devices, links, and everything
 * about how they are drawn — completely separate from any other page in the
 * project, the way a rack elevation and a logical topology are two drawings
 * rather than two views of one.
 */
export interface ProjectPage {
  id: string;
  name: string;
  nodes: TopoNode[];
  edges: TopoEdge[];
  canvas: {
    gridEnabled: boolean;
    snapEnabled: boolean;
    minimap: boolean;
    /** What a link looks like unless it has been given a look of its own.
     *  On the page, so the choice travels with the diagram. */
    linkStyle?: Partial<LinkStyleDefaults>;
    /** Little hops where one link crosses another. On by default: two lines
     *  meeting at a point look exactly like two lines joined at a point. */
    lineJumps?: boolean;
    /** Management links are on the page and not drawn: the network
     *  without the ports it is managed through. */
    hideManagement?: boolean;
    /** Three or more parallel links between two devices drawn as one line
     *  labelled with how many there are. A view of the page only: the
     *  links are kept and exported one by one wherever a reader cannot
     *  open a fold. A page saved without it draws every link. */
    foldParallel?: boolean;
    /** The sheet the diagram is drawn on. On by default; turning it off gives
     *  back the endless desk for a diagram that is not going on paper. Named
     *  apart from "page" so the print-sheet boundary of one drawing
     *  is never confused with which of several drawings this is. */
    sheet?: boolean;
    /** What the sheet has grown to. Grows automatically, shrinks only through
     *  "Fit page to content" — a sheet that snaps smaller mid-drag makes the
     *  whole layout jump. */
    sheetRect?: { x: number; y: number; w: number; h: number };
    /** The radial, mesh or grid layout the page was last given, and a mark
     *  of the page as that layout left it (`arrangementMark`). Asked for
     *  the same layout while the page still has that mark, nothing moves. */
    arranged?: { kind: 'radial' | 'force' | 'orthogonal'; mark: string };
    /** The views this page is drawn in. A network is documented more than
     *  once — physical, logical, the change on Saturday — and three files that
     *  disagree within a fortnight is what this exists to avoid. */
    layers?: Layer[];
    /** What device colour means. Health is the default and is what the app is
     *  for; the others answer questions a general drawing tool cannot, because
     *  it does not know what an address is. */
    colourBy?: ColourBy;
    /** How device nodes are drawn. 'glyph' is the icon with its name beneath
     *  and no box, the way a network diagram is normally drawn. 'card' is the
     *  bordered panel that holds the same text inside it. */
    nodeStyle?: 'glyph' | 'card';
    /** Device glyphs drawn as outlines (the default) or as solid tiles —
     *  the device's colour filled, the glyph in ink over it. A
     *  device can override it. */
    glyphVariant?: 'outline' | 'solid';
    /** How the grid is drawn — lines (the default), dots, or none.
     *  `gridEnabled` false is the same as none and is kept for old files. */
    gridStyle?: 'lines' | 'dots' | 'none';
    /** Whether the sheet grows on its own when something is put
     *  past its edge. On by default; off, the sheet stays the size it is
     *  and "Fit page to content" is how it changes. */
    growPage?: boolean;
    /** The sheet as a paper size, when one was chosen; the sheet
     *  then has that size and does not grow. Absent, the sheet fits the
     *  diagram. */
    pageSize?: { id: 'a4' | 'a3' | 'letter' | 'tabloid'; orientation: 'portrait' | 'landscape' };
    /** The 10 mm print margin drawn inside the sheet. */
    showMargins?: boolean;
    /** Rulers along the top and left, in millimetres or inches. */
    rulers?: boolean;
    rulerUnits?: 'mm' | 'in';
    /** Freehand marks on this page, in diagram coordinates. */
    ink?: InkStroke[];
    /** Ink kept but not shown, nor exported. */
    inkHidden?: boolean;
    /** Named places on this page to come back to: where the viewport
     *  was, and how far in. */
    viewpoints?: { id: string; name: string; x: number; y: number; zoom: number }[];
    /** The minimap coloured by health rather than drawn plain. */
    minimapHealth?: boolean;
    /** The legend kept off the canvas, and out of what is exported from
     *  this page. Shown unless it was hidden. */
    legendHidden?: boolean;
  };
}

/** The durable part of a project. Everything else is UI or live state. */
/** One SSH session's tab. Window state — see `sshSessions`. */
export interface SshTab {
  /** The backend's session id; also the key of its terminal. */
  id: string;
  /** What was connected to. */
  address: string;
  /** What the tab is called — the device's name where it has one. */
  label: string;
  /** The node it was opened from, so the tab can select it again. */
  nodeId?: string;
  status: 'open' | 'closed';
  /** Why it ended, once it has. */
  reason?: string;
  /** Where this session's transcript is being appended, if it is. */
  logPath?: string | null;
  /** When the device last took a keepalive, so "is it still up" is
   *  answered by looking rather than by typing into somebody's command line. */
  lastAlive?: number;
  /** The tab's own identity, fixed when it is first opened. `id` is
   *  the session's and changes when an ended session is reopened here. */
  tabKey?: string;
  /** The saved login it was opened with — its id, never a secret —
   *  so an ended session can be opened again from its own tab. */
  credentialId?: string;
  /** It was opened with a login typed in the Connect form. Only that it
   *  was: nothing of the login is kept, so opening it again means typing
   *  the login again. */
  typed?: boolean;
  /** The neighbour it was reached through, when it was not reached
   *  directly: that device's address and name. Reopening goes the same way. */
  via?: { address: string; label: string };
  /** A serial console rather than an SSH session: the port and the speed
   *  it was opened at, so an ended one can be opened again the same way. */
  console?: { port: string; baud: number };
  /** A telnet session rather than SSH: reopened over telnet, with the
   *  same saved login or, where it had none, none. */
  telnet?: boolean;
  /** A port typed in the Connect form, where it was not the protocol's
   *  own, so reopening goes to the same one. */
  port?: number;
  /** The device's name as its transcript is filed, where the tab's label
   *  says more than the name (a telnet tab). */
  device?: string;
}

/** An address handed to the terminal's Connect form to be filled in:
 *  where to, and, when it is a device of the diagram, which. Never a
 *  login. */
export interface TerminalConnectRequest {
  address: string;
  label?: string;
  /** The device the address is of, so the session is opened as that
   *  device's and its tab carries the device's name. */
  nodeId?: string;
  /** A port that is not the protocol's own. */
  port?: number;
  telnet?: boolean;
}

/** A `.corelens` file as exported: the project's details, its document,
 *  and its sealed credentials when it was exported with them. */
export type ProjectPackageFile = {
  meta: ProjectMeta;
  document: ProjectDocument;
  vault?: unknown;
  /** The workspace it was exported from, as `readStamp` reads it; absent
   *  in a file from before workspaces. */
  workspace?: unknown;
};

/** Reads a `.corelens` file's text, refusing what is not a project. */
export function parseProjectPackage(text: string): ProjectPackageFile {
  // A file may begin with a byte-order mark, which is not JSON.
  const pkg = JSON.parse(text.replace(/^\uFEFF/, '')) as ProjectPackageFile;
  if (!pkg?.meta?.name || !pkg.document) throw new Error('missing project metadata');
  return pkg;
}

export interface ProjectDocument {
  pages: ProjectPage[];
  /** Which page is being viewed and edited. Always one of `pages` once
   *  through migration/emptyDocument — never used to mean "no page". */
  activePageId: string;
  /** Flat and project-wide regardless of which page a device or link is
   *  drawn on — which page something is drawn on is not the same
   *  question as whether it is being checked. */
  probes: Probe[];
  /** Shapes captured from a device already on the canvas, kept
   *  with this project rather than a shared library. Optional — absent on
   *  every project saved before this existed, same as `canvas.layers`. */
  customShapes?: IconLibEntry[];
  /** Snap a dragged object to the grid where no alignment guide applies
   *  (the amendment). A project setting, off by default. */
  gridSnap?: boolean;
  /** When a link's port labels are drawn: always (the default), only
   *  while the link or one of its devices is pointed at or selected, or
   *  never. A view of the project, kept with it and outside undo; exports
   *  follow it. */
  portLabels?: PortLabelMode;
  /** The project's racks. A device is in one when its `rack` names
   *  it; where, is its `rackU`. Absent on projects saved before racks. */
  racks?: Rack[];
  /** The stacks — the diagram's devices in member order,
   *  with a technology. Absent on projects saved before stacks. */
  stacks?: Stack[];
  /** Device templates the operator imported (NetBox device types);
   *  the generic set is in code. */
  deviceTemplates?: DeviceTemplate[];
  /** Saved credentials to try first by subnet or vendor. Vault ids
   *  only. */
  credentialRules?: CredentialRule[];
  /** Named crawl settings. No secrets — see crawlProfiles.ts. */
  crawlProfiles?: CrawlProfile[];
  /** Rules about how the estate is meant to be, checked against
   *  every crawl and reported among the findings. See intentChecks.ts. */
  intentRules?: IntentRule[];
  /** Assertions checked against collection runs (see assertions.ts):
   *  versioned, apart from the crawl's intent rules above. */
  assertions?: AssertionSet;
  /** The user's own lifecycle table — model, end of sale, end of
   *  support — read from a CSV the user supplies. Nothing is fetched from a vendor. */
  lifecycle?: LifecycleRow[];
  /** Saved checks to add to other devices. */
  probeTemplates?: ProbeTemplate[];
  /** A guided tour, and the steps already done: the guided sample's, or
   *  the first-crawl tour of a project made by Map a network. No kind is
   *  the sample's. */
  guide?: { kind?: GuideKind; done: string[]; hidden?: boolean };
  /** The saved credentials this project reaches for, by vault id.
   *  Ids only — every secret stays in the vault, so a project handed
   *  to someone else carries a reference to nothing they can open. Written by
   *  "Keep for this project" in the crawl and backup forms, so a rescan or a
   *  backup does not start by typing the same password again. */
  /** `ssh` is the first login tried; `sshMore` the others, in order. */
  credentialDefaults?: { ssh?: string; sshMore?: string[]; snmp?: string[] };
  /** The address register's declared half — subnets someone wrote
   *  down and addresses held back. What is *known* about addresses is derived
   *  from the devices themselves and is not stored twice. */
  ipam?: IpamState;
}

/** The dock's tabs. */
export type PathQuestion = { to: string; app: string; protocol: string; port: string; vrf: string };
export type InspectorTab = 'status' | 'identity' | 'ports' | 'checks' | 'notes';
export type DockTab = 'objects' | 'events' | 'compare' | 'discover' | 'crawl' | 'collect' | 'backup' | 'path' | 'trace' | 'tracert' | 'whereis' | 'ssh' | 'console';

/** A trace's state, kept outside the Tracert panel. */
export interface TracertRun {
  busy: boolean;
  /** When the trace began, for the elapsed counter. */
  began: number | null;
  fromDevice: boolean;
  hops: import('../lib/ipc').TracerouteHopDto[] | null;
  complete: boolean;
  /** How the trace was run, in words, once it has. */
  ran: string | null;
  problem: string | null;
  hadPrevious: boolean;
  changed: number[];
}

/** A collection's state, kept outside the Collect panel. */
export interface CollectionRun {
  busy: boolean;
  /** The last 200 lines of what the collector said. */
  live: string[];
  /** The run that just finished, for the panel to open; cleared once it has. */
  finished: string | null;
  /** A run started by "Collect again": its id once the backend gave it, true
   *  until then. When it finishes, the comparison with the run before of the
   *  same scope opens. Absent otherwise. */
  again?: string | true | null;
}

export interface AppSettings {
  reduceMotion: boolean;
  /** The floating Ask AI button over a project. */
  askAiButton: boolean;
  /** How timestamps are written. A machine preference, not part of
   *  the document: two people reading the same diagram may want different
   *  clocks. */
  timeFormat: TimeFormat;
  /** The address table's columns this machine has hidden. Stored as
   *  what is hidden rather than what is shown, so a custom field added later
   *  appears without anybody having to go and find it. */
  registerHiddenColumns: string[];
  highContrast: boolean;
  /** The chrome's size, as a multiple of the root size the screen
   *  sets (0.5–2), or 'auto' to follow the window's width. A machine
   *  preference. The canvas's zoom is its own. */
  uiScale: number | 'auto';
  /** The overview box, bottom-right. A view preference for this machine, like
   *  which panels are open — not part of any project. */
  minimap: boolean;
  /** Whether a fan of six or more folds into a chip on its own when the
   *  diagram is zoomed out so far that its labels would be unreadable. A
   *  view preference for this machine. */
  foldFans: boolean;
  /** Whether a large page is drawn as an overview, blocks and lines on one
   *  canvas, while its devices are too small to read (lib/farView.ts). Off,
   *  it is drawn as devices and links at every zoom, as a small page is. A
   *  view preference for this machine. */
  farView: boolean;
  /** Paper for exports and printing. 'fit' sizes the file to the diagram. */
  paper: string;
  orientation: 'portrait' | 'landscape';
  /** 'light' draws the diagram on white, for a document or a projector. */
  ground: 'dark' | 'light';
  /** How the canvas is drawn: the standard look, or Blueprint Classic (a
   *  printed network drawing on white, whatever the ground says).
   *  Presentation only, a machine preference. */
  canvasTheme: CanvasTheme;
  /** Blueprint Classic's title block on the canvas. Always in its exports. */
  blueprintTitleBlock: boolean;
  /** What the mouse wheel does on the diagram. 'zoom' (the
   *  default) zooms to the cursor and Shift+wheel scrolls; 'scroll' scrolls
   *  the way a document does, Shift sideways, and Ctrl+wheel or a pinch
   *  zooms. A machine preference. */
  wheel: 'zoom' | 'scroll';
  /** How the diagram goes on paper — scaled to fit the sheet (the
   *  default), or at 1:1, one unit to 1/144 inch, so an A4 page prints as
   *  A4. A machine preference. */
  printScale: 'fit' | 'actual';
  /** Where configuration backups are written. Chosen by the user, and kept
   *  well away from exports: a running-config holds SNMP communities and
   *  hashed passwords, and must not travel inside a project someone shares. */
  backupFolder: string | null;
  /** The company folder projects are kept in; this computer's. */
  sharedProjectsFolder: string | null;
  /** Where the open project is kept for other engineers, or null. */
  projectFolder: string | null;
  /** Where exports land without prompting. Null falls back to a save dialog. */
  exportFolder: string | null;
  /** The SFTP server a Cisco device sends its configuration to under a
   *  backup over SNMP, and the saved login it is given, by vault id. A
   *  project's, like the folders: a customer's server. Empty when unset. */
  sftpHost: string;
  sftpPort: string;
  sftpFolder: string;
  sftpCredentialId: string;
  /** How the SSH terminal behaves. How somebody likes to read and
   *  work, so these belong to the machine and never to a project. */
  terminal: TerminalSettings;
  /** Whether to ask the update address for a newer release when the app
   *  starts. Off until switched on: with it off, the app never contacts it. A
   *  machine preference, kept in the database so the backend can be
   *  asked about it before any project opens. */
  updateCheckOnStart: boolean;
}

/** Where a check for a newer release has got to. One per window; the
 *  Settings screen shows it and the top bar says when one is waiting. */
export interface UpdateState {
  state: 'idle' | 'checking' | 'latest' | 'available' | 'installing' | 'problem';
  /** The version running now, as the backend reported it. */
  current: string | null;
  /** The newer release, once found. */
  version: string | null;
  notes: string | null;
  date: string | null;
  /** Why the last check or install failed, in words. */
  problem: string | null;
  /** Which of the two it was: a release that could not be downloaded or
   *  installed is not a check that failed, and is not said to be. */
  failed: 'check' | 'install' | null;
  /** The download so far, while installing. */
  downloaded: number;
  total: number | null;
  /** Whether the last check was the automatic one at start, so a quiet
   *  failure stays quiet: nobody pressed anything. */
  automatic: boolean;
}

export const UPDATE_IDLE: UpdateState = { state: 'idle', current: null, version: null, notes: null, date: null, problem: null, failed: null, downloaded: 0, total: null, automatic: false };

/**
 * The terminal's preferences as they come back from the settings table.
 *
 * Everything stored is a string, and a stored value that has become nonsense —
 * a hand-edited database, a setting written by an older build — falls back to
 * the default rather than leaving the terminal with a font size of `NaN`.
 */
export function terminalFromStored(stored: StoredSettings, current: TerminalSettings): TerminalSettings {
  const number = (raw: string | undefined, fallback: number, low: number, high: number) => {
    const n = Number(raw);
    return raw !== undefined && Number.isFinite(n) ? Math.min(Math.max(n, low), high) : fallback;
  };
  const flag = (raw: string | undefined, fallback: boolean) =>
    raw === undefined ? fallback : raw === 'true';
  return {
    fontFamily: stored.sshFontFamily ?? current.fontFamily,
    fontSize: number(stored.sshFontSize, current.fontSize, 8, 32),
    colourise: flag(stored.sshColourise, current.colourise),
    // Zero is off, and is a real choice; anything above an hour is not.
    keepaliveSeconds: number(stored.sshKeepaliveSeconds, current.keepaliveSeconds, 0, 3600),
    keepAwake: flag(stored.sshKeepAwake, current.keepAwake),
    logByDefault: flag(stored.sshLogByDefault, current.logByDefault),
    openWith: stored.sshOpenWith === 'external' ? 'external' : 'panel',
    externalCommand: stored.sshExternalCommand ?? current.externalCommand,
    copyOnSelect: flag(stored.sshCopyOnSelect, current.copyOnSelect),
    pasteOnRight: flag(stored.sshPasteOnRight, current.pasteOnRight),
    consoleBaud: stored.consoleBaud === undefined ? current.consoleBaud : consoleSpeed(stored.consoleBaud),
  };
}

/** @see AppSettings.terminal */
export interface TerminalSettings {
  fontFamily: string;
  fontSize: number;
  /** Colour output from devices that send none. */
  colourise: boolean;
  /** Seconds between keepalives; 0 turns them off. */
  keepaliveSeconds: number;
  /** On each keepalive, a space and a backspace at a bare prompt, so the
   *  device's own idle timer (exec-timeout) does not log the session out.
   *  Nothing is sent into a half-typed line, a pager or a question. */
  keepAwake: boolean;
  /** Start every session logging, without being asked each time. */
  logByDefault: boolean;
  /** Where a plain **SSH to this device** goes. */
  openWith: 'panel' | 'external';
  /** The command that opens somebody else's terminal, with {user}, {host} and
   *  {port}. Empty means the sensible one for this platform. */
  externalCommand: string;
  /** Highlighting text copies it, the way PuTTY does — on unless it is
   *  turned off, which is what a terminal's users expect of one. */
  copyOnSelect: boolean;
  /** Right-click pastes into the session instead of opening the menu.
   *  Off until asked for: it types into a live device with no confirmation. */
  pasteOnRight: boolean;
  /** The speed a console session is opened at. */
  consoleBaud: number;
}

/** What the terminal does before anyone has said otherwise. */
export const TERMINAL_DEFAULTS: TerminalSettings = {
  fontFamily: '',
  fontSize: 12,
  colourise: true,
  // Long enough not to be chatter, short enough to beat a five-minute idle
  // timer and to hold a NAT translation open.
  keepaliveSeconds: 30,
  // An SSH keepalive does not reset a device's CLI idle timer; this does.
  keepAwake: true,
  // A transcript of every session, kept beside the device's backups: what
  // an engineer wants after the fact and cannot go back for. Written only
  // where a configuration folder has been chosen.
  logByDefault: true,
  openWith: 'panel',
  externalCommand: '',
  copyOnSelect: true,
  pasteOnRight: false,
  consoleBaud: DEFAULT_CONSOLE_SPEED,
};

export interface HistoryEntry {
  pages: ProjectPage[];
  activePageId: string;
  probes: Probe[];
  customShapes?: IconLibEntry[];
  /** The address register is part of the document, so removing a
   *  subnet by accident is undone like anything else. */
  ipam?: IpamState;
  /** The racks and their furniture, and the stacks, for
   *  the same reason. Absent on histories saved before them. */
  racks?: Rack[];
  stacks?: Stack[];
  deviceTemplates?: DeviceTemplate[];
  /** The intent rules, the assertions and the lifecycle table: each is
   *  replaced whole as one step, so each is in the step. */
  intentRules?: IntentRule[];
  assertions?: AssertionSet;
  lifecycle?: LifecycleRow[];
}

interface Store {
  // --- project
  projects: ProjectMeta[];
  /** The folders on the project screen, and which folder is open. */
  folderTree: FolderTree;
  projectFolderId: string | null;
  setProjectFolder: (id: string | null) => void;
  /** All projects was chosen in the rail, and no folder since: only then
   *  does it look chosen. Kept here with the folder, so it outlasts a
   *  project opened and closed as the folder does. */
  projectAllPicked: boolean;
  pickAllProjects: () => void;
  /** Archived chosen: the folder group's choice is no longer All projects. */
  unpickAllProjects: () => void;
  /** The customer workspaces and which one each project is in. */
  workspaceTree: WorkspaceTree;
  /** Deletes a workspace with every project in it; how many went. */
  deleteWorkspace: (id: string) => Promise<number>;
  meta: ProjectMeta | null;
  doc: ProjectDocument;
  dirty: boolean;
  /** The trial or the licence has ended: projects open to be looked at and
   *  nothing in one can be changed. Every change is refused in one place,
   *  `viewOnlyGuard`. */
  viewOnly: boolean;
  setViewOnly: (on: boolean) => Promise<void>;
  /** Says why and returns true while the app is view only. */
  refuseViewOnly: () => boolean;
  lastSavedAt: number | null;
  /** When a person last asked for a save. Autosave does not set it. */
  savedAck: number | null;

  // --- selection & ui
  selectedNodeId: string | null;
  /** A node that has just been made and should be typed into straight away. */
  editingNodeId: string | null;
  /** Devices the panel filter currently matches, lit up on the canvas so the
   *  table and the drawing answer the same question at the same time. */
  canvasHighlight: Set<string> | null;
  /** Who lit `canvasHighlight`: a diagnosis on the map, a traced path, or
   *  a filter. Whichever asked last owns it, and clearing it lets go only
   *  of one's own. */
  highlightOwner: HighlightOwner | null;
  /** A diagnosis drawn on the map. Window state, never the document. */
  diagnosis: DiagnosisShown | null;
  /** Exports draw built-in shapes in place of imported stencils. One
   *  choice for every export of the window, the diagram's and a diagnosis's
   *  map page alike; window state, never the document. */
  exportVendorSafe: boolean;
  /** The devices of a traced path in the order a packet meets them, so the
   *  links along it can carry arrows the way it goes. */
  canvasPath: string[] | null;
  /** Bumped to ask the canvas to fit what is on the page. A counter
   *  rather than a flag, so two requests in a row both take effect. Landing on
   *  a generated page showing one corner of it is a poor way to arrive. */
  fitRequest: number;
  /** Unsaved work recovered from a previous session that ended badly. */
  recovery: { savedAt: number } | null;
  selectedEdgeId: string | null;
  settings: AppSettings;
  /** The check for a newer release, as far as it has got. */
  update: UpdateState;
  /** Which build this is: the direct download, which checks for updates
   *  when asked, or the Mac App Store's, which the store updates. */
  edition: 'direct' | 'store';
  /** The welcome shown once per install, and again from Help. */
  welcomeOpen: boolean;
  /** Runtime-indexed icon library. Never persisted with the project — the
   *  project stores an iconRef plus an inlined copy instead. */
  iconLibrary: IconLibEntry[];
  iconLibraryDir: string | null;
  iconLibraryError: string | null;
  /** What each imported icon stands for, by icon id: a device class the
   *  person chose in the library. Kept in this computer's settings, never
   *  written into the icon folder. */
  iconClasses: Record<string, DeviceType>;
  /** What the last scan said about the folder, a line each, and the files
   *  it could not use, each named. */
  iconLibraryReport: { lines: string[]; problems: string[] } | null;
  /** A folder is being read. */
  iconLibraryLoading: boolean;
  /** The shapes that ship inside the installer — always there,
   *  untouched by loading or clearing the user's own folder. */
  bundledIcons: IconLibEntry[];
  /** The bundled stencil packs each of those shapes came from —
   *  Cisco today — each removable to free space. */
  stencilPacks: { name: string }[];
  panelOpen: boolean;
  /** Which of the dock's tabs is showing — held here so the rail
   *  can name it and open it, not only the panel's own strip. */
  dockTab: DockTab;
  /** The dock taking the canvas's room, until it is restored. */
  dockMax: boolean;
  /** The dock is in a window of its own rather than in the main one. Window
   *  state: not saved, because a window can only be opened by a click. */
  dockDetached: boolean;
  setDockDetached: (on: boolean) => void;
  /** Which side each dock tab sits on when it is not the default: a
   *  per-machine override of `dockSideFor`. The dock follows the active
   *  tab's side, so discovering devices and the terminal open down the
   *  right without moving the wide tables there. */
  dockPlacements: Partial<Record<DockTab, 'bottom' | 'right'>>;
  /** Window state: a right dock that does not fit beside a usable diagram
   *  sits below for now, without changing the remembered side. */
  dockBelowForRoom: boolean;
  setDockPlacement: (tab: DockTab, side: 'bottom' | 'right') => void;
  setDockTab: (tab: DockTab) => void;
  setDockMax: (on: boolean) => void;
  /** Which of the device inspector's tabs is showing. Kept across a
   *  change of selection, so editing the identities of several devices does
   *  not mean choosing Identity again for each. */
  inspectorTab: InspectorTab;
  setInspectorTab: (tab: InspectorTab) => void;
  /** Devices handed to the Backups tab by something other than a
   *  crawl — the inspector's Backup button. The panel takes them and clears it. */
  backupHandover: { address: string; name: string }[] | null;
  requestBackup: (targets: { address: string; name: string }[] | null) => void;
  /** Whether Discover's Advanced step is unfolded. The Collect view
   *  lives under it, so a request for that view opens it. */
  discoverAdvanced: boolean;
  setDiscoverAdvanced: (open: boolean) => void;
  /** The one question the four path tools answer — where to, for
   *  what — kept here so it is asked once and carried from tab to tab.
   *  From stays with each tool, because each chooses it from a different
   *  list (a crawl's devices, this machine or a device, the diagram). */
  pathQuestion: PathQuestion;
  setPathQuestion: (patch: Partial<PathQuestion>) => void;
  /** A question for Where is, asked from the inspector. */
  whereIsRequest: string | null;
  requestWhereIs: (query: string | null) => void;
  /** An address handed to the terminal's Connect form, for a device that
   *  is not drawn: the form is filled in and the login is chosen there. */
  terminalConnectRequest: TerminalConnectRequest | null;
  requestTerminalConnect: (req: TerminalConnectRequest | null) => void;
  /** Something asked the canvas to bring one drawn device (and the link
   *  on one of its ports) into view; `n` makes two requests in a row both
   *  take effect. */
  revealRequest: { n: number; nodeId: string; edgeId: string | null } | null;
  /** Goes to the device's page, selects it (and the link, when one is
   *  named) and asks the canvas to zoom to it. Changes nothing drawn. */
  revealOnCanvas: (pageId: string, nodeId: string, edgeId: string | null) => void;
  /** The top bar's Search asks the canvas to open the command
   *  palette, which owns it. */
  commandPaletteRequest: boolean;
  requestCommandPalette: (on: boolean) => void;
  paletteOpen: boolean;
  inspectorOpen: boolean;

  // --- live
  session: { id: string | null; state: SessionState; startedAt: number | null };
  runtime: Map<string, ProbeRuntime>;
  /** Each probe's latest results, for its live sparkline. */
  recentSamples: Map<string, Sample[]>;
  events: EventRow[];
  statusMessage: string | null;
  /** A layered (ELK) layout is running in its worker. */
  elkBusy: boolean;

  // --- history
  past: HistoryEntry[];
  future: HistoryEntry[];

  // actions
  refreshProjects: () => Promise<void>;
  createProject: (meta: Partial<ProjectMeta>, doc?: ProjectDocument, opts?: { keepShared?: boolean; workspaceId?: string | null }) => Promise<void>;
  /** Projects found in the company folder, for the start screen. */
  sharedProjects: SharedEntry[];
  /** The banner while somebody else has the open project open. */
  sharedNotice: string | null;
  refreshSharedProjects: () => Promise<void>;
  chooseSharedFolder: () => Promise<string | null>;
  clearSharedFolder: () => Promise<void>;
  /** Keeps the open project in the shared folder from now on. */
  keepInSharedFolder: () => Promise<string>;
  stopKeepingShared: () => Promise<void>;
  /** Opens a project from the shared folder, bringing it onto this
   *  machine first when it is not here yet. */
  /** Opens a project listed in the shared folder; one not on this machine
   *  yet is brought in, into the workspace the person chose. */
  openSharedProject: (entry: SharedEntry, target?: ImportTarget) => Promise<void>;
  openProject: (id: string) => Promise<void>;
  closeProject: () => Promise<void>;
  /** `over`: the stamp of a stored copy this save may replace, when that
   *  is not the one the window read: the answer to a refused save. */
  saveProject: (opts?: { auto?: boolean; over?: number }) => Promise<void>;
  /** A kept project's two copies have both moved on since they last
   *  matched: which to open is asked, and opening waits for the answer. */
  copyQuestion: { id: string; name: string; localAt: number; sharedAt: number; by: string | null } | null;
  answerCopyQuestion: (use: 'local' | 'shared') => void;
  /** A save was refused: the project as stored is not the one this window
   *  last read or wrote, another window having saved it since. */
  saveConflict: { theirs: number } | null;
  /** `mine`: this window's work is saved over what is stored. `theirs`:
   *  what is stored is opened, and this window's work kept as a project of
   *  its own. */
  resolveSaveConflict: (keep: 'mine' | 'theirs') => Promise<void>;
  duplicateProject: (id: string) => Promise<void>;
  deleteProject: (id: string) => Promise<void>;
  updateMeta: (patch: Partial<ProjectMeta>) => void;

  // --- pages
  /** Adds a page and makes it the active one. */
  addPage: (name: string) => void;
  /** A page that arrives with a diagram already on it, for Path
   *  Intelligence. The same Pages machinery as `addPage` — unique name, link
   *  style inherited, made active — so a generated page renames, saves,
   *  exports and deletes like any other. Returns its id. */
  addGeneratedPage: (name: string, content: { nodes: TopoNode[]; edges: TopoEdge[] }) => string;
  /** Removes a page and everything drawn on it, cascading to its probes.
   *  Refuses to remove the last page. */
  removePage: (id: string) => void;
  /** Selects one object and lets go of everything else: its mark on the
   *  canvas and the one the inspector shows. */
  selectOnly: (nodeId: string | null, edgeId: string | null) => void;
  renamePage: (id: string, name: string) => void;
  /** A copy of one page with fresh ids throughout and no probes carried
   *  over — the same rule paste already applies to a copied selection. */
  duplicatePage: (id: string) => void;
  reorderPages: (fromIndex: number, toIndex: number) => void;
  setActivePage: (id: string) => void;

  onNodesChange: (changes: NodeChange<TopoNode>[]) => void;
  /** Bind the current selection together so it moves as one. */
  groupSelected: () => void;
  /** Release the group a node belongs to. */
  ungroup: (nodeId: string) => void;
  /** Every node in this node's group, itself included. Empty if ungrouped. */
  groupMembers: (nodeId: string) => string[];
  /** Binds each subnet's devices together. Returns how many groups were made. */
  groupBySubnet: () => { groups: number; ungrouped: number };
  tidyLayout: () => { moved: number; rows: number; locked: number };
  /** Rearranges the page as a top-to-bottom flow. Unlike `tidyLayout`, this
   *  deliberately moves things: it is for a topology that arrived without an
   *  arrangement worth keeping. */
  flowLayout: () => { moved: number; tiers: number; locked: number; pinned: number };
  /** The layered layout from the Eclipse Layout Kernel, run in a worker: on
   *  the selection when two or more devices are selected, otherwise the
   *  page. Applied as one undo step when it finishes, unless the page was
   *  changed meanwhile. */
  elkLayout: () => Promise<ElkLayoutOutcome>;
  /** Stops a running ELK layout; nothing is moved. */
  stopElkLayout: () => void;
  /** Releases the devices somebody moved by hand after an arrangement, so
   *  the next arrangement moves them again. Returns how many there were. */
  unpinMoved: () => number;
  /** Radial, force-directed or orthogonal — on the selection when
   *  two or more devices are selected, otherwise the page. One undo step. */
  autoLayout: (kind: 'radial' | 'force' | 'orthogonal') => { moved: number; scope: 'selection' | 'page'; locked: number; pinned: number; tooMany?: number; already?: boolean };
  routeLinks: () => number;
  addLayer: (name: string) => void;
  removeLayer: (id: string) => void;
  setLayer: (id: string, patch: Partial<Layer>) => void;
  /** Adds Physical, Logical, Overlay and Annotations where missing. */
  addStandardLayers: () => number;
  /** Releases every link somebody pinned, so they all follow again. */
  unpinLinks: () => number;
  /** Lines a selection up on one edge, or evens the gaps between them. */
  copySelection: () => number;
  paste: () => number;
  /** Pastes at the coordinates the objects were copied from — onto
   *  whichever page is open, so a copy can land in the same place on another. */
  pasteInPlace: () => number;
  /** Whether there is anything to paste. */
  canPaste: () => boolean;
  /** Resizes several shapes at once about their centres, as one undo step.
   *  Locked shapes are left as they are and counted. */
  resizeNodes: (ids: string[], op: ResizeOp) => { changed: number; skipped: number };
  /** One text change — face, size, colour, bold, italic, alignment,
   *  background — to several shapes, as one undo step; the same field of
   *  the same shapes changed again without a pause is the same step, so a
   *  colour dragged across its picker is one. Returns how many changed. */
  styleNodesText: (ids: string[], patch: TextPatch) => number;
  /** The centre label's font or size on several links at once, one step to
   *  undo; each link keeps the rest of its label style. How many changed. */
  styleEdgesText: (ids: string[], patch: TextPatch) => number;
  /** How a shape looks, taken by Copy style; kept until the next copy and
   *  never saved. */
  copiedStyle: StyleSample | null;
  /** Takes the look of one shape. Returns whether there was one to take. */
  copyStyle: (id: string) => boolean;
  /** Puts the copied look on several shapes, its size too when asked, as
   *  one undo step. Locked shapes keep their size and are counted. */
  pasteStyle: (ids: string[], withSize: boolean) => { changed: number; skipped: number };
  selectAll: (only?: ReadonlySet<string>) => void;
  selectNone: () => void;
  beginEditing: (id: string | null) => void;
  /** Lights `ids` and dims the rest, for `owner` (a filter where none is
   *  named). Another owner taking it hides a diagnosis on the map, and a
   *  traced path's arrows go with the path's highlight; null clears it only
   *  where `owner` holds it. With `refresh`, what `owner` lit is brought up
   *  to date and nothing is taken: it lights only where `owner` holds the
   *  highlight or nobody does. */
  setCanvasHighlight: (ids: Set<string> | null, owner?: HighlightOwner, opts?: { refresh?: boolean }) => void;
  /** Draws a diagnosis on the map, on the page that holds its break (or
   *  most of it), and asks the canvas to fit it. */
  showDiagnosis: (report: DiagnoseReport) => void;
  /** Takes the diagnosis off the map; with `runId`, only that run. */
  clearDiagnosis: (runId?: string) => void;
  setExportVendorSafe: (on: boolean) => void;
  /** The hop a pointer is on in the report, lit on the map. */
  setDiagnosisHover: (at: HopAt | null) => void;
  setCanvasPath: (ids: string[] | null) => void;
  requestFit: () => void;
  /** Presentation mode: the chrome hidden, the diagram alone. A way
   *  of looking, not part of the project, so never saved. */
  presenting: boolean;
  setPresenting: (on: boolean) => void;
  /** The address register has a screen of its own, reached from the
   *  toolbar. The diagram stays mounted behind it — leaving comes back to the
   *  same selection and the same viewport. */
  registerOpen: boolean;
  setRegisterOpen: (on: boolean) => void;
  /** The user guide, on a screen of its own. */
  helpOpen: boolean;
  setHelpOpen: (on: boolean) => void;
  /** The AI chat panel, and what a question from the canvas, the
   *  inspector or a finding is about. Window state, never the document. */
  aiChatOpen: boolean;
  aiChatContext: string | null;
  setAiChatOpen: (on: boolean) => void;
  /** Opens the chat with `context` (a device, a link, a finding) ready to
   *  ask about. */
  /** Opens the chat, about `context` when given, with `draft` in its box. */
  askAi: (context: string | null, draft?: string) => void;
  aiChatDraft: string | null;
  /** A terminal copilot question for the chat to send: its words, the
   *  session's lines it is about by their numbers, and what they are called
   *  where the chat shows it. Window state, never the document. */
  aiChatAsk: { text: string; attachment: TerminalAttachment; label: string } | null;
  askAboutTerminal: (text: string, attachment: TerminalAttachment, label: string) => void;
  /** Every configuration change this window has heard of, by id, as Rust
   *  last reported it; and the one the approval dialog should show. */
  aiChanges: Record<string, ConfigChange>;
  applyAiChange: (c: ConfigChange) => void;
  approvalOpen: string | null;
  openApproval: (id: string | null) => void;
  /** The open project's investigations, its live session and the
   *  proposals waiting for a decision, as Rust last reported them. */
  investigations: InvestigationsView;
  setInvestigations: (v: InvestigationsView) => void;
  /** An event about an investigation or the live session, applied to the
   *  open project's view until the list is read again. */
  applyInvestigationChange: (c: InvestigationsChanged) => void;
  /** Diagnose network: the panel, and what a button asked it to run. */
  diagnoseOpen: boolean;
  diagnoseRequest: { args: DiagnoseArgs; start: boolean; at: number } | null;
  requestDiagnose: (args: DiagnoseArgs, start: boolean) => void;
  setDiagnoseOpen: (on: boolean) => void;
  /** The interactive SSH sessions this window has open, one per tab
   *  in the panel's SSH section. Window state, never the document: a live
   *  connection cannot be saved, and a `.corelens` file must not carry a
   *  hostname and a username it was never asked to keep. */
  sshSessions: SshTab[];
  sshActive: string | null;
  /** The drawer beside the canvas — a device or a finding — and
   *  whether it is pinned. Window state, never the document. */
  drawer: DrawerContent | null;
  drawerPinned: boolean;
  openDrawer: (content: DrawerContent) => void;
  closeDrawer: () => void;
  setDrawerPinned: (on: boolean) => void;
  /** Every job running or stopping right now, as `jobs.rs` reports
   *  them on `corelens://job`. Window state: a job belongs to the process,
   *  not to the document, and the list is rebuilt from `job_list` on load. */
  jobs: JobSnapshot[];
  /** How many crawls, collections, backups and sweeps have ended since the
   *  window opened. A panel that lists the project's runs lists them again
   *  when this moves, so a run that ends while it is in front is shown. */
  runsEnded: number;
  setJobs: (jobs: JobSnapshot[]) => void;
  applyJobEvent: (snapshot: JobSnapshot) => void;
  openSshTab: (tab: SshTab) => void;
  setSshActive: (id: string | null) => void;
  /** One session's tab moved onto another's place, or a place left or
   *  right. Order only: which is in front does not change. */
  moveSshTab: (movedId: string, onto: string | -1 | 1) => void;
  /** The session ended — at the device's end or ours. The tab stays, with
   *  what it said, until it is closed by hand: a shell that vanishes the
   *  moment it drops takes the error message with it. */
  /** An ended session's tab takes its new session's id. */
  reopenSshTab: (oldId: string, newId: string) => void;
  endSshTab: (id: string, reason: string) => void;
  /** Takes the tab away. The backend is told separately. */
  forgetSshTab: (id: string) => void;
  /** Drops references to credentials the vault no longer holds.
   *  Returns how many went, so the caller can say so. */
  pruneStaleCredentials: (inVault: { id: string }[]) => number;
  /** How many saved logins a project kept in a company folder points at
   *  that this computer does not hold: another engineer's, left in place. */
  loginsHeldElsewhere: (inVault: { id: string }[]) => number;
  /** Logins just imported into the open project under new ids: every
   *  reference the document holds follows them (exported id → id here). */
  adoptImportedCredentialIds: (ids: Record<string, string>) => void;
  /** The transcript started, moved or stopped. */
  setSshLog: (id: string, path: string | null) => void;
  /** A keepalive went out and the connection took it. */
  noteSshAlive: (id: string, at: number) => void;
  /** Compare, Racks and the two imports, on a screen of their own.
   *  None of them reports on the live diagram, and all four want height the
   *  bottom panel does not have. A way of looking, so never saved. */
  toolsOpen: boolean;
  toolsView: 'compare' | 'racks' | 'csv' | 'visio' | 'lifecycle' | 'settings';
  /** Opens one of the screens the rail names — Racks, Inventory
   *  ('lifecycle'), Settings. The views that used to share a Tools screen
   *  go where they live now: Compare to the dock's Monitor group, the two
   *  imports to the Import dialog. */
  setToolsOpen: (on: boolean, view?: 'compare' | 'racks' | 'csv' | 'visio' | 'lifecycle' | 'settings') => void;
  /** The Import dialog: choosing a source, or one of the two open. */
  importOpen: 'choose' | 'csv' | 'visio' | 'project' | null;
  /** Another project's pages added to this one: fresh ids throughout,
   *  its probes, stacks, missing racks and shapes with them. One undo step. */
  importPagesFrom: (source: ProjectDocument, pageIds: string[], from: string) => { pages: number; devices: number; links: number; probes: number; racks: number };
  /** A project file to import as its own project once the start screen is
   *  showing: set after this project is saved and closed, read and cleared
   *  by the start screen, which asks about any credentials it carries. */
  pendingImport: ProjectPackageFile | null;
  importAsSeparateProject: (pkg: ProjectPackageFile) => Promise<void>;
  takePendingImport: () => ProjectPackageFile | null;
  /** The application's settings on the start screen: closed, or open at a
   *  section (`''` for the one last chosen, or the first). Only ever shown
   *  with no project open. */
  appSettings: string | null;
  setAppSettings: (section: string | null) => void;
  /** A newer release, from inside a project: the project is saved and
   *  closed, and the start screen's Settings opens at Updates. */
  openUpdateFromProject: () => Promise<void>;
  setImportOpen: (open: 'choose' | 'csv' | 'visio' | 'project' | null) => void;
  setToolsView: (view: 'compare' | 'racks' | 'csv' | 'visio' | 'lifecycle' | 'settings') => void;
  /** True while the canvas is being printed, so views set not to
   *  print are left off the page. Not part of the document. */
  printing: boolean;
  setPrinting: (on: boolean) => void;
  /** A bottom-panel tab asked for from elsewhere (the command
   *  palette); the panel opens it and clears the request. */
  panelRequest: string | null;
  /** A topology built from a collection run, waiting for the Discover
   *  panel to open it in its review — as it opens SNMP walk files. */
  /** `leftOut`: what a collection run did not visit, and why. */
  pendingCrawlResult: { devices: CrawledDevice[]; notVisited: Neighbor[]; label: string; failures?: { address: string; reason: string }[]; leftOut?: LeftOut } | null;
  setPendingCrawlResult: (r: Store['pendingCrawlResult']) => void;
  /** A Discover run on the collector, which outlives the panel. */
  /** `planOnly`: a preview of the run's plan, which draws nothing. */
  discoverRun: { runId: string; status: string; failures: { address: string; reason: string }[]; planOnly?: boolean } | null;
  setDiscoverRun: (r: Store['discoverRun']) => void;
  /** The devices of the collection run being followed, live: one row a
   *  device. Outlives the panel as the run does. */
  discoverDevices: DiscoverDevices | null;
  setDiscoverDevices: (d: DiscoverDevices | null) => void;
  /** A trace on the Tracert tab, and a run on the Collect tab,
   *  which outlive their panels the same way: what is running and what it
   *  found stay here, so a tab change loses nothing. */
  tracertRun: TracertRun;
  setTracertRun: (patch: Partial<TracertRun>) => void;
  collectionRun: CollectionRun;
  setCollectionRun: (patch: Partial<CollectionRun>) => void;
  /** What is dimmed. View state, not saved with the project. */
  canvasFilter: CanvasFilter | null;
  setCanvasFilter: (f: CanvasFilter | null) => void;
  /** Devices whose branch is folded away. A view, never the
   *  document — nothing here is saved with the project. */
  collapsed: string[];
  toggleCollapsed: (id: string) => void;
  /** Folds several at once — the fans below one role, from the Arrange
   *  menu. */
  collapseMany: (ids: string[]) => void;
  /** Devices folded on their own because the diagram is zoomed out too far
   *  to read their fans. Replaced whole as the zoom crosses the line. */
  autoCollapsed: string[];
  setAutoCollapsed: (ids: string[]) => void;
  /** Sites and groups folded into one box each: a group's id, or
   *  `site:<name>`. A view, never the document. */
  foldedGroups: string[];
  setFoldedGroups: (keys: string[]) => void;
  /** The chips opened on the way in, for the breadcrumb: the device or
   *  fold key each one stood for, outermost first. */
  drill: string[];
  setDrill: (ids: string[]) => void;
  /** Everything open again: branches, fans, sites, and the trail. */
  expandAll: () => void;
  focus: { ids: string[]; hops: number } | null;
  /** The ink tool in hand, if any, and its colour and width. */
  inkTool: { mode: 'pen' | 'eraser'; color: string; width: number } | null;
  setInkTool: (t: { mode: 'pen' | 'eraser'; color: string; width: number } | null) => void;
  addInkStroke: (s: InkStroke) => void;
  /** The stroke being drawn, before it is kept. */
  inkDraft: InkStroke | null;
  removeInkStroke: (id: string) => void;
  setFocus: (f: { ids: string[]; hops: number } | null) => void;
  requestPanelTab: (tab: string | null) => void;
  /** A seed for Discover to start from, handed over once and then cleared. */
  requestedSeed: string | null;
  requestSeed: (seed: string | null) => void;
  /** A new project for the network behind `seed`, opened on Discover with
   *  the seed already filled in. */
  mapNetwork: (seed: string, workspaceId?: string | null) => Promise<void>;
  /** A filter the Monitored objects table should take — set from the top
   *  bar's health counts, so a count is a way into the list it stands for. */
  dockFilterRequest: 'all' | 'problems' | 'down' | null;
  requestDockFilter: (f: 'all' | 'problems' | 'down' | null) => void;
  setGridSnap: (on: boolean) => void;
  setPortLabels: (mode: PortLabelMode) => void;
  /** The project's credential rules by subnet or vendor. */
  setCredentialRules: (rules: CredentialRule[]) => void;
  /** Records guided-tour steps as done, or hides the tour. No-ops on
   *  a project with no tour. */
  noteGuide: (...steps: string[]) => void;
  hideGuide: () => void;
  /** Help's "Show the tour again": the project's tour from its first step,
   *  or the first-crawl tour on a project that has none. */
  showGuideAgain: () => void;
  /** Bumped whenever the vault changes — created, unlocked, a credential
   *  saved, replaced or deleted. Every credential chooser on screen watches
   *  it, because each used to keep its own copy of the vault's state and a
   *  second chooser went on believing there was no vault at all. */
  vaultRevision: number;
  bumpVault: () => void;
  /** This project uses that saved credential from now on. */
  rememberCredential: (kind: 'ssh' | 'snmp', id: string) => void;
  addProjectSsh: (id: string) => void;
  replaceProjectCredential: (kind: 'ssh' | 'snmp', oldId: string, newId: string | undefined) => void;
  forgetCredential: (kind: 'ssh' | 'snmp', id?: string) => void;
  saveCrawlProfile: (profile: CrawlProfile) => void;
  /** The project's intent rules, replaced whole. One undo step. */
  setIntentRules: (rules: IntentRule[]) => void;
  /** The project's assertions over collection runs, replaced whole. One undo step. */
  setAssertions: (set: AssertionSet) => void;
  /** The project's lifecycle table, replaced whole. One undo step. */
  setLifecycle: (rows: LifecycleRow[]) => void;
  /** The accepted changes of a crawl review, as one undo step. In the same
   *  step, what earlier draws left on the page is folded: stacked copies
   *  of one inferred switch and discovered links written more than once.
   *  Returns the devices it added and how much it folded. */
  /** Writes a discovery's accepted changes to a page as one undo step: the
   *  page in front, or the one named, for changes worked out against a page
   *  that may no longer be in front. Says what was written. */
  applyCrawlChanges: (accepted: Change[], undoLabel?: string, pageId?: string) => { added: TopoNode[]; links: number; tidied: { devices: number; links: number } };
  /** Writes the document the assistant's tools worked out (`planEdit`,
   *  `planDraw`) as one undo step. Refused in view only, and says so. */
  applyAssistantEdit: (next: ProjectDocument) => boolean;
  /** `applyProbeTemplate` adds the check to each device with an
   *  address, as one undo step, and says how many it added and skipped. */
  saveProbeTemplate: (t: ProbeTemplate) => void;
  deleteProbeTemplate: (id: string) => void;
  applyProbeTemplate: (templateId: string, nodeIds: string[]) => { added: number; skipped: string[] };
  deleteCrawlProfile: (id: string) => void;
  /** Racks. Each returns why it could not, or null when done. */
  /** The address register. Each returns why it could
   *  not, or null. A subnet the app derived is *adopted* by declaring it —
   *  `addIpamSubnet` with the CIDR it was derived as. */
  addIpamSubnet: (
    cidr: string,
    patch?: {
      name?: string; vlan?: number; note?: string; vrfId?: string; containerId?: string;
      siteId?: string; tenantId?: string; custom?: Record<string, string>;
    },
  ) => string | null;
  updateIpamSubnet: (
    id: string,
    patch: {
      cidr?: string; name?: string; vlan?: number; note?: string; vrfId?: string; containerId?: string;
      siteId?: string; tenantId?: string; custom?: Record<string, string>;
    },
  ) => string | null;
  removeIpamSubnet: (id: string) => void;
  addIpamEntry: (entry: Omit<IpamEntry, 'id'>) => string | null;
  updateIpamEntry: (id: string, patch: Partial<Omit<IpamEntry, 'id'>>) => string | null;
  removeIpamEntry: (id: string) => void;
  /** A filter worth keeping, by name. */
  saveIpamView: (name: string, query: string) => string | null;
  removeIpamView: (id: string) => void;
  /** Many addresses added at once: one undo step and one line of history.
   *  What cannot be added (not an address, or already held in its routing
   *  table, by the register or earlier in the same list) is counted. */
  addIpamEntries: (entries: readonly Omit<IpamEntry, 'id'>[], what: string) => { added: number; refused: number };
  /** One edit applied to many entries, as one undo step. */
  applyIpamBulk: (changes: readonly { entryId: string; patch: Partial<Omit<IpamEntry, 'id'>> }[], what: string) => number;
  /** A DHCP pool or an excluded span. */
  addIpamRange: (range: Omit<IpamRange, 'id'>) => string | null;
  updateIpamRange: (id: string, patch: Partial<Omit<IpamRange, 'id'>>) => string | null;
  removeIpamRange: (id: string) => void;
  /** The hierarchy and the routing tables. */
  addIpamContainer: (container: Omit<IpamContainer, 'id'>) => string | null;
  updateIpamContainer: (id: string, patch: Partial<Omit<IpamContainer, 'id'>>) => string | null;
  removeIpamContainer: (id: string) => void;
  addIpamVrf: (vrf: Omit<IpamVrf, 'id'>) => string | null;
  updateIpamVrf: (id: string, patch: Partial<Omit<IpamVrf, 'id'>>) => string | null;
  removeIpamVrf: (id: string) => string | null;
  /** A site or a tenant — the same shape, kept as two lists. `id`
   *  null adds one. Returns why it could not be saved, or null. */
  saveIpamPlace: (kind: 'site' | 'tenant', id: string | null, place: { name: string; note?: string }) => string | null;
  /** Removes it, and every subnet and address naming it is left with none. */
  removeIpamPlace: (kind: 'site' | 'tenant', id: string) => void;
  /** The operator's own fields. `id` null adds one. */
  saveIpamField: (id: string | null, draft: CustomFieldDraft) => string | null;
  /** Removes the field and every value anybody put in it. */
  removeIpamField: (id: string) => void;
  /** One subnet becomes several, or several become one. Both take the
   *  plan they were shown, so what is committed is what was reviewed. */
  splitIpamSubnet: (cidr: string, vrfId: string, into: number) => string | null;
  mergeIpamSubnets: (cidrs: [string, string], vrfId: string, into: string) => string | null;
  /** Edit a device's own address from the register, on whichever page
   *  the device is drawn. Writes through to the device; one undo step. */
  editDeviceAddress: (
    nodeId: string,
    addressId: string | undefined,
    patch: { label?: string; address?: string; interfaceLabel?: string; mac?: string; hostname?: string },
  ) => string | null;
  addRack: (name: string, units: number) => string | null;
  updateRack: (id: string, patch: Partial<Omit<Rack, 'id' | 'items'>>) => string | null;
  /** Rows and positions read off the floor, one undo step. */
  renumberRacks: (patches: readonly { id: string; row: string; position: string }[]) => void;
  removeRack: (id: string) => void;
  placeInRack: (nodeId: string, rackId: string, u: number, face?: RackFace) => string | null;
  /** A mounted device given a new height, its bottom at `u`, when the
   *  space is free; the reason it cannot be otherwise. */
  resizeInRack: (nodeId: string, rackId: string, u: number, units: number, face?: RackFace) => string | null;
  takeOutOfRack: (nodeId: string) => void;
  setRackDetails: (nodeId: string, patch: { rackFace?: RackFace; rackDepth?: 'full' | 'half'; rackSide?: 'left' | 'right'; airflow?: Airflow; powerW?: number; weightKg?: number; rackColour?: string; depthMm?: number; powerFeeds?: { pduId: string; outlet: number }[] }) => string | null;
  /** Furniture on a rack. Each returns why it could not, or null. */
  addFurniture: (rackId: string, kind: FurnitureKind, label?: string, units?: number, u?: number, face?: RackFace) => string | null;
  updateFurniture: (rackId: string, itemId: string, patch: Partial<Omit<RackFurniture, 'id' | 'kind'>>) => string | null;
  placeFurniture: (rackId: string, itemId: string, u: number, face?: RackFace) => string | null;
  /** A rack item moved to another rack, whole and as one change: the same
   *  item with its note, its figures, its colour, its outlets and what
   *  feeds it, at a new U. */
  moveFurniture: (fromRackId: string, itemId: string, toRackId: string, u: number, face?: RackFace) => string | null;
  removeFurniture: (rackId: string, itemId: string) => void;
  /** A copy of a rack — its size, place, limits and furniture with
   *  new ids, under the next free name — beside it. Returns the copy's id. */
  duplicateRack: (id: string) => string | null;
  /** Several boxes at once — devices and furniture together — in one undo step. */
  shiftInRack: (rackId: string, ids: readonly string[], delta: number) => string | null;
  closeGapsInRack: (rackId: string, ids: readonly string[]) => string | null;
  takeOut: (ids: readonly string[]) => void;
  pasteLayout: (rackId: string, layout: RackLayout) => string;
  /** Templates. */
  addTemplate: (t: DeviceTemplate) => string | null;
  removeTemplate: (id: string) => void;
  applyTemplate: (nodeId: string, t: DeviceTemplate) => string | null;
  /** Every device with no height whose model an imported template names
   *  exactly takes that template's rack fields, as one undo step. Says how
   *  many were filled, which models matched nothing, how many devices
   *  without a height name no model, and which placed devices the height
   *  would not fit where they are. */
  fillHeightsFromTemplates: () => { filled: number; unmatched: { label: string; model: string }[]; noModel: number; blocked: { label: string; problem: string }[] };
  /** Stacks. */
  addStack: (stack: Omit<Stack, 'id'>) => string | null;
  updateStack: (id: string, patch: Partial<Omit<Stack, 'id'>>) => string | null;
  removeStack: (id: string) => void;
  buildRacksFromDevices: () => { racks: number; placed: number; full: string[] };
  restoreRecovery: () => void;
  discardRecovery: () => void;
  arrange: (
    ids: string[],
    how: 'left' | 'centre' | 'right' | 'top' | 'middle' | 'bottom' | 'across' | 'down',
  ) => number;
  onEdgesChange: (changes: EdgeChange<TopoEdge>[]) => void;
  addNode: (node: TopoNode) => void;
  addEdge: (edge: TopoEdge) => void;
  updateNodeData: (id: string, patch: Partial<DeviceNodeData & NoteNodeData>) => void;
  /** The same change applied to many nodes as one undoable step. Applying it
   *  node by node would leave forty entries in the undo history for one
   *  action, and undoing would then have to be pressed forty times. */
  /** One change to several links, as one undo step. */
  updateManyEdgeData: (ids: string[], patch: Partial<LinkData>, label?: string) => void;
  /** Every link on the page back to the page's default path, with
   *  no hand-drawn route, pinned end or moved label left; one undo step.
   *  Returns how many links were touched. */
  rerouteAll: () => number;
  /** A device's or link's comments, as one undo step. */
  setComments: (objectId: string, threads: CommentThread[], label: string) => void;
  updateManyNodeData: (
    ids: string[],
    patch: Partial<DeviceNodeData & NoteNodeData>,
    label?: string,
  ) => void;
  /** Rewrites each selected node's data from its own current value, for
   *  changes that are not the same everywhere — adding a tag to nodes that
   *  have different tags already. */
  mapManyNodeData: (
    ids: string[],
    change: (data: DeviceNodeData & NoteNodeData) => Partial<DeviceNodeData & NoteNodeData>,
    label?: string,
    /** When given, repeated changes with the same key in quick succession
     *  are one step, as typing in one field is: a colour dragged across
     *  its picker sends a change for every colour it passes. */
    burst?: string,
  ) => void;
  updateEdgeData: (id: string, patch: Partial<LinkData>) => void;
  /** Moves one end of a link to another device, as one undoable step.
   *  The moved end forgets what described the old device — its port label, its
   *  hand-placed anchor and where its port label sat. A link to itself, or to
   *  a device that is not on the page, is refused. */
  reconnectEdge: (id: string, which: 'source' | 'target', nodeId: string, anchor?: { x: number; y: number }) => void;
  deleteSelected: () => void;
  select: (nodeId: string | null, edgeId: string | null) => void;

  upsertProbe: (probe: Probe) => void;
  /** Applies one timing policy to every check in the project. */
  setProbeTiming: (intervalSeconds: number, failureThreshold: number) => number;
  removeProbe: (probeId: string) => void;
  probesFor: (objectId: string) => Probe[];
  nodeStatus: (nodeId: string) => HealthStatus;
  linkStatus: (edgeId: string) => HealthStatus;

  commit: (label?: string) => void;
  /** A step for an edit made by hand to one thing (`key` names it). Edits
   *  to the same thing in quick succession are one step. */
  commitEdit: (key: string) => void;
  /** The same as `updateNodeData`, `updateEdgeData`, `upsertProbe` and
   *  `removeProbe`, as a person's edit: each is a step to undo, and typing
   *  in one field is one. The plain ones take no step, for the program's
   *  own writes and for callers that take theirs. */
  editNodeData: Store['updateNodeData'];
  editEdgeData: Store['updateEdgeData'];
  editProbe: Store['upsertProbe'];
  dropProbe: Store['removeProbe'];
  undo: () => void;
  redo: () => void;

  startValidation: () => Promise<void>;
  stopValidation: () => Promise<void>;
  applyEngineEvent: (payload: unknown) => void;
  testNow: (probe: Probe) => Promise<ProbeResultDto>;
  loadEvents: () => Promise<void>;

  setSettings: (patch: Partial<AppSettings>) => void;
  /** A terminal preference, remembered on this machine. */
  setTerminalSettings: (patch: Partial<TerminalSettings>) => void;
  loadSettings: () => Promise<void>;
  /** Asks the update address for a newer release — one request, now. `automatic` marks
   *  the check made at start under the setting, whose failures are not
   *  shown: nobody pressed anything. */
  checkForUpdate: (automatic?: boolean) => Promise<void>;
  /** Downloads and installs the release the last check found, then
   *  restarts. Only returns on failure. */
  installUpdate: () => Promise<void>;
  /** The at-start check, on or off, kept on this machine. */
  setUpdateCheckOnStart: (on: boolean) => Promise<void>;
  /** At start: checks only if the setting is on. Otherwise sends nothing. */
  startupUpdateCheck: () => Promise<void>;
  /** At start: opens the welcome if this install has not seen it. */
  startupWelcome: () => Promise<void>;
  /** Opens the welcome again, from Help or the start screen. */
  showWelcome: () => void;
  /** Closes the welcome and marks it seen. `updateCheck` is the answer
   *  to its update question: true turns the at-start check on, and
   *  anything else leaves the setting as it was. */
  closeWelcome: (updateCheck?: boolean) => Promise<void>;
  chooseFolder: (which: 'backupFolder' | 'exportFolder') => Promise<string | null>;
  clearFolder: (which: 'backupFolder' | 'exportFolder') => Promise<void>;
  loadIconLibrary: (dir: string) => Promise<void>;
  /** Says what an imported icon stands for, or forgets it with null. */
  setIconClass: (iconId: string, cls: DeviceType | null) => void;
  /** Draws every device of `type` on the page with the icon, as one undo
   *  step. Returns how many devices changed. */
  applyIconToType: (iconId: string, type: DeviceType, label: string) => number;
  ensureNodeCheck: (id: string) => void;
  clearIconLibrary: () => Promise<void>;
  /** Permanent — restored only by reinstalling the app. Refreshes
   *  the bundled shape list afterward, so the palette drops that pack's
   *  shapes without needing a restart. */
  /** Hides the pack and deletes its files where it can. Permanent either way;
   *  see the status message for whether the space came back. */
  removeStencilPack: (name: string) => Promise<void>;
  /** Captures a device already on the canvas as a new shape in this
   *  project's own library, so it can be dragged onto the canvas
   *  again — customisation and all — without repeating it. */
  saveCustomShape: (nodeId: string, name: string) => void;
  /** Only from this project's own library — undoable, unlike removing a
   *  stencil pack, since nothing was deleted from disk. */
  removeCustomShape: (id: string) => void;
  setCanvas: (patch: Partial<ProjectPage['canvas']>) => void;
  /** One page's links replaced as one undo step — the page named, not the
   *  one in front, because what replaces them may have taken a while. */
  setPageEdges: (pageId: string, edges: TopoEdge[], label: string) => void;
  /** How links on this diagram are drawn by default — every page, since a
   *  diagram whose pages disagree about it is nobody's intent. */
  setDefaultLinkStyle: (style: LinkStyleDefaults) => void;
  setPanelOpen: (open: boolean) => void;
  setPaletteOpen: (open: boolean) => void;
  setInspectorOpen: (open: boolean) => void;
  setStatusMessage: (msg: string | null) => void;
}

/** How many results the live sparkline shows. */
const RECENT_SAMPLES = 120;

export const emptyDocument = (): ProjectDocument => {
  const id = uid();
  const page = newPage('Page 1', id);
  // A new project starts with the usual views, all empty.
  page.canvas = { ...page.canvas, layers: standardLayers(uid) };
  return {
    pages: [page],
    activePageId: id,
    probes: [],
  };
};

/** At least two hundred steps, and they outlive closing the app. */
export const HISTORY_LIMIT = 200;
/** How long between two edits of the same thing before the second is a
 *  step of its own: typing is one edit, a second thought is another. */
const EDIT_BURST_MS = 2_000;
/** The edit in progress, if the last step taken was one: what was being
 *  edited, when it was last touched, and the step it took. */
let lastEdit: { key: string; at: number; top: unknown } | null = null;

/** The most devices a force-directed layout is run on at once. */
export const FORCE_LAYOUT_LIMIT = 1500;

/**
 * Per-machine view preferences: which panels are open.
 *
 * localStorage is the right home for these — unlike the icon library folder,
 * which the backend also reads and so belongs in the database. Nothing outside
 * this file reads them, they are meaningless on another machine, and losing
 * them costs a click.
 */
/** Whether two lists hold the same ids in the same order. */
function sameList(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

function viewPref(key: string, fallback = true): boolean {
  try {
    const v = localStorage.getItem(`corelens.view.${key}`);
    return v === null ? fallback : v === '1';
  } catch {
    return fallback;
  }
}

/** The register's hidden columns, remembered for this machine. */
function readHiddenColumns(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem('corelens.view.registerHiddenColumns') ?? '[]');
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

/** The remembered clock, defaulting to the DTG this was built around. */
function readTimeFormat(): TimeFormat {
  try {
    const v = localStorage.getItem('corelens.view.timeFormat');
    const allowed: TimeFormat[] = ['dtg-zulu', 'dtg-local', 'local-24', 'local-12'];
    return allowed.includes(v as TimeFormat) ? (v as TimeFormat) : 'dtg-zulu';
  } catch {
    return 'dtg-zulu';
  }
}

function rememberView(key: string, open: boolean): void {
  try {
    localStorage.setItem(`corelens.view.${key}`, open ? '1' : '0');
  } catch {
    /* private mode, or storage disabled — the panel just reopens next time */
  }
}

/** The group a node belongs to, if any. */
function groupOf(node: TopoNode | undefined): string | undefined {
  return (node?.data as { groupId?: string } | undefined)?.groupId;
}

/**
 * Applies React Flow's changes, then carries the rest of a group along.
 *
 * A group is drawn as nothing at all — it is a device and the notes that
 * explain it staying together, not a box around them. So the only place it
 * exists is here: when one member is dragged, its companions move by the same
 * delta.
 *
 * Members React Flow already moved are skipped. Dragging a multi-selection
 * emits a position change per node, and moving those again would send anything
 * both selected and grouped twice as far.
 */
export function moveGroups(changes: NodeChange<TopoNode>[], before: TopoNode[]): TopoNode[] {
  const after = applyNodeChanges(changes, before) as TopoNode[];

  // A corner pulled is not a move. Pulled by its top or left edge, a shape
  // has a new corner, which arrives as a new position beside the new size:
  // taken for a move, it carried a section's contents, and a grouped
  // device's companions, along with the corner.
  const resized = new Set<string>();
  for (const c of changes) if (c.type === 'dimensions' && c.resizing) resized.add(c.id);

  const deltas = new Map<string, { dx: number; dy: number }>();
  const movedItself = new Set<string>();
  for (const c of changes) {
    if (c.type !== 'position' || !c.position) continue;
    movedItself.add(c.id);
    if (resized.has(c.id)) continue;
    const was = before.find((n) => n.id === c.id);
    const groupId = groupOf(was);
    if (!was || !groupId || deltas.has(groupId)) continue;
    deltas.set(groupId, {
      dx: c.position.x - was.position.x,
      dy: c.position.y - was.position.y,
    });
  }
  // A section carries whatever is standing in it. Membership is geometric and
  // recomputed, so nothing has to be re-assigned when a device is dragged into
  // one — and a device dragged out is simply out.
  const dragged: { id: string; dx: number; dy: number }[] = [];
  for (const c of changes) {
    if (c.type !== 'position' || !c.position || resized.has(c.id)) continue;
    const was = before.find((n) => n.id === c.id);
    if (!was) continue;
    dragged.push({
      id: c.id,
      dx: c.position.x - was.position.x,
      dy: c.position.y - was.position.y,
    });
  }
  const fromZones = zoneDeltas(dragged, before);

  if (deltas.size === 0 && fromZones.size === 0) return after;

  return after.map((n) => {
    if (movedItself.has(n.id)) return n;
    const groupId = groupOf(n);
    const d = (groupId ? deltas.get(groupId) : undefined) ?? fromZones.get(n.id);
    // A locked companion stays put, the same as it would under its own drag.
    if (!d || (n.data as { locked?: boolean }).locked) return n;
    return { ...n, position: { x: n.position.x + d.dx, y: n.position.y + d.dy } };
  });
}

/** What was copied. Kept while the project is open and dropped when it is
 *  closed: a copy is one project's devices, with their names and addresses,
 *  and nothing of one project is carried into another. */
let clipboard: Clipping | null = null;
/** The copy as it was taken, which pasting never moves on — paste in
 *  place always puts it back where it came from, however many pastes since. */
let copiedAt: Clipping | null = null;

/**
 * Everything in the window that was about the project just closed, back to
 * how a fresh window has it: the results of its runs, its job strip, what
 * was asked of its path tools, a drawer pinned on one of its findings, the
 * status line. Each of these names a customer's devices, and none of it may
 * be on screen — or handed to a panel — when another project opens.
 * `store.leaving.test.ts` holds the list against the store's own state.
 */
const LEFT_WITH_THE_PROJECT = () => ({
  jobs: [],
  drawer: null,
  drawerPinned: false,
  editingNodeId: null,
  canvasHighlight: null,
  highlightOwner: null,
  diagnosis: null,
  exportVendorSafe: false,
  canvasPath: null,
  requestedSeed: null,
  tracertRun: { busy: false, began: null, fromDevice: false, hops: null, complete: true, ran: null, problem: null, hadPrevious: false, changed: [] },
  collectionRun: { busy: false, live: [], finished: null },
  backupHandover: null,
  pathQuestion: { to: '', app: '', protocol: 'tcp' as const, port: '', vrf: '' },
  whereIsRequest: null,
  terminalConnectRequest: null,
  revealRequest: null,
  statusMessage: null,
  elkBusy: false,
  panelRequest: null,
  dockFilterRequest: null,
  pendingCrawlResult: null,
  discoverRun: null,
  discoverDevices: null,
  canvasFilter: null,
  collapsed: [],
  autoCollapsed: [],
  foldedGroups: [],
  drill: [],
  focus: null,
  inkDraft: null,
  // What the assistant was asked about this project. A diagnosis asked
  // for from a device stayed here and started again by itself when the
  // next project opened; a question in hand named this project's device
  // in the next one's chat; a change waiting was still up for approval.
  diagnoseOpen: false,
  diagnoseRequest: null,
  aiChatContext: null,
  aiChatDraft: null,
  aiChatAsk: null,
  aiChanges: {},
  approvalOpen: null,
  investigations: NO_INVESTIGATIONS,
  // A save refused in this project is this project's question.
  saveConflict: null,
});

/** Every device on every page, as a rack sees it. */
function rackables(doc: ProjectDocument): Rackable[] {
  return allNodes(doc)
    .filter((n) => n.type === 'device')
    .map((n) => rackableOf(n.id, n.data as DeviceNodeData));
}

const sameRack = (a: string | undefined, b: string) => (a ?? '').trim().toLowerCase() === b.trim().toLowerCase();

function rackNameProblem(racks: readonly Rack[], name: string): string | null {
  if (!name) return 'A rack needs a name.';
  if (racks.some((r) => sameRack(r.name, name))) return `There is already a rack called ${name}.`;
  return null;
}

function rackUnitsProblem(units: number): string | null {
  return Number.isInteger(units) && units >= 1 && units <= MAX_RACK_UNITS ? null : `A rack is 1 to ${MAX_RACK_UNITS}U.`;
}

/** Patches devices' data wherever they are drawn, by id. Pages with none of
 *  them keep their objects. */
/** A planned set of moves in one rack — devices and furniture — applied as one commit. */
function applyMoves(
  get: () => Store,
  set: (fn: (s: Store) => Partial<Store>) => void,
  rackId: string,
  plan: (rack: Rack, all: Rackable[]) => { moves: { id: string; u: number }[] } | { problem: string },
  what: string,
): string | null {
  const doc = get().doc;
  const rack = (doc.racks ?? []).find((r) => r.id === rackId);
  if (!rack) return 'That rack is no longer there.';
  const result = plan(rack, [...rackables(doc), ...furnitureRackables(rack)]);
  if ('problem' in result) return result.problem;
  if (result.moves.length === 0) return null;
  const furnitureIds = new Set((rack.items ?? []).map((f) => f.id));
  const deviceMoves = new Map(result.moves.filter((m) => !furnitureIds.has(m.id)).map((m) => [m.id, { rackU: m.u }]));
  const itemMoves = new Map(result.moves.filter((m) => furnitureIds.has(m.id)).map((m) => [m.id, m.u]));
  get().commit(what);
  set((s) => ({
    doc: {
      ...patchDevices(s.doc, deviceMoves),
      racks: (s.doc.racks ?? []).map((r) => (r.id === rackId ? { ...r, items: (r.items ?? []).map((f) => (itemMoves.has(f.id) ? { ...f, u: itemMoves.get(f.id) } : f)) } : r)),
    },
    dirty: true,
  }));
  return null;
}

function patchDevices(doc: ProjectDocument, patches: ReadonlyMap<string, Partial<DeviceNodeData>>): ProjectDocument {
  if (patches.size === 0) return doc;
  return {
    ...doc,
    pages: doc.pages.map((p) =>
      p.nodes.some((n) => patches.has(n.id))
        ? {
            ...p,
            nodes: p.nodes.map((n) => {
              const patch = patches.get(n.id);
              if (!patch || n.type !== 'device') return n;
              const data = { ...n.data, ...patch } as Record<string, unknown>;
              // An undefined in a patch means "remove", not "store undefined".
              for (const k of Object.keys(patch)) if (data[k] === undefined) delete data[k];
              return { ...n, data } as TopoNode;
            }),
          }
        : p,
    ),
  };
}

/**
 * The one object the inspector shows, brought into line with the marks the
 * canvas keeps on the objects themselves.
 *
 * A click names an object; a box, a lasso and Ctrl+click only change the
 * marks. Left alone, the name went stale: the inspector showed, and edited,
 * a device that was no longer the one highlighted. So when the marks change
 * and the named object is not among the marked, the name follows them: the
 * single marked object, or nobody when there are several or none.
 */
function namedFromMarks(doc: ProjectDocument, s: { selectedNodeId: string | null; selectedEdgeId: string | null }): { selectedNodeId: string | null; selectedEdgeId: string | null } | Record<string, never> {
  const page = activePage(doc);
  const nodes = page.nodes.filter((n) => n.selected);
  const edges = page.edges.filter((e) => e.selected);
  const named = s.selectedNodeId ?? s.selectedEdgeId;
  const stillMarked = nodes.some((n) => n.id === s.selectedNodeId) || edges.some((e) => e.id === s.selectedEdgeId);
  // Named and marked, alone: as it should be.
  if (named && stillMarked && nodes.length + edges.length === 1) return {};
  if (nodes.length + edges.length === 1) return { selectedNodeId: nodes[0]?.id ?? null, selectedEdgeId: edges[0]?.id ?? null };
  // Several marked, or none: the inspector's own several-objects view, or nothing.
  if (!named) return {};
  return { selectedNodeId: null, selectedEdgeId: null };
}

/**
 * The named object after a step back or forward. The pages come back with
 * the marks they had, so where the step moved the marks, changed the page
 * or took the named object away, the name follows the marks as above.
 * Where it did none of these the name stays: an object named from a list
 * and never marked is still the one being edited after its edit is undone.
 */
function namedAfterStep(before: ProjectDocument, after: ProjectDocument, s: { selectedNodeId: string | null; selectedEdgeId: string | null }): ReturnType<typeof namedFromMarks> {
  const marks = (doc: ProjectDocument): string => {
    const page = activePage(doc);
    return [...page.nodes.filter((n) => n.selected).map((n) => `n ${n.id}`), ...page.edges.filter((e) => e.selected).map((e) => `e ${e.id}`)].join('\n');
  };
  const page = activePage(after);
  const gone =
    (s.selectedNodeId !== null && !page.nodes.some((n) => n.id === s.selectedNodeId)) ||
    (s.selectedEdgeId !== null && !page.edges.some((e) => e.id === s.selectedEdgeId));
  if (!gone && before.activePageId === after.activePageId && marks(before) === marks(after)) return {};
  return namedFromMarks(after, s);
}

/** A section given the place and size a layout's refit worked out for it. */
function withFrame(n: TopoNode, frames: ReadonlyMap<string, { x: number; y: number; width: number; height: number }>): TopoNode {
  const f = frames.get(n.id);
  return f ? ({ ...n, position: { x: f.x, y: f.y }, width: f.width, height: f.height } as TopoNode) : n;
}

/** Adds a paste to the open page, selected and with nothing else selected, so
 *  it can be dragged into place straight away. */
function placePaste(set: (fn: (s: Store) => Partial<Store>) => void, fresh: Clipping): void {
  set((state) => ({
    doc: withPage(state.doc, {
      nodes: [
        ...activePage(state.doc).nodes.map((n) => (n.selected ? { ...n, selected: false } : n)),
        ...fresh.nodes,
      ],
      // The links let go of too: a box marks the links between what it
      // catches, and one still marked went with the paste at the next Delete.
      edges: [...activePage(state.doc).edges.map((e) => (e.selected ? { ...e, selected: false } : e)), ...fresh.edges],
    }),
    dirty: true,
    selectedNodeId: fresh.nodes.length === 1 ? fresh.nodes[0]!.id : null,
    selectedEdgeId: null,
  }));
}

/**
 * Crash recovery.
 *
 * Edits are already saved for real 2.5 seconds after they stop, so the slot
 * here covers only the window that save can miss: the app dying mid-edit, or
 * the machine going down before the debounce fires. Written every minute, on
 * the way out, and before a rearrangement of the whole page is drawn (see
 * `applyRearranged`); offered back only when it is newer than the last real
 * save — an old slot is stale, not a recovery.
 */
const recoveryKey = (id: string) => `corelens.recovery.${id}`;
let recoveryTimer: ReturnType<typeof setInterval> | null = null;
let recoveryUnload: (() => void) | null = null;
/** The document the slot was last written with, so the same one is not
 *  written out again minute after minute. */
let recoveryHolds: { id: string; document: ProjectDocument } | null = null;
/** Calls off a write of the slot that is waiting for a pause. */
let recoveryWaiting: (() => void) | null = null;

// A project kept in the company folder: the shared copy's `updatedAt`
// this machine last saw, and the minute-by-minute refresh of its lock.
let keptSeenAt: number | null = null;
/** The stamp of the open project as it is stored on this machine: what
 *  this window last read or wrote, and the only copy its saves may replace.
 *  Kept apart from `meta.updatedAt`, which takes a save's stamp only when
 *  the whole save, the shared folder included, is back. */
let storedAt: { id: string; at: number } | null = null;
/** The write of the project to the database that is under way, if one
 *  is: one at a time. Two sent together could arrive in either order, and
 *  the second would then find a copy it had not read: its own window's. */
let writing: Promise<void> | null = null;
/** The write of the open project's shared copy that is under way, if one
 *  is: one at a time, and apart from `writing`, so a save to this machine
 *  never waits on a share. Two sent together both named the copy from
 *  before either, and the second was told it had replaced a colleague's. */
let keeping: Promise<void> | null = null;
/** The second try of an autosave that could not be written. */
let autosaveRetry: ReturnType<typeof setTimeout> | null = null;
const AUTOSAVE_RETRY_MS = 10_000;

/** The reason of the failed autosave the status line gives, while one is
 *  owed a second try; and how many in a row have failed. */
let autosaveSaid: { reason: unknown } | null = null;
let autosaveFailures = 0;

function stopAutosaveRetry(): void {
  if (autosaveRetry) clearTimeout(autosaveRetry);
  autosaveRetry = null;
  autosaveSaid = null;
  autosaveFailures = 0;
}

/**
 * Whether a save's rejection is the failed autosave the store has already
 * put in the status line and will try again. Whoever started an autosave
 * and has nothing else to do about its failure asks this, so that it is
 * said once; any other rejection is still theirs to report.
 */
export function autosaveFailureSaid(reason: unknown): boolean {
  return autosaveSaid !== null && Object.is(autosaveSaid.reason, reason);
}

/**
 * Tries an autosave again after a pause. The autosave is armed by a save
 * coming back or by the first unsaved edit; one that failed leaves neither,
 * so without this nothing was saved again until somebody pressed for it.
 * A try that fails arms the next one through the same path.
 */
function retryAutosave(get: () => Store, id: string, reason: unknown): void {
  if (autosaveRetry) clearTimeout(autosaveRetry);
  autosaveSaid = { reason };
  // The app's log is told of the first in a row, not of every try.
  autosaveFailures += 1;
  if (autosaveFailures === 1) reportBoundaryError('autosave', reason);
  autosaveRetry = setTimeout(() => {
    autosaveRetry = null;
    const now = get();
    if (now.meta?.id !== id || !now.dirty || now.viewOnly) {
      stopAutosaveRetry();
      return;
    }
    void now.saveProject({ auto: true }).catch((err: unknown) => {
      if (!autosaveFailureSaid(err)) throw err;
    });
  }, AUTOSAVE_RETRY_MS);
}
/** Whoever is waiting on the answer to `copyQuestion`. */
let answerCopy: ((use: 'local' | 'shared') => void) | null = null;

/** Asks which of a kept project's two copies to open, and waits. */
function askWhichCopy(set: (patch: Partial<Store>) => void, question: NonNullable<Store['copyQuestion']>): Promise<'local' | 'shared'> {
  return new Promise((resolve) => {
    answerCopy = resolve;
    set({ copyQuestion: question });
  });
}

/**
 * The shared copy of a kept project, read as this project and no other,
 * and what reading it made stricter in the project's workspace here, to
 * be said: the copy's content lands in that workspace whichever copy is
 * kept as the project, so the backend first makes it at least as strict
 * as the one the copy was kept from.
 */
async function readSharedCopy(get: () => Store, id: string): Promise<{ pkg: ProjectPackage; stricter: string | null; workspaceId: string }> {
  const { text, placed } = await ipc.readKeptProject(id);
  const to = get().workspaceTree.workspaces.find((w) => w.id === placed.workspaceId)?.name ?? placed.workspaceId;
  const said = [placed.madeLocalOnly ? t('shared.copy.madeLocalOnly', { to }) : null, placed.keptAssistantsOut ? t('shared.copy.keptAssistantsOut', { to }) : null].filter(Boolean);
  const stricter = said.length ? said.join(' ') : null;
  const shared = JSON.parse(text) as Partial<ProjectPackage>;
  if (shared?.meta?.id !== id || !shared.document) throw new Error('it is not this project');
  return { pkg: { meta: shared.meta, documentVersion: shared.documentVersion ?? 1, document: shared.document }, stricter, workspaceId: placed.workspaceId };
}

/** Two notices as one status line. */
const andThen = (first: string | null, then: string | null): string | null => (first && then ? `${first} ${then}` : (first ?? then));

/**
 * Keeps a copy that is not going to be the open one as a project of its
 * own, on this machine only, and gives back the name it was kept under.
 * Whichever of two copies is chosen, the work in the other is still there.
 *
 * `workspaceId` is the project's workspace as the backend gave it, where
 * it did: a shared copy's content goes into the workspace the backend made
 * at least as strict as the copy, never into one guessed from the page's
 * cached list, which can be stale or, failed to load, empty (and so
 * Unassigned).
 */
async function keepAside(get: () => Store, pkg: ProjectPackage, which: 'local' | 'shared' | 'window' | 'unsaved', workspaceId?: string): Promise<string> {
  const now = Date.now();
  const meta: ProjectMeta = { ...pkg.meta, id: uid(), name: asideName(pkg.meta.name, which, when, pkg.meta.updatedAt), createdAt: now, updatedAt: now, archived: false };
  const copy = JSON.parse(JSON.stringify(pkg.document)) as ProjectDocument;
  if (Array.isArray(copy.probes)) copy.probes = copy.probes.map((p) => ({ ...p, projectId: meta.id }));
  // Beside the project it is a copy of, in its workspace and its folder.
  await ipc.saveProject({ meta, documentVersion: pkg.documentVersion ?? 1, document: copy }, null, workspaceId ?? get().workspaceTree.placement[pkg.meta.id] ?? null);
  const folder = get().folderTree.placement[pkg.meta.id];
  if (folder) await ipc.moveProjectToFolder(meta.id, folder).catch(() => undefined);
  return meta.name;
}
let lockTimer: ReturnType<typeof setInterval> | null = null;
const when = (ms: number) => new Date(ms).toLocaleString();

function stopWatchingLock(): void {
  if (lockTimer) clearInterval(lockTimer);
  lockTimer = null;
}

/** Takes or refreshes this machine's lock, and keeps the banner honest
 *  about whose it is; then again every minute while the project is open. */
async function watchLock(get: () => Store, set: (patch: Partial<Store>) => void, id: string): Promise<void> {
  stopWatchingLock();
  const refresh = async () => {
    if (get().meta?.id !== id || !get().settings.projectFolder) return;
    const lock = await ipc.keepProjectLock(id).catch(() => null);
    set({ sharedNotice: heldBy(lock, when) });
  };
  await refresh();
  lockTimer = setInterval(() => void refresh(), 60_000);
}

/** Writes the slot: the open document while it has unsaved work or, given
 *  one, a document that is about to become the open one. Returns whether it
 *  was written. */
function writeRecovery(get: () => Store, about?: ProjectDocument): boolean {
  const { meta, doc, dirty, recovery } = get();
  // Unsaved work from before a crash is on offer and not yet answered:
  // the slot holds it, and is not written over until it is.
  if (!meta || (!dirty && !about) || recovery) return false;
  const document = about ?? doc;
  // The slot holds this very document already: not written out again.
  if (recoveryHolds?.id === meta.id && recoveryHolds.document === document) return true;
  try {
    // A picture many devices carry is written once (`keptJson`): written
    // once per device, a page of devices drawn with stencils did not fit.
    localStorage.setItem(recoveryKey(meta.id), keptJson({ savedAt: Date.now(), document }));
    recoveryHolds = { id: meta.id, document };
    return true;
  } catch {
    /* storage full or blocked — the debounced real save still runs */
    return false;
  }
}

/**
 * Applies a rearrangement of the whole page: an arrangement that moves
 * every device, a re-routing that redraws every link.
 *
 * Drawing one is the heaviest thing the window does, every device and
 * every link at once, and a window that does not survive it (the system
 * ends a page that takes more memory than it allows) loses whatever was
 * not yet saved; the slot's own timer can be a minute behind. So the
 * result is in the slot before the page is told of it, whatever is
 * driving the page: a later save clears it as it clears any other.
 */
function applyRearranged(get: () => Store, set: (patch: Partial<Store>) => void, rearranged: (state: Store) => ProjectDocument): void {
  if (get().refuseViewOnly()) return;
  const doc = rearranged(get());
  writeRecovery(get, doc);
  set({ doc, dirty: true });
}

function clearRecovery(id: string): void {
  if (recoveryHolds?.id === id) recoveryHolds = null;
  try {
    localStorage.removeItem(recoveryKey(id));
  } catch {
    /* nothing to clear */
  }
}

function readRecovery(id: string): { savedAt: number; document: ProjectDocument } | null {
  try {
    const raw = localStorage.getItem(recoveryKey(id));
    if (!raw) return null;
    const slot = parseKept(raw) as { savedAt?: number; document?: ProjectDocument };
    // A slot written has no `pages` — pre-migration shape, and
    // restoreRecovery merges this straight onto emptyDocument() without
    // running migrateDocument. Discarding it here is the same "old slot is
    // stale" rule this function already applies to time, applied to shape.
    if (typeof slot.savedAt !== 'number' || !slot.document?.pages) return null;
    return { savedAt: slot.savedAt, document: slot.document };
  } catch {
    return null;
  }
}

/**
 * One undo step: the document's parts as they are, shared rather than
 * copied.
 *
 * Every change to the document already replaces what it changes and keeps the
 * rest, so an entry can hold the same objects the document does and two hundred
 * steps cost little more than one diagram — a deep copy per step made two
 * hundred steps of a large diagram hundreds of megabytes. The price is that
 * nothing may edit a document object in place; in development every entry is
 * frozen, so anything that tries fails loudly in the harnesses instead of
 * quietly rewriting history.
 */
/** Drops fields that are undefined or blank, so clearing a name in a form
 *  leaves the record without one rather than carrying an empty string that
 *  then renders as a named-nothing row. */
/** The same, minus the fields a record always writes explicitly. */
/** A register record as its history should describe it — a site by
 *  name, a linked device by what the diagram calls it, each custom field
 *  under its own name — rather than as ids nobody can read. */
function readable(record: object, doc: ProjectDocument): Record<string, unknown> {
  const nodes = allNodes(doc);
  return auditView(record as Record<string, unknown>, doc.ipam, (id) => {
    const label = (nodes.find((n) => n.id === id)?.data as { label?: string } | undefined)?.label;
    return label?.trim() || undefined;
  });
}

function extras<T extends Record<string, unknown>>(from: T, ...drop: (keyof T)[]): Partial<T> {
  const rest = { ...from };
  for (const k of drop) delete rest[k];
  return clean(rest);
}

function clean<T extends Record<string, unknown>>(patch: T | undefined): Partial<T> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(patch ?? {})) {
    if (v === undefined || v === null) continue;
    if (typeof v === 'string' && !v.trim()) continue;
    out[k] = typeof v === 'string' ? v.trim() : v;
  }
  return out as Partial<T>;
}

function snapshot(doc: ProjectDocument): HistoryEntry {
  const entry: HistoryEntry = {
    pages: doc.pages,
    activePageId: doc.activePageId,
    probes: doc.probes,
    customShapes: doc.customShapes,
    ipam: doc.ipam,
    racks: doc.racks,
    stacks: doc.stacks,
    deviceTemplates: doc.deviceTemplates,
    intentRules: doc.intentRules,
    assertions: doc.assertions,
    lifecycle: doc.lifecycle,
  };
  if (import.meta.env.DEV) deepFreeze(entry);
  return entry;
}

function deepFreeze(value: unknown, seen = new WeakSet<object>()): void {
  if (!value || typeof value !== 'object' || seen.has(value)) return;
  seen.add(value);
  Object.freeze(value);
  for (const v of Object.values(value)) deepFreeze(v, seen);
}


/** The ELK layout running now, so it can be stopped. */
let elkStop: AbortController | null = null;

/** How an ELK layout ended, for the status line. */
export interface ElkLayoutOutcome {
  outcome: 'done' | 'busy' | 'tooMany' | 'stopped' | 'timeout' | 'changed' | 'failed' | 'noRoom';
  moved: number;
  tiers: number;
  locked: number;
  pinned: number;
  scope: 'selection' | 'page';
  sections?: number;
  sites?: number;
  limit?: number;
  count?: number;
  seconds?: number;
  error?: string;
  /** Links crossing in the result, and in what Arrange by layer would have
   *  made of the same devices. */
  crossings?: number;
  layerCrossings?: number;
  /** ELK's own order crossed more links than Arrange by layer's, and ELK
   *  run again in that order did better. */
  reordered?: boolean;
}

/** Whether two versions of a page have the same nodes in the same places
 *  and the same links: selecting something does not count as a change. */
function samePlaces(a: ProjectPage, b: ProjectPage): boolean {
  if (a === b) return true;
  if (a.nodes.length !== b.nodes.length || a.edges.length !== b.edges.length) return false;
  for (let i = 0; i < a.nodes.length; i += 1) {
    const x = a.nodes[i]!;
    const y = b.nodes[i]!;
    if (x.id !== y.id || x.position.x !== y.position.x || x.position.y !== y.position.y || x.width !== y.width || x.height !== y.height) return false;
    if (x.data !== y.data && (x.data as DeviceNodeData).locked !== (y.data as DeviceNodeData).locked) return false;
  }
  for (let i = 0; i < a.edges.length; i += 1) {
    const x = a.edges[i]!;
    const y = b.edges[i]!;
    if (x.id !== y.id || x.source !== y.source || x.target !== y.target) return false;
  }
  return true;
}

/** Whether something of a size, at a place, has its middle inside a box:
 *  what makes it stand in a section. */
function standsIn(at: { x: number; y: number }, size: { width: number; height: number }, box: { x: number; y: number; width: number; height: number }): boolean {
  const cx = at.x + size.width / 2;
  const cy = at.y + size.height / 2;
  return cx >= box.x && cx <= box.x + box.width && cy >= box.y && cy <= box.y + box.height;
}

/** A project's probes by the device or link they watch, and by their own
 *  id. Asked for by every device and every link on every store update, and a
 *  scan of the whole list each time was most of what a store update cost.
 *  Indexed once per list instead; the list is replaced, never edited in place. */
const probeIndexes = new WeakMap<readonly Probe[], { byObject: Map<string, Probe[]>; byId: Map<string, Probe> }>();
const NO_PROBES: Probe[] = [];
function probeIndex(probes: readonly Probe[]) {
  let index = probeIndexes.get(probes);
  if (!index) {
    index = { byObject: new Map(), byId: new Map() };
    for (const p of probes) {
      const list = index.byObject.get(p.objectId);
      if (list) list.push(p);
      else index.byObject.set(p.objectId, [p]);
      if (!index.byId.has(p.id)) index.byId.set(p.id, p);
    }
    probeIndexes.set(probes, index);
  }
  return index;
}
/** The probes watching one device or link. The same array for the same
 *  list of probes, so a selector returning it does not re-render its reader. */
export function probesOf(probes: readonly Probe[], objectId: string): Probe[] {
  return probeIndex(probes).byObject.get(objectId) ?? NO_PROBES;
}
function probeById(probes: readonly Probe[]): Map<string, Probe> {
  return probeIndex(probes).byId;
}

/** Each device's and link's health, kept for as long as what it is worked
 *  out from is the same. Every link asks for its own and both of its
 *  devices', and every device for its own, on every store write: on a page
 *  of 500 devices and 2,000 links that was some 6,000 workings-out for each
 *  batch of monitoring results.
 *
 *  The checks, the results and the session are replaced, never edited in
 *  place, so the same three mean the same answers and a new one starts
 *  afresh. The document is not one of them: a click that selects a device
 *  and a device moved replace the document too, and neither changes any
 *  health. What a health reads of its own device or link is kept beside the
 *  answer instead, and the answer stands while that is unchanged. */
interface StatusMemo {
  probes: readonly Probe[];
  runtime: Map<string, ProbeRuntime>;
  session: Store['session'];
  nodes: Map<string, { status: HealthStatus; maintenance: boolean }>;
  links: Map<string, { status: HealthStatus; data: unknown; source: string; target: string; from: HealthStatus; to: HealthStatus }>;
}
let statusMemo: StatusMemo | null = null;
function statusMemoFor(probes: readonly Probe[], runtime: Map<string, ProbeRuntime>, session: Store['session']): StatusMemo {
  const m = statusMemo;
  if (m && m.probes === probes && m.runtime === runtime && m.session === session) return m;
  return (statusMemo = { probes, runtime, session, nodes: new Map(), links: new Map() });
}

function nodeStatusOf(doc: ProjectDocument, runtime: Map<string, ProbeRuntime>, session: Store['session'], nodeId: string): HealthStatus {
  // Every page, not just the active one: a status can be asked for a
  // device on any page (the Monitored Objects table spans the whole
  // project), and monitoring does not depend on which page is on screen.
  const node = nodeById(doc, nodeId);
  const maintenance = Boolean((node?.data as DeviceNodeData | undefined)?.maintenance);
  const probes = probesOf(doc.probes, nodeId);
  if (session.state !== 'running' && !maintenance) {
    // Stopped means unknown, except where the operator disabled monitoring.
    if (probes.length > 0 && probes.every((p) => !p.enabled)) return 'disabled';
    return 'unknown';
  }
  return computeNodeStatus(probes, runtime, maintenance);
}

function linkStatusOf(
  doc: ProjectDocument,
  runtime: Map<string, ProbeRuntime>,
  session: Store['session'],
  edgeId: string,
  nodeStatus: (nodeId: string) => HealthStatus,
): HealthStatus {
  const edge = edgeById(doc, edgeId);
  if (!edge) return 'unknown';
  const data = (edge.data ?? {}) as LinkData;
  return computeLinkStatus({
    link: {
      enabled: data.enabled ?? true,
      maintenance: data.maintenance ?? false,
      healthRule: data.healthRule ?? { type: 'manual' },
    },
    sourceStatus: nodeStatus(edge.source),
    targetStatus: nodeStatus(edge.target),
    linkProbes: probesOf(doc.probes, edgeId),
    allProbes: doc.probes,
    runtime,
    sessionRunning: session.state === 'running',
  });
}

/** Probe results waiting to be applied together — see `applyEngineEvent`. */
interface PendingSample {
  result: { probeId: string; rttMs: number | null; summary: string; timestampMs: number; outcome: string };
  status: HealthStatus;
}
const SAMPLE_BATCH_MS = 120;
let pendingSamples: PendingSample[] = [];
let sampleTimer: ReturnType<typeof setTimeout> | null = null;
let lastSampleFlush = 0;
/** Forgets results that have arrived but not yet been applied. Called
 *  wherever the live results are reset — a run stopping or starting, a
 *  project opening — so a result from before never lands after. */
function dropPendingSamples(): void {
  pendingSamples = [];
  if (sampleTimer) clearTimeout(sampleTimer);
  sampleTimer = null;
}

/** Shapes put back on the open page in place of those with their ids, as
 *  one step to undo. Every other shape keeps the object it was, so the
 *  canvas draws again only what changed. Nothing changed is no step. With
 *  `burst`, a change with the same key straight after the last one joins
 *  its step, as typing in one field does. */
function replaceNodesAsOneStep(changed: TopoNode[], label: string, burst?: string): void {
  if (changed.length === 0) return;
  const st = useStore.getState();
  if (burst) st.commitEdit(burst);
  else st.commit(label);
  const byId = new Map(changed.map((n) => [n.id, n]));
  useStore.setState((s) => ({
    doc: withPage(s.doc, { nodes: activePage(s.doc).nodes.map((n) => byId.get(n.id) ?? n) }),
    dirty: true,
  }));
}

/** What of a page's settings is only how it is looked at. */
const LOOKS: ReadonlySet<string> = new Set([
  'colourBy', 'legendHidden', 'gridEnabled', 'gridStyle', 'inkHidden', 'hideManagement', 'foldParallel', 'showMargins', 'rulers', 'minimapHealth',
]);

/**
 * Refuses every change to a project while the app is view only.
 *
 * Every change marks the project unsaved in the same step, and what only
 * looks (selecting, another page, zooming, measuring) never does, so that
 * mark is what is refused, wherever the change came from. What an action
 * says it did, right after its change was refused, is not shown over the
 * reason.
 */
function viewOnlyGuard(creator: StateCreator<Store>): StateCreator<Store> {
  return (_set, get, api) => {
    const raw = api.setState;
    let refusing = false;
    const guarded = (partial: Store | Partial<Store> | ((s: Store) => Store | Partial<Store>)): void => {
      const state = get() as Store | undefined;
      if (!state?.viewOnly) {
        raw(partial);
        return;
      }
      const next = typeof partial === 'function' ? partial(state) : partial;
      // A save under way when the app became view only says what it left
      // unsaved, which is saved next.
      const saved = next.lastSavedAt !== undefined && next.doc === undefined;
      if (next.dirty === true && !saved) {
        // An older document brought up to date as it opens: shown, not saved.
        if (next.meta && next.meta.id !== state.meta?.id) {
          raw({ ...next, dirty: false });
          return;
        }
        refusing = true;
        setTimeout(() => { refusing = false; }, 0);
        raw({ statusMessage: t('licence.viewOnly.refused') });
        return;
      }
      if (refusing && 'statusMessage' in next) {
        const rest = { ...next };
        delete rest.statusMessage;
        raw(rest);
        return;
      }
      raw(next);
    };
    api.setState = guarded as typeof raw;
    return creator(guarded as typeof raw, get, api);
  };
}

export const useStore = create<Store>(viewOnlyGuard((set, get) => ({
  projects: [],
  folderTree: EMPTY_TREE,
  projectFolderId: null,
  setProjectFolder: (id) => set({ projectFolderId: id, projectAllPicked: false }),
  projectAllPicked: false,
  pickAllProjects: () => set({ projectFolderId: null, projectAllPicked: true }),
  unpickAllProjects: () => set({ projectAllPicked: false }),
  workspaceTree: EMPTY_WORKSPACES,
  async deleteWorkspace(id) {
    const ids = Object.entries(get().workspaceTree.placement).filter(([, w]) => w === id).map(([p]) => p);
    let gone: number;
    try {
      gone = await ipc.deleteWorkspace(id);
    } catch (e) {
      // Refused (one of its projects is open, or a change of one is
      // still open): nothing went, and the caller says why.
      await get().refreshProjects();
      throw e;
    }
    // What the page kept of each project goes with it, as with one
    // project deleted on its own.
    for (const p of ids) {
      forgetSummary(p);
      clearRecovery(p);
      await deleteHistory(p);
    }
    await get().refreshProjects();
    return gone;
  },
  meta: null,
  vaultRevision: 0,
  registerOpen: false,
  helpOpen: false,
  aiChatOpen: false,
  aiChatContext: null,
  aiChanges: {},
  approvalOpen: null,
  investigations: NO_INVESTIGATIONS,
  diagnoseOpen: false,
  diagnoseRequest: null,
  aiChatDraft: null,
  aiChatAsk: null,
  toolsOpen: false,
  toolsView: 'settings',
  importOpen: null,
  pendingImport: null,
  appSettings: null,
  sshSessions: [],
  sshActive: null,
  jobs: [],
  runsEnded: 0,
  drawer: null,
  drawerPinned: false,
  doc: emptyDocument(),
  dirty: false,
  lastSavedAt: null,
  savedAck: null,
  selectedNodeId: null,
  editingNodeId: null,
  canvasHighlight: null,
  highlightOwner: null,
  diagnosis: null,
  exportVendorSafe: false,
  canvasPath: null,
  requestedSeed: null,
  fitRequest: 0,
  recovery: null,
  selectedEdgeId: null,
  iconLibrary: [],
  iconLibraryDir: null,
  iconLibraryError: null,
  iconClasses: {},
  iconLibraryReport: null,
  iconLibraryLoading: false,
  bundledIcons: [],
  stencilPacks: [],
  settings: {
    reduceMotion:
      typeof window !== 'undefined' &&
      window.matchMedia?.('(prefers-reduced-motion: reduce)').matches,
    // The system's own "more contrast" setting until one is chosen here.
    highContrast: viewPref('highContrast', (() => {
      try {
        return window.matchMedia?.('(prefers-contrast: more)').matches ?? false;
      } catch {
        return false;
      }
    })()),
    uiScale: (() => {
      try {
        const raw = localStorage.getItem('corelens.view.uiScale');
        const v = Number(raw);
        return raw !== null && raw !== 'auto' && v >= 0.5 && v <= 2 ? v : 'auto';
      } catch {
        return 'auto' as const;
      }
    })(),
    minimap: viewPref('minimap'),
    askAiButton: viewPref('askAiButton'),
    foldFans: viewPref('foldFans'),
    farView: viewPref('farView'),
    wheel: (() => {
      try {
        return localStorage.getItem('corelens.view.wheel') === 'scroll' ? 'scroll' : 'zoom';
      } catch {
        return 'zoom';
      }
    })(),
    printScale: (() => {
      try {
        return localStorage.getItem('corelens.view.printScale') === 'actual' ? 'actual' : 'fit';
      } catch {
        return 'fit';
      }
    })(),
    timeFormat: readTimeFormat(),
    registerHiddenColumns: readHiddenColumns(),
    paper: 'fit',
    orientation: 'landscape',
    ground: 'dark',
    canvasTheme: readCanvasTheme(),
    blueprintTitleBlock: readTitleBlock(),
    backupFolder: null,
    sharedProjectsFolder: null,
    projectFolder: null,
    exportFolder: null,
    sftpHost: '',
    sftpPort: '',
    sftpFolder: '',
    sftpCredentialId: '',
    terminal: TERMINAL_DEFAULTS,
    updateCheckOnStart: false,
  },
  update: UPDATE_IDLE,
  viewOnly: false,
  edition: 'direct',
  welcomeOpen: false,
  tracertRun: { busy: false, began: null, fromDevice: false, hops: null, complete: true, ran: null, problem: null, hadPrevious: false, changed: [] },
  collectionRun: { busy: false, live: [], finished: null },
  panelOpen: viewPref('panelOpen'),
  dockTab: 'objects',
  dockMax: false,
  dockDetached: false,
  dockPlacements: readDockPlacements(),
  dockBelowForRoom: false,
  inspectorTab: 'status',
  backupHandover: null,
  discoverAdvanced: false,
  pathQuestion: { to: '', app: '', protocol: 'tcp', port: '', vrf: '' },
  whereIsRequest: null,
  terminalConnectRequest: null,
  revealRequest: null,
  commandPaletteRequest: false,
  // Which panels are open is a view preference for this machine, not part of
  // the project, so it lives in localStorage rather than the document (which
  // would mark it dirty and travel in an export) or the settings table.
  paletteOpen: viewPref('paletteOpen'),
  inspectorOpen: viewPref('inspectorOpen'),
  session: { id: null, state: 'stopped', startedAt: null },
  runtime: new Map(),
  recentSamples: new Map(),
  events: [],
  statusMessage: null,
  elkBusy: false,
  presenting: false,
  printing: false,
  panelRequest: null,
  dockFilterRequest: null,
  pendingCrawlResult: null,
  discoverRun: null,
  discoverDevices: null,
  canvasFilter: null,
  collapsed: [],
  autoCollapsed: [],
  foldedGroups: [],
  drill: [],
  focus: null,
  inkTool: null,
  inkDraft: null,
  past: [],
  future: [],

  async refreshProjects() {
    const [projects, folderTree, workspaceTree] = await Promise.all([
      ipc.listProjects(),
      // A tree that cannot be read leaves every project at the top rather
      // than hiding the list.
      ipc.listProjectFolders().catch(() => EMPTY_TREE),
      // Likewise every project in Unassigned.
      ipc.listWorkspaces().catch(() => EMPTY_WORKSPACES),
    ]);
    // An open folder that is gone falls back to the top.
    const open = get().projectFolderId;
    const still = open === null || folderTree.folders.some((f) => f.id === open);
    set({ projects, folderTree, workspaceTree, ...(still ? {} : { projectFolderId: null }) });
  },

  sharedProjects: [],
  sharedNotice: null,
  copyQuestion: null,
  saveConflict: null,

  async createProject(partial, doc, opts) {
    if (get().refuseViewOnly()) throw new Error(t('licence.viewOnly.refused'));
    const now = Date.now();
    const meta: ProjectMeta = {
      id: uid(),
      name: partial.name?.trim() || 'Untitled project',
      customer: partial.customer ?? '',
      site: partial.site ?? '',
      ticket: partial.ticket ?? '',
      engineer: partial.engineer ?? '',
      description: partial.description ?? '',
      createdAt: now,
      updatedAt: now,
      archived: false,
    };
    // An imported package may be in an older shape than this build draws.
    const document = doc ? migrateDocument(doc).doc : emptyDocument();
    // Re-key probes so a seeded sample never shares ids with another project.
    document.probes = document.probes.map((p) => ({ ...p, projectId: meta.id }));
    // Made in the workspace the page chose; Unassigned when it chose none.
    await ipc.saveProject({ meta, documentVersion: 1, document }, null, opts?.workspaceId ?? null);
    // Made inside a folder, it lives in that folder.
    const folder = get().projectFolderId;
    if (folder) await ipc.moveProjectToFolder(meta.id, folder).catch(() => undefined);
    set({ meta, doc: document, dirty: false, lastSavedAt: now, savedAck: null, past: [], future: [] });
    // A project made here is open, exactly as one opened from the
    // list is — told to the layer that scopes settings and backups, and its
    // (empty) settings read, so a folder chosen in it is kept.
    await setCurrentProject(meta.id);
    await get().loadSettings();
    await get().refreshProjects();
    // Asked for on the create dialog: kept in the company folder from
    // its first save.
    if (opts?.keepShared && get().settings.sharedProjectsFolder) {
      await get().keepInSharedFolder().catch((err: unknown) => set({ statusMessage: `Not kept in the shared folder: ${err instanceof Error ? err.message : String(err)}` }));
    }
  },

  async openProject(id) {
    // Known before the project is read: what opening one may write depends on it.
    const licence = await ipc.licenceStatus().catch(() => null);
    if (licence && typeof licence.readOnly === 'boolean') await get().setViewOnly(licence.readOnly);
    await get().closeProject();
    const local = await ipc.loadProject(id);
    if (!local) {
      set({ statusMessage: 'That project could not be found in local storage.' });
      return;
    }
    // From here on, settings and backups are this project's.
    // Set before anything reads them, and cleared by `closeProject`.
    await setCurrentProject(id);
    // And read again, because the first read happened on the project list
    // where there was no project — so it saw this computer's preferences and
    // none of this project's.
    await get().loadSettings();
    // A project kept in the company folder opens from the shared copy
    // when another engineer has saved since this machine last did; the
    // local copy is replaced by it. Then this machine's lock, refreshed
    // every minute while the project is open.
    let pkg = local;
    // This computer's copy chosen over a different one in the folder: the
    // folder is written once the project is open.
    let writeFolder = false;
    // The project's workspace, as the backend gave it with the shared copy.
    let sharedWs: string | undefined;
    // View only, this machine's copy is shown as it is: taking the
    // folder's would write it here.
    if (get().settings.projectFolder && !get().viewOnly) {
      const status = await ipc.keptProjectStatus(id).catch(() => null);
      const choice = copyToOpen(local.meta.updatedAt, status, when);
      let notice = choice.notice;
      const theirsAt = status?.updatedAt ?? null;
      let shared: ProjectPackage | null = null;
      // What reading the shared copy made stricter here, said whichever
      // copy opens.
      let stricter: string | null = null;
      if (choice.use !== 'local') {
        try {
          ({ pkg: shared, stricter, workspaceId: sharedWs } = await readSharedCopy(get, id));
        } catch (err) {
          notice = `The shared copy could not be read (${err instanceof Error ? err.message : String(err)}), so this is this machine's copy.`;
        }
      }
      /** The shared copy becomes this machine's, and is noted as read. */
      const takeShared = async (copy: ProjectPackage) => {
        pkg = copy;
        await ipc.saveProject(copy);
        if (theirsAt !== null) await ipc.noteKeptSeen(id, theirsAt).catch(() => undefined);
        keptSeenAt = theirsAt;
      };
      if (!shared) {
        // This machine's copy. What it last saw of the folder is what the
        // folder holds, unless that could not be read: then it has seen
        // only what is on record, and a save over it says so.
        keptSeenAt = choice.use === 'local' ? (theirsAt ?? pkg.meta.updatedAt) : (status?.seenAt ?? null);
      } else if (choice.use === 'shared') {
        await takeShared(shared);
      } else {
        // Both have moved on since they last matched. Neither is picked
        // by its clock: the engineer says, and the other is kept.
        const by = status?.lock && !status.lock.mine ? `${status.lock.engineer} on ${status.lock.machine}` : null;
        const answer = await askWhichCopy(set, { id, name: local.meta.name, localAt: local.meta.updatedAt, sharedAt: theirsAt ?? shared.meta.updatedAt, by });
        if (answer === 'shared') {
          const aside = await keepAside(get, local, 'local', sharedWs);
          await takeShared(shared);
          notice = `Opened the shared copy. This computer's copy is now the project “${aside}”.`;
        } else {
          const aside = await keepAside(get, shared, 'shared', sharedWs);
          keptSeenAt = theirsAt;
          writeFolder = true;
          notice = `Opened this computer's copy and wrote it to the shared folder. The copy that was there is now the project “${aside}”.`;
        }
      }
      notice = andThen(notice, stricter);
      if (notice) set({ statusMessage: notice });
    }
    storedAt = { id, at: pkg.meta.updatedAt };
    // Wraps a pre-LT-094 document into a single page, then brings an
    // old document's device glyphs onto square bounds so the selection ring
    // and corners hug them. Marks the doc dirty only when it actually
    // changed something, so opening a current project is read-only.
    const { doc, changed } = migrateDocument(pkg.document);
    dropPendingSamples();
    set({
      meta: pkg.meta,
      doc,
      dirty: changed > 0,
      lastSavedAt: pkg.meta.updatedAt,
      savedAck: null,
      past: [],
      future: [],
      runtime: new Map(),
      recentSamples: new Map(),
      events: [],
      selectedNodeId: null,
      selectedEdgeId: null,
    });
    // The lock, once the project counts as open on this machine.
    if (get().settings.projectFolder && !get().viewOnly) await watchLock(get, set, id);
    // The undo history of the save being opened, if it is still that
    // save. A document that had to be migrated is not the one its history was
    // taken from, so it starts fresh.
    if (changed === 0) {
      const kept = await loadHistory(pkg.meta.id, pkg.meta.updatedAt);
      if (kept && get().meta?.id === pkg.meta.id && get().meta?.updatedAt === pkg.meta.updatedAt) {
        set({ past: kept.past.slice(-HISTORY_LIMIT), future: kept.future.slice(0, HISTORY_LIMIT) });
      }
    }
    await get().loadEvents();

    // Anything left behind by a session that ended badly. Only offered when
    // it is newer than the last real save; an older slot is stale.
    const slot = readRecovery(pkg.meta.id);
    if (pkg !== local) {
      // The shared copy opened in place of this machine's. The slot is
      // judged against this machine's own last save, the copy its work was
      // done on: a colleague's later save does not make it stale. Restoring
      // it here would put that work over the colleague's, so it is kept as
      // a project of its own, and said.
      let offered: { savedAt: number } | null = null;
      if (slot && slot.savedAt > local.meta.updatedAt) {
        try {
          const aside = await keepAside(get, { meta: { ...local.meta, updatedAt: slot.savedAt }, documentVersion: 1, document: slot.document }, 'unsaved', sharedWs);
          set({ statusMessage: andThen(get().statusMessage, t('shared.unsavedKeptAside', { name: aside })) });
        } catch {
          // Not kept: it is the only copy, so it stays where it is, on offer.
          offered = { savedAt: slot.savedAt };
        }
      }
      set({ recovery: offered });
      if (slot && !offered) clearRecovery(pkg.meta.id);
    } else {
      set({ recovery: slot && slot.savedAt > pkg.meta.updatedAt ? { savedAt: slot.savedAt } : null });
      if (slot && slot.savedAt <= pkg.meta.updatedAt) clearRecovery(pkg.meta.id);
    }

    if (recoveryTimer) clearInterval(recoveryTimer);
    // Not under automation: the Playwright harness suffers occasional
    // environmental page reloads mid-run, and the writer then arms a
    // perfectly correct recovery banner whose 34px shifts every screen
    // measurement taken after it. The harness tests recovery by planting
    // slots directly, so it loses no coverage; real sessions are unaffected.
    if (!navigator.webdriver) {
      // Each minute, at the next pause: never in the middle of a drag.
      recoveryTimer = setInterval(() => {
        recoveryWaiting?.();
        recoveryWaiting = whenQuiet(() => writeRecovery(get), RECOVERY_TIMES, windowHands());
      }, 60_000);
      const onUnload = () => writeRecovery(get);
      window.addEventListener('beforeunload', onUnload);
      recoveryUnload = () => window.removeEventListener('beforeunload', onUnload);
    }
    // The folder holds what was chosen from now, not from the next edit.
    if (writeFolder) {
      const said = get().statusMessage;
      await get().saveProject({ auto: true });
      if (said && !get().statusMessage) set({ statusMessage: said });
    }
    if (pkg !== local || writeFolder) await get().refreshProjects();
  },

  answerCopyQuestion(use) {
    const answer = answerCopy;
    answerCopy = null;
    set({ copyQuestion: null });
    answer?.(use);
  },

  async resolveSaveConflict(keep) {
    const { meta, doc, saveConflict } = get();
    if (!meta || !saveConflict) return;
    if (keep === 'mine') {
      set({ saveConflict: null });
      await get().saveProject({ over: saveConflict.theirs });
      return;
    }
    // What is stored is opened; what is in this window is kept first, as
    // a project of its own, so neither window's work is lost.
    const aside = await keepAside(get, { meta, documentVersion: 1, document: doc }, 'window');
    clearRecovery(meta.id);
    set({ saveConflict: null, dirty: false });
    await get().openProject(meta.id);
    set({ statusMessage: `Opened the project as it was saved from the other window. What was in this window is now the project “${aside}”.` });
  },

  restoreRecovery() {
    // Refused before the slot is touched: it is the only copy.
    if (get().refuseViewOnly()) return;
    const { meta } = get();
    if (!meta) return;
    const slot = readRecovery(meta.id);
    if (!slot) {
      set({ recovery: null, statusMessage: 'The unsaved work could not be found any more, so nothing was restored. The project is as it was last saved.' });
      return;
    }
    // The restored state is an edit on top of what was loaded, so undo can
    // take it back and the debounced save will make it real.
    get().commit('Restore unsaved work');
    set({
      doc: { ...emptyDocument(), ...slot.document },
      dirty: true,
      recovery: null,
      selectedNodeId: null,
      selectedEdgeId: null,
    });
    clearRecovery(meta.id);
  },

  discardRecovery() {
    const { meta } = get();
    if (meta) clearRecovery(meta.id);
    set({ recovery: null });
  },

  async closeProject() {
    // A layout still being worked out was for this project's page: stopped
    // before anything below waits, so its answer cannot land while the
    // project is being saved and let go.
    elkStop?.abort();
    // Closing always stops probing first (test cases 14, 15). Now
    // this cannot throw: a stop that met an error is still a stop.
    if (get().session.state !== 'stopped') await get().stopValidation();
    // Unsaved work is saved before anything is let go. A save that
    // fails keeps the project open and says why — closing would lose it —
    // where before it threw half-way and the screen simply stayed put.
    if (get().meta && get().dirty) {
      try {
        await get().saveProject();
        // Refused, not failed: another window saved this project. Closing
        // now would lose what is in this one.
        if (get().saveConflict) {
          set({ statusMessage: 'Not closed: this project was saved from another window, and what is in this one is not saved. Choose on the banner which to keep.' });
          return;
        }
      } catch (err) {
        // View only, nothing can be put right here to save it: the work is
        // kept aside, and offered when the project is next opened.
        if (!get().viewOnly || !writeRecovery(get)) {
        set({ statusMessage: `Not closed: this project's changes could not be saved (${err instanceof Error ? err.message : String(err)}). Fix that, or export the project, then close it again.` });
        return;
        }
      }
    }
    // This machine's lock on a kept project goes with the project.
    stopWatchingLock();
    if (get().meta && get().settings.projectFolder) await ipc.releaseProjectLock(get().meta!.id).catch(() => undefined);
    keptSeenAt = null;
    storedAt = null;
    stopAutosaveRetry();
    // Nothing that follows may read another project's settings or backups —
    // and what this one chose is dropped rather than left in the form for the
    // next project to inherit, which is the whole.
    // Every job still running belongs to this project. Rust ends them when
    // the project changes whatever the page does; asking here as well means
    // they are already stopping before the screen moves on.
    if (get().jobs.some((j) => j.state === 'running')) {
      await Promise.all([ipc.cancelCrawl(), ipc.cancelCollection(), ipc.cancelBackup()].map((p) => p.catch(() => undefined)));
    }
    await setCurrentProject(null).catch(() => undefined);
    set((s) => ({ settings: { ...s.settings, backupFolder: null, exportFolder: null, projectFolder: null, sftpHost: '', sftpPort: '', sftpFolder: '', sftpCredentialId: '' }, sharedNotice: null }));
    recoveryWaiting?.();
    recoveryWaiting = null;
    if (recoveryTimer) {
      clearInterval(recoveryTimer);
      recoveryTimer = null;
    }
    recoveryUnload?.();
    recoveryUnload = null;
    // And every shell. Leaving a project must not leave a login open
    // on somebody's core switch.
    // Asked whether or not a tab is drawn: a session the page has no tab
    // for is the one nothing else would ever end.
    await ipc.sshCloseAll().catch(() => 0);
    dropPendingSamples();
    // What was copied, and what each panel keeps of its own.
    clipboard = null;
    copiedAt = null;
    projectLeft();
    set({
      meta: null,
      doc: emptyDocument(),
      dirty: false,
      runtime: new Map(),
      recentSamples: new Map(),
      events: [],
      past: [],
      future: [],
      selectedNodeId: null,
      selectedEdgeId: null,
      sshSessions: [],
      sshActive: null,
      ...LEFT_WITH_THE_PROJECT(),
    });
  },

  async saveProject(opts) {
    // What is written is what there is now. The write takes time, more of
    // it for a project kept in a company folder, and work goes on meanwhile:
    // everything below judges what happened during it against these.
    if (!get().meta) return;
    // View only, all there can be to save is what was drawn before it was.
    if (!get().dirty && get().refuseViewOnly()) return;
    // A save refused because another window saved this project is not
    // tried again by itself: it is answered on the banner, or by a save
    // asked for by hand.
    if (opts?.auto && get().saveConflict) return;
    // One write at a time. With none under way this one is sent at once,
    // with what there is now; behind another, with what there is when its
    // turn comes.
    while (writing) await writing;
    const { meta, doc, past, future, viewOnly } = get();
    if (!meta) return;
    const updated = { ...meta, updatedAt: Date.now() };
    let theirs: number | null;
    let done: () => void = () => undefined;
    writing = new Promise<void>((resolve) => {
      done = resolve;
    });
    try {
      // Over the copy this window last read or wrote, and no other.
      const known = opts?.over ?? (storedAt?.id === meta.id ? storedAt.at : meta.updatedAt);
      theirs = refusedBy(await ipc.saveProject({ meta: updated, documentVersion: 1, document: doc }, known));
      if (theirs === null) storedAt = { id: meta.id, at: updated.updatedAt };
      // Written, or refused and answered on the banner: no second try is owed.
      stopAutosaveRetry();
    } catch (err) {
      // An autosave nobody pressed for says why it was not made, and is
      // tried again. View only, a refusal is not something a second try
      // gets past.
      if (opts?.auto && !viewOnly && get().meta?.id === meta.id) {
        set({ statusMessage: t('save.autoFailed', { reason: describeRejection(err) }) });
        retryAutosave(get, meta.id, err);
      }
      throw err;
    } finally {
      writing = null;
      done();
    }
    if (theirs !== null) {
      // Something else saved this project since: another window of the
      // application on the same data. Nothing was written; the work here
      // stays unsaved, and the banner offers the two ways on.
      if (get().meta?.id === meta.id) {
        set({ saveConflict: { theirs }, statusMessage: `Not saved: this project was saved from another window at ${when(theirs)}. Choose on the banner which to keep.` });
      }
      return;
    }
    if (get().saveConflict && get().meta?.id === meta.id) set({ saveConflict: null });
    /** The same project is still the one open. A save can come back after
     *  its project was closed or another opened, and must then leave what
     *  is open alone: its details written over the open project's would
     *  file one project's drawing under another's name at the next save. */
    const stillOpen = () => get().meta?.id === meta.id;
    /** Nothing was drawn or typed while the write was away. */
    const untouched = () => viewOnly || (get().doc === doc && get().meta === meta);
    // The save is real, so the crash slot for it is stale; unless work went
    // on during the save, when the slot may hold exactly that work, or the
    // slot is unsaved work from before a crash still on offer: a save made
    // before the offer was answered used to throw it away, and Restore
    // then restored nothing.
    if (!stillOpen() || (untouched() && !get().recovery)) clearRecovery(meta.id);
    // And the shared copy, for a project kept in the company folder —
    // the same files the folder export writes, never the vault. A save that
    // replaced somebody's newer copy says so.
    const toFolder = () => stillOpen() && Boolean(get().settings.projectFolder);
    if (toFolder()) {
      // One write of the shared copy at a time, each in its turn: the
      // stamp it names is then the one the write before it left there.
      while (keeping) await keeping;
    }
    // Asked again: the project may have been closed, or let go from the
    // folder, while this save waited its turn.
    if (toFolder()) {
      let kept: () => void = () => undefined;
      keeping = new Promise<void>((resolve) => {
        kept = resolve;
      });
      const { json, yaml } = projectFolderFiles({ meta: updated, documentVersion: 1, document: doc } as unknown as Record<string, unknown>);
      try {
        const written = await ipc.keepProject(meta.id, json, yaml, keptSeenAt);
        if (stillOpen()) {
          keptSeenAt = updated.updatedAt;
          const note = overwroteNotice(written, when);
          set({ sharedNotice: heldBy(written.lock, when), ...(note ? { statusMessage: note } : {}) });
        }
      } catch (err) {
        if (stillOpen()) set({ statusMessage: `Saved on this machine, but not to the shared folder: ${err instanceof Error ? err.message : String(err)}` });
      } finally {
        keeping = null;
        kept();
      }
    }
    // What the project card says about it, as of now, on this machine.
    rememberSummary(meta.id, summarise(doc, get().nodeStatus, updated.updatedAt));
    // This save's undo history, kept on this machine only: the steps that
    // led to what was written, not the ones taken since.
    void saveHistory(meta.id, updated.updatedAt, past, future);
    if (stillOpen()) {
      const now = get();
      // An explicit save says so; autosave stays quiet, because a
      // flash on its own schedule would answer no press in particular.
      // What was drawn or typed during the save is not in it: the project
      // stays unsaved, and its details keep what was typed, with only the
      // time of this save added. A new object either way, which is what
      // arms the next autosave.
      set({
        meta: { ...now.meta!, updatedAt: updated.updatedAt },
        dirty: !untouched(),
        lastSavedAt: updated.updatedAt,
        savedAck: opts?.auto ? now.savedAck : updated.updatedAt,
      });
    }
    await get().refreshProjects();
  },

  async refreshSharedProjects() {
    if (!get().settings.sharedProjectsFolder) {
      set({ sharedProjects: [] });
      return;
    }
    set({ sharedProjects: await ipc.listSharedProjects().catch(() => []) });
  },

  async chooseSharedFolder() {
    const picked = await ipc.pickFolder('Choose the folder your company keeps its projects in', get().settings.sharedProjectsFolder ?? undefined);
    if (!picked) return null;
    await ipc.checkFolderWritable(picked);
    await ipc.setSetting('sharedProjectsFolder', picked);
    set((s) => ({ settings: { ...s.settings, sharedProjectsFolder: picked } }));
    await get().refreshSharedProjects();
    return picked;
  },

  async clearSharedFolder() {
    await ipc.setSetting('sharedProjectsFolder', null);
    set((s) => ({ settings: { ...s.settings, sharedProjectsFolder: null }, sharedProjects: [] }));
  },

  async keepInSharedFolder() {
    const meta = get().meta;
    if (!meta) throw new Error('No project is open.');
    const dir = await ipc.linkProjectFolder(meta.id, folderName(meta.name, meta.id));
    // The folder is not the page's yet. A save can come at any moment from
    // here on, an autosave or Ctrl+S under the question below, and one that
    // found the folder set wrote over whatever copy it holds before that
    // copy had been read or asked about.
    keptSeenAt = null;
    // The folder may already hold this project: kept before and let go,
    // or kept from another computer. A copy there that is not this one is
    // somebody's work, and is not written over unasked.
    const status = await ipc.keptProjectStatus(meta.id).catch(() => null);
    if (status?.exists && status.updatedAt !== null) {
      if (status.updatedAt === meta.updatedAt) {
        keptSeenAt = status.updatedAt;
      } else {
        let shared: ProjectPackage;
        let stricter: string | null;
        let sharedWs: string;
        try {
          ({ pkg: shared, stricter, workspaceId: sharedWs } = await readSharedCopy(get, meta.id));
        } catch (err) {
          await ipc.unlinkProjectFolder(meta.id).catch(() => undefined);
          set((s) => ({ settings: { ...s.settings, projectFolder: null } }));
          throw new Error(`${dir} already holds a copy of this project that could not be read (${err instanceof Error ? err.message : String(err)}). Nothing was written.`, { cause: err });
        }
        const by = status.lock && !status.lock.mine ? `${status.lock.engineer} on ${status.lock.machine}` : null;
        const answer = await askWhichCopy(set, { id: meta.id, name: meta.name, localAt: meta.updatedAt, sharedAt: status.updatedAt, by });
        if (answer === 'shared') {
          // What is open here is kept as a project of its own, and the
          // folder's copy becomes this project.
          const aside = await keepAside(get, { meta, documentVersion: 1, document: get().doc }, 'local', sharedWs);
          await ipc.saveProject(shared);
          await ipc.noteKeptSeen(meta.id, status.updatedAt).catch(() => undefined);
          clearRecovery(meta.id);
          set({ dirty: false });
          await get().openProject(meta.id);
          set({ statusMessage: andThen(`Opened the copy that was in the shared folder. What was open here is now the project “${aside}”.`, stricter) });
          return dir;
        }
        const aside = await keepAside(get, shared, 'shared', sharedWs);
        keptSeenAt = status.updatedAt;
        set({ statusMessage: andThen(`Kept in the shared folder. The copy that was there is now the project “${aside}”.`, stricter) });
      }
    }
    // Written now, whether or not anything has changed, so the folder
    // holds the project from this moment: what it held has been read, and
    // answered for where it was another copy.
    if (get().meta?.id === meta.id) set((s) => ({ settings: { ...s.settings, projectFolder: dir } }));
    const said = get().statusMessage;
    await get().saveProject();
    if (said && get().meta?.id === meta.id) set({ statusMessage: said });
    await watchLock(get, set, meta.id);
    return dir;
  },

  async stopKeepingShared() {
    const meta = get().meta;
    if (!meta) return;
    stopWatchingLock();
    await ipc.unlinkProjectFolder(meta.id);
    keptSeenAt = null;
    set((s) => ({ settings: { ...s.settings, projectFolder: null }, sharedNotice: null }));
  },

  async openSharedProject(entry, target) {
    if (get().projects.some((p) => p.id === entry.id)) {
      await get().openProject(entry.id);
      return;
    }
    // Not on this machine yet: it joins no workspace until the person
    // has chosen one.
    if (!target) throw new Error('Choose the workspace this project joins first.');
    // The shared copy is saved here under its own id, in the workspace
    // chosen, and the folder remembered as the project's, before it opens.
    const { text, placed } = await ipc.adoptSharedProject(entry.folder, target);
    privacyChanged();
    const pkg = JSON.parse(text) as Partial<ProjectPackage>;
    if (!pkg?.meta?.id || !pkg.meta.name || !pkg.document) throw new Error(`${entry.folder} does not hold a Corelens project.`);
    await ipc.saveProject({ meta: pkg.meta, documentVersion: pkg.documentVersion ?? 1, document: pkg.document }, null, placed.workspaceId);
    await get().refreshProjects();
    await get().openProject(pkg.meta.id);
  },

  async duplicateProject(id) {
    if (get().refuseViewOnly()) return;
    const pkg = await ipc.loadProject(id);
    if (!pkg) return;
    const now = Date.now();
    const meta: ProjectMeta = {
      ...pkg.meta,
      id: uid(),
      name: `${pkg.meta.name} (copy)`,
      createdAt: now,
      updatedAt: now,
    };
    const doc = pkg.document as ProjectDocument;
    // Deep copy so edits to the duplicate cannot touch the original.
    const copy: ProjectDocument = JSON.parse(JSON.stringify(doc));
    copy.probes = copy.probes.map((p) => ({ ...p, projectId: meta.id }));
    // A copy sits beside its original, in its workspace and its folder.
    await ipc.saveProject({ meta, documentVersion: 1, document: copy }, null, get().workspaceTree.placement[id] ?? null);
    const folder = get().folderTree.placement[id];
    if (folder) await ipc.moveProjectToFolder(meta.id, folder).catch(() => undefined);
    await get().refreshProjects();
  },

  async deleteProject(id) {
    forgetSummary(id);
    // The crash-recovery copy is the whole document; it goes too.
    clearRecovery(id);
    if (get().meta?.id === id) await get().closeProject();
    try {
      await ipc.deleteProject(id);
    } catch (e) {
      // Refused (a change of the project is still open): it stays, and
      // the caller says why.
      await get().refreshProjects();
      throw e;
    }
    await deleteHistory(id);
    await get().refreshProjects();
  },

  updateMeta(patch) {
    const meta = get().meta;
    if (!meta) return;
    set({ meta: { ...meta, ...patch }, dirty: true });
  },

  addPage(name) {
    get().commit('Add a page');
    set((s) => ({ doc: withNewPage(s.doc, name, uid()), dirty: true }));
  },

  addGeneratedPage(name, content) {
    const id = uid();
    // An undo step, like adding a page by hand: generating one is something
    // somebody did and may want to take back.
    get().commit('Add an application path page');
    set((s) => ({ doc: withNewPage(s.doc, name, id, content), dirty: true }));
    return id;
  },

  removePage(id) {
    get().commit('Remove a page');
    set((s) => ({ doc: withoutPage(s.doc, id), dirty: true }));
  },

  renamePage(id, name) {
    // One step to take back, and none for a name that is the one it has
    // or is blank, which changes nothing.
    const next = renamePageIn(get().doc, id, name);
    if (next === get().doc || next.pages.every((p, i) => p.name === get().doc.pages[i]?.name)) return;
    get().commit('Rename a page');
    set({ doc: next, dirty: true });
  },

  duplicatePage(id) {
    get().commit('Duplicate a page');
    set((s) => ({ doc: duplicatePageIn(s.doc, id, uid), dirty: true }));
  },

  reorderPages(fromIndex, toIndex) {
    const next = reorderPagesIn(get().doc, fromIndex, toIndex);
    if (next === get().doc) return;
    get().commit('Move a page');
    set({ doc: next, dirty: true });
  },

  setInkTool(t) {
    set({ inkTool: t });
  },

  addInkStroke(stroke) {
    get().commit('Draw');
    set((s) => {
      const page = activePage(s.doc);
      return { doc: withPage(s.doc, { canvas: { ...page.canvas, ink: [...(page.canvas.ink ?? []), stroke] } }), dirty: true };
    });
  },

  removeInkStroke(id) {
    const page = activePage(get().doc);
    if (!(page.canvas.ink ?? []).some((x) => x.id === id)) return;
    get().commit('Erase');
    set((s) => {
      const p = activePage(s.doc);
      return { doc: withPage(s.doc, { canvas: { ...p.canvas, ink: (p.canvas.ink ?? []).filter((x) => x.id !== id) } }), dirty: true };
    });
  },

  toggleCollapsed(id) {
    set((s) => ({
      collapsed: s.collapsed.includes(id) ? s.collapsed.filter((x) => x !== id) : [...s.collapsed, id],
    }));
  },

  collapseMany(ids) {
    set((s) => ({ collapsed: [...new Set([...s.collapsed, ...ids])] }));
  },

  setAutoCollapsed(ids) {
    // The state itself when nothing changes: an empty object would still
    // wake every subscriber, and this runs each time the zoom crosses the
    // folding line.
    set((s) => (sameList(s.autoCollapsed, ids) ? s : { autoCollapsed: ids }));
  },

  setFoldedGroups(keys) {
    set({ foldedGroups: keys });
  },

  setDrill(ids) {
    set({ drill: ids });
  },

  expandAll() {
    set({ collapsed: [], autoCollapsed: [], foldedGroups: [], drill: [] });
  },

  setCanvasFilter(f) {
    set({ canvasFilter: f });
  },

  setFocus(f) {
    set({ focus: f });
  },

  setPendingCrawlResult(r) {
    set({ pendingCrawlResult: r });
  },
  setDiscoverRun(r) {
    set({ discoverRun: r });
  },
  setDiscoverDevices(d) {
    set({ discoverDevices: d });
  },
  requestDockFilter(f) {
    set({ dockFilterRequest: f });
  },

  requestSeed(seed) {
    set({ requestedSeed: seed });
  },

  async mapNetwork(seed, workspaceId) {
    // The project comes with the first-crawl tour, which watches the
    // person seed, log in, run, review and draw; it starts nothing itself.
    const doc = emptyDocument();
    doc.guide = { kind: 'crawl', done: [] };
    await get().createProject({ name: mapProjectName(seed, new Date()) }, doc, { workspaceId: workspaceId ?? null });
    set({ requestedSeed: seed.trim() });
    get().requestPanelTab('crawl');
  },

  requestPanelTab(tab) {
    set({ panelRequest: tab, ...(tab ? { panelOpen: true } : {}) });
  },

  setInspectorTab(tab) {
    set({ inspectorTab: tab });
  },
  requestBackup(targets) {
    set({ backupHandover: targets });
    if (targets) get().requestPanelTab('backup');
  },
  setPathQuestion(patch) {
    set((s) => ({ pathQuestion: { ...s.pathQuestion, ...patch } }));
  },
  setDiscoverAdvanced(open) {
    set({ discoverAdvanced: open });
  },
  requestWhereIs(query) {
    set({ whereIsRequest: query });
    if (query !== null) get().requestPanelTab('whereis');
  },
  requestTerminalConnect(req) {
    set({ terminalConnectRequest: req });
    if (req !== null) get().requestPanelTab('ssh');
  },
  revealOnCanvas(pageId, nodeId, edgeId) {
    if (get().doc.activePageId !== pageId) get().setActivePage(pageId);
    get().selectOnly(nodeId, edgeId);
    set((s) => ({ revealRequest: { n: (s.revealRequest?.n ?? 0) + 1, nodeId, edgeId } }));
  },
  setDockMax(on) {
    set({ dockMax: on });
  },
  setDockDetached(on) {
    if (get().dockDetached !== on) set({ dockDetached: on });
  },

  setDockPlacement(tab, side) {
    set((s) => {
      const next = { ...s.dockPlacements, [tab]: side };
      try {
        localStorage.setItem('corelens.view.dockPlacements', JSON.stringify(next));
      } catch {
        /* private mode — the choice lasts this session */
      }
      return { dockPlacements: next };
    });
  },

  setDockTab(tab) {
    set({ dockTab: tab });
  },

  requestCommandPalette(on) {
    set({ commandPaletteRequest: on });
  },

  setTracertRun(patch) {
    set((s) => ({ tracertRun: { ...s.tracertRun, ...patch } }));
  },

  setCollectionRun(patch) {
    set((s) => ({ collectionRun: { ...s.collectionRun, ...patch } }));
  },

  setPrinting(on) {
    set({ printing: on });
  },

  openDrawer(content) {
    set({ drawer: content });
  },

  closeDrawer() {
    set({ drawer: null, drawerPinned: false });
  },

  setDrawerPinned(on) {
    set({ drawerPinned: on });
  },

  setJobs(jobs) {
    set({ jobs: [...jobs].sort((a, b) => a.id - b.id) });
  },

  applyJobEvent(snapshot) {
    set((s) => ({ jobs: applyJob(s.jobs, snapshot), ...(leavesRun(snapshot) ? { runsEnded: s.runsEnded + 1 } : {}) }));
  },

  openSshTab(tab) {
    set((s) => ({
      sshSessions: [...s.sshSessions.filter((t) => t.id !== tab.id), { ...tab, tabKey: tab.tabKey ?? tab.id }],
      sshActive: tab.id,
      panelOpen: true,
    }));
  },

  setSshActive(id) {
    set({ sshActive: id });
  },

  moveSshTab(movedId, onto) {
    set((s) => ({
      sshSessions: typeof onto === 'string' ? moveSession(s.sshSessions, movedId, onto) : nudgeSession(s.sshSessions, movedId, onto),
    }));
  },

  reopenSshTab(oldId, newId) {
    set((s) => ({
      sshSessions: s.sshSessions.map((t) => (t.id === oldId ? { ...t, id: newId, status: 'open' as const, reason: undefined, logPath: null } : t)),
      sshActive: s.sshActive === oldId ? newId : s.sshActive,
    }));
  },

  endSshTab(id, reason) {
    set((s) => ({
      sshSessions: s.sshSessions.map((t) => (t.id === id ? { ...t, status: 'closed' as const, reason } : t)),
    }));
  },

  forgetSshTab(id) {
    set((s) => {
      const left = s.sshSessions.filter((t) => t.id !== id);
      return {
        sshSessions: left,
        sshActive: s.sshActive === id ? (left[left.length - 1]?.id ?? null) : s.sshActive,
      };
    });
  },

  loginsHeldElsewhere(inVault) {
    return get().settings.projectFolder ? staleCredentials(get().doc, inVault).length : 0;
  },

  pruneStaleCredentials(inVault) {
    const { doc } = get();
    // A project kept in a company folder is other engineers' too. Their
    // saved logins are on their computers and never on this one, and a
    // login not held here is not a login that was deleted: tidied out, the
    // next save to the folder took every device's login from the engineer
    // whose it was. They stay, and are said to be elsewhere.
    if (get().settings.projectFolder || get().viewOnly) return 0;
    const stale = staleCredentials(doc, inVault);
    if (stale.length === 0) return 0;
    const cleaned = withoutStaleCredentials(doc, inVault);
    if (!cleaned) return 0;
    // Not an undo step: nothing the operator did caused it, and a credential
    // that is gone from the vault cannot be brought back by undoing a diagram.
    set({ doc: cleaned, dirty: true });
    return stale.length;
  },

  adoptImportedCredentialIds(ids) {
    const { doc } = get();
    const next = withCredentialIds(doc, ids);
    // Part of opening what was imported, not an edit to take back.
    if (next !== doc) set({ doc: next, dirty: true });
  },

  setSshLog(id, path) {
    set((s) => ({ sshSessions: s.sshSessions.map((t) => (t.id === id ? { ...t, logPath: path } : t)) }));
  },

  noteSshAlive(id, at) {
    set((s) => ({ sshSessions: s.sshSessions.map((t) => (t.id === id ? { ...t, lastAlive: at } : t)) }));
  },

  setToolsOpen(on, view) {
    if (on && view === 'compare') {
      set({ toolsOpen: false });
      get().requestPanelTab('compare');
      return;
    }
    if (on && (view === 'csv' || view === 'visio')) {
      set({ toolsOpen: false, importOpen: view });
      return;
    }
    set({ toolsOpen: on, ...(view ? { toolsView: view } : {}), ...(on ? { registerOpen: false, helpOpen: false } : {}) });
  },

  setAppSettings(section) {
    set({ appSettings: section });
  },
  async openUpdateFromProject() {
    await get().closeProject();
    // A save that failed keeps the project open, and says why.
    if (get().meta) return;
    set({ appSettings: 'updates' });
  },
  setImportOpen(open) {
    set({ importOpen: open });
  },

  importPagesFrom(source, pageIds, from) {
    const meta = get().meta;
    const none = { pages: 0, devices: 0, links: 0, probes: 0, racks: 0 };
    if (!meta) return none;
    // The other project may be in an older shape than this build draws.
    const migrated = migrateDocument(source).doc;
    const got = withImportedPages(get().doc, migrated, { newId: uid, projectId: meta.id, pageIds });
    if (got.pages === 0) return none;
    get().commit(`Import pages from ${from}`);
    set({ doc: got.doc, dirty: true });
    return got;
  },

  async importAsSeparateProject(pkg) {
    await get().closeProject();
    // A save that failed keeps the project open, and says why.
    if (get().meta) return;
    set({ pendingImport: pkg, importOpen: null });
  },

  takePendingImport() {
    const pkg = get().pendingImport;
    if (pkg) set({ pendingImport: null });
    return pkg;
  },

  setToolsView(view) {
    set({ toolsView: view });
  },

  setRegisterOpen(on) {
    set({ registerOpen: on, ...(on ? { helpOpen: false, toolsOpen: false } : {}) });
  },

  setHelpOpen(on) {
    set({ helpOpen: on, ...(on ? { registerOpen: false, toolsOpen: false } : {}) });
  },

  setAiChatOpen(on) {
    set({ aiChatOpen: on });
  },

  askAi(context, draft) {
    set({ aiChatOpen: true, aiChatContext: context, aiChatDraft: draft ?? null });
  },

  askAboutTerminal(text, attachment, label) {
    set({ aiChatOpen: true, aiChatAsk: { text, attachment, label } });
  },

  applyAiChange(c) {
    set((st) => ({ aiChanges: { ...st.aiChanges, [c.id]: c } }));
  },

  openApproval(id) {
    set({ approvalOpen: id });
  },

  setInvestigations(v) {
    set({ investigations: v });
  },

  applyInvestigationChange(c) {
    set((st) => ({ investigations: applyInvestigationChangeTo(st.investigations, c, st.meta?.id ?? null) }));
  },

  requestDiagnose(args, start) {
    set({ diagnoseOpen: true, diagnoseRequest: { args, start, at: Date.now() } });
  },

  setDiagnoseOpen(on) {
    set({ diagnoseOpen: on });
  },

  setPresenting(on) {
    set({ presenting: on });
  },

  addIpamSubnet(cidr, patch) {
    const problem = subnetProblem(cidr);
    if (problem) return problem;
    const normal = normaliseCidr(cidr)!;
    const had = get().doc.ipam?.subnets ?? [];
    const vrfId = patch?.vrfId ?? DEFAULT_VRF.id;
    if (had.some((x) => normaliseCidr(x.cidr) === normal && (x.vrfId ?? DEFAULT_VRF.id) === vrfId)) {
      return `${normal} is already in the register.`;
    }
    get().commit('Add a subnet');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          subnets: [...had, { id: uid(), cidr: normal, ...clean(patch) }],
          audit: noteChange(s.doc.ipam, { action: 'added', object: 'subnet', label: normal }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  updateIpamSubnet(id, patch) {
    const had = get().doc.ipam?.subnets ?? [];
    const at = had.find((x) => x.id === id);
    if (!at) return 'That subnet is no longer in the register.';
    let cidr = at.cidr;
    if (patch.cidr !== undefined) {
      const problem = subnetProblem(patch.cidr);
      if (problem) return problem;
      cidr = normaliseCidr(patch.cidr)!;
      // In its own routing table: another table may hold the same subnet,
      // which is what a second table is for.
      const table = patch.vrfId ?? at.vrfId ?? DEFAULT_VRF.id;
      if (had.some((x) => x.id !== id && normaliseCidr(x.cidr) === cidr && (x.vrfId ?? DEFAULT_VRF.id) === table)) return `${cidr} is already in the register.`;
    }
    get().commit('Edit a subnet');
    const after = { id: at.id, cidr, ...clean({ ...at, ...patch, id: undefined, cidr: undefined }) };
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          // `clean` drops an emptied field rather than storing "", so clearing
          // a name leaves the subnet unnamed instead of named nothing.
          subnets: (s.doc.ipam?.subnets ?? []).map((x) => (x.id === id ? after : x)),
          audit: noteChange(s.doc.ipam, {
            action: 'edited', object: 'subnet', label: cidr,
            changes: diffOf(readable(at, s.doc), readable(after, s.doc)),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  removeIpamSubnet(id) {
    const gone = (get().doc.ipam?.subnets ?? []).find((x) => x.id === id);
    if (!gone) return;
    get().commit('Remove a subnet');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          subnets: (s.doc.ipam?.subnets ?? []).filter((x) => x.id !== id),
          audit: noteChange(s.doc.ipam, { action: 'removed', object: 'subnet', label: gone.cidr }),
        },
      },
      dirty: true,
    }));
  },

  addIpamEntry(entry) {
    if (toValue(entry.address) === null) return 'That is not an IPv4 address.';
    const address = entry.address.trim();
    const had = entriesOf(get().doc.ipam);
    // In its own routing table: two tables may each hold the address.
    const table = entry.vrfId ?? DEFAULT_VRF.id;
    if (had.some((e) => e.address.trim() === address && (e.vrfId ?? DEFAULT_VRF.id) === table)) return `${address} is already in the register.`;
    get().commit('Add an address');
    const made: IpamEntry = {
      id: uid(), address, label: entry.label.trim(), kind: entry.kind,
      ...extras(entry, 'address', 'label', 'kind'),
    };
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          entries: [...entriesOf(s.doc.ipam), made],
          reservations: undefined,
          audit: noteChange(s.doc.ipam, {
            action: 'added', object: 'address', label: address, changes: diffOf({}, readable(made, s.doc)),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  addIpamEntries(entries, what) {
    const had = entriesOf(get().doc.ipam);
    const held = new Set(had.map((e) => `${e.vrfId ?? DEFAULT_VRF.id}|${e.address.trim()}`));
    const made: IpamEntry[] = [];
    let refused = 0;
    for (const entry of entries) {
      const address = (entry.address ?? '').trim();
      const key = `${entry.vrfId ?? DEFAULT_VRF.id}|${address}`;
      if (toValue(address) === null || held.has(key)) {
        refused += 1;
        continue;
      }
      held.add(key);
      made.push({ id: uid(), address, label: entry.label.trim(), kind: entry.kind, ...extras(entry, 'address', 'label', 'kind') });
    }
    if (made.length === 0) return { added: 0, refused };
    // One step and one line, however many: added one at a time, an import
    // of two hundred took two hundred Undos to take back, and pushed out
    // the undo steps and the register's history that were there before it.
    get().commit(what);
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          entries: [...entriesOf(s.doc.ipam), ...made],
          reservations: undefined,
          audit: noteChange(s.doc.ipam, {
            action: 'added',
            object: 'address',
            label: made.length === 1 ? made[0]!.address : `${made.length} addresses`,
            changes: [{ field: what }],
          }),
        },
      },
      dirty: true,
    }));
    return { added: made.length, refused };
  },

  updateIpamEntry(id, patch) {
    const had = entriesOf(get().doc.ipam);
    const at = had.find((e) => e.id === id);
    if (!at) return 'That address is no longer in the register.';
    const address = patch.address === undefined ? at.address : patch.address.trim();
    if (toValue(address) === null) return 'That is not an IPv4 address.';
    const table = ('vrfId' in patch ? patch.vrfId : at.vrfId) ?? DEFAULT_VRF.id;
    if (had.some((e) => e.id !== id && e.address.trim() === address && (e.vrfId ?? DEFAULT_VRF.id) === table)) return `${address} is already in the register.`;
    get().commit('Edit an address');
    const next: IpamEntry = {
      id: at.id,
      address,
      label: (patch.label ?? at.label).trim(),
      kind: patch.kind ?? at.kind,
      ...extras({ ...at, ...patch }, 'id', 'address', 'label', 'kind'),
    };
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          entries: entriesOf(s.doc.ipam).map((e) => (e.id === id ? next : e)),
          reservations: undefined,
          audit: noteChange(s.doc.ipam, {
            action: 'edited', object: 'address', label: address,
            changes: diffOf(readable(at, s.doc), readable(next, s.doc)),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  /**
   * Keeps a filter under a name.
   *
   * A view holds only the query, never the addresses it matched — so it cannot
   * go stale, and reopening it asks the register again rather than showing an
   * answer from last week.
   */
  saveIpamView(name, query) {
    const label = name.trim();
    if (!label) return 'Give the view a name.';
    if (!query.trim()) return 'There is no filter to save.';
    const had = get().doc.ipam?.views ?? [];
    if (had.some((v) => v.name.toLowerCase() === label.toLowerCase())) {
      return `There is already a view called ${label}.`;
    }
    get().commit('Save a view');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          views: [...(s.doc.ipam?.views ?? []), { id: uid(), name: label, query: query.trim() }],
        },
      },
      dirty: true,
    }));
    return null;
  },

  saveIpamPlace(kind, id, place) {
    const list = kind === 'site' ? 'sites' : 'tenants';
    const had = get().doc.ipam?.[list] ?? [];
    const problem = nameProblem(had, place.name, id ?? undefined);
    if (problem) return problem;
    const name = place.name.trim();
    const note = place.note?.trim() || undefined;
    const before = id ? had.find((x) => x.id === id) : undefined;
    if (id && !before) return `That ${kind} is no longer in the register.`;
    const after = { id: id ?? uid(), name, ...(note ? { note } : {}) };
    get().commit(before ? `Edit a ${kind}` : `Add a ${kind}`);
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          [list]: before
            ? (s.doc.ipam?.[list] ?? []).map((x) => (x.id === id ? after : x))
            : [...(s.doc.ipam?.[list] ?? []), after],
          audit: noteChange(s.doc.ipam, {
            action: before ? 'edited' : 'added', object: kind, label: name,
            changes: diffOf(before ?? {}, after),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  removeIpamPlace(kind, id) {
    const list = kind === 'site' ? 'sites' : 'tenants';
    const gone = (get().doc.ipam?.[list] ?? []).find((x) => x.id === id);
    if (!gone) return;
    get().commit(`Remove a ${kind}`);
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...withoutReference(s.doc.ipam ?? {}, kind, id),
          audit: noteChange(s.doc.ipam, { action: 'removed', object: kind, label: gone.name }),
        },
      },
      dirty: true,
    }));
  },

  saveIpamField(id, draft) {
    const had = get().doc.ipam?.customFields ?? [];
    const problem = customFieldProblem(had, draft, id ?? undefined);
    if (problem) return problem;
    const before = id ? had.find((f) => f.id === id) : undefined;
    if (id && !before) return 'That field is no longer in the register.';
    const choices = draft.type === 'choice'
      ? [...new Set((draft.choices ?? []).map((c) => c.trim()).filter(Boolean))]
      : undefined;
    const after = {
      id: id ?? uid(),
      name: draft.name.trim(),
      type: draft.type,
      ...(choices ? { choices } : {}),
      on: [...new Set(draft.on)],
    };
    get().commit(before ? 'Edit a field' : 'Add a field');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          customFields: before
            ? (s.doc.ipam?.customFields ?? []).map((f) => (f.id === id ? after : f))
            : [...(s.doc.ipam?.customFields ?? []), after],
          audit: noteChange(s.doc.ipam, {
            action: before ? 'edited' : 'added', object: 'field', label: after.name,
            changes: diffOf(
              before ? { ...before, choices: before.choices?.join(', '), on: before.on.join(', ') } : {},
              { ...after, choices: after.choices?.join(', '), on: after.on.join(', ') },
            ),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  removeIpamField(id) {
    const gone = (get().doc.ipam?.customFields ?? []).find((f) => f.id === id);
    if (!gone) return;
    get().commit('Remove a field');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...withoutField(s.doc.ipam ?? {}, id),
          audit: noteChange(s.doc.ipam, { action: 'removed', object: 'field', label: gone.name }),
        },
      },
      dirty: true,
    }));
  },

  removeIpamView(id) {
    if (!(get().doc.ipam?.views ?? []).some((v) => v.id === id)) return;
    get().commit('Remove a view');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: { ...s.doc.ipam, views: (s.doc.ipam?.views ?? []).filter((v) => v.id !== id) },
      },
      dirty: true,
    }));
  },

  /**
   * Applies one decision to many entries and commits **once**.
   *
   * Calling `updateIpamEntry` in a loop would be correct and unusable: two
   * hundred changes would be two hundred undo steps, so putting it back would
   * mean pressing undo two hundred times. A bulk edit is one decision and
   * undoes as one.
   */
  applyIpamBulk(changes, what) {
    if (changes.length === 0) return 0;
    const had = entriesOf(get().doc.ipam);
    let changed = 0;
    const next = had.map((e) => {
      const change = changes.find((c) => c.entryId === e.id);
      if (!change) return e;
      changed += 1;
      const merged = { ...e, ...change.patch };
      return {
        id: e.id,
        address: merged.address,
        label: merged.label,
        kind: merged.kind,
        ...extras(merged, 'id', 'address', 'label', 'kind'),
      } as IpamEntry;
    });
    if (changed === 0) return 0;
    get().commit(what);
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          entries: next,
          reservations: undefined,
          audit: noteChange(s.doc.ipam, {
            action: 'edited',
            object: 'address',
            label: `${changed} addresses`,
            changes: [{ field: what }],
          }),
        },
      },
      dirty: true,
    }));
    return changed;
  },

  removeIpamEntry(id) {
    const gone = entriesOf(get().doc.ipam).find((e) => e.id === id);
    if (!gone) return;
    get().commit('Remove an address');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          entries: entriesOf(s.doc.ipam).filter((e) => e.id !== id),
          reservations: undefined,
          audit: noteChange(s.doc.ipam, { action: 'removed', object: 'address', label: gone.address }),
        },
      },
      dirty: true,
    }));
  },

  addIpamRange(range) {
    const problem = rangeProblem(range.from, range.to);
    if (problem) return problem;
    // A range is drawn in the subnet that holds its first address, in its
    // own routing table. One that sat in no subnet, or ran past the end of
    // its subnet, was kept and shown nowhere: it could not be seen, and so
    // could not be removed either.
    const table = range.vrfId ?? DEFAULT_VRF.id;
    const first = toValue(range.from)!;
    const holder = ipamModelOf(get().doc)
      .blocks.filter((b) => b.vrfId === table && first >= b.network && first < b.network + 2 ** (32 - b.prefix))
      .sort((a, b) => b.prefix - a.prefix)[0];
    if (!holder) return `${range.from.trim()} is in no subnet of the register. Add the subnet first.`;
    const outside = rangeProblem(range.from, range.to, holder);
    if (outside) return `${outside} ${range.from.trim()} is in ${holder.cidr}.`;
    get().commit('Add a range');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          ranges: [
            ...(s.doc.ipam?.ranges ?? []),
            {
              id: uid(), from: range.from.trim(), to: range.to.trim(), kind: range.kind,
              ...extras(range, 'from', 'to', 'kind'),
            },
          ],
        },
      },
      dirty: true,
    }));
    return null;
  },

  updateIpamRange(id, patch) {
    const had = get().doc.ipam?.ranges ?? [];
    const at = had.find((r) => r.id === id);
    if (!at) return 'That range is no longer in the register.';
    const from = (patch.from ?? at.from).trim();
    const to = (patch.to ?? at.to).trim();
    const problem = rangeProblem(from, to);
    if (problem) return problem;
    get().commit('Edit a range');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          ranges: (s.doc.ipam?.ranges ?? []).map((r) => {
            if (r.id !== id) return r;
            return {
              id: r.id, from, to, kind: patch.kind ?? r.kind,
              ...extras({ ...r, ...patch }, 'id', 'from', 'to', 'kind'),
            };
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  removeIpamRange(id) {
    if (!(get().doc.ipam?.ranges ?? []).some((r) => r.id === id)) return;
    get().commit('Remove a range');
    set((s) => ({
      doc: { ...s.doc, ipam: { ...s.doc.ipam, ranges: (s.doc.ipam?.ranges ?? []).filter((r) => r.id !== id) } },
      dirty: true,
    }));
  },

  /** The register edits the device, not a copy of it. Every page is
   *  searched, because the register is project-wide and `updateNodeData` only
   *  reaches the page being looked at. */
  editDeviceAddress(nodeId, addressId, patch) {
    if (patch.address !== undefined && toValue(patch.address) === null) return 'That is not an IPv4 address.';
    const page = get().doc.pages.find((p) => p.nodes.some((n) => n.id === nodeId));
    if (!page) return 'That device is no longer in this project.';
    get().commit('Edit an address');
    set((s) => ({
      doc: {
        ...s.doc,
        pages: s.doc.pages.map((p) =>
          p.id !== page.id
            ? p
            : {
                ...p,
                nodes: p.nodes.map((n) => {
                  if (n.id !== nodeId) return n;
                  const d = n.data as DeviceNodeData;
                  const addresses = (d.addresses ?? []).map((a) =>
                    a.id !== addressId
                      ? a
                      : {
                          ...a,
                          ...(patch.address !== undefined ? { address: patch.address.trim() } : {}),
                          ...(patch.interfaceLabel !== undefined ? { label: patch.interfaceLabel.trim() } : {}),
                        },
                  );
                  return {
                    ...n,
                    data: {
                      ...d,
                      addresses,
                      ...(patch.label !== undefined ? { label: patch.label.trim() } : {}),
                      ...(patch.mac !== undefined ? { mac: patch.mac.trim() } : {}),
                      ...(patch.hostname !== undefined ? { hostname: patch.hostname.trim() } : {}),
                    },
                  } as TopoNode;
                }),
              },
        ),
      },
      dirty: true,
    }));
    if (patch.address !== undefined) get().ensureNodeCheck(nodeId);
    return null;
  },

  addIpamContainer(container) {
    const problem = subnetProblem(container.cidr);
    if (problem) return problem;
    const cidr = normaliseCidr(container.cidr)!;
    const name = container.name.trim();
    if (!name) return 'Give the container a name.';
    const had = get().doc.ipam?.containers ?? [];
    const vrfId = container.vrfId ?? DEFAULT_VRF.id;
    if (had.some((c) => normaliseCidr(c.cidr) === cidr && (c.vrfId ?? DEFAULT_VRF.id) === vrfId)) {
      return `${cidr} is already a container here.`;
    }
    get().commit('Add a container');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          containers: [...had, { id: uid(), cidr, name, ...extras(container, 'cidr', 'name') }],
          audit: noteChange(s.doc.ipam, { action: 'added', object: 'container', label: `${cidr} ${name}` }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  updateIpamContainer(id, patch) {
    const had = get().doc.ipam?.containers ?? [];
    const at = had.find((c) => c.id === id);
    if (!at) return 'That container is no longer in the register.';
    let cidr = at.cidr;
    if (patch.cidr !== undefined) {
      const problem = subnetProblem(patch.cidr);
      if (problem) return problem;
      cidr = normaliseCidr(patch.cidr)!;
    }
    const name = (patch.name ?? at.name).trim();
    if (!name) return 'Give the container a name.';
    get().commit('Edit a container');
    const next: IpamContainer = { id: at.id, cidr, name, ...extras({ ...at, ...patch }, 'id', 'cidr', 'name') };
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          containers: (s.doc.ipam?.containers ?? []).map((c) => (c.id === id ? next : c)),
          audit: noteChange(s.doc.ipam, {
            action: 'edited', object: 'container', label: cidr, changes: diffOf(at, next),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  /** The subnets inside it are left exactly where they are: a container is a
   *  folder, and removing a folder does not delete the network. */
  removeIpamContainer(id) {
    const gone = (get().doc.ipam?.containers ?? []).find((c) => c.id === id);
    if (!gone) return;
    get().commit('Remove a container');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          containers: (s.doc.ipam?.containers ?? []).filter((c) => c.id !== id),
          subnets: (s.doc.ipam?.subnets ?? []).map((x) => (x.containerId === id ? { ...x, containerId: undefined } : x)),
          audit: noteChange(s.doc.ipam, { action: 'removed', object: 'container', label: `${gone.cidr} ${gone.name}` }),
        },
      },
      dirty: true,
    }));
  },

  addIpamVrf(vrf) {
    const name = vrf.name.trim();
    if (!name) return 'Give the routing table a name.';
    const had = get().doc.ipam?.vrfs ?? [];
    if (name.toLowerCase() === DEFAULT_VRF.name.toLowerCase() || had.some((v) => v.name.trim().toLowerCase() === name.toLowerCase())) {
      return `There is already a routing table called ${name}.`;
    }
    get().commit('Add a routing table');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          vrfs: [...had, { id: uid(), name, ...extras(vrf, 'name') }],
          audit: noteChange(s.doc.ipam, { action: 'added', object: 'routing table', label: name }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  updateIpamVrf(id, patch) {
    const had = get().doc.ipam?.vrfs ?? [];
    const at = had.find((v) => v.id === id);
    if (!at) return 'That routing table is no longer in the register.';
    const name = (patch.name ?? at.name).trim();
    if (!name) return 'Give the routing table a name.';
    get().commit('Edit a routing table');
    const next: IpamVrf = { id: at.id, name, ...extras({ ...at, ...patch }, 'id', 'name') };
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          vrfs: (s.doc.ipam?.vrfs ?? []).map((v) => (v.id === id ? next : v)),
          audit: noteChange(s.doc.ipam, {
            action: 'edited', object: 'routing table', label: name, changes: diffOf(at, next),
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  /** Refused while anything is still in it: a subnet whose routing table has
   *  gone is a subnet that has quietly moved to the default one. */
  removeIpamVrf(id) {
    const ipam = get().doc.ipam;
    const gone = (ipam?.vrfs ?? []).find((v) => v.id === id);
    if (!gone) return 'That routing table is no longer in the register.';
    const inUse =
      (ipam?.subnets ?? []).filter((x) => x.vrfId === id).length +
      (ipam?.containers ?? []).filter((c) => c.vrfId === id).length +
      entriesOf(ipam).filter((e) => e.vrfId === id).length;
    if (inUse > 0) {
      return `${gone.name} still holds ${inUse} thing${inUse === 1 ? '' : 's'}. Move or remove them first.`;
    }
    get().commit('Remove a routing table');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          vrfs: (s.doc.ipam?.vrfs ?? []).filter((v) => v.id !== id),
          audit: noteChange(s.doc.ipam, { action: 'removed', object: 'routing table', label: gone.name }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  /**
   * One declared subnet becomes several, in one step.
   *
   * The addresses and ranges inside are not touched: they are derived from
   * where they sit, so once the children exist every one of them is already
   * in the right child. What this does is replace the declaration — which is
   * why a range straddling a new boundary is a question for the person, and
   * the screen asks it before calling this.
   */
  splitIpamSubnet(cidr, vrfId, into) {
    const normal = normaliseCidr(cidr);
    if (!normal) return 'That is not an IPv4 subnet.';
    const parsed = parseCidrOf(normal)!;
    if (!Number.isInteger(into) || into <= parsed.prefix || into > 32) {
      return `A /${into} is not a smaller subnet than ${normal}.`;
    }
    if (into - parsed.prefix > 8) return 'That is too many subnets at once. Split in smaller steps.';
    const had = get().doc.ipam?.subnets ?? [];
    const parent = had.find((x) => normaliseCidr(x.cidr) === normal && (x.vrfId ?? DEFAULT_VRF.id) === vrfId);

    const size = 2 ** (32 - into);
    const count = 2 ** (into - parsed.prefix);
    const children = Array.from({ length: count }, (_, i) => ({
      id: uid(),
      cidr: `${addressOf(parsed.network + i * size)}/${into}`,
      ...(parent?.name ? { name: `${parent.name} ${i + 1}` } : {}),
      ...(parent?.vlan !== undefined ? { vlan: parent.vlan } : {}),
      ...(vrfId !== DEFAULT_VRF.id ? { vrfId } : {}),
      ...(parent?.containerId ? { containerId: parent.containerId } : {}),
      // A split moves nothing to another building or another owner.
      ...carriedBy(parent),
    }));

    get().commit('Split a subnet');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          subnets: [...(s.doc.ipam?.subnets ?? []).filter((x) => x.id !== parent?.id), ...children],
          audit: noteChange(s.doc.ipam, {
            action: 'split', object: 'subnet', label: normal,
            changes: [{ field: 'into', after: children.map((c) => c.cidr).join(', ') }],
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  /** Two declared subnets become the one they are the halves of. */
  mergeIpamSubnets(cidrs, vrfId, into) {
    const target = normaliseCidr(into);
    if (!target) return 'That is not an IPv4 subnet.';
    const had = get().doc.ipam?.subnets ?? [];
    const wanted = cidrs.map((c) => normaliseCidr(c));
    const parts = had.filter(
      (x) => wanted.includes(normaliseCidr(x.cidr)) && (x.vrfId ?? DEFAULT_VRF.id) === vrfId,
    );
    const first = parts[0];
    get().commit('Merge subnets');
    set((s) => ({
      doc: {
        ...s.doc,
        ipam: {
          ...s.doc.ipam,
          subnets: [
            ...(s.doc.ipam?.subnets ?? []).filter((x) => !parts.some((p) => p.id === x.id)),
            {
              id: uid(),
              cidr: target,
              ...(first?.name ? { name: first.name } : {}),
              ...(first?.vlan !== undefined ? { vlan: first.vlan } : {}),
              ...(vrfId !== DEFAULT_VRF.id ? { vrfId } : {}),
              ...(first?.containerId ? { containerId: first.containerId } : {}),
              // Only what every half agreed on.
              ...agreedBy(parts),
            },
          ],
          audit: noteChange(s.doc.ipam, {
            action: 'merged', object: 'subnet', label: target,
            changes: [{ field: 'from', before: cidrs.join(', ') }],
          }),
        },
      },
      dirty: true,
    }));
    return null;
  },

  addRack(name, units) {
    const trimmed = name.trim();
    const racks = get().doc.racks ?? [];
    const problem = rackNameProblem(racks, trimmed) ?? rackUnitsProblem(units);
    if (problem) return problem;
    get().commit('Add a rack');
    set((s) => ({ doc: { ...s.doc, racks: [...(s.doc.racks ?? []), { id: uid(), name: trimmed, units }] }, dirty: true }));
    return null;
  },

  updateRack(id, patch) {
    const doc = get().doc;
    const racks = doc.racks ?? [];
    const rack = racks.find((r) => r.id === id);
    if (!rack) return 'That rack is no longer there.';
    const name = patch.name?.trim() ?? rack.name;
    const units = patch.units ?? rack.units;
    const problem =
      (name.toLowerCase() !== rack.name.toLowerCase() ? rackNameProblem(racks, name) : null) ?? rackUnitsProblem(units);
    if (problem) return problem;
    const members = [...rackables(doc).filter((d) => sameRack(d.rack, rack.name)), ...furnitureRackables(rack)];
    const over = members.find((d) => (spanOf(d)?.top ?? 0) > units);
    if (over) return `${over.label} sits at U${spanOf(over)!.top}, above ${units}U. Move it first.`;
    get().commit('Change a rack');
    // Renaming carries the devices with it: they name the rack they are in.
    const moved = new Map(members.filter((d) => d.kind !== 'furniture').map((d) => [d.id, { rack: name }]));
    // The place and the limits travel in the same patch; an
    // empty string clears a field.
    const rest: Partial<Rack> = {};
    for (const k of ['building', 'floor', 'room', 'row', 'position', 'notes', 'revision'] as const) {
      if (patch[k] !== undefined) rest[k] = patch[k]!.trim() || undefined;
    }
    if (patch.numbering !== undefined) rest.numbering = patch.numbering === 'top' ? 'top' : undefined;
    if (patch.form !== undefined) rest.form = patch.form === '4-post' ? undefined : patch.form;
    for (const k of ['powerLimitW', 'weightLimitKg', 'widthMm', 'depthMm'] as const) {
      if (patch[k] !== undefined) rest[k] = Number.isFinite(patch[k]) && patch[k]! > 0 ? patch[k] : undefined;
    }
    // The spot on the floor, or none; NaN clears it.
    for (const k of ['floorX', 'floorY'] as const) {
      if (patch[k] !== undefined) rest[k] = Number.isFinite(patch[k]) ? patch[k] : undefined;
    }
    if (patch.facing !== undefined) rest.facing = ['n', 'e', 's', 'w'].includes(patch.facing) ? patch.facing : undefined;
    set((s) => ({
      doc: {
        ...patchDevices(s.doc, moved),
        racks: (s.doc.racks ?? []).map((r) => (r.id === id ? { ...r, ...rest, name, units } : r)),
      },
      dirty: true,
    }));
    return null;
  },

  removeRack(id) {
    if (!(get().doc.racks ?? []).some((r) => r.id === id)) return;
    get().commit('Remove a rack');
    // Devices keep their rack name and U: removing the drawing of a rack does
    // not unrack anything, and adding it back puts them where they were.
    set((s) => ({ doc: { ...s.doc, racks: (s.doc.racks ?? []).filter((r) => r.id !== id) }, dirty: true }));
  },

  placeInRack(nodeId, rackId, u, face) {
    const doc = get().doc;
    const rack = (doc.racks ?? []).find((r) => r.id === rackId);
    const devices = rackables(doc);
    const device = devices.find((d) => d.id === nodeId);
    if (!rack || !device) return 'That rack or device is no longer there.';
    const problem = placementProblem(rack, [...devices, ...furnitureRackables(rack)], device, u, face);
    if (problem) return problem;
    get().commit('Place in a rack');
    set((s) => ({
      doc: patchDevices(s.doc, new Map([[nodeId, { rack: rack.name, rackU: u, ...(face ? { rackFace: face } : {}) }]])),
      dirty: true,
    }));
    return null;
  },

  resizeInRack(nodeId, rackId, u, units, face) {
    const doc = get().doc;
    const rack = (doc.racks ?? []).find((r) => r.id === rackId);
    const devices = rackables(doc);
    const device = devices.find((d) => d.id === nodeId);
    if (!rack || !device) return 'That rack or device is no longer there.';
    if (!Number.isInteger(units) || units < 1) return 'A mounted device is at least 1U.';
    const problem = placementProblem(rack, [...devices, ...furnitureRackables(rack)], { ...device, rackUnits: units }, u, face);
    if (problem) return problem;
    if (device.rackU === u && device.rackUnits === units) return null;
    get().commit('Change a height in a rack');
    set((s) => ({
      doc: patchDevices(s.doc, new Map([[nodeId, { rack: rack.name, rackU: u, rackUnits: units, ...(face ? { rackFace: face } : {}) }]])),
      dirty: true,
    }));
    return null;
  },

  duplicateRack(id) {
    const racks = get().doc.racks ?? [];
    const rack = racks.find((r) => r.id === id);
    if (!rack) return null;
    const names = new Set(racks.map((r) => r.name.toLowerCase()));
    let name = `${rack.name} copy`;
    for (let n = 2; names.has(name.toLowerCase()); n++) name = `${rack.name} copy ${n}`;
    const copy: Rack = { ...rack, id: uid(), name, floorX: undefined, floorY: undefined, items: (rack.items ?? []).map((f) => ({ ...f, id: uid(), powerFeeds: undefined })) };
    // Its position in the row is the next one along, so it stands beside the original.
    const pos = Number(rack.position);
    if (Number.isFinite(pos) && rack.position) copy.position = String(pos + 1).padStart(rack.position.length, '0');
    get().commit('Duplicate a rack');
    set((s) => ({ doc: { ...s.doc, racks: [...(s.doc.racks ?? []), copy] }, dirty: true }));
    return copy.id;
  },

  renumberRacks(patches) {
    const byId = new Map(patches.map((p) => [p.id, p]));
    const racks = get().doc.racks ?? [];
    if (!racks.some((r) => { const p = byId.get(r.id); return p && (p.row !== r.row || p.position !== r.position); })) return;
    get().commit('Number the racks as they stand');
    set((s) => ({
      doc: { ...s.doc, racks: (s.doc.racks ?? []).map((r) => { const p = byId.get(r.id); return p ? { ...r, row: p.row, position: p.position } : r; }) },
      dirty: true,
    }));
  },

  takeOutOfRack(nodeId) {
    get().commit('Take out of a rack');
    set((s) => ({ doc: patchDevices(s.doc, new Map([[nodeId, { rackU: undefined }]])), dirty: true }));
  },

  setRackDetails(nodeId, patch) {
    const doc = get().doc;
    const devices = rackables(doc);
    const device = devices.find((d) => d.id === nodeId);
    if (!device) return 'That device is no longer there.';
    const rack = (doc.racks ?? []).find((r) => sameRack(device.rack, r.name));
    // A change of face or depth can make a placed box collide: refused, the
    // same as a move into occupied space.
    if (rack && spanOf(device) && (patch.rackFace !== undefined || patch.rackDepth !== undefined)) {
      const changed: Rackable = { ...device, ...patch };
      const problem = placementProblem(rack, [...devices, ...furnitureRackables(rack)], changed, device.rackU!, changed.rackFace);
      if (problem) return problem;
    }
    get().commit('Change how a device is racked');
    set((s) => ({ doc: patchDevices(s.doc, new Map([[nodeId, patch]])), dirty: true }));
    return null;
  },

  addFurniture(rackId, kind, label, units, u, face) {
    const rack = (get().doc.racks ?? []).find((r) => r.id === rackId);
    if (!rack) return 'That rack is no longer there.';
    const item = newFurniture(kind, uid(), label, units);
    // It lands on the face it was dropped on, whatever its kind's habit.
    if (face) item.face = face;
    const problem = furnitureProblem(item);
    if (problem) return problem;
    if (u !== undefined && item.units > 0) {
      const others = [...rackables(get().doc), ...furnitureRackables(rack)];
      const asRackable: Rackable = { id: item.id, label: item.label, rack: rack.name, rackUnits: item.units, rackFace: item.face, rackDepth: item.depth, kind: 'furniture', furniture: item.kind };
      const blocked = placementProblem(rack, others, asRackable, u, item.face);
      if (blocked) return blocked;
      item.u = u;
    }
    get().commit(kind === 'reserved' ? 'Reserve rack space' : 'Add to a rack');
    set((s) => ({ doc: { ...s.doc, racks: (s.doc.racks ?? []).map((r) => (r.id === rackId ? { ...r, items: [...(r.items ?? []), item] } : r)) }, dirty: true }));
    return null;
  },

  updateFurniture(rackId, itemId, patch) {
    const doc = get().doc;
    const rack = (doc.racks ?? []).find((r) => r.id === rackId);
    const item = rack?.items?.find((f) => f.id === itemId);
    if (!rack || !item) return 'That item is no longer there.';
    const next: RackFurniture = { ...item, ...patch };
    if (patch.label !== undefined) next.label = patch.label.trim();
    const problem = furnitureProblem(next);
    if (problem) return problem;
    // A change of height, face or depth can make a placed item collide.
    if (next.u !== undefined && next.units > 0) {
      const others = [...rackables(doc), ...furnitureRackables(rack).filter((f) => f.id !== itemId)];
      const asRackable: Rackable = { id: next.id, label: next.label, rack: rack.name, rackU: next.u, rackUnits: next.units, rackFace: next.face, rackDepth: next.depth, kind: 'furniture', furniture: next.kind };
      const blocked = placementProblem(rack, others, asRackable, next.u, next.face);
      if (blocked) return blocked;
    }
    for (const k of Object.keys(next) as (keyof RackFurniture)[]) if (next[k] === undefined) delete next[k];
    get().commit('Change a rack item');
    set((s) => ({ doc: { ...s.doc, racks: (s.doc.racks ?? []).map((r) => (r.id === rackId ? { ...r, items: (r.items ?? []).map((f) => (f.id === itemId ? next : f)) } : r)) }, dirty: true }));
    return null;
  },

  placeFurniture(rackId, itemId, u, face) {
    const doc = get().doc;
    const rack = (doc.racks ?? []).find((r) => r.id === rackId);
    const item = rack?.items?.find((f) => f.id === itemId);
    if (!rack || !item) return 'That item is no longer there.';
    return get().updateFurniture(rackId, itemId, { u, ...(face ? { face } : {}) });
  },

  moveFurniture(fromRackId, itemId, toRackId, u, face) {
    if (fromRackId === toRackId) return get().placeFurniture(toRackId, itemId, u, face);
    const doc = get().doc;
    const from = (doc.racks ?? []).find((r) => r.id === fromRackId);
    const to = (doc.racks ?? []).find((r) => r.id === toRackId);
    const item = from?.items?.find((f) => f.id === itemId);
    if (!from || !to || !item) return 'That item is no longer there.';
    // The item itself, not a new one of its kind: made again in the other
    // rack it arrived bare, with what had been written on it left behind.
    const next: RackFurniture = { ...item, ...(item.units > 0 ? { u } : {}), ...(face ? { face } : {}) };
    if (next.u !== undefined && next.units > 0) {
      const others = [...rackables(doc), ...furnitureRackables(to)];
      const asRackable: Rackable = { id: next.id, label: next.label, rack: to.name, rackU: next.u, rackUnits: next.units, rackFace: next.face, rackDepth: next.depth, kind: 'furniture', furniture: next.kind };
      const blocked = placementProblem(to, others, asRackable, next.u, next.face);
      if (blocked) return blocked;
    }
    get().commit('Move to another rack');
    set((s) => ({
      doc: {
        ...s.doc,
        racks: (s.doc.racks ?? []).map((r) =>
          r.id === fromRackId
            ? { ...r, items: (r.items ?? []).filter((f) => f.id !== itemId) }
            : r.id === toRackId
              ? { ...r, items: [...(r.items ?? []), next] }
              : r,
        ),
      },
      dirty: true,
    }));
    return null;
  },

  removeFurniture(rackId, itemId) {
    if (!(get().doc.racks ?? []).some((r) => r.id === rackId && r.items?.some((f) => f.id === itemId))) return;
    get().commit('Remove from a rack');
    set((s) => ({ doc: { ...s.doc, racks: (s.doc.racks ?? []).map((r) => (r.id === rackId ? { ...r, items: (r.items ?? []).filter((f) => f.id !== itemId) } : r)) }, dirty: true }));
  },

  shiftInRack(rackId, ids, delta) {
    return applyMoves(get, set, rackId, (rack, all) => shiftPlan(rack, all, ids, delta), 'Move in a rack');
  },

  closeGapsInRack(rackId, ids) {
    return applyMoves(get, set, rackId, (rack, all) => closeGapsPlan(rack, all, ids), 'Close the gaps');
  },

  takeOut(ids) {
    const doc = get().doc;
    const want = new Set(ids);
    const devices = rackables(doc).filter((d) => want.has(d.id) && d.rackU !== undefined).map((d) => d.id);
    const racks = (doc.racks ?? []).filter((r) => r.items?.some((f) => want.has(f.id)));
    if (devices.length === 0 && racks.length === 0) return;
    get().commit('Take out of a rack');
    set((s) => ({
      doc: {
        ...patchDevices(s.doc, new Map(devices.map((id) => [id, { rackU: undefined }]))),
        racks: (s.doc.racks ?? []).map((r) => (r.items?.some((f) => want.has(f.id)) ? { ...r, items: (r.items ?? []).filter((f) => !want.has(f.id)) } : r)),
      },
      dirty: true,
    }));
  },

  pasteLayout(rackId, layout) {
    const doc = get().doc;
    const rack = (doc.racks ?? []).find((r) => r.id === rackId);
    if (!rack) return 'That rack is no longer there.';
    if (layout.items.length === 0) return `${layout.from} had nothing to copy.`;
    const plan = pastePlan(rack, [...rackables(doc), ...furnitureRackables(rack)], layout, layout.items.map(() => uid()));
    get().commit('Paste a rack layout');
    set((s) => ({ doc: { ...s.doc, racks: (s.doc.racks ?? []).map((r) => (r.id === rackId ? { ...r, items: [...(r.items ?? []), ...plan.items] } : r)) }, dirty: true }));
    return `${plan.placed} of ${layout.items.length} from ${layout.from} placed in ${rack.name}${plan.left ? `; ${plan.left} left unplaced where the U was taken` : ''}.`;
  },

  addTemplate(t) {
    if (!t.name.trim()) return 'A template needs a name.';
    const have = get().doc.deviceTemplates ?? [];
    if (have.some((x) => x.id === t.id)) return `There is already a template ${t.name}.`;
    get().commit('Add a template');
    set((s) => ({ doc: { ...s.doc, deviceTemplates: [...(s.doc.deviceTemplates ?? []), t] }, dirty: true }));
    return null;
  },

  removeTemplate(id) {
    if (!(get().doc.deviceTemplates ?? []).some((x) => x.id === id)) return;
    get().commit('Remove a template');
    set((s) => ({ doc: { ...s.doc, deviceTemplates: (s.doc.deviceTemplates ?? []).filter((x) => x.id !== id) } , dirty: true }));
  },

  applyTemplate(nodeId, t) {
    const doc = get().doc;
    const device = rackables(doc).find((d) => d.id === nodeId);
    if (!device) return 'That device is no longer there.';
    const fields = deviceFieldsFrom(t);
    // A placed box that grows must still fit where it is.
    const rack = (doc.racks ?? []).find((r) => sameRack(device.rack, r.name));
    if (rack && device.rackU !== undefined) {
      const grown: Rackable = { ...device, rackUnits: fields.rackUnits, rackDepth: fields.rackDepth };
      const problem = placementProblem(rack, [...rackables(doc), ...furnitureRackables(rack)], grown, device.rackU, device.rackFace);
      if (problem) return problem;
    }
    get().commit('Apply a template');
    set((s) => ({ doc: patchDevices(s.doc, new Map([[nodeId, { ...fields, ...(t.deviceType && t.deviceType !== 'generic' ? { deviceType: t.deviceType as DeviceNodeData['deviceType'] } : {}) }]])), dirty: true }));
    return null;
  },

  fillHeightsFromTemplates() {
    const doc = get().doc;
    const devices = allNodes(doc).filter((n) => n.type === 'device').map((n) => ({ id: n.id, data: n.data as DeviceNodeData }));
    const plan = planTemplateFill(devices, doc.deviceTemplates ?? []);
    // A device that already has a U (a sheet can give one without a height)
    // must still fit there at the template's height, as when one template is
    // applied by hand; one that would not is left as it is and named.
    let placed = rackables(doc);
    const patches = new Map<string, Partial<DeviceNodeData>>();
    const blocked: { label: string; problem: string }[] = [];
    for (const [id, patch] of plan.patches) {
      const device = placed.find((d) => d.id === id);
      const rack = device && device.rackU !== undefined ? (doc.racks ?? []).find((r) => sameRack(device.rack, r.name)) : undefined;
      if (device && rack && device.rackU !== undefined) {
        const grown: Rackable = { ...device, rackUnits: patch.rackUnits ?? device.rackUnits, rackDepth: patch.rackDepth ?? device.rackDepth };
        const problem = placementProblem(rack, [...placed, ...furnitureRackables(rack)], grown, device.rackU, device.rackFace);
        if (problem) {
          blocked.push({ label: device.label, problem });
          continue;
        }
        placed = placed.map((d) => (d.id === id ? grown : d));
      }
      patches.set(id, patch);
    }
    const said = { filled: patches.size, unmatched: plan.unmatched.map(({ label, model }) => ({ label, model })), noModel: plan.noModel, blocked };
    if (patches.size === 0) return said;
    get().commit('Fill heights from templates');
    set((s) => ({ doc: patchDevices(s.doc, patches), dirty: true }));
    return said;
  },

  addStack(stack) {
    const problem = stackProblem(stack, stackPreset(stack.technology));
    if (problem) return problem;
    const taken = (get().doc.stacks ?? []).flatMap((s) => s.members.map((m) => m.nodeId));
    const twice = stack.members.find((m) => taken.includes(m.nodeId));
    if (twice) return 'A device can be in one stack only.';
    get().commit('Add a stack');
    set((s) => ({ doc: { ...s.doc, stacks: [...(s.doc.stacks ?? []), { ...stack, id: uid(), name: stack.name.trim() }] }, dirty: true }));
    return null;
  },

  updateStack(id, patch) {
    const was = (get().doc.stacks ?? []).find((s) => s.id === id);
    if (!was) return 'That stack is no longer there.';
    const next: Stack = { ...was, ...patch, id };
    const problem = stackProblem(next, stackPreset(next.technology));
    if (problem) return problem;
    const taken = (get().doc.stacks ?? []).filter((s) => s.id !== id).flatMap((s) => s.members.map((m) => m.nodeId));
    const twice = next.members.find((m) => taken.includes(m.nodeId));
    if (twice) return 'A device can be in one stack only.';
    get().commit('Change a stack');
    set((s) => ({ doc: { ...s.doc, stacks: (s.doc.stacks ?? []).map((x) => (x.id === id ? { ...next, name: next.name.trim() } : x)) }, dirty: true }));
    return null;
  },

  removeStack(id) {
    if (!(get().doc.stacks ?? []).some((s) => s.id === id)) return;
    get().commit('Remove a stack');
    set((s) => ({ doc: { ...s.doc, stacks: (s.doc.stacks ?? []).filter((x) => x.id !== id) }, dirty: true }));
  },

  buildRacksFromDevices() {
    const doc = get().doc;
    const before = doc.racks ?? [];
    const got = racksFromDevices(before, rackables(doc), uid);
    const added = got.racks.length - before.length;
    if (added === 0 && got.placed.size === 0) return { racks: 0, placed: 0, full: got.full.map((d) => d.label) };
    get().commit('Build racks from devices');
    const patches = new Map([...got.placed].map(([id, u]) => [id, { rackU: u }]));
    set((s) => ({ doc: { ...patchDevices(s.doc, patches), racks: got.racks }, dirty: true }));
    return { racks: added, placed: got.placed.size, full: got.full.map((d) => d.label) };
  },

  saveProbeTemplate(t) {
    if (!t.name.trim()) return;
    set((s) => ({ doc: { ...s.doc, probeTemplates: withTemplate(s.doc.probeTemplates ?? [], t) }, dirty: true }));
  },

  deleteProbeTemplate(id) {
    set((s) => ({ doc: { ...s.doc, probeTemplates: (s.doc.probeTemplates ?? []).filter((t) => t.id !== id) }, dirty: true }));
  },

  applyProbeTemplate(templateId, nodeIds) {
    const doc = get().doc;
    const t = (doc.probeTemplates ?? []).find((x) => x.id === templateId);
    const meta = get().meta;
    if (!t || !meta) return { added: 0, skipped: [] };
    const skipped: string[] = [];
    const probes: Probe[] = [];
    for (const id of nodeIds) {
      const node = nodeById(doc, id);
      if (!node || node.type !== 'device') continue;
      const d = node.data as DeviceNodeData;
      const target = targetOf(d);
      if (!target) {
        skipped.push(d.label);
        continue;
      }
      probes.push(probeFromTemplate(t, 'node', id, meta.id, target, uid()));
    }
    if (probes.length) {
      get().commit(`Add ${t.name}`);
      set((s) => ({ doc: { ...s.doc, probes: [...s.doc.probes, ...probes] }, dirty: true }));
    }
    return { added: probes.length, skipped };
  },

  applyCrawlChanges(accepted, undoLabel = 'Apply a crawl', pageId = activePage(get().doc).id) {
    const nothing = { added: [], links: 0, tidied: { devices: 0, links: 0 } };
    if (accepted.length === 0 || !get().doc.pages.some((p) => p.id === pageId)) return nothing;
    get().commit(undoLabel);
    // Written the way the assistant's drawing of a run is: `crawlChangesOn`.
    const applied = crawlChangesOn(get().doc, pageId, accepted);
    set({ doc: applied.doc, dirty: true });
    for (const c of accepted) if (c.patch && 'addresses' in c.patch.data) get().ensureNodeCheck(c.patch.id);
    return { added: applied.added, links: applied.links, tidied: applied.tidied };
  },

  applyAssistantEdit(next) {
    if (get().refuseViewOnly()) return false;
    get().commit('Assistant');
    // Nothing stays named as selected that the edit took away.
    const there = new Set([...allNodes(next).map((n) => n.id), ...allEdges(next).map((e) => e.id)]);
    set((s) => ({
      doc: next,
      dirty: true,
      selectedNodeId: s.selectedNodeId && there.has(s.selectedNodeId) ? s.selectedNodeId : null,
      selectedEdgeId: s.selectedEdgeId && there.has(s.selectedEdgeId) ? s.selectedEdgeId : null,
    }));
    return true;
  },

  setIntentRules(rules) {
    get().commit();
    set((s) => ({ doc: { ...s.doc, intentRules: rules }, dirty: true }));
  },

  setAssertions(assertions) {
    get().commit();
    set((s) => ({ doc: { ...s.doc, assertions }, dirty: true }));
  },

  setLifecycle(rows) {
    get().commit();
    set((s) => ({ doc: { ...s.doc, lifecycle: rows }, dirty: true }));
  },

  saveCrawlProfile(profile) {
    const clean = readProfile(profile);
    if (!clean) return;
    set((s) => ({ doc: { ...s.doc, crawlProfiles: withProfile(s.doc.crawlProfiles ?? [], clean) }, dirty: true }));
  },

  deleteCrawlProfile(id) {
    set((s) => ({ doc: { ...s.doc, crawlProfiles: (s.doc.crawlProfiles ?? []).filter((p) => p.id !== id) }, dirty: true }));
  },

  setCredentialRules(rules) {
    set((s) => ({ doc: { ...s.doc, credentialRules: rules }, dirty: true }));
  },

  noteGuide(...steps) {
    const guide = get().doc.guide;
    // Only the steps this project's tour has: searching on a first-crawl
    // tour is not one of its steps.
    const ids = new Set(guideSteps(guide?.kind).map((step) => step.id));
    const fresh = steps.filter((id) => guide && ids.has(id) && !guide.done.includes(id));
    if (!guide || fresh.length === 0 || get().viewOnly) return;
    set((s) => ({ doc: { ...s.doc, guide: { ...guide, done: [...guide.done, ...fresh] } }, dirty: true }));
  },

  hideGuide() {
    const guide = get().doc.guide;
    if (!guide) return;
    set((s) => ({ doc: { ...s.doc, guide: { ...guide, hidden: true } }, dirty: true }));
  },

  showGuideAgain() {
    if (!get().meta) return;
    const kind: GuideKind = get().doc.guide?.kind ?? (get().doc.guide ? 'sample' : 'crawl');
    set((s) => ({ doc: { ...s.doc, guide: kind === 'sample' ? { done: [] } : { kind, done: [] } }, dirty: true, helpOpen: false }));
    // The first-crawl tour's steps are in Discover.
    if (kind === 'crawl') get().requestPanelTab('crawl');
  },

  bumpVault() {
    set((s) => ({ vaultRevision: s.vaultRevision + 1 }));
  },

  rememberCredential(kind, id) {
    set((s) => {
      const had = s.doc.credentialDefaults ?? {};
      const next =
        kind === 'ssh'
          ? { ...had, ssh: id }
          : { ...had, snmp: [...new Set([...(had.snmp ?? []), id])] };
      return { doc: { ...s.doc, credentialDefaults: next }, dirty: true };
    });
  },

  /** Another SSH login for the project, tried after the first. */
  addProjectSsh(id) {
    set((s) => {
      const had = s.doc.credentialDefaults ?? {};
      if (had.ssh === id || (had.sshMore ?? []).includes(id)) return s;
      // The first one saved is the project's first login.
      const next = had.ssh ? { ...had, sshMore: [...(had.sshMore ?? []), id] } : { ...had, ssh: id };
      return { doc: { ...s.doc, credentialDefaults: next }, dirty: true };
    });
  },

  /** One of the project's logins, replaced by another or removed. */
  replaceProjectCredential(kind, oldId, newId) {
    set((s) => {
      const had = s.doc.credentialDefaults ?? {};
      const swap = (list: string[] | undefined) => (list ?? []).flatMap((x) => (x === oldId ? (newId ? [newId] : []) : [x]));
      const next =
        kind === 'ssh'
          ? had.ssh === oldId
            ? { ...had, ssh: newId ?? had.sshMore?.[0], sshMore: newId ? had.sshMore : (had.sshMore ?? []).slice(1) }
            : { ...had, sshMore: swap(had.sshMore) }
          : { ...had, snmp: swap(had.snmp) };
      return { doc: { ...s.doc, credentialDefaults: next }, dirty: true };
    });
  },

  /** Without an `id`, the project forgets every credential of that kind;
   *  with one, only that credential, and only if it is the one in use. The
   *  first version read `id !== undefined && x !== id`, which emptied the
   *  whole SNMP list whenever it was called without an id. */
  forgetCredential(kind, id) {
    set((s) => {
      const had = s.doc.credentialDefaults;
      if (!had) return s;
      const next =
        kind === 'ssh'
          ? { ...had, ssh: id !== undefined && had.ssh !== id ? had.ssh : undefined }
          : { ...had, snmp: id === undefined ? [] : (had.snmp ?? []).filter((x) => x !== id) };
      return { doc: { ...s.doc, credentialDefaults: next }, dirty: true };
    });
  },

  setGridSnap(on) {
    set((s) => ({ doc: { ...s.doc, gridSnap: on }, dirty: true }));
  },

  setPortLabels(mode) {
    set((s) => ({ doc: { ...s.doc, portLabels: mode === 'always' ? undefined : mode }, dirty: true }));
  },

  setActivePage(id) {
    set((s) => ({ doc: setActivePageIn(s.doc, id) }));
  },

  onNodesChange(incoming) {
    // A size the canvas measured (no resize under way, nothing set on the
    // node's own width and height) is the drawing being read, not edited.
    // React Flow needs it kept on the node, which it reads again whenever it
    // takes the node back; but it is no step to undo and does not mark the
    // project changed, and the same size measured again leaves the node as
    // it was.
    const page = activePage(get().doc).nodes;
    const measuredOnly = (c: NodeChange<TopoNode>) => c.type === 'dimensions' && c.resizing === undefined && !c.setAttributes;
    let byId: Map<string, TopoNode> | null = null;
    const changes = incoming.filter((c) => {
      if (c.type !== 'dimensions' || !measuredOnly(c) || !c.dimensions) return true;
      byId ??= new Map(page.map((n) => [n.id, n]));
      const was = byId.get(c.id)?.measured;
      return !was || was.width !== c.dimensions.width || was.height !== c.dimensions.height;
    });
    if (changes.length === 0) return;
    const structural = changes.some((c) => c.type === 'remove' || c.type === 'add');
    // A resize is a step to undo, taken as the corner is first pulled and
    // not again while it is on its way: a shape under way says so itself.
    const resizeBegins = changes.some(
      (c) => c.type === 'dimensions' && c.resizing === true && !(page.find((n) => n.id === c.id) as { resizing?: boolean } | undefined)?.resizing,
    );
    if (structural || resizeBegins) get().commit();
    // Which device is selected is view state, not document state.
    // Marking the project dirty for it made a click look like unsaved work,
    // had autosave rewrite a document identical to the stored one, and let
    // closing ask about changes nobody made. Anything else still dirties.
    const substantive = changes.some((c) => c.type !== 'select' && !measuredOnly(c));
    set((s) => {
      const before = activePage(s.doc).nodes;
      let nodes = moveGroups(changes, before);
      // A device an arrangement placed and somebody then moved is pinned:
      // the next arrangement leaves it where it was put.
      if (changes.some((c) => c.type === 'position')) {
        const was = new Map(before.map((n) => [n.id, n.position]));
        nodes = nodes.map((n) => {
          const from = was.get(n.id);
          if ((n.data as DeviceNodeData).placedBy !== 'layout' || !from) return n;
          if (from.x === n.position.x && from.y === n.position.y) return n;
          return { ...n, data: { ...n.data, placedBy: 'hand' } } as TopoNode;
        });
      }
      const doc = withPage(s.doc, { nodes });
      return {
        doc,
        ...(substantive ? { dirty: true } : {}),
        ...(changes.some((c) => c.type === 'select') ? namedFromMarks(doc, s) : {}),
      };
    });
  },

  groupSelected() {
    const selected = activePage(get().doc).nodes.filter((n) => n.selected);
    // One object is not a group, and grouping is only meaningful across two.
    if (selected.length < 2) return;
    get().commit('Group');
    const groupId = uid();
    const ids = new Set(selected.map((n) => n.id));
    set((s) => ({
      doc: withPage(s.doc, {
        nodes: activePage(s.doc).nodes.map((n) =>
          ids.has(n.id) ? ({ ...n, data: { ...n.data, groupId } } as TopoNode) : n,
        ),
      }),
      dirty: true,
    }));
  },

  ungroup(nodeId) {
    const groupId = groupOf(activePage(get().doc).nodes.find((n) => n.id === nodeId));
    if (!groupId) return;
    get().commit('Ungroup');
    set((s) => ({
      doc: withPage(s.doc, {
        nodes: activePage(s.doc).nodes.map((n) => {
          if (groupOf(n) !== groupId) return n;
          const data = { ...n.data };
          delete (data as { groupId?: string }).groupId;
          return { ...n, data } as TopoNode;
        }),
      }),
      dirty: true,
    }));
  },

  groupBySubnet() {
    const { assignments, subnets, ungrouped } = bucketBySubnet(activePage(get().doc).nodes);
    if (assignments.size === 0) return { groups: 0, ungrouped };
    get().commit('Group by subnet');
    // One id per subnet rather than the subnet string itself: a group id is
    // opaque everywhere else, and making it meaningful here would invite
    // something to start parsing it.
    const ids = new Map(subnets.map((s) => [s, uid()]));
    set((state) => ({
      doc: withPage(state.doc, {
        nodes: activePage(state.doc).nodes.map((n) => {
          const subnet = assignments.get(n.id);
          return subnet
            ? ({ ...n, data: { ...n.data, groupId: ids.get(subnet) } } as TopoNode)
            : n;
        }),
      }),
      dirty: true,
    }));
    return { groups: subnets.length, ungrouped };
  },

  tidyLayout() {
    // Everything that stands free, notes and text with the devices, so
    // the order things were in is kept. Not a section or a box drawn
    // round other things: evened out as one of a row, it came away from
    // what it held. A section is put back round its devices after.
    const nodes = standingFree(activePage(get().doc).nodes);
    const { moved, rows } = evenOutSpacing(nodes);
    const locked = nodes.filter((n) => (n.data as { locked?: boolean }).locked).length;
    if (moved.size === 0) return { moved: 0, rows, locked };
    get().commit('Tidy layout');
    applyRearranged(get, set, (state) => {
      const frames = refitZones(activePage(state.doc).nodes, moved);
      const nodes = activePage(state.doc).nodes.map((n) => {
        const at = moved.get(n.id);
        return at ? ({ ...n, position: at } as TopoNode) : withFrame(n, frames);
      });
      // The sheet follows, for the same reason it does after Arrange.
      return withPage(state.doc, { nodes, canvas: { ...activePage(state.doc).canvas, sheetRect: pageForContent(nodes) } });
    });
    return { moved: moved.size, rows, locked };
  },

  autoLayout(kind) {
    const page = activePage(get().doc);
    // What is on the diagram, as Arrange by layer: only sections were left
    // out, and text and the boxes drawn round things were laid out as
    // devices with no links.
    const devices = laidOut(page.nodes);
    const selected = devices.filter((n) => n.selected);
    const scope = selected.length >= 2 ? 'selection' : 'page';
    const chosen = scope === 'selection' ? selected : devices;
    const input = chosen.map((n) => ({
      id: n.id,
      x: n.position.x,
      y: n.position.y,
      width: n.width ?? n.measured?.width ?? 76,
      height: n.height ?? n.measured?.height ?? 76,
      // Locked, or moved by hand since the last arrangement: either stays.
      locked: Boolean((n.data as DeviceNodeData).locked) || (n.data as DeviceNodeData).placedBy === 'hand',
    }));
    // A cable written into the page several times is one link to a layout.
    const links = distinctLinks(page.edges).map((e) => ({ source: e.source, target: e.target }));
    const locked = chosen.filter((n) => (n.data as DeviceNodeData).locked).length;
    const pinned = chosen.filter((n) => !(n.data as DeviceNodeData).locked && (n.data as DeviceNodeData).placedBy === 'hand').length;
    // Force-directed makes hundreds of passes over the devices: past this
    // many it would hold the window too long. Refused rather than started.
    if (kind === 'force' && input.length > FORCE_LAYOUT_LIMIT) {
      return { moved: 0, scope, locked: 0, pinned: 0, tooMany: FORCE_LAYOUT_LIMIT };
    }
    // The page as this same layout left it, with nothing moved, added or
    // taken away since: it stays as it is. A mesh is settled from where its
    // devices stand, for as many passes as there is time for, and one of
    // hundreds of devices is not at rest when they run out; asked again it
    // went on from there, and every press moved the diagram a little more.
    const was = page.canvas.arranged;
    if (was?.kind === kind && was.mark === arrangementMark(input, links)) {
      return { moved: 0, scope, locked: 0, pinned: 0, already: true };
    }
    const moved = kind === 'radial' ? radialLayout(input, links) : kind === 'force' ? forceLayout(input, links) : orthogonalLayout(input, links);
    const arranged = { kind, mark: arrangementMark(input.map((n) => ({ ...n, ...(moved.get(n.id) ?? {}) })), links) };
    const changed = [...moved].filter(([id, at]) => {
      const n = chosen.find((c) => c.id === id)!;
      return n.position.x !== at.x || n.position.y !== at.y;
    });
    if (changed.length === 0) return { moved: 0, scope, locked, pinned };
    get().commit('Lay out');
    applyRearranged(get, set, (state) => {
      const frames = refitZones(activePage(state.doc).nodes, moved);
      const nodes = activePage(state.doc).nodes.map((n) => {
        const at = moved.get(n.id);
        // Signed by the layout, so a later hand move pins the device.
        return at ? ({ ...n, position: at, data: { ...n.data, placedBy: 'layout' } } as TopoNode) : withFrame(n, frames);
      });
      // The sheet follows, as after Arrange by layer: left alone it only
      // ever grows, and stays the size of the widest arrangement tried,
      // which is then what Fit view shows and what is printed.
      return withPage(state.doc, { nodes, canvas: { ...activePage(state.doc).canvas, sheetRect: pageForContent(nodes), arranged } });
    });
    return { moved: changed.length, scope, locked, pinned };
  },

  flowLayout() {
    const page = activePage(get().doc);
    // Devices only. A note is an annotation about a place on the diagram, and
    // sweeping notes into the hierarchy would file each one under a tier it
    // has no business being in.
    // Nor the shapes drawn about the diagram: a section, a title, a box
    // round other things. They are `device` nodes too, with no links and
    // no tier, and each was filed as an unlinked device in a row under
    // everything, away from what it framed. A drawn box that is itself a
    // thing on the diagram is placed like any device.
    const allDevices = laidOut(page.nodes);
    // On the selection when two or more devices are selected,
    // otherwise the page — the same rule `autoLayout` has had.
    // Arranging a chosen corner of a large diagram is a different and equally
    // reasonable request from arranging all of it, and it was only the
    // hierarchical layout that could not do it.
    const selected = allDevices.filter((n) => n.selected);
    const devices = selected.length >= 2 ? selected : allDevices;
    const { moved, tiers, locked, pinned } = hierarchicalLayout(
      devices.map((n) => ({
        id: n.id,
        deviceType: (n.data as DeviceNodeData).deviceType,
        width: n.width ?? 76,
        height: n.height ?? 76,
        locked: (n.data as DeviceNodeData).locked,
        // Moved by hand since the last arrangement: it stays where it was put.
        pinned: (n.data as DeviceNodeData).placedBy === 'hand',
        x: n.position.x,
        y: n.position.y,
      })),
      // The proven direction goes with the link. Without it the
      // layout falls back to guessing tiers from the glyph, which is what put
      // an access switch at the top of a diagram crawled from one.
      // Plus evidence the links do not carry: a device whose `switchPort`
      // names a switch on this page hangs off it, and a switch sits
      // above what is plugged into it. That comes from a MAC table, so it is
      // proof — and unlike a drawn arrow it is not something anyone wants on
      // every access port.
      [
        // Each cable once, however many times the page holds it.
        ...distinctLinks(page.edges).map((e) => ({
          source: e.source,
          target: e.target,
          direction: (e.data as LinkData | undefined)?.direction,
        })),
        ...hangsOffLinks(devices),
      ],
      { originX: 80, originY: 80 },
    );
    if (moved.size === 0) return { moved: 0, tiers, locked, pinned };
    get().commit('Arrange by layer');
    applyRearranged(get, set, (state) => {
      // Each section back round the devices that stood in it.
      const frames = refitZones(activePage(state.doc).nodes, moved);
      const nodes = activePage(state.doc).nodes.map((n) => {
        const at = moved.get(n.id);
        // The arrangement signs what it placed, so a later hand move is
        // recognised as one and pins the device.
        return at ? ({ ...n, position: at, data: { ...n.data, placedBy: 'layout' } } as TopoNode) : withFrame(n, frames);
      });
      // The sheet follows the drawing it holds.
      //
      // Growth has always been automatic and shrinking was not, for a good
      // reason written down beside `sheetRect`: a sheet that snaps smaller
      // *mid-drag* makes the layout jump under the pointer. Rearranging is
      // not a drag — it is the one moment the diagram's size certainly
      // changed, and after a crawl places two hundred devices the sheet is
      // left far larger than the drawing, so the boundary means nothing and
      // an export crops.
      return withPage(state.doc, { nodes, canvas: { ...activePage(state.doc).canvas, sheetRect: pageForContent(nodes) } });
    });
    return { moved: moved.size, tiers, locked, pinned };
  },

  async elkLayout() {
    if (get().elkBusy) return { outcome: 'busy', moved: 0, tiers: 0, locked: 0, pinned: 0, scope: 'page' };
    const doc = get().doc;
    const page = activePage(doc);
    // What Arrange by layer places, and on the same rule: the selection when
    // two or more are selected, otherwise the page.
    const all = laidOut(page.nodes);
    const selected = all.filter((n) => n.selected);
    const scope: 'selection' | 'page' = selected.length >= 2 ? 'selection' : 'page';
    const devices = scope === 'selection' ? selected : all;
    const base = { moved: 0, tiers: 0, locked: 0, pinned: 0, scope };
    if (devices.length === 0) return { ...base, outcome: 'done' };
    if (devices.length > ELK_LIMIT) return { ...base, outcome: 'tooMany', limit: ELK_LIMIT, count: devices.length };
    const chosen = new Set(devices.map((n) => n.id));
    const size = (n: TopoNode) => ({ width: n.width ?? n.measured?.width ?? 76, height: n.height ?? n.measured?.height ?? 76 });
    const zones = page.nodes.filter((n) => isZone(n)).map((n) => ({
      id: n.id,
      locked: Boolean((n.data as DeviceNodeData).locked),
      rect: { x: n.position.x, y: n.position.y, width: n.width ?? n.measured?.width ?? 320, height: n.height ?? n.measured?.height ?? 220 },
    }));
    // A section the selection takes only some of is not the selection's to
    // move or redraw: the devices of it that are selected are laid out, and
    // it stays as it is.
    const partial = new Set(
      scope === 'selection'
        ? zones.filter((z) => {
            const held = all.filter((n) => standsIn(n.position, size(n), z.rect));
            return held.some((n) => chosen.has(n.id)) && held.some((n) => !chosen.has(n.id));
          }).map((z) => z.id)
        : [],
    );
    const input: ElkLayoutInput = {
      devices: devices.map((n) => {
        const d = n.data as DeviceNodeData;
        return { id: n.id, deviceType: d.deviceType, ...size(n), x: n.position.x, y: n.position.y, locked: d.locked, pinned: d.placedBy === 'hand', site: d.site };
      }),
      links: [
        // Each cable once, however many times the page holds it.
        ...distinctLinks(page.edges)
          // A leader points a note at something; it is not a cable.
          .filter((e) => chosen.has(e.source) && chosen.has(e.target) && (e.data as LinkData | undefined)?.kind !== 'leader')
          .map((e) => {
            const l = e.data as LinkData | undefined;
            return { id: e.id, source: e.source, target: e.target, sourcePort: l?.sourcePortLabel, targetPort: l?.targetPortLabel, direction: l?.direction };
          }),
        // The same evidence Arrange by layer reads: what a MAC table says
        // hangs off which switch.
        ...hangsOffLinks(devices).map((l, i) => ({ id: `~hangs:${i}`, ...l })),
      ],
      sections: zones.map((z) => ({ ...z.rect, id: z.id, locked: z.locked, partial: partial.has(z.id) })),
      // What a selection leaves out stays, and nothing is put on it.
      obstacles: scope === 'selection' ? all.filter((n) => !chosen.has(n.id)).map((n) => ({ x: n.position.x, y: n.position.y, ...size(n) })) : [],
      origin: scope === 'selection'
        ? { x: Math.min(...devices.map((n) => n.position.x)), y: Math.min(...devices.map((n) => n.position.y)) }
        : { x: 80, y: 80 },
    };
    const stop = new AbortController();
    elkStop = stop;
    set({ elkBusy: true });
    // One time limit for the whole layout, a second run included.
    const deadline = Date.now() + ELK_TIMEOUT_MS;
    let arranged;
    try {
      arranged = await elkArrangement(input, (graph) => runElk(graph, { signal: stop.signal, timeoutMs: Math.max(0, deadline - Date.now()) }));
    } catch (err) {
      if (err instanceof ElkStopped) return { ...base, outcome: err.reason, seconds: Math.round(ELK_TIMEOUT_MS / 1000) };
      return { ...base, outcome: 'failed', error: err instanceof Error ? err.message : String(err) };
    } finally {
      if (elkStop === stop) elkStop = null;
      set({ elkBusy: false });
    }
    // The page as it was when the layout began, or nothing is applied: a
    // device moved, added or deleted meanwhile would be put back by an
    // answer worked out without it.
    if (get().doc.activePageId !== doc.activePageId || !samePlaces(activePage(get().doc), page)) return { ...base, outcome: 'changed' };
    const { plan, placed } = arranged;
    const moved = new Map([...placed.moved].filter(([id, at]) => {
      const n = devices.find((d) => d.id === id)!;
      return n.position.x !== at.x || n.position.y !== at.y;
    }));
    const kept = {
      tiers: placed.tiers, locked: placed.locked, pinned: placed.pinned, scope, sections: plan.sections.length, sites: plan.sites.length,
      crossings: arranged.crossings, layerCrossings: arranged.layerCrossings, reordered: arranged.reordered,
    };
    if (moved.size === 0) return { ...kept, moved: 0, outcome: 'done' };
    // Every device stands in the sections it stood in before, by where its
    // middle is, or nothing is applied: one that came to stand in another
    // section would move with it from then on.
    const frames = refitZones(page.nodes, moved);
    for (const id of partial) frames.delete(id);
    const zoneAt = (z: (typeof zones)[number]) => {
      const f = frames.get(z.id);
      return f ? { x: f.x, y: f.y, width: f.width, height: f.height } : z.rect;
    };
    const holders = (n: TopoNode, at: { x: number; y: number }, rect: (z: (typeof zones)[number]) => typeof zones[number]['rect']) =>
      zones.filter((z) => standsIn(at, size(n), rect(z))).map((z) => z.id).join('|');
    if (all.some((n) => holders(n, n.position, (z) => z.rect) !== holders(n, moved.get(n.id) ?? n.position, zoneAt))) {
      return { ...kept, moved: 0, outcome: 'noRoom' };
    }
    get().commit('Layered layout (ELK)');
    applyRearranged(get, set, (state) => {
      const nodes = activePage(state.doc).nodes.map((n) => {
        const at = moved.get(n.id);
        // Signed by the layout, so a later hand move pins the device.
        return at ? ({ ...n, position: at, data: { ...n.data, placedBy: 'layout' } } as TopoNode) : withFrame(n, frames);
      });
      return withPage(state.doc, { nodes, canvas: { ...activePage(state.doc).canvas, sheetRect: pageForContent(nodes) } });
    });
    return { ...kept, moved: moved.size, outcome: 'done' };
  },

  stopElkLayout() {
    elkStop?.abort();
  },

  unpinMoved() {
    const pinned = activePage(get().doc).nodes.filter((n) => (n.data as DeviceNodeData).placedBy === 'hand');
    if (pinned.length === 0) return 0;
    get().commit('Unpin moved devices');
    const ids = new Set(pinned.map((n) => n.id));
    set((s) => ({
      doc: withPage(s.doc, {
        nodes: activePage(s.doc).nodes.map((n) => {
          if (!ids.has(n.id)) return n;
          const data = { ...n.data } as DeviceNodeData;
          delete data.placedBy;
          return { ...n, data } as TopoNode;
        }),
      }),
      dirty: true,
    }));
    return pinned.length;
  },

  routeLinks() {
    const changed = chooseLinkSides(activePage(get().doc).nodes, activePage(get().doc).edges);
    if (changed.length === 0) return 0;
    get().commit('Re-route links');
    const byId = new Map(changed.map((c) => [c.id, c]));
    applyRearranged(get, set, (state) =>
      withPage(state.doc, {
        edges: activePage(state.doc).edges.map((e) => {
          const want = byId.get(e.id);
          if (!want) return e;
          // A floating anchor is exactly the kind of "not the
          // computed default" this action exists to undo — leaving one in
          // place would have the link silently ignore its own new side.
          const data = { ...(e.data as LinkData) };
          delete data.sourceAnchor;
          delete data.targetAnchor;
          delete data.pinnedSides;
          return {
            ...e,
            sourceHandle: want.sourceHandle,
            targetHandle: want.targetHandle,
            data,
          } as TopoEdge;
        }),
      }),
    );
    return changed.length;
  },

  addLayer(name) {
    const page = activePage(get().doc);
    const layers = layersOf(page.canvas.layers);
    get().commit('Add a view');
    set((s) => ({
      doc: withPage(s.doc, {
        canvas: { ...activePage(s.doc).canvas, layers: withNewLayer(layers, name, uid()) },
      }),
      dirty: true,
    }));
  },

  removeLayer(id) {
    const layers = layersOf(activePage(get().doc).canvas.layers);
    get().commit('Remove a view');
    // The objects on it are deliberately left alone: they fall back to being
    // on every view, which is where an unassigned object lives. Deleting a
    // view of the network must not delete the network.
    set((s) => ({
      doc: withPage(s.doc, {
        canvas: { ...activePage(s.doc).canvas, layers: withoutLayer(layers, id) },
      }),
      dirty: true,
    }));
  },

  addStandardLayers() {
    const page = activePage(get().doc);
    const used = new Set<string>();
    for (const o of [...page.nodes, ...page.edges]) {
      for (const l of ((o.data as { layers?: string[] } | undefined)?.layers ?? [])) used.add(l);
    }
    const before = layersOf(page.canvas.layers);
    const next = withStandardLayers(page.canvas.layers, uid, used);
    const added = next.filter((l) => !before.some((b) => b.id === l.id)).length;
    if (added === 0) return 0;
    get().commit('Add the standard views');
    set((s) => ({
      doc: withPage(s.doc, { canvas: { ...activePage(s.doc).canvas, layers: next } }),
      dirty: true,
    }));
    return added;
  },

  setLayer(id, patch) {
    const layers = layersOf(activePage(get().doc).canvas.layers);
    set((s) => ({
      doc: withPage(s.doc, {
        canvas: {
          ...activePage(s.doc).canvas,
          layers: layers.map((l) => (l.id === id ? { ...l, ...patch } : l)),
        },
      }),
      // Which views are on is part of how the diagram was left; view only,
      // it can still be changed to look, and is not saved.
      ...(s.viewOnly && Object.keys(patch).every((k) => k === 'visible') ? {} : { dirty: true }),
    }));
  },

  copySelection() {
    const { nodes, edges } = activePage(get().doc);
    clipboard = copySelection(nodes, edges);
    copiedAt = clipboard;
    return clipboard.nodes.length;
  },

  copiedStyle: null,

  resizeNodes(ids, op) {
    const page = activePage(get().doc);
    const wanted = new Set(ids);
    const mode = page.canvas.nodeStyle ?? 'glyph';
    // The grid at 100 %, whose lines every finer grid also draws.
    const grid = get().doc.gridSnap ? BASE_MINOR : undefined;
    const { changed, skipped } = planResize(page.nodes.filter((n) => wanted.has(n.id)), op, mode, grid);
    replaceNodesAsOneStep(changed, 'Resize');
    return { changed: changed.length, skipped };
  },

  styleNodesText(ids, patch) {
    const wanted = new Set(ids);
    const changed = planText(activePage(get().doc).nodes.filter((n) => wanted.has(n.id)), patch);
    // Keyed on the shapes and the fields: dragging one colour is one step,
    // a different field or a different selection is a step of its own.
    const burst = `text:${[...wanted].sort().join(',')}:${Object.keys(patch).sort().join(',')}`;
    replaceNodesAsOneStep(changed, 'Text style', burst);
    return changed.length;
  },

  styleEdgesText(ids, patch) {
    const wanted = new Set(ids);
    const changed = planLinkText(activePage(get().doc).edges.filter((e) => wanted.has(e.id)), patch);
    if (changed.length === 0) return 0;
    get().commit('Link text style');
    const byId = new Map(changed.map((e) => [e.id, e]));
    set((s) => ({
      doc: withPage(s.doc, { edges: activePage(s.doc).edges.map((e) => byId.get(e.id) ?? e) }),
      dirty: true,
    }));
    return changed.length;
  },

  copyStyle(id) {
    const node = activePage(get().doc).nodes.find((n) => n.id === id);
    const sample = node ? sampleStyle(node) : null;
    if (!sample) return false;
    set({ copiedStyle: sample });
    return true;
  },

  pasteStyle(ids, withSize) {
    const sample = get().copiedStyle;
    if (!sample) return { changed: 0, skipped: 0 };
    const page = activePage(get().doc);
    const wanted = new Set(ids);
    const mode = page.canvas.nodeStyle ?? 'glyph';
    const grid = get().doc.gridSnap ? BASE_MINOR : undefined;
    const { changed, skipped } = planPasteStyle(page.nodes.filter((n) => wanted.has(n.id)), sample, withSize, mode, grid);
    replaceNodesAsOneStep(changed, 'Paste style');
    return { changed: changed.length, skipped };
  },

  canPaste() {
    return Boolean(copiedAt && copiedAt.nodes.length > 0);
  },

  pasteInPlace() {
    if (!copiedAt || copiedAt.nodes.length === 0) return 0;
    const fresh = pasteClipping(copiedAt, { x: 0, y: 0 }, uid);
    get().commit('Paste in place');
    placePaste(set, fresh);
    // A plain paste after this goes on from here, as it would after any paste.
    clipboard = { nodes: fresh.nodes.map((n) => ({ ...n })), edges: fresh.edges.map((e) => ({ ...e })) };
    return fresh.nodes.length;
  },

  paste() {
    if (!clipboard || clipboard.nodes.length === 0) return 0;
    const fresh = pasteClipping(clipboard, { x: 40, y: 40 }, uid);
    get().commit('Paste');
    placePaste(set, fresh);
    // Pasting again offsets further, so a run of pastes makes a row rather
    // than a stack nobody can separate.
    clipboard = {
      nodes: fresh.nodes.map((n) => ({ ...n })),
      edges: fresh.edges.map((e) => ({ ...e })),
    };
    return fresh.nodes.length;
  },

  selectNone() {
    set((state) => ({
      doc: withPage(state.doc, {
        nodes: activePage(state.doc).nodes.map((n) => (n.selected ? { ...n, selected: false } : n)),
        edges: activePage(state.doc).edges.map((e) => (e.selected ? { ...e, selected: false } : e)),
      }),
      selectedNodeId: null,
      selectedEdgeId: null,
    }));
  },

  requestFit() {
    set((s) => ({ fitRequest: s.fitRequest + 1 }));
  },

  setCanvasHighlight(ids, owner = 'filter', opts) {
    set((s) => {
      // Clearing what is already clear changes nothing, and tells nobody.
      if (ids === null) return (s.highlightOwner === null && s.canvasHighlight === null) || (s.highlightOwner !== null && s.highlightOwner !== owner) ? s : { canvasHighlight: null, highlightOwner: null };
      if (opts?.refresh && s.highlightOwner !== null && s.highlightOwner !== owner) return s;
      // Another tool lighting the canvas takes it from a diagnosis, which
      // goes off the map rather than being drawn over what it lit, and from
      // a traced path, whose arrows go with it.
      const taken = owner !== 'diagnosis' && s.diagnosis ? { diagnosis: null } : {};
      const arrows = owner !== 'path' && s.canvasPath ? { canvasPath: null } : {};
      return { canvasHighlight: ids, highlightOwner: owner, ...taken, ...arrows };
    });
  },

  showDiagnosis(report) {
    const s = get();
    const { legs, firstBreak } = reportLegs(report);
    const where = pagesFor(s.doc, legs, firstBreak);
    if (where.pageId && where.pageId !== s.doc.activePageId) s.setActivePage(where.pageId);
    // It takes the highlight, and a traced path's arrows go with it.
    set((st) => ({ diagnosis: { report, fit: (st.diagnosis?.fit ?? 0) + 1, hover: null }, highlightOwner: 'diagnosis', canvasHighlight: st.highlightOwner === 'diagnosis' ? st.canvasHighlight : null, canvasPath: null }));
  },

  clearDiagnosis(runId) {
    set((s) => {
      if (!s.diagnosis || (runId !== undefined && s.diagnosis.report.id !== runId)) return s;
      const drawer = s.drawer && (s.drawer.kind === 'diagnoseHop' || s.drawer.kind === 'diagnoseFinding') ? { drawer: null, drawerPinned: false } : {};
      const lit = s.highlightOwner === 'diagnosis' ? { canvasHighlight: null, highlightOwner: null } : {};
      return { diagnosis: null, ...lit, ...drawer };
    });
  },

  setExportVendorSafe(on) {
    set((s) => (s.exportVendorSafe === on ? s : { exportVendorSafe: on }));
  },

  setDiagnosisHover(at) {
    set((s) => (s.diagnosis ? { diagnosis: { ...s.diagnosis, hover: at } } : s));
  },

  setCanvasPath(ids) {
    set({ canvasPath: ids && ids.length > 1 ? ids : null });
  },

  beginEditing(id) {
    set({ editingNodeId: id });
  },

  selectAll(only) {
    set((state) => ({
      doc: withPage(state.doc, {
        // Every object, or only those named: the canvas names what it
        // draws, so that what a view, a fold or a filter has taken off the
        // page is not selected unseen.
        nodes: activePage(state.doc).nodes.map((n) => {
          const on = only ? only.has(n.id) : true;
          return Boolean(n.selected) === on ? n : { ...n, selected: on };
        }),
      }),
      selectedNodeId: null,
      selectedEdgeId: null,
    }));
  },

  arrange(ids, how) {
    const wanted = new Set(ids);
    const boxes = activePage(get().doc)
      .nodes.filter((n) => wanted.has(n.id) && !(n.data as { locked?: boolean }).locked)
      .map((n) => ({
        id: n.id,
        x: n.position.x,
        y: n.position.y,
        w: n.width ?? n.measured?.width ?? 168,
        h: n.height ?? n.measured?.height ?? 92,
      }));
    const moved =
      how === 'across'
        ? distribute(boxes, 'x')
        : how === 'down'
          ? distribute(boxes, 'y')
          : alignTo(boxes, how);
    if (moved.size === 0) return 0;
    get().commit('Arrange');
    set((state) => ({
      doc: withPage(state.doc, {
        nodes: activePage(state.doc).nodes.map((n) => {
          const at = moved.get(n.id);
          return at ? ({ ...n, position: at } as TopoNode) : n;
        }),
      }),
      dirty: true,
    }));
    return moved.size;
  },

  unpinLinks() {
    const pinned = activePage(get().doc).edges.filter(
      (e) => (e.data as { pinnedSides?: boolean } | undefined)?.pinnedSides,
    );
    if (pinned.length === 0) return 0;
    const ids = new Set(pinned.map((e) => e.id));
    get().commit('Release links');
    set((state) => ({
      doc: withPage(state.doc, {
        edges: activePage(state.doc).edges.map((e) =>
          ids.has(e.id) ? ({ ...e, data: { ...e.data, pinnedSides: false } } as TopoEdge) : e,
        ),
      }),
      dirty: true,
    }));
    return pinned.length;
  },

  groupMembers(nodeId) {
    const nodes = activePage(get().doc).nodes;
    const groupId = groupOf(nodes.find((n) => n.id === nodeId));
    return groupId ? nodes.filter((n) => groupOf(n) === groupId).map((n) => n.id) : [];
  },

  onEdgesChange(changes) {
    const structural = changes.some((c) => c.type === 'remove' || c.type === 'add');
    if (structural) get().commit();
    // Which link is selected is the view's, as which device is: a click on
    // a link is not unsaved work.
    const substantive = changes.some((c) => c.type !== 'select');
    set((s) => {
      const doc = withPage(s.doc, { edges: applyEdgeChanges(changes, activePage(s.doc).edges) as TopoEdge[] });
      return {
        doc,
        ...(substantive ? { dirty: true } : {}),
        ...(changes.some((c) => c.type === 'select') ? namedFromMarks(doc, s) : {}),
      };
    });
  },

  addNode(node) {
    get().commit();
    set((s) => ({ doc: withPage(s.doc, { nodes: [...activePage(s.doc).nodes, node] }), dirty: true }));
  },

  addEdge(edge) {
    // A group folded into one box is drawn with an id the document does
    // not have. A link stored against it shows only while the group stays
    // folded, and is then in the file with one end nowhere: not made.
    if (isCollapsed(edge.source) || isCollapsed(edge.target)) return;
    get().commit();
    // A new link is born with the look the operator chose, so a
    // diagram drawn after that choice needs no tidying up afterwards. What
    // the caller set explicitly still wins — a crawl that marks a link red
    // means it.
    const style = linkStyleDefaults(activePage(get().doc).canvas.linkStyle);
    const withStyle = {
      ...edge,
      data: { ...style, ...(edge.data ?? {}) },
    } as typeof edge;
    set((s) => ({ doc: withPage(s.doc, { edges: [...activePage(s.doc).edges, withStyle] }), dirty: true }));
  },

  updateNodeData(id, patch) {
    set((s) => ({
      doc: withPage(s.doc, {
        nodes: activePage(s.doc).nodes.map((n) =>
          n.id === id ? ({ ...n, data: { ...n.data, ...patch } } as TopoNode) : n,
        ),
      }),
      dirty: true,
    }));
    // The primary check follows the primary address. A device that
    // has an address and no check gets one; a check aimed at nothing gets
    // the address the moment it exists. Only address edits do this — a
    // target typed into the check itself is never overwritten from here.
    if ('addresses' in patch) get().ensureNodeCheck(id);
  },

  /** The automatic half of monitoring: give a device's primary
   *  check the device's primary address. Called on address edits; a check
   *  the operator aimed somewhere on purpose keeps its aim unless the
   *  addresses change again. Searches every page: monitoring is project-wide
   *  regardless of which page a device is drawn on. */
  ensureNodeCheck(id) {
    const { doc, meta } = get();
    if (!meta) return;
    const node = allNodes(doc).find((n) => n.id === id);
    if (!node || node.type !== 'device') return;
    const d = node.data as DeviceNodeData;
    const primary =
      d.addresses?.find((a) => a.isPrimary && a.address.trim())?.address.trim() ??
      d.addresses?.find((a) => a.address.trim())?.address.trim();
    if (!primary) return;
    const mine = doc.probes.filter((p) => p.objectId === id);
    if (mine.length === 0) {
      get().upsertProbe(newProbe('node', id, meta.id, primary, 'Management'));
      return;
    }
    const lead = mine.find((p) => p.isPrimary) ?? mine[0]!;
    if (lead.target.trim() !== primary) {
      get().upsertProbe({ ...lead, target: primary });
    }
  },

  setComments(objectId, threads, label) {
    const doc = get().doc;
    if (nodeById(doc, objectId)) {
      get().commit(label);
      set((s) => ({ doc: patchDevices(s.doc, new Map([[objectId, { comments: threads }]])), dirty: true }));
    } else if (edgeById(doc, objectId)) {
      get().commit(label);
      set((s) => ({
        doc: { ...s.doc, pages: s.doc.pages.map((p) => (p.edges.some((e) => e.id === objectId) ? { ...p, edges: p.edges.map((e) => (e.id === objectId ? { ...e, data: { ...(e.data as LinkData), comments: threads } } : e)) } : p)) },
        dirty: true,
      }));
    }
  },

  updateManyEdgeData(ids, patch, label) {
    if (ids.length === 0) return;
    const wanted = new Set(ids);
    get().commit(label ?? 'Edit links');
    set((s) => ({
      doc: withPage(s.doc, {
        edges: activePage(s.doc).edges.map((e) => (wanted.has(e.id) ? { ...e, data: { ...(e.data as LinkData), ...patch } } : e)),
      }),
      dirty: true,
    }));
  },



  updateManyNodeData(ids, patch, label) {
    if (ids.length === 0) return;
    const wanted = new Set(ids);
    get().commit(label ?? 'Edit devices');
    set((s) => ({
      doc: withPage(s.doc, {
        nodes: activePage(s.doc).nodes.map((n) =>
          wanted.has(n.id) ? ({ ...n, data: { ...n.data, ...patch } } as TopoNode) : n,
        ),
      }),
      dirty: true,
    }));
  },

  mapManyNodeData(ids, change, label, burst) {
    if (ids.length === 0) return;
    const wanted = new Set(ids);
    if (burst) get().commitEdit(`${burst}:${[...wanted].sort().join(',')}`);
    else get().commit(label ?? 'Edit devices');
    set((s) => ({
      doc: withPage(s.doc, {
        nodes: activePage(s.doc).nodes.map((n) =>
          wanted.has(n.id)
            ? ({
                ...n,
                data: { ...n.data, ...change(n.data as DeviceNodeData & NoteNodeData) },
              } as TopoNode)
            : n,
        ),
      }),
      dirty: true,
    }));
  },

  updateEdgeData(id, patch) {
    set((s) => ({
      doc: withPage(s.doc, {
        edges: activePage(s.doc).edges.map((e) =>
          e.id === id ? { ...e, data: { ...(e.data as LinkData), ...patch } } : e,
        ),
      }),
      dirty: true,
    }));
  },

  reconnectEdge(id, which, nodeId, anchor) {
    const page = activePage(get().doc);
    const edge = page.edges.find((e) => e.id === id);
    if (!edge) return;
    const here = which === 'source' ? edge.source : edge.target;
    const other = which === 'source' ? edge.target : edge.source;
    if (nodeId === here || nodeId === other) return;
    if (!page.nodes.some((n) => n.id === nodeId)) return;
    get().commit('Move a link');
    set((s) => ({
      doc: withPage(s.doc, {
        edges: activePage(s.doc).edges.map((e) => {
          if (e.id !== id) return e;
          const data = { ...(e.data as LinkData) };
          if (which === 'source') {
            data.sourcePortLabel = '';
            data.sourceAnchor = anchor;
            data.sourcePortAt = undefined;
          } else {
            data.targetPortLabel = '';
            data.targetAnchor = anchor;
            data.targetPortAt = undefined;
          }
          // Dropped on one of the new device's connection points, the
          // end stays exactly there.
          if (anchor) data.pinnedSides = true;
          return { ...e, [which]: nodeId, data } as TopoEdge;
        }),
      }),
      dirty: true,
    }));
  },

  deleteSelected() {
    const { doc, selectedNodeId, selectedEdgeId } = get();
    const page = activePage(doc);
    // What is marked on the canvas is the selection. The one object chosen
    // by name (a row of a table, a search) counts only when nothing is
    // marked: left over from an earlier click, beside a box drawn round
    // others, it used to go with them.
    const marked = page.nodes.some((n) => n.selected) || page.edges.some((e) => e.selected);
    const selectedNodes = new Set(page.nodes.filter((n) => (marked ? n.selected : n.id === selectedNodeId)).map((n) => n.id));
    const selectedEdges = new Set(page.edges.filter((e) => (marked ? e.selected : e.id === selectedEdgeId)).map((e) => e.id));
    // Nothing selected, nothing done: no empty step to undo, nothing unsaved.
    if (selectedNodes.size === 0 && selectedEdges.size === 0) return;
    const lockedIds = new Set(
      page.nodes.filter((n) => (n.data as { locked?: boolean }).locked).map((n) => n.id),
    );
    const nodes = page.nodes.filter((n) => !selectedNodes.has(n.id) || lockedIds.has(n.id));
    const keptNodeIds = new Set(nodes.map((n) => n.id));
    const edges = page.edges.filter(
      (e) =>
        !selectedEdges.has(e.id) && keptNodeIds.has(e.source) && keptNodeIds.has(e.target),
    );
    // Only a selection of locked devices: they stay, and so does the rest.
    if (nodes.length === page.nodes.length && edges.length === page.edges.length) return;
    get().commit();
    // The checks that go are those of what went: a locked device kept in
    // place keeps its own, and a link removed with its device takes its
    // own with it, where they used to be left running with nothing on the
    // page to show them.
    const keptEdgeIds = new Set(edges.map((e) => e.id));
    const gone = new Set([
      ...page.nodes.filter((n) => !keptNodeIds.has(n.id)).map((n) => n.id),
      ...page.edges.filter((e) => !keptEdgeIds.has(e.id)).map((e) => e.id),
    ]);
    set({
      doc: {
        ...withPage(doc, { nodes, edges }),
        probes: doc.probes.filter((p) => !gone.has(p.objectId)),
      },
      selectedNodeId: null,
      selectedEdgeId: null,
      dirty: true,
    });
  },

  selectOnly(nodeId, edgeId) {
    set((state) => ({
      doc: withPage(state.doc, {
        nodes: activePage(state.doc).nodes.map((n) => (Boolean(n.selected) === (n.id === nodeId) ? n : { ...n, selected: n.id === nodeId })),
        edges: activePage(state.doc).edges.map((e) => (Boolean(e.selected) === (e.id === edgeId) ? e : { ...e, selected: e.id === edgeId })),
      }),
      selectedNodeId: nodeId,
      selectedEdgeId: edgeId,
    }));
  },

  select(nodeId, edgeId) {
    set({ selectedNodeId: nodeId, selectedEdgeId: edgeId });
  },

  upsertProbe(probe) {
    set((s) => {
      const existing = s.doc.probes.findIndex((p) => p.id === probe.id);
      const probes = [...s.doc.probes];
      if (existing >= 0) probes[existing] = probe;
      else probes.push(probe);
      // Exactly one primary per object.
      if (probe.isPrimary) {
        for (let i = 0; i < probes.length; i += 1) {
          const p = probes[i]!;
          if (p.objectId === probe.objectId && p.id !== probe.id && p.isPrimary) {
            probes[i] = { ...p, isPrimary: false };
          }
        }
      }
      return { doc: { ...s.doc, probes }, dirty: true };
    });
  },

  setProbeTiming(intervalSeconds, failureThreshold) {
    // Clamped rather than validated: the field is a number input, and a
    // interval of zero would spin a check as fast as the machine allows.
    const interval = Math.min(3600, Math.max(1, Math.round(intervalSeconds)));
    const threshold = Math.min(60, Math.max(1, Math.round(failureThreshold)));
    const probes = get().doc.probes;
    if (probes.length === 0) return 0;
    get().commit('Check timing');
    set((s) => ({
      doc: {
        ...s.doc,
        probes: s.doc.probes.map((p) => ({
          ...p,
          intervalSeconds: interval,
          failureThreshold: threshold,
        })),
      },
      dirty: true,
    }));
    return probes.length;
  },

  removeProbe(probeId) {
    set((s) => ({
      doc: { ...s.doc, probes: s.doc.probes.filter((p) => p.id !== probeId) },
      dirty: true,
    }));
  },

  probesFor(objectId) {
    return probesOf(get().doc.probes, objectId);
  },

  nodeStatus(nodeId) {
    const { doc, runtime, session } = get();
    const memo = statusMemoFor(doc.probes, runtime, session);
    const maintenance = Boolean((nodeById(doc, nodeId)?.data as DeviceNodeData | undefined)?.maintenance);
    const known = memo.nodes.get(nodeId);
    if (known && known.maintenance === maintenance) return known.status;
    const status = nodeStatusOf(doc, runtime, session, nodeId);
    memo.nodes.set(nodeId, { status, maintenance });
    return status;
  },

  linkStatus(edgeId) {
    const { doc, runtime, session } = get();
    const edge = edgeById(doc, edgeId);
    if (!edge) return 'unknown';
    const memo = statusMemoFor(doc.probes, runtime, session);
    const from = get().nodeStatus(edge.source);
    const to = get().nodeStatus(edge.target);
    const known = memo.links.get(edgeId);
    if (known && known.data === edge.data && known.source === edge.source && known.target === edge.target && known.from === from && known.to === to) {
      return known.status;
    }
    const status = linkStatusOf(doc, runtime, session, edgeId, get().nodeStatus);
    memo.links.set(edgeId, { status, data: edge.data, source: edge.source, target: edge.target, from, to });
    return status;
  },

  commit() {
    if (get().viewOnly) return;
    set((s) => {
      const entry = snapshot(s.doc);
      const top = s.past[s.past.length - 1];
      // A step taken twice with nothing changed between is one step. Left
      // as two, the second was undone into exactly what was on the screen:
      // a press of Undo that did nothing.
      const same = top !== undefined && (Object.keys(entry) as (keyof HistoryEntry)[]).every((k) => top[k] === entry[k]);
      return { past: same ? s.past : [...s.past, entry].slice(-HISTORY_LIMIT), future: [] };
    });
  },

  commitEdit(key) {
    const now = Date.now();
    const top = get().past[get().past.length - 1];
    // Typing in one field is one edit: while the same thing is being
    // edited, without a pause, and the step it took is still the last one,
    // no other is taken. Anything done in between, an undo among them,
    // ends it.
    if (lastEdit && top !== undefined && lastEdit.key === key && lastEdit.top === top && now - lastEdit.at < EDIT_BURST_MS) {
      lastEdit.at = now;
      return;
    }
    get().commit();
    lastEdit = { key, at: now, top: get().past[get().past.length - 1] };
  },

  editNodeData(id, patch) {
    get().commitEdit(`node:${id}:${Object.keys(patch).sort().join(',')}`);
    get().updateNodeData(id, patch);
  },

  editEdgeData(id, patch) {
    get().commitEdit(`link:${id}:${Object.keys(patch).sort().join(',')}`);
    get().updateEdgeData(id, patch);
  },

  editProbe(probe) {
    get().commitEdit(`check:${probe.id}`);
    get().upsertProbe(probe);
  },

  dropProbe(probeId) {
    get().commit();
    get().removeProbe(probeId);
  },

  undo() {
    const { past, doc } = get();
    const prev = past[past.length - 1];
    if (!prev) return;
    const back = { ...doc, ...prev };
    set({
      doc: back,
      past: past.slice(0, -1),
      future: [snapshot(doc), ...get().future].slice(0, HISTORY_LIMIT),
      dirty: true,
      // The pages come back with the marks they had; the object the
      // inspector is on follows them, or is nobody when it is gone.
      ...namedAfterStep(doc, back, get()),
    });
  },

  redo() {
    const { future, doc } = get();
    const next = future[0];
    if (!next) return;
    const forward = { ...doc, ...next };
    set({
      doc: forward,
      future: future.slice(1),
      past: [...get().past, snapshot(doc)].slice(-HISTORY_LIMIT),
      dirty: true,
      ...namedAfterStep(doc, forward, get()),
    });
  },

  async startValidation() {
    const { meta, doc } = get();
    if (!meta || get().refuseViewOnly()) return;
    set({ session: { ...get().session, state: 'starting' }, statusMessage: null });
    try {
      // With the maintenance of what each checks: the engine knows nothing
      // of the diagram, and logged a planned reload as an outage.
      const probes = probesForEngine(doc, meta.id);
      if (probes.length === 0) {
        set({
          session: { id: null, state: 'stopped', startedAt: null },
          statusMessage:
            'No enabled probes in this project. Add an ICMP, TCP or DNS target to a node or link first.',
        });
        return;
      }
      const info = await ipc.startValidation(meta.id, meta.engineer || 'operator', probes);
      dropPendingSamples();
      set({
        session: { id: info.sessionId, state: 'running', startedAt: Date.now() },
        runtime: new Map(),
        recentSamples: new Map(),
        statusMessage: `Validating ${info.probeCount} target${info.probeCount === 1 ? '' : 's'} from this machine.`,
      });
    } catch (err) {
      set({
        session: { id: null, state: 'error', startedAt: null },
        statusMessage: err instanceof Error ? err.message : String(err),
      });
    }
  },

  async stopValidation() {
    set({ session: { ...get().session, state: 'stopping' } });
    try {
      await ipc.stopValidation();
    } catch (err) {
      // The engine stops its probes before anything here can fail —
      // what fails is closing the session's row. Stopped is the truth either
      // way, so it is said, not thrown at whoever pressed Stop or Close.
      set({ statusMessage: `Validation stopped, but: ${err instanceof Error ? err.message : String(err)}` });
    } finally {
      dropPendingSamples();
      set({
        session: { id: null, state: 'stopped', startedAt: null },
        runtime: new Map(),
        recentSamples: new Map(),
      });
    }
  },

  applyEngineEvent(payload) {
    const p = payload as {
      kind: string;
      result?: {
        probeId: string;
        rttMs: number | null;
        summary: string;
        timestampMs: number;
        outcome: string;
      };
      status?: HealthStatus;
      transition?: {
        probeId: string;
        objectKind: 'node' | 'link';
        objectId: string;
        timestampMs: number;
        previous: HealthStatus;
        current: HealthStatus;
        message: string;
      };
      state?: SessionState;
    };

    // An event belongs to the run that sent it. Samples the engine
    // had already sent when Stop was pressed arrive after the page has reset,
    // and applying them relit the diagram as if nothing had stopped. Only the
    // run in progress is listened to; once stopped, nothing moves it back.
    const raw = payload as { session_id?: string; sessionId?: string };
    const from = raw.session_id ?? raw.sessionId ?? null;
    const current = get().session;
    const live = current.state === 'running' || current.state === 'starting';
    const ours = from === null || current.id === null || from === current.id;
    if ((p.kind === 'sample' || p.kind === 'transition') && (!live || !ours)) return;
    if (p.kind === 'sessionState' && (current.state === 'stopped' || current.id === null || from !== current.id)) return;

    if (p.kind === 'sample' && p.result) {
      // Results are applied in batches. Each one used to be its own
      // store update, and every update re-ran every selector on the page and
      // re-rendered everything listening to the results — with a few hundred
      // probes answering, that was the canvas redrawn dozens of times a second
      // and the app at two or three frames a second for as long as monitoring
      // ran. The first result after a quiet spell still lands at once; the
      // ones on its heels land together, a moment later.
      const sample: PendingSample = { result: p.result, status: p.status ?? 'unknown' };
      const flush = () => {
        sampleTimer = null;
        lastSampleFlush = Date.now();
        const batch = pendingSamples;
        pendingSamples = [];
        // Each was checked against the run in progress as it arrived. A run
        // that is stopped, started or closed throws away whatever is still
        // waiting (`dropPendingSamples`), so nothing here is a late sample.
        const ours = batch;
        if (ours.length === 0) return;
        set((s) => {
          const runtime = new Map(s.runtime);
          const recentSamples = new Map(s.recentSamples);
          const thresholds = probeById(s.doc.probes);
          for (const { result: r, status } of ours) {
            const prev = runtime.get(r.probeId);
            runtime.set(r.probeId, {
              probeId: r.probeId,
              status,
              lastRttMs: r.rttMs,
              lastSuccessMs: answered(r.outcome) ? r.timestampMs : (prev?.lastSuccessMs ?? null),
              lastFailureMs: !answered(r.outcome) && wasCarriedOut(r.outcome) ? r.timestampMs : (prev?.lastFailureMs ?? null),
              lastSummary: r.summary,
              // A device that answered and had restarted missed nothing,
              // and a check that could not be made is not a miss.
              consecutiveFailures: missesAfter(r.outcome, prev?.consecutiveFailures ?? 0),
              failureThreshold: thresholds.get(r.probeId)?.failureThreshold ?? 3,
            });
            // The live sparkline's window.
            const list = [...(recentSamples.get(r.probeId) ?? []), { timestampMs: r.timestampMs, status, rttMs: r.rttMs }];
            recentSamples.set(r.probeId, list.slice(-RECENT_SAMPLES));
          }
          return { runtime, recentSamples };
        });
      };
      pendingSamples.push(sample);
      if (sampleTimer === null) {
        const wait = SAMPLE_BATCH_MS - (Date.now() - lastSampleFlush);
        if (wait <= 0) flush();
        else sampleTimer = setTimeout(flush, wait);
      }
    }

    if (p.kind === 'transition' && p.transition) {
      const t = p.transition;
      const { meta, doc, session } = get();
      if (!meta) return;
      const probe = doc.probes.find((x) => x.id === t.probeId);
      const objectName =
        t.objectKind === 'node'
          ? ((allNodes(doc).find((n) => n.id === t.objectId)?.data as DeviceNodeData | undefined)
              ?.label ?? t.objectId)
          : linkName(get(), t.objectId);
      const row: EventRow = {
        id: uid(),
        projectId: meta.id,
        sessionId: session.id,
        timestampMs: t.timestampMs,
        objectType: t.objectKind,
        objectId: t.objectId,
        objectName,
        eventType: 'transition',
        previousStatus: t.previous,
        currentStatus: t.current,
        probeType: probe?.kind ?? null,
        target: probe?.target ?? null,
        rttMs: get().runtime.get(t.probeId)?.lastRttMs ?? null,
        message: t.message,
      };
      set((s) => ({ events: [row, ...s.events].slice(0, 5000) }));
      void ipc.recordEvent(row);
    }

    if (p.kind === 'sessionState' && p.state) {
      set((s) => ({ session: { ...s.session, state: p.state! } }));
    }
  },

  async testNow(probe) {
    return ipc.testProbeNow(probe);
  },

  async loadEvents() {
    const meta = get().meta;
    if (!meta) return;
    set({ events: await ipc.listEvents(meta.id) });
  },

  setTerminalSettings(patch) {
    set((s) => ({ settings: { ...s.settings, terminal: { ...s.settings.terminal, ...patch } } }));
    // Written through one key at a time, the way every other stored setting
    // is, so nothing has to parse a blob back out on the next start.
    const keys: Record<keyof TerminalSettings, keyof StoredSettings> = {
      fontFamily: 'sshFontFamily',
      fontSize: 'sshFontSize',
      colourise: 'sshColourise',
      keepaliveSeconds: 'sshKeepaliveSeconds',
      keepAwake: 'sshKeepAwake',
      logByDefault: 'sshLogByDefault',
      openWith: 'sshOpenWith',
      externalCommand: 'sshExternalCommand',
      copyOnSelect: 'sshCopyOnSelect',
      pasteOnRight: 'sshPasteOnRight',
      consoleBaud: 'consoleBaud',
    };
    for (const [key, value] of Object.entries(patch)) {
      const stored = keys[key as keyof TerminalSettings];
      if (stored) void ipc.setSetting(stored, String(value)).catch(() => undefined);
    }
  },

  async checkForUpdate(automatic = false) {
    set((s) => ({ update: { ...s.update, state: 'checking', problem: null, failed: null, automatic } }));
    try {
      const found = await ipc.checkForUpdate();
      set({
        update: {
          ...UPDATE_IDLE,
          automatic,
          current: found.current,
          state: found.available ? 'available' : 'latest',
          version: found.available?.version ?? null,
          notes: found.available?.notes ?? null,
          date: found.available?.date ?? null,
        },
      });
    } catch (e: unknown) {
      const why = e instanceof Error ? e.message : String(e);
      set((s) => ({ update: { ...s.update, state: 'problem', problem: why, failed: 'check', automatic } }));
    }
  },

  async installUpdate() {
    const { update } = get();
    if (update.state !== 'available') return;
    set({ update: { ...update, state: 'installing', problem: null, failed: null, downloaded: 0, total: null } });
    const un = await ipc.onUpdateProgress((p) => set((s) => ({ update: { ...s.update, downloaded: p.downloaded, total: p.total } })));
    try {
      await ipc.installUpdate();
      // Only a failure returns; success ended this process.
    } catch (e: unknown) {
      const why = e instanceof Error ? e.message : String(e);
      set((s) => ({ update: { ...s.update, state: 'problem', problem: why, failed: 'install' } }));
    } finally {
      un();
    }
  },

  async setUpdateCheckOnStart(on) {
    set((s) => ({ settings: { ...s.settings, updateCheckOnStart: on } }));
    await ipc.setSetting('updateCheckOnStart', on ? '1' : null);
  },

  async startupUpdateCheck() {
    if (!isDesktop) return;
    // The administrator's policy is read at start in every edition: what it
    // turns off (telnet on the canvas, the update check) holds before
    // Settings has ever been opened.
    const policy = await usePolicy.getState().load();
    // The App Store updates its own copy; a tick stored by an earlier
    // install of the direct download is not a reason to ask the update address.
    const edition = (await ipc.appInfo()).edition === 'store' ? 'store' : 'direct';
    set({ edition });
    if (edition === 'store') return;
    // An administrator's policy that turns the check off holds at start too.
    if (policy?.updateCheckOff) return;
    const stored = await ipc.getSettings();
    if (stored.updateCheckOnStart !== '1') return;
    set((s) => ({ settings: { ...s.settings, updateCheckOnStart: true } }));
    await get().checkForUpdate(true);
  },

  async startupWelcome() {
    // In the browser there is nothing to remember it in, so it would come
    // back at every reload; the welcome is the installed app's.
    if (!isDesktop) return;
    const stored = await ipc.getSettings();
    if (stored.welcomeSeen === '1') return;
    set({ welcomeOpen: true });
  },

  showWelcome() {
    set({ welcomeOpen: true });
  },

  async closeWelcome(updateCheck) {
    set({ welcomeOpen: false });
    await ipc.setSetting('welcomeSeen', '1');
    if (updateCheck === true) await get().setUpdateCheckOnStart(true);
  },

  setSettings(patch) {
    if (patch.minimap !== undefined) rememberView('minimap', patch.minimap);
    if (patch.askAiButton !== undefined) rememberView('askAiButton', patch.askAiButton);
    if (patch.foldFans !== undefined) rememberView('foldFans', patch.foldFans);
    if (patch.farView !== undefined) rememberView('farView', patch.farView);
    // A machine preference, kept like the others.
    if (patch.highContrast !== undefined) rememberView('highContrast', patch.highContrast);
    if (patch.uiScale !== undefined) {
      try {
        localStorage.setItem('corelens.view.uiScale', String(patch.uiScale));
      } catch {
        /* private mode — the choice lasts this session */
      }
    }
    if (patch.printScale !== undefined) {
      try {
        localStorage.setItem('corelens.view.printScale', patch.printScale);
      } catch {
        /* private mode — the choice lasts this session */
      }
    }
    if (patch.wheel !== undefined) {
      try {
        localStorage.setItem('corelens.view.wheel', patch.wheel);
      } catch {
        /* private mode — the choice lasts this session */
      }
    }
    if (patch.registerHiddenColumns !== undefined) {
      try {
        localStorage.setItem('corelens.view.registerHiddenColumns', JSON.stringify(patch.registerHiddenColumns));
      } catch {
        /* private mode — the choice lasts this session */
      }
    }
    if (patch.canvasTheme !== undefined) {
      try {
        localStorage.setItem(THEME_KEY, patch.canvasTheme);
      } catch {
        /* private mode — the choice lasts this session */
      }
    }
    if (patch.blueprintTitleBlock !== undefined) rememberView('blueprintTitleBlock', patch.blueprintTitleBlock);
    if (patch.timeFormat !== undefined) {
      try {
        localStorage.setItem('corelens.view.timeFormat', patch.timeFormat);
      } catch {
        /* private mode — the choice lasts this session */
      }
    }
    set((s) => ({ settings: { ...s.settings, ...patch } }));
  },

  /** Reads the folders back from the database on startup. Without this they
   *  would have to be re-picked every session, which is the whole point of
   *  storing them. */
  async loadSettings() {
    const stored = await ipc.getSettings();
    set((s) => ({
      settings: {
        ...s.settings,
        backupFolder: stored.backupFolder ?? null,
        exportFolder: stored.exportFolder ?? null,
        sharedProjectsFolder: stored.sharedProjectsFolder ?? null,
        projectFolder: stored.projectFolder ?? null,
        sftpHost: stored.sftpHost ?? '',
        sftpPort: stored.sftpPort ?? '',
        sftpFolder: stored.sftpFolder ?? '',
        sftpCredentialId: stored.sftpCredentialId ?? '',
        terminal: terminalFromStored(stored, s.settings.terminal),
        updateCheckOnStart: stored.updateCheckOnStart === '1',
      },
      iconLibraryDir: stored.iconLibraryDir ?? s.iconLibraryDir,
      iconClasses: parseIconClasses(stored.iconClasses),
    }));
    if (stored.iconLibraryDir) {
      // Re-index the folder rather than trusting a remembered list: the icons
      // live outside the app and may have changed since last time.
      void get().loadIconLibrary(stored.iconLibraryDir);
    }
    // The built-in shapes. Quietly absent in the browser and in a
    // build without the resource; the palette then simply has no built-in
    // section rather than an error nobody can act on.
    if (get().bundledIcons.length === 0) {
      try {
        const bundled = await ipc.listBundledIcons();
        if (bundled.icons.length) set({ bundledIcons: bundled.icons });
      } catch {
        /* no bundled set here */
      }
    }
    try {
      set({ stencilPacks: await ipc.listStencilPacks() });
    } catch {
      /* no packs to manage here */
    }
  },

  async removeStencilPack(name) {
    const outcome = await ipc.removeStencilPack(name);
    const [bundled, packs] = await Promise.all([
      ipc.listBundledIcons(),
      ipc.listStencilPacks(),
    ]);
    set({ bundledIcons: bundled.icons, stencilPacks: packs });
    // The pack is gone from the palette either way. Whether the disk space
    // came back is a separate question, and worth a straight answer: an app
    // installed where the person running it cannot write — /Applications,
    // Program Files — cannot delete its own resources.
    get().setStatusMessage(
      outcome.deleted
        ? `Removed the ${name} stencil pack and freed the space it used.`
        : `Removed the ${name} stencil pack from the palette. Its files could not be deleted, so the space is still used — the app is installed somewhere it cannot write to.`,
    );
  },

  saveCustomShape(nodeId, name) {
    const node = allNodes(get().doc).find((n) => n.id === nodeId);
    if (!node || node.type !== 'device') return;
    const d = node.data as DeviceNodeData;
    const auto = computeDeviceColor(d.deviceType, get().settings.ground);
    const svg = svgForDevice(d, auto);
    get().commit('Save shape');
    set((s) => ({
      doc: {
        ...s.doc,
        customShapes: [
          ...(s.doc.customShapes ?? []),
          // A capture of a built-in glyph is Corelens's own artwork;
          // a capture of an imported picture is still someone else's.
          {
            id: uid(),
            name: name.trim() || d.label,
            category: 'Custom',
            svg,
            ...(!d.imageDataUrl || d.ownArtwork ? { own: true } : {}),
          },
        ],
      },
      dirty: true,
    }));
  },

  removeCustomShape(id) {
    get().commit('Remove shape');
    set((s) => ({
      doc: { ...s.doc, customShapes: (s.doc.customShapes ?? []).filter((c) => c.id !== id) },
      dirty: true,
    }));
  },

  /** Opens the folder picker, checks the folder can actually be written to,
   *  and stores it. Returns the chosen path, or null if cancelled. */
  async chooseFolder(which) {
    const label = which === 'backupFolder' ? 'Choose a folder for configuration backups' : 'Choose a folder for exports';
    const current = get().settings[which] ?? undefined;
    const picked = await ipc.pickFolder(label, current);
    if (!picked) return null;
    try {
      await ipc.checkFolderWritable(picked);
    } catch (err) {
      set({ statusMessage: err instanceof Error ? err.message : String(err) });
      return null;
    }
    await ipc.setSetting(which, picked);
    set((s) => ({ settings: { ...s.settings, [which]: picked } }));
    return picked;
  },

  async clearFolder(which) {
    await ipc.setSetting(which, null);
    set((s) => ({ settings: { ...s.settings, [which]: null } }));
  },

  /** Index a folder of icons (SVGs, pictures, Visio stencils, zips of them)
   *  and expose them in the palette.
   *  Desktop only: in browser mode there is no filesystem access. */
  async loadIconLibrary(dir: string) {
    if (!isDesktop) {
      set({ iconLibraryError: 'An icon library needs the desktop app.' });
      return;
    }
    set({ iconLibraryLoading: true, iconLibraryError: null });
    try {
      const lib = await ipc.listIconLibrary(dir);
      const report = libraryReport(lib);
      set({
        iconLibrary: lib.icons,
        iconLibraryDir: lib.dir,
        iconLibraryError: null,
        iconLibraryReport: report.lines.length || report.problems.length ? report : null,
        iconLibraryLoading: false,
      });
      // Into the database, which is where loadSettings reads it back from on
      // startup. This wrote to localStorage, which nothing has ever read, so
      // the folder had to be typed in again every session even though the
      // backend has stored the key and re-indexed on startup all along.
      try {
        await ipc.setSetting('iconLibraryDir', lib.dir);
      } catch {
        /* the icons still loaded; only remembering the folder failed */
      }
    } catch (e) {
      // A stopped scan keeps what the palette had; any other failure is said.
      set(String(e).includes('was stopped')
        ? { iconLibraryLoading: false }
        : { iconLibrary: [], iconLibraryError: String(e), iconLibraryReport: null, iconLibraryLoading: false });
    }
  },

  setIconClass(iconId, cls) {
    const next = { ...get().iconClasses };
    if (cls) next[iconId] = cls;
    else delete next[iconId];
    set({ iconClasses: next });
    void ipc.setSetting('iconClasses', Object.keys(next).length ? JSON.stringify(next) : null).catch(() => {
      /* chosen for this session even where remembering it failed */
    });
  },

  applyIconToType(iconId, type, label) {
    const s = get();
    const icon = [...s.iconLibrary, ...s.bundledIcons, ...(s.doc.customShapes ?? [])].find((i) => i.id === iconId);
    if (!icon) return 0;
    const art = iconArtwork(icon);
    const ids = activePage(s.doc)
      .nodes.filter((n) => {
        if (n.type !== 'device') return false;
        const d = n.data as DeviceNodeData;
        return d.deviceType === type && d.imageDataUrl !== art.imageDataUrl;
      })
      .map((n) => n.id);
    s.updateManyNodeData(ids, art, label);
    return ids.length;
  },

  /** Forget the library folder: empty the palette section and clear the
   *  stored setting, so the app stops re-indexing it on startup and the
   *  folder input comes back. Nothing on disk is touched — the icons were
   *  never copied in. */
  async clearIconLibrary() {
    set({ iconLibrary: [], iconLibraryDir: null, iconLibraryError: null, iconLibraryReport: null });
    try {
      await ipc.setSetting('iconLibraryDir', null);
    } catch {
      /* cleared for this session even where forgetting it failed */
    }
  },

  rerouteAll() {
    const page = activePage(get().doc);
    const style = linkStyleDefaults(page.canvas.linkStyle);
    const ids = page.edges.filter((e) => (e.data as LinkData | undefined)?.kind !== 'leader').map((e) => e.id);
    if (ids.length === 0) return 0;
    get().commit('Re-route all links');
    applyRearranged(get, set, (s) =>
      withPage(s.doc, {
        edges: activePage(s.doc).edges.map((e) =>
          ids.includes(e.id)
            ? {
                ...e,
                data: {
                  ...(e.data as LinkData),
                  pathType: style.pathType,
                  waypoints: [],
                  curvature: undefined,
                  sourceAnchor: undefined,
                  targetAnchor: undefined,
                  pinnedSides: undefined,
                  labelAt: undefined,
                  sourcePortAt: undefined,
                  targetPortAt: undefined,
                },
              }
            : e,
        ),
      }),
    );
    return ids.length;
  },

  setDefaultLinkStyle(style) {
    // Written to every page, not just the one in front of you. The canvas is
    // per page and that is right for a grid or a set of views, but the default
    // look of a link belongs to the diagram — a project whose second page
    // draws links differently from its first is not something anyone asked
    // for, and is what made this setting look as though it did nothing.
    set((s) => ({
      doc: {
        ...s.doc,
        pages: s.doc.pages.map((p) => ({ ...p, canvas: { ...p.canvas, linkStyle: style } })),
      },
      dirty: true,
    }));
  },

  setPageEdges(pageId, edges, label) {
    if (!get().doc.pages.some((p) => p.id === pageId)) return;
    get().commit(label);
    set((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p) => (p.id === pageId ? { ...p, edges } : p)) }, dirty: true }));
  },

  setCanvas(patch) {
    // View only, how the page is looked at still changes; it is not saved.
    const looking = get().viewOnly && Object.keys(patch).every((k) => LOOKS.has(k));
    set((s) => ({
      doc: withPage(s.doc, { canvas: { ...activePage(s.doc).canvas, ...patch } }),
      ...(looking ? {} : { dirty: true }),
    }));
  },

  setPanelOpen(open) {
    rememberView('panelOpen', open);
    set({ panelOpen: open });
  },

  setPaletteOpen(open) {
    rememberView('paletteOpen', open);
    set({ paletteOpen: open });
  },

  setInspectorOpen(open) {
    rememberView('inspectorOpen', open);
    set({ inspectorOpen: open });
  },

  setStatusMessage(msg) {
    set({ statusMessage: msg });
  },

  async setViewOnly(on) {
    if (get().viewOnly === on) return;
    set({ viewOnly: on });
    if (!on) {
      // A project kept in the shared folder was opened without reading the
      // folder or taking its lock. It is opened again as any other is,
      // before anything can be saved over a colleague's copy.
      const open = get().meta;
      if (open && get().settings.projectFolder && keptSeenAt === null) await get().openProject(open.id);
      return;
    }
    if (get().session.state !== 'stopped') await get().stopValidation().catch(() => undefined);
    // What was drawn before the licence ended is saved, once. Where that
    // fails it is kept aside and offered again when the project is opened.
    if (get().meta && get().dirty) await get().saveProject({ auto: true }).catch(() => writeRecovery(get));
  },

  refuseViewOnly() {
    if (!get().viewOnly) return false;
    set({ statusMessage: t('licence.viewOnly.refused') });
    return true;
  },
})));

setExportGuard(() => (useStore.getState().refuseViewOnly() ? t('licence.viewOnly.refused') : null));

function linkName(state: Store, edgeId: string): string {
  const edge = allEdges(state.doc).find((e) => e.id === edgeId);
  if (!edge) return edgeId;
  const label = (n?: TopoNode) => (n?.data as DeviceNodeData | undefined)?.label ?? '?';
  const nodes = allNodes(state.doc);
  const src = label(nodes.find((n) => n.id === edge.source));
  const dst = label(nodes.find((n) => n.id === edge.target));
  return `${src} ↔ ${dst}`;
}

// A check added, changed or removed while validation runs reaches
// the engine without a stop/start. Watching the store beats wiring every
// mutation site: undo, restore and bulk edits all funnel through here too.
// Debounced so a burst of edits lands as one push; the engine diffs.
let probeSync: ReturnType<typeof setTimeout> | null = null;
let lastSyncedProbes: unknown = null;
// A device or link going into or out of maintenance changes what the
// engine should be running as much as a check does. Looked for only when
// the document has changed at all.
let lastSyncedDoc: unknown = null;
let lastSyncedMaintenance = '';
useStore.subscribe((s) => {
  if (s.doc === lastSyncedDoc) return;
  lastSyncedDoc = s.doc;
  const quiet = maintenanceKey(s.doc);
  if (s.session.state !== 'running') {
    lastSyncedProbes = s.doc.probes;
    lastSyncedMaintenance = quiet;
    return;
  }
  if (s.doc.probes === lastSyncedProbes && quiet === lastSyncedMaintenance) return;
  lastSyncedProbes = s.doc.probes;
  lastSyncedMaintenance = quiet;
  if (probeSync) clearTimeout(probeSync);
  probeSync = setTimeout(() => {
    const { session, doc, meta } = useStore.getState();
    if (session.state !== 'running' || !meta) return;
    const probes = probesForEngine(doc, meta.id);
    void ipc
      .updateValidation(probes)
      .then((info) => {
        useStore.setState({
          statusMessage: `Validating ${info.probeCount} target${info.probeCount === 1 ? '' : 's'} from this machine.`,
        });
      })
      .catch((err) => {
        useStore.setState({
          statusMessage: err instanceof Error ? err.message : String(err),
        });
      });
  }, 400);
});

// The Playwright harness cannot start a real validation session — that needs
// the Tauri backend — so in dev the store is reachable from the page and the
// harness stages session state directly. Never present in a build.
// For the harnesses, and for a benchmark against a production build made
// with VITE_BENCH=1. Both conditions are replaced at build time, so an
// ordinary build carries none of this.
if ((import.meta.env.DEV || import.meta.env.VITE_BENCH === '1') && typeof window !== 'undefined') {
  (window as unknown as { __cvStore: typeof useStore }).__cvStore = useStore;
}

/**
 * The live probe results, for a panel: the same map the canvas reads, but
 * handed over at most once every `everyMs`.
 *
 * A device on the canvas listens to its own probe and re-renders when that
 * one answers. A panel — the monitored-objects table, the inspector's
 * summary — shows many at once, and listening to the map itself re-rendered
 * the whole panel on every batch of answers, several times a second, for
 * numbers nobody reads that fast. Stopping (the map emptied) is passed on at
 * once, so a stopped run never lingers on screen.
 */
export function useRuntimeSlowly(everyMs = 1000): Map<string, ProbeRuntime> {
  const [value, setValue] = useState(() => useStore.getState().runtime);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | null = null;
    let last = Date.now();
    const deliver = () => {
      timer = null;
      last = Date.now();
      setValue(useStore.getState().runtime);
    };
    // The run may have moved on between the first render and this effect.
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the store value is read again at subscription in case it moved after render
    setValue(useStore.getState().runtime);
    const unsubscribe = useStore.subscribe((s, prev) => {
      if (s.runtime === prev.runtime) return;
      const wait = everyMs - (Date.now() - last);
      if (s.runtime.size === 0 || wait <= 0) {
        if (timer) clearTimeout(timer);
        deliver();
      } else if (!timer) {
        timer = setTimeout(deliver, wait);
      }
    });
    return () => {
      unsubscribe();
      if (timer) clearTimeout(timer);
    };
  }, [everyMs]);
  return value;
}
