import { cycleRegion } from './lib/regions';
import { useEffect, useState, type CSSProperties } from 'react';
import { ReactFlowProvider } from '@xyflow/react';

import { Canvas } from './components/Canvas';
import { Inspector } from './components/inspector/Inspector';
import { Palette } from './components/Palette';
import { ProjectScreen } from './components/ProjectScreen';
import { CopyQuestion, SaveConflict, SharedAhead, SharedNotice } from './components/SharedProjects';
import { HelpScreen } from './components/HelpScreen';
import { RegisterScreen } from './components/RegisterScreen';
import { ToolsScreen } from './components/ToolsScreen';
import { ImportDialog } from './components/ImportDialog';
import { StatusPanel } from './components/StatusPanel';
import { DockHost } from './components/DockHost';
import { ErrorBoundary } from './components/ErrorBoundary';
import { DrawerHost } from './components/Drawer';
import { TopBar } from './components/TopBar';
import { WhatsNew, offerWhatsNew, type WhatsNewOffer } from './components/WhatsNew';
import { Welcome } from './components/Welcome';
import { CrashBanner } from './components/CrashBanner';
import { KeptNoteBanner } from './components/KeptNoteBanner';
import { useViewOnly, ViewOnlyBanner } from './components/LicenceSettings';
import { LocalNetworkBanner } from './components/LocalNetworkBanner';
import { ipc, isDesktop } from './lib/ipc';

/** The keychain is asked at most once per window. */
let keychainTried = false;
/** The at-start check for a newer release, likewise once per window. */
let updateCheckTried = false;
/** Whether this version's release notes are due, decided once per window. */
let whatsNewTried = false;
/** Whether this install's welcome is due, likewise once per window. */
let welcomeTried = false;
import { useStore } from './state/store';
import { reopenOncePerWindow, usePageRestart } from './state/pageRestart';
import { installLeaving } from './state/leaving';
import { installStatusLifetime } from './state/statusLifetime';
import { watchProjectCards } from './state/projectCards';
import { autoUiScale, dockSideFor, dockTakesDiagram, dockWidthClass, fitColumns, fitSides, roomClasses, stepUiScale } from './lib/dockPlacement';
import { dockRoom } from './lib/aiChatFrame';
import { NavRail } from './components/NavRail';
import { CanvasToolbar } from './components/CanvasToolbar';
import { AiChat } from './components/AiChat';
import { AskDialog } from './components/AskDialog';
import { Leaving } from './components/Leaving';
import { StatusLine } from './components/StatusLine';
import { ChangeApproval } from './components/ChangeApproval';
import { ApiChangeApproval } from './components/ApiChangeApproval';
import { PlanCard } from './components/PlanCard';
import { InvestigationApproval } from './components/Investigations';
import { DiagramRequests } from './components/DiagramRequests';
import { DiscoveryApproval } from './components/DiscoveryApproval';
import { MerakiLiveApproval } from './components/MerakiLiveApproval';
import { sayMerakiKeyMoved } from './components/MerakiKeySettings';
import { DiagnosePanel } from './components/DiagnosePanel';
import { AdvisoryCheck } from './components/AdvisoryCheck';
import { NeighboursDialog } from './components/NeighboursDialog';

import { DESKTOP_APP_URL } from './components/EmptyState';
import { hearSessions } from './components/sshFeed';
import { t } from './i18n';
import { installRowKeys } from './lib/rowKeys';
import { takeScreen } from './lib/presentScreen';
import { groundFor } from './themes/blueprint-classic';

/** The smallest interface scale high contrast allows. */
const CONTRAST_SCALE_FLOOR = 1.15;

export default function App() {
  useViewOnly();
  // Only whether a project is open: its details change on every save,
  // autosave included, which can land mid-drag, and nothing here draws them.
  const projectOpen = useStore((s) => s.meta !== null);
  const highContrast = useStore((s) => s.settings.highContrast);
  const reduceMotion = useStore((s) => s.settings.reduceMotion);
  const uiScale = useStore((s) => s.settings.uiScale);
  const dockTab = useStore((s) => s.dockTab);
  const dockPlacements = useStore((s) => s.dockPlacements);
  const dockDetached = useStore((s) => s.dockDetached);
  const panelOpen = useStore((s) => s.panelOpen);
  // Whether anything is selected, not which: the columns do not depend on
  // it, and a click from one device to another drew the whole window again.
  const selection = useStore((s) => Boolean(s.selectedNodeId ?? s.selectedEdgeId));
  const paletteOpen = useStore((s) => s.paletteOpen);
  const inspectorOpen = useStore((s) => s.inspectorOpen);
  const sshSessions = useStore((s) => s.sshSessions);
  // An empty terminal tab is narrow until a session opens in it.
  const dockHasSession = dockTab === 'console' ? sshSessions.some((x) => x.console) : sshSessions.some((x) => !x.console);
  const [vw, setVw] = useState(() => window.innerWidth);
  const [keepPalette, setKeepPalette] = useState(false);
  const [keepInspector, setKeepInspector] = useState(false);
  const [whatsNew, setWhatsNew] = useState<WhatsNewOffer | null>(null);
  // A page that starts in a window that already had a project open opens
  // it again. Until the backend has said which, the start screen is not
  // drawn: it would ask for settings the backend still keeps to that
  // project, and offer other projects to open while this one is opening.
  const reopening = usePageRestart((s) => s.phase);
  useEffect(() => reopenOncePerWindow(), []);
  // What reads this computer's settings at start waits for that too: the
  // backend answers a page with no project only once it has none open.
  const settingsReadable = reopening === 'done';
  // A Meraki key saved in a project before there was an application key
  // becomes the application's once the vault is open; said once.
  useEffect(() => {
    if (!settingsReadable || !isDesktop) return;
    void ipc.merakiAppKey().then(sayMerakiKeyMoved).catch(() => undefined);
  }, [settingsReadable]);
  useEffect(() => {
    const on = () => setVw(window.innerWidth);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, []);
  const scale = uiScale === 'auto' ? autoUiScale(vw) : uiScale;
  const effectiveScale = highContrast ? Math.max(CONTRAST_SCALE_FLOOR, scale) : scale;
  // The root size the stylesheet sets, `html { font-size }`, at this scale.
  const rem = Math.min(16, Math.max(13, 0.0025 * vw + 9)) * effectiveScale;
  // Ask AI docked to the right is a column of the window: everything else is
  // laid out in what it leaves. Presenting, the diagram is the whole window.
  const presenting = useStore((s) => s.presenting);
  const beside = useStore((s) => (s.presenting ? 0 : s.aiChatBeside));
  const work = vw - beside;
  // Folded, the dock is its strip along the bottom whichever side it opens
  // on: a column kept for a folded dock is a column of nothing, taken from
  // the diagram.
  const preferredSide = dockDetached || !panelOpen ? 'bottom' : dockSideFor(dockTab, dockPlacements);
  const room = {
    // The body is the workspace less the navigation rail (--rail-w).
    body: work - Math.max(5.53846154 * rem, 4.5 * rem + 13), vw: work, rem,
    selection, paletteOpen, inspectorOpen, keepPalette, keepInspector,
  };
  const fit = fitColumns({ ...room, dock: dockWidthClass(dockTab, dockHasSession) === 'is-dock-wide' ? 'wide' : 'narrow' });
  const roomBelow = preferredSide === 'right' && fit.dockBelow;
  useEffect(() => {
    if (useStore.getState().dockBelowForRoom !== roomBelow) useStore.setState({ dockBelowForRoom: roomBelow });
  }, [roomBelow]);
  // In its own window the dock takes no room here at all.
  const dockSide = roomBelow ? 'bottom' : preferredSide;
  const sides = dockSide === 'right' ? fit : fitSides(room);
  const paletteShown = sides.palette;
  const inspectorShown = sides.inspector;
  // Maximise is for the dock open along the bottom: a right dock already
  // takes a column, and the canvas must not vanish beside a tall tab, behind
  // a folded dock, or while the dock is in a window of its own.
  const dockMaxSet = useStore((s) => s.dockMax);
  const dockMax = dockTakesDiagram({ max: dockMaxSet, open: panelOpen, detached: dockDetached, presenting, side: dockSide });
  const ground = useStore((s) => groundFor(s.settings.canvasTheme, s.settings.ground));
  const applyEngineEvent = useStore((s) => s.applyEngineEvent);
  // Read above the early return: a hook after one is called conditionally,
  // which React rejects and which broke the move from the launcher into a
  // project entirely.
  const setPaletteOpen = useStore((s) => s.setPaletteOpen);
  const setInspectorOpen = useStore((s) => s.setInspectorOpen);
  const registerOpen = useStore((s) => s.registerOpen);
  const helpOpen = useStore((s) => s.helpOpen);
  const toolsOpen = useStore((s) => s.toolsOpen);

  // Up and Down between the rows of any table.
  useEffect(() => installRowKeys(), []);

  // What the status line says goes by itself once it has been read.
  useEffect(() => installStatusLifetime(), []);

  // What each project's card on the start screen says of it.
  useEffect(() => watchProjectCards(), []);

  // The chrome's scale, on the root element so every rem follows it.
  useEffect(() => {
    // High contrast is a bigger build as well as a starker one: never under
    // 115 %, so the smallest text is still 12 px.
    document.documentElement.style.setProperty('--ui-scale', String(effectiveScale));
  }, [effectiveScale]);

  // Ctrl+Shift + and − size the whole interface, Ctrl+Shift+0 hands it back
  // to the window. By key position, so the shifted characters do not
  // matter; Ctrl + and − without Shift stay the diagram's zoom.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || !e.shiftKey || e.altKey) return;
      const st = useStore.getState();
      const now = st.settings.uiScale === 'auto' ? autoUiScale(window.innerWidth) : st.settings.uiScale;
      let next: number | 'auto';
      if (e.code === 'Equal' || e.code === 'NumpadAdd') next = stepUiScale(now, 1);
      else if (e.code === 'Minus' || e.code === 'NumpadSubtract') next = stepUiScale(now, -1);
      else if (e.code === 'Digit0' || e.code === 'Numpad0') next = 'auto';
      else return;
      e.preventDefault();
      e.stopPropagation();
      st.setSettings({ uiScale: next });
      st.setStatusMessage(next === 'auto' ? t('settings.uiScaleAutoSaid') : t('settings.uiScaleSaid', { percent: Math.round(next * 100) }));
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, []);

  // Presentation takes the whole screen where the window can go full
  // screen, and leaving full screen by the system's own means leaves
  // presentation too (lib/presentScreen.ts). Where full screen is refused,
  // the chrome still goes.
  useEffect(() => {
    if (!presenting) return;
    return takeScreen(() => useStore.getState().setPresenting(false));
  }, [presenting]);

  // A vault whose key this machine keeps opens by itself — once per
  // window, however often the effect runs.
  useEffect(() => {
    if (keychainTried) return;
    keychainTried = true;
    void ipc.unlockVaultFromKeychain().then((r) => {
      if (r === 'stale') useStore.getState().setStatusMessage('The key kept in the system keychain no longer opens the vault, so it was removed. Unlock with the passphrase.');
    }).catch((e: unknown) => useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)));
  }, []);

  // Asks the update address for a newer release at start only if the
  // setting says so; with it off, which it is until switched on, nothing is sent.
  useEffect(() => {
    if (!settingsReadable || updateCheckTried) return;
    updateCheckTried = true;
    void useStore.getState().startupUpdateCheck().catch(() => undefined);
  }, [settingsReadable]);

  // After an update, this version's release notes, once. They are compiled
  // in; only the setting that records the version is read and written.
  useEffect(() => {
    if (!settingsReadable || whatsNewTried) return;
    whatsNewTried = true;
    void offerWhatsNew().then(setWhatsNew).catch(() => undefined);
  }, [settingsReadable]);

  // The welcome, once per install: shown until it is finished or skipped.
  useEffect(() => {
    if (!settingsReadable || welcomeTried) return;
    welcomeTried = true;
    void useStore.getState().startupWelcome().catch(() => undefined);
  }, [settingsReadable]);

  // What the open sessions say is heard whatever the window is showing.
  useEffect(() => hearSessions(), []);

  // Engine events arrive on one channel for the life of the window.
  useEffect(() => {
    let un: (() => void) | undefined;
    void ipc.onEngineEvent(applyEngineEvent).then((f) => {
      un = f;
    });
    return () => un?.();
  }, [applyEngineEvent]);

  // The running jobs, listed once on load and then kept current by
  // one event for every change, whichever panel started the job.
  useEffect(() => {
    let un: (() => void) | undefined;
    void ipc.listJobs().then((jobs) => useStore.getState().setJobs(jobs)).catch(() => undefined);
    void ipc.onJob((j) => useStore.getState().applyJobEvent(j)).then((f) => {
      un = f;
    });
    return () => un?.();
  }, []);

  // Closing, quitting, an update and going back ask this page first, which
  // saves what is not saved.
  useEffect(() => installLeaving(), []);

  // Belt and braces alongside the Rust-side window close handler.
  useEffect(() => {
    const stop = () => {
      if (useStore.getState().session.state !== 'stopped') void ipc.stopValidation();
    };
    window.addEventListener('beforeunload', stop);
    return () => window.removeEventListener('beforeunload', stop);
  }, []);

  // F6 and Shift+F6 move between the toolbar, palette, diagram,
  // inspector and bottom panel.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'F6') return;
      e.preventDefault();
      cycleRegion(e.shiftKey ? -1 : 1);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  if (!projectOpen && reopening !== 'done') {
    return (
      <div className={`cv-app cv-reopening ${highContrast ? 'is-contrast' : ''} ${ground === 'light' ? 'is-light' : ''} ${reduceMotion ? 'is-reduce-motion' : ''}`}>
        {/* The backend answers at once; only an opening takes long enough to say. */}
        {reopening === 'opening' && (
          <div role="status" data-region="reopening" className="cv-reopening-said">
            <p>{t('pageRestart.opening')}</p>
            <p className="cv-help">{t('pageRestart.openingWhy')}</p>
          </div>
        )}
        {/* A kept project's opening can ask which of two copies to open. */}
        <ErrorBoundary what={t('errorBoundary.copyQuestion')}><CopyQuestion /></ErrorBoundary>
      </div>
    );
  }

  if (!projectOpen) {
    return (
      <div className={`cv-app ${highContrast ? 'is-contrast' : ''} ${ground === 'light' ? 'is-light' : ''} ${reduceMotion ? 'is-reduce-motion' : ''}`}>
        {!isDesktop && (
          <div className="cv-browser-banner">
            <span>{t('banner.browser')}</span>
            <a href={DESKTOP_APP_URL} target="_blank" rel="noreferrer noopener">{t('banner.getApp')}</a>
          </div>
        )}
        {/* A crash report written since the last start, offered once. */}
        <ErrorBoundary what={t('errorBoundary.crashBanner')}><CrashBanner /></ErrorBoundary>
        {/* A going-back that did not finish, and what was done about the data. */}
        <ErrorBoundary what={t('errorBoundary.keptNote')}><KeptNoteBanner /></ErrorBoundary>
        <ErrorBoundary what={t('errorBoundary.startScreen')}><ProjectScreen /></ErrorBoundary>
        {whatsNew && <ErrorBoundary what={t('errorBoundary.whatsNew')}><WhatsNew offer={whatsNew} onClose={() => setWhatsNew(null)} /></ErrorBoundary>}
        <ErrorBoundary what="The welcome"><Welcome /></ErrorBoundary>
        {/* What was reported with no project open: there is no dock here to say it. */}
        <ErrorBoundary what={t('errorBoundary.statusLine')}><StatusLine onStart /></ErrorBoundary>
        {/* Last, over every other dialog, as in a project. */}
        {/* A kept project changed here and in the folder: which to open. */}
        <ErrorBoundary what={t('errorBoundary.copyQuestion')}><CopyQuestion /></ErrorBoundary>
        {/* The window's own question, here too: the application's Settings
            are on this screen, and turning an AI feature on asks first. */}
        <ErrorBoundary what={t('errorBoundary.askDialog')}><AskDialog /></ErrorBoundary>
      </div>
    );
  }

  return (
    <ReactFlowProvider>
      <div
        className={`cv-app cv-workspace ${highContrast ? 'is-contrast' : ''} ${ground === 'light' ? 'is-light' : ''} ${reduceMotion ? 'is-reduce-motion' : ''}${
          presenting ? ' is-presenting' : ''
        }${beside ? ' has-chat' : ''}${roomClasses(work)}`}
        style={beside ? { '--work-vw': `${work / 100}px`, '--beside-w': `${beside}px` } as CSSProperties : undefined}
      >
        {/* The rail names the modes; everything else is the shell beside it. */}
        <ErrorBoundary what="The rail"><NavRail /></ErrorBoundary>
        <div className="cv-shell">
        <ErrorBoundary what="The toolbar"><TopBar onExit={() => undefined} /></ErrorBoundary>
        {/* Who else has a kept project open, while they do. */}
        <ErrorBoundary what={t('errorBoundary.sharedNotice')}><SharedNotice /></ErrorBoundary>
        <ErrorBoundary what={t('errorBoundary.crashBanner')}><CrashBanner /></ErrorBoundary>
        <ErrorBoundary what={t('errorBoundary.keptNote')}><KeptNoteBanner /></ErrorBoundary>
        {/* After the trial or the licence: look, but change nothing. */}
        <ErrorBoundary what={t('licence.title')}><ViewOnlyBanner /></ErrorBoundary>
        {/* macOS keeping the live checks off the local network. */}
        <ErrorBoundary what={t('errorBoundary.localNetwork')}><LocalNetworkBanner /></ErrorBoundary>
        {/* A save refused because another window saved this project. */}
        <ErrorBoundary what={t('errorBoundary.saveConflict')}><SaveConflict /></ErrorBoundary>
        {/* A colleague saved this kept project since: saves stay here. */}
        <ErrorBoundary what={t('errorBoundary.sharedNotice')}><SharedAhead /></ErrorBoundary>
        {whatsNew && <ErrorBoundary what={t('errorBoundary.whatsNew')}><WhatsNew offer={whatsNew} onClose={() => setWhatsNew(null)} /></ErrorBoundary>}
        {/* A device or a finding, at a width the rail cannot give. */}
        <ErrorBoundary what="The drawer"><DrawerHost /></ErrorBoundary>
        {/* The register takes the whole workspace when it is open. The
            diagram below stays mounted — React Flow rebuilds its viewport from
            scratch when unmounted, so leaving the register would otherwise come
            back to a diagram that had jumped. */}
        {registerOpen && (
          <ErrorBoundary what="The address register"><RegisterScreen /></ErrorBoundary>
        )}
        {/* Compare, Racks and the two imports, out of the bottom panel. */}
        {toolsOpen && <ErrorBoundary what="The tools"><ToolsScreen /></ErrorBoundary>}
        {helpOpen && <ErrorBoundary what="The guide"><HelpScreen /></ErrorBoundary>}
        <ErrorBoundary what="Import"><ImportDialog /></ErrorBoundary>
        {/* The narrow layouts show the palette or the inspector, not both,
            and which one depends on whether there is something to inspect. */}
        {/* The body holds the canvas and the dock, so the dock can sit
            along the bottom or, popped out, down the right. */}
        {/* Presenting, the dock is hidden and the diagram is the whole
            window: none of a right dock's columns or widths apply. */}
        <div className={`cv-body${dockSide === 'right' && !presenting ? ` is-dock-right ${dockWidthClass(dockTab, dockHasSession)}` : ''}${dockMax ? ' is-dock-max' : ''}${registerOpen || helpOpen || toolsOpen ? ' is-behind' : ''}`}>
        <div
          className={[
            'cv-main',
            registerOpen || helpOpen || toolsOpen ? 'is-behind' : '',
            selection ? 'has-selection' : '',
            paletteShown ? '' : 'palette-hidden',
            inspectorShown ? '' : 'inspector-hidden',
          ]
            .filter(Boolean)
            .join(' ')}
          style={dockSide === 'right' && !presenting && fit.mainMin ? { minWidth: `${fit.mainMin}px` } : undefined}
        >
          {/* Both stay mounted and are hidden in CSS. Unmounting one leaves
              two children in a three-track grid, and the canvas slides into
              the collapsed track — which is how the inspector ended up
              occupying the middle of the window. */}
          <ErrorBoundary what="The shape palette"><Palette /></ErrorBoundary>
          {/* The canvas toolbar is a row docked above the pane, not a
              float on it — a float stole the top-left band from pointer work
              (lassos, drops, the harnesses' clicks), and the overlays measure
              themselves against `.cv-canvas`, which must stay the pane. */}
          <div className="cv-canvas-col">
            <ErrorBoundary what="The canvas toolbar"><CanvasToolbar /></ErrorBoundary>
            <ErrorBoundary what="The diagram"><Canvas /></ErrorBoundary>
          </div>
          <ErrorBoundary what="The inspector"><Inspector /></ErrorBoundary>

          {/* Slim rails, so the way back is always visible. A panel that
              hides with no handle left behind reads as something broken. */}
          <button
            type="button"
            className="cv-rail cv-rail-left"
            // Brought back by hand after being folded for room, it stays.
            onClick={() => { setPaletteOpen(!paletteShown); setKeepPalette(!paletteShown); }}
            title={paletteShown ? 'Hide the shapes panel' : 'Show the shapes panel'}
            aria-label={paletteShown ? 'Hide the shapes panel' : 'Show the shapes panel'}
            aria-expanded={paletteShown}
          >
            {paletteShown ? '‹' : '›'}
          </button>
          <button
            type="button"
            className="cv-rail cv-rail-right"
            // Brought back by hand after being folded for room, it stays.
            onClick={() => { setInspectorOpen(!inspectorShown); setKeepInspector(!inspectorShown); }}
            title={inspectorShown ? 'Hide the details panel' : 'Show the details panel'}
            aria-label={inspectorShown ? 'Hide the details panel' : 'Show the details panel'}
            aria-expanded={inspectorShown}
          >
            {inspectorShown ? '›' : '‹'}
          </button>
        </div>
        <ErrorBoundary what={t('errorBoundary.dock')}>
        <DockHost
          appClass={`cv-app ${highContrast ? 'is-contrast' : ''} ${ground === 'light' ? 'is-light' : ''} ${reduceMotion ? 'is-reduce-motion' : ''}`}
          inPlace={!registerOpen && !helpOpen && !toolsOpen}
        >
          <ErrorBoundary what="The monitoring panel"><StatusPanel /></ErrorBoundary>
        </DockHost>
        </ErrorBoundary>
        </div>
        {/* The window's foot where no dock is drawn in it. */}
        <ErrorBoundary what={t('errorBoundary.statusLine')}><StatusLine /></ErrorBoundary>
        </div>
        {/* Ask AI, and where a change or an investigation it proposes is
            decided. They sit over the workspace: a proposal can arrive
            whichever screen is open. */}
        <ErrorBoundary what="The AI chat"><AiChat room={dockRoom({ w: vw, rem })} /></ErrorBoundary>
        <ErrorBoundary what="The change approval"><ChangeApproval /></ErrorBoundary>
        <ErrorBoundary what="The API change approval"><ApiChangeApproval /></ErrorBoundary>
        <ErrorBoundary what="The plan's card"><PlanCard /></ErrorBoundary>
        <ErrorBoundary what="The investigation approval"><InvestigationApproval /></ErrorBoundary>
        <ErrorBoundary what="The discovery approval"><DiscoveryApproval /></ErrorBoundary>
        <ErrorBoundary what="The assistant's drawing"><DiagramRequests /></ErrorBoundary>
        <ErrorBoundary what="The Meraki live tool approval"><MerakiLiveApproval /></ErrorBoundary>
        <ErrorBoundary what="The welcome"><Welcome /></ErrorBoundary>
        <ErrorBoundary what="Diagnose network"><DiagnosePanel /></ErrorBoundary>
        <ErrorBoundary what={t('advisories.title')}><AdvisoryCheck /></ErrorBoundary>
        <ErrorBoundary what={t('neighbours.button')}><NeighboursDialog /></ErrorBoundary>
        {/* Every dialog lies in one layer, the later over the earlier. These
            come by themselves (an autosave, the window's close button), with
            any of the others open, and must not be under it: a question
            nobody can see is one nobody answers. */}
        <ErrorBoundary what={t('errorBoundary.copyQuestion')}><CopyQuestion /></ErrorBoundary>
        <ErrorBoundary what={t('errorBoundary.askDialog')}><AskDialog /></ErrorBoundary>
        <ErrorBoundary what={t('errorBoundary.leaving')}><Leaving /></ErrorBoundary>
      </div>
    </ReactFlowProvider>
  );
}
