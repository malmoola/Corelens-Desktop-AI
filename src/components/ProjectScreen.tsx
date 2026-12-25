import { useTimes } from './useTimes';
import { Fragment, useEffect, useMemo, useRef, useState } from 'react';

import { parseProjectPackage, useStore, type ProjectDocument, type ProjectPackageFile } from '../state/store';
import { SAMPLES } from '../lib/samples';
import { readSummary } from '../lib/projectSummary';
import { STATUS_COLOR } from './edges/LiveEdge';
import { TEMPLATES, templateById } from '../lib/templates';
import { ipc, isDesktop, type ImportTarget, type LocalNetworks } from '../lib/ipc';
import { gatewayOffer } from '../lib/sweepKnown';
import { saveExport, slug } from '../lib/exports';
import { SharedProjectsSection } from './SharedProjects';
import { AppSettingsView } from './SettingsView';
import type { ProjectMeta } from '../types/domain';
import { t } from '../i18n';
import {
  childFolders,
  destinations,
  moveTargets,
  pathLabel,
  pathTo,
  folderOf,
  projectCountWithin,
  projectsIn,
  projectsWithin,
  subtreeIds,
  type ProjectFolder,
} from '../lib/projectFolders';

import { ChromeIcon } from './chromeIcons';
import { FOLDER_NAME_MAX, PROJECT_NAME_MAX, WORKSPACE_NAME_MAX } from '../lib/nameLimits';
import { emptyGroupSays, groupByWorkspace, isSeed, matchesSearch, sampleThumb, workspaceCounts } from '../lib/startScreen';
import { UNASSIGNED, readStamp, workspaceOf, type Workspace } from '../lib/workspaces';
import {
  choiceOf,
  choiceReady,
  DeleteWorkspaceDialog,
  ImportWorkspaceDialog,
  MoveToWorkspaceDialog,
  NewWorkspaceDialog,
  WorkspacePicker,
  workspaceFor,
  workspaceLabel,
  type WorkspaceChoice,
} from './Workspaces';
import { useVaultState, VaultForImport } from './VaultGate';
import { FAMILY_TINT_DARK } from '../theme';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { LicenceNotice } from './LicenceSettings';
import { BulkExport, BulkImport } from './BulkProjects';
import { readProjectFiles, type ReadFile } from '../lib/bulkProjects';
import { problemText, problemWhy } from '../lib/problem';
export function ProjectScreen() {
  const times = useTimes();
  const projects = useStore((s) => s.projects);
  const [showArchived, setShowArchived] = useState(false);
  // The application's settings, shown in place of the projects.
  const appSettings = useStore((s) => s.appSettings);
  const settingsOpen = appSettings !== null;
  const [creating, setCreating] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<ProjectMeta | null>(null);
  const [error, setError] = useState<string | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  // Set when an imported package turned out to carry credentials, so the
  // passphrase can be asked for after the project itself is safely in.
  const [pending, setPending] = useState<{
    meta: ProjectMeta;
    document: ProjectDocument;
    vault?: unknown;
    /** The workspace chosen for it. */
    workspaceId?: string | null;
  } | null>(null);
  // A project from a file, waiting for the person to choose the
  // workspace it joins: nothing joins one before that.
  const [placing, setPlacing] = useState<ProjectPackageFile | null>(null);
  // Several files chosen at once, and the export of several projects.
  const [bulkFiles, setBulkFiles] = useState<ReadFile[] | null>(null);
  const [bulkExport, setBulkExport] = useState(false);
  const [vaultPassphrase, setVaultPassphrase] = useState('');
  const [vaultNote, setVaultNote] = useState<string | null>(null);
  // This computer's own vault, which the logins go into, and whether it is
  // being asked for because it was not open.
  const { vault, refresh: refreshVault } = useVaultState();
  const [vaultFirst, setVaultFirst] = useState(false);

  useEffect(() => {
    void useStore.getState().refreshProjects();
    // The chosen folders live in the database, so they have to be read back
    // before anything can use them.
    void useStore.getState().loadSettings();
  }, []);

  // One folder at a time. Archived projects stay one flat list, each
  // with the folder it is filed in.
  const tree = useStore((s) => s.folderTree);
  const here = useStore((s) => s.projectFolderId);
  const setHere = useStore((s) => s.setProjectFolder);
  const [newFolder, setNewFolder] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<{ id: string; name: string } | null>(null);
  const [confirmFolder, setConfirmFolder] = useState<ProjectFolder | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [folderProblem, setFolderProblem] = useState<string | null>(null);
  // The customer workspaces. Projects are grouped under them once there
  // is one besides Unassigned; the rail can narrow the list to one.
  const wsTree = useStore((s) => s.workspaceTree);
  const wsHere = useStore((s) => s.projectWorkspaceId);
  const setWsHere = useStore((s) => s.setProjectWorkspace);
  // The rail shows the chosen look only on a filter the person chose: a
  // default (all) is current for aria-current but not marked until picked.
  const allProjectsPicked = useStore((s) => s.projectAllPicked);
  const pickAllProjects = useStore((s) => s.pickAllProjects);
  const unpickAllProjects = useStore((s) => s.unpickAllProjects);
  const allWorkspacesPicked = useStore((s) => s.projectAllWorkspacesPicked);
  const pickAllWorkspaces = useStore((s) => s.pickAllWorkspaces);
  const grouped = wsTree.workspaces.length > 1;
  const wsById = (id: string) => wsTree.workspaces.find((w) => w.id === id) ?? wsTree.workspaces[0]!;
  const wsNameOf = (projectId: string) => workspaceLabel(wsById(workspaceOf(wsTree, projectId)));
  const [makingWorkspace, setMakingWorkspace] = useState(false);
  const [renamingWs, setRenamingWs] = useState<{ id: string; name: string } | null>(null);
  const [moving, setMoving] = useState<{ project: ProjectMeta; to: Workspace } | null>(null);
  const [deletingWs, setDeletingWs] = useState<Workspace | null>(null);
  const [wsNotice, setWsNotice] = useState<string | null>(null);
  const live = projects.filter((p) => !p.archived);
  const inWorkspace = (p: ProjectMeta) => wsHere === null || workspaceOf(wsTree, p.id) === wsHere;
  // A search — name, customer, site, ticket, and the workspace a project
  // is in — looks in the folder open and in every folder under it: from
  // All projects, in all of them. Each card found deeper says where it is.
  const [search, setSearch] = useState('');
  const needle = search.trim().toLowerCase();
  const searching = needle !== '' && !showArchived;
  const visible = (showArchived ? projects.filter((p) => p.archived) : searching ? projectsWithin(tree, live, here) : projectsIn(tree, live, here)).filter(inWorkspace);
  const shown = needle ? visible.filter((p) => matchesSearch(p, wsNameOf(p.id), needle)) : visible;
  // What the counts beside a folder say: the projects of the workspace
  // chosen, or of all of them.
  const liveHere = live.filter(inWorkspace);
  /** " · in Customer A / Site 1" on a card listed away from its folder: an
   *  archived one, or one a search found below the folder open. */
  const whereFiled = (id: string) => {
    const f = folderOf(tree, id);
    return f !== null && (showArchived || (searching && f !== here)) ? ` · ${t('folders.in', { path: pathLabel(tree, f) })}` : null;
  };
  const wsCounts = workspaceCounts(live, wsTree);
  const shelved = workspaceCounts(projects.filter((p) => p.archived), wsTree);
  /** The projects of a workspace that are in folders under the one open: not
   *  listed here, and not to be taken for none. A search lists those it finds. */
  const inFoldersBelow = (w: Workspace) =>
    showArchived || searching ? [] : projectsWithin(tree, live, here).filter((p) => workspaceOf(wsTree, p.id) === w.id && folderOf(tree, p.id) !== here);
  // The workspace chosen in the rail is shown even while it is empty, and
  // so is one whose own name was searched for from All projects, where
  // empty means it has no project anywhere. In a folder the search looks
  // only there, and among the archived only at those, and a workspace with
  // nothing there is not shown as an empty one.
  const groups = grouped
    ? groupByWorkspace(shown, wsTree, (w) => w.id === wsHere || (searching && wsHere === null && here === null && workspaceLabel(w).toLowerCase().includes(needle)))
    : [];
  const renameWorkspace = () => {
    if (!renamingWs) return;
    const { id, name } = renamingWs;
    folderAction(async () => {
      await ipc.renameWorkspace(id, name);
      setRenamingWs(null);
    });
  };
  // While searching, a folder is listed when its own name answers; what
  // is in it is listed as the projects found.
  const folders = showArchived ? [] : childFolders(tree, here).filter((f) => !searching || f.name.toLowerCase().includes(needle));
  const crumbs = pathTo(tree, here);
  /** What stands under the heading of a workspace with no project listed. */
  const underHeading = (w: Workspace) =>
    emptyGroupSays({ held: wsCounts[w.id] ?? 0, below: inFoldersBelow(w).length, shelved: shelved[w.id] ?? 0, archived: showArchived, searching: needle !== '' });
  // Found by its own name, a folder or a workspace is an answer to the
  // search: a workspace where something is said under its heading. The one
  // chosen in the rail has its heading whatever is found, and with its
  // projects filed elsewhere nothing under it.
  const foundByName = folders.length > 0
    || groups.some((g) => g.projects.length === 0 && workspaceLabel(g.workspace).toLowerCase().includes(needle) && underHeading(g.workspace) !== null);

  /** Closes the folder and workspace forms, and the refusal one of them
   *  was given: an error goes with the form it was about. */
  const closeForms = () => {
    setFolderProblem(null);
    setNewFolder(null);
    setRenaming(null);
    setRenamingWs(null);
  };
  /** Runs one folder change, then reads the tree back; a refusal is shown. */
  const folderAction = (run: () => Promise<void>) => {
    setFolderProblem(null);
    void run()
      .then(() => useStore.getState().refreshProjects())
      .catch((e: unknown) => setFolderProblem(problemText(e)));
  };
  const createFolder = () => {
    const name = (newFolder ?? '').trim();
    if (!name) return;
    folderAction(async () => {
      await ipc.createProjectFolder(name, here);
      setNewFolder(null);
    });
  };
  const renameFolder = () => {
    if (!renaming) return;
    const { id, name } = renaming;
    folderAction(async () => {
      await ipc.renameProjectFolder(id, name);
      setRenaming(null);
    });
  };
  /** A project or a folder dropped on a folder (or on a breadcrumb). */
  const dropOn = (target: string | null, e: React.DragEvent) => {
    e.preventDefault();
    setDropTarget(null);
    const projectId = e.dataTransfer.getData('application/x-corelens-project');
    const folderId = e.dataTransfer.getData('application/x-corelens-folder');
    if (projectId) folderAction(() => ipc.moveProjectToFolder(projectId, target));
    else if (folderId && folderId !== target) folderAction(() => ipc.moveProjectFolder(folderId, target));
  };
  const dropProps = (target: string | null) => ({
    onDragOver: (e: React.DragEvent) => {
      e.preventDefault();
      setDropTarget(target ?? '');
    },
    onDragLeave: () => setDropTarget(null),
    onDrop: (e: React.DragEvent) => dropOn(target, e),
  });
  const isDropTarget = (target: string | null) => dropTarget === (target ?? '');

  type Package = ProjectPackageFile;

  // Nothing yet, not even archived: the screen is a way in, not a list. It
  // shows no folder, so none is open: a project made from it is at the top,
  // not in the folder that was open when the last project was deleted.
  const firstRun = projects.length === 0;
  useEffect(() => {
    if (firstRun && here !== null) setHere(null);
  }, [firstRun, here, setHere]);
  const [seed, setSeed] = useState('');
  // This machine's default gateway, read from its own route table, is
  // offered as the seed: on a laptop plugged into a port of the network
  // it is the usual first device. Offered, never typed in for the person,
  // and nothing is dialled until Start discovery is pressed.
  const [localNets, setLocalNets] = useState<LocalNetworks | null>(null);
  useEffect(() => {
    if (!firstRun || !isDesktop) return;
    let gone = false;
    void ipc.localNetworks().then((n) => { if (!gone) setLocalNets(n); }).catch(() => undefined);
    return () => { gone = true; };
  }, [firstRun]);
  const offer = gatewayOffer(localNets, seed);
  const [mapInto, setMapInto] = useState<WorkspaceChoice>(choiceOf(UNASSIGNED));
  const [mapProblem, setMapProblem] = useState<string | null>(null);
  const mapNetwork = () => {
    setMapProblem(null);
    void workspaceFor(mapInto)
      .then((ws) => useStore.getState().mapNetwork(seed.trim(), ws))
      .catch((e: unknown) => setMapProblem(problemText(e)));
  };
  const openSample = (s: (typeof SAMPLES)[number]) =>
    void useStore.getState().createProject(
      { name: s.name, customer: 'Example Customer', site: 'Example site', engineer: '' },
      s.build(),
    );

  const openImported = (pkg: Package & { workspaceId?: string | null }) =>
    useStore.getState().createProject(
      { ...pkg.meta, name: `${pkg.meta.name} (imported)` },
      pkg.document as ProjectDocument,
      { workspaceId: pkg.workspaceId ?? null },
    );

  const readPackage = async (text: string) => {
    await takePackage(parseProjectPackage(text));
  };

  const takePackage = async (pkg: Package) => {
    // The workspace it joins is asked first, on the desktop, where there
    // are workspaces; the browser build has only Unassigned.
    if (isDesktop) {
      setPlacing(pkg);
      return;
    }
    await continueImport(pkg);
  };

  const failedImport = (err: unknown) =>
    setError(
      `That file could not be read as a Corelens project (${
        problemText(err)
      }). Choose a .corelens file exported from Corelens (.coreview and .livetopo files from before the renames still work).`,
    );

  /** The workspace chosen, made ready by the backend: the import goes on. */
  const bringInto = async (pkg: Package, target: ImportTarget) => {
    const stamp = readStamp(pkg.workspace);
    const placed = await ipc.placeImportedProject(target, stamp);
    await useStore.getState().refreshProjects();
    setPlacing(null);
    const joined = useStore.getState().workspaceTree.workspaces.find((w) => w.id === placed.workspaceId);
    const to = joined ? workspaceLabel(joined) : 'newName' in target ? target.newName : '';
    try {
      await continueImport({ ...pkg, workspaceId: placed.workspaceId });
    } catch (e) {
      failedImport(e);
      return;
    }
    if (placed.madeLocalOnly) useStore.getState().setStatusMessage(t('workspaces.import.madeLocalOnly', { to, name: pkg.meta.name }));
    else if (placed.keptAssistantsOut) useStore.getState().setStatusMessage(t('workspaces.import.keptAssistantsOut', { to, name: pkg.meta.name }));
  };

  const continueImport = async (pkg: Package & { workspaceId?: string | null }) => {
    // A package carrying credentials asks about them here, before the project
    // opens — creating it first would navigate away from this screen and the
    // question would never be seen. Either answer still opens the project, so
    // a refused or failed credential import never costs the diagram.
    if (pkg.vault) {
      setPending(pkg);
      setVaultPassphrase('');
      setVaultNote(null);
      setVaultFirst(false);
      return;
    }
    await openImported(pkg);
  };

  // A file chosen inside a project, under Import… → From a project → Open
  // as a separate project: that project was saved and closed, and the file
  // goes through the same import as one chosen here, credentials included.
  // Watched rather than read once: the screen appears as the project
  // closes, a moment before the file is handed over.
  const pendingImport = useStore((s) => s.pendingImport);
  useEffect(() => {
    if (!pendingImport) return;
    const pkg = useStore.getState().takePendingImport();
    if (pkg) void takePackage(pkg).catch((err: unknown) => failedImport(err));
    // takePackage and failedImport are this render's; only the hand-over matters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pendingImport]);

  /** Native dialog, then a backend read.
   *
   *  This was an `<input type="file" accept=".corelens,...">`, which does not
   *  work on Linux: WebKitGTK turns the accept list into a filter that matches
   *  nothing when the extension has no registered MIME type, so the dialog
   *  opened on an empty folder with Open greyed out and no way to proceed. */
  const importFromDialog = async () => {
    setError(null);
    try {
      // One file goes through the import of one, which opens it; several
      // are brought in together, none opened.
      const paths = await ipc.pickProjectFiles();
      const [first] = paths;
      if (first === undefined) return;
      if (paths.length > 1) {
        setBulkExport(false);
        setBulkFiles(await readProjectFiles(paths));
        return;
      }
      await readPackage(await ipc.readImport(first));
    } catch (err) {
      failedImport(err);
    }
  };

  /** Browser fallback, where there is no native dialog. */
  const importPackage = async (file: File) => {
    setError(null);
    try {
      await readPackage(await file.text());
    } catch (err) {
      failedImport(err);
    }
  };

  // A saved login belongs to one project, so the credentials can only be
  // written once the imported project exists and is open. The passphrase is
  // tried first, writing nothing, so a wrong one is said here and the
  // question stays; then the project is made, then they go into it.
  const importCredentials = () => {
    if (!pending) return;
    const pkg = pending;
    const passphrase = vaultPassphrase;
    const said = problemWhy;
    setVaultNote(null);
    setError(null);
    void (async () => {
      // Asked before the passphrase is tried: with the vault shut, no
      // passphrase of the file's opens anything.
      const shut = isDesktop && !(await refreshVault()).unlocked;
      setVaultFirst(shut);
      if (shut) return;
      try {
        await ipc.importVault(pkg.vault, passphrase, true);
      } catch (e) {
        // Said beside the passphrase, where it can be typed again.
        setVaultNote(said(e));
        return;
      }
      setPending(null);
      setVaultPassphrase('');
      try {
        await openImported(pkg);
      } catch (e) {
        // The question is gone by now, so this is said on the screen itself.
        setError(`The project could not be made here, so nothing was imported: ${said(e)}`);
        return;
      }
      try {
        const got = await ipc.importVault(pkg.vault, passphrase);
        useStore.getState().adoptImportedCredentialIds(got.ids);
        await useStore.getState().saveProject();
        useStore.getState().setStatusMessage(
          `Imported ${t('plural.credential', { count: got.count })}, re-sealed with this machine's passphrase.`,
        );
      } catch (e) {
        useStore.getState().setStatusMessage(`The project was imported, but not its credentials: ${said(e)}`);
      }
    })();
  };

  const skipCredentials = () => {
    if (!pending) return;
    const pkg = pending;
    setPending(null);
    setVaultPassphrase('');
    void openImported(pkg)
      .then(() => useStore.getState().setStatusMessage('Credentials left in the file. The project was imported without them.'))
      .catch((e: unknown) => setError(`The project could not be made here, so nothing was imported: ${problemWhy(e)}`));
  };

  /** What was said about the last thing done goes with the next one, which
   *  is any control used. */
  const nextAction = (e: React.SyntheticEvent) => {
    if (!(e.target as Element).closest('button, select, input, textarea, a, summary')) return;
    setWsNotice(null);
    setError(null);
  };

  return (
    <div className="cv-welcome" onClickCapture={nextAction} onChangeCapture={nextAction} onDropCapture={() => setWsNotice(null)}>
      <div className="cv-welcome-inner">
        <header className="cv-welcome-head">
          <div className="cv-welcome-title">
            <h1>{t('projectScreen.corelens')}</h1>
            {/* The application's settings live here, outside any project:
                what is this computer's is changed where no project is open. */}
            <span className="cv-welcome-actions">
            <button type="button" className="cv-btn" data-action="app-settings" aria-pressed={settingsOpen}
              onClick={() => useStore.getState().setAppSettings(settingsOpen ? null : '')}>
              {settingsOpen ? <>{t('projectScreen.backToProjects')}</> : <><ChromeIcon name="settings" /> {t('projectScreen.settings')}</>}
            </button>
            {/* There is no Help screen outside a project, so the way back
                to the welcome is here as well. */}
            {isDesktop && (
              <button type="button" className="cv-btn" data-action="welcome-again"
                onClick={() => useStore.getState().showWelcome()}>
                {t('welcome.showAgain')}
              </button>
            )}
            {!settingsOpen && <LicenceNotice />}
            </span>
          </div>
          <p>
            {t('projectScreen.drawTheTopologyYou')}
          </p>
        </header>

        {!isDesktop && (
          <input
            ref={fileRef}
            type="file"
            accept=".corelens,.coreview,.livetopo,application/json"
            hidden
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) void importPackage(f);
              e.target.value = '';
            }}
          />
        )}

        {settingsOpen && <AppSettingsView at={appSettings || undefined} />}
        {!settingsOpen && (
        <>
        {/* Before the first project: three ways in, and the samples drawn
            from their own devices. */}
        {firstRun && (
          <>
            <div className="cv-start" data-region="start-cards">
              <form
                className="cv-start-card is-map"
                data-region="start-map"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (isDesktop && isSeed(seed) && choiceReady(mapInto)) mapNetwork();
                }}
              >
                <h2 className="cv-start-title">{t('start.mapTitle')}</h2>
                <p className="cv-start-blurb">{t('start.mapBlurb')}</p>
                <div className="cv-start-seed">
                  <input
                    className="cv-input cv-mono"
                    value={seed}
                    placeholder={localNets?.gateway ?? '192.0.2.1'}
                    aria-label={t('start.seed')}
                    disabled={!isDesktop}
                    onChange={(e) => setSeed(e.target.value)}
                  />
                  <button type="submit" className="cv-btn cv-btn-primary" disabled={!isDesktop || !isSeed(seed) || !choiceReady(mapInto)}>
                    {t('start.startDiscovery')}
                  </button>
                </div>
                {offer && (
                  <p className="cv-start-note" data-hint="start-gateway">
                    {t('start.gatewayHint', { gateway: offer })}{' '}
                    <button type="button" className="cv-link-btn" onClick={() => setSeed(offer)}>
                      {t('start.useGateway')}
                    </button>
                  </p>
                )}
                <WorkspacePicker tree={wsTree} value={mapInto} onChange={setMapInto} />
                {mapProblem && <p className="cv-error" role="alert">{mapProblem}</p>}
                {!isDesktop && <p className="cv-start-note">{t('start.mapNeedsApp')}</p>}
              </form>
              <button type="button" className="cv-start-card" data-region="start-blank" onClick={() => setCreating(true)}>
                <span className="cv-start-title">{t('start.blankTitle')}</span>
                <span className="cv-start-blurb">{t('start.blankBlurb')}</span>
              </button>
              <button
                type="button"
                className="cv-start-card"
                data-region="start-import"
                onClick={() => (isDesktop ? void importFromDialog() : fileRef.current?.click())}
              >
                <span className="cv-start-title">{t('start.importTitle')}</span>
                <span className="cv-start-blurb">{t('start.importBlurb')}</span>
              </button>
            </div>
            <section className="cv-welcome-section cv-start-samples">
              <h2>{t('projectScreen.startFromASample')}</h2>
              <p className="cv-help">{t('projectScreen.samplesUseDocumentationAddress')}</p>
              <div className="cv-sample-grid">
                {SAMPLES.map((s, i) => (
                  <button key={s.name} type="button" className="cv-sample" onClick={() => openSample(s)}>
                    <SampleThumbnail index={i} />
                    <span className="cv-sample-title">{s.name.replace('Sample — ', '')}</span>
                    <span className="cv-sample-desc">{s.description}</span>
                  </button>
                ))}
              </div>
            </section>
          </>
        )}

        {!firstRun && (
        <div className="cv-welcome-actions">
          <button type="button" className="cv-btn cv-btn-start" onClick={() => setCreating(true)}>
            {t('projectScreen.createProject')}
          </button>
          <button
            type="button"
            className="cv-btn"
            onClick={() => (isDesktop ? void importFromDialog() : fileRef.current?.click())}
          >
            {t('projectScreen.importProject')}
          </button>
          {isDesktop && (
            <button type="button" className="cv-btn" data-action="bulk-export" aria-pressed={bulkExport}
              onClick={() => { setBulkFiles(null); setBulkExport((v) => !v); }}>
              {t('projectScreen.exportProjects')}
            </button>
          )}
          <label className="cv-check cv-check-inline">
            <input
              type="checkbox"
              checked={showArchived}
              onChange={(e) => { setShowArchived(e.target.checked); if (e.target.checked) unpickAllProjects(); }}
            />
            {t('projectScreen.showArchived')}
          </label>
        </div>
        )}

        {error && <p className="cv-error">{error}</p>}

        {bulkExport && <BulkExport onClose={() => setBulkExport(false)} />}
        {bulkFiles && <BulkImport files={bulkFiles} folderId={here} onClose={() => setBulkFiles(null)} />}

        {placing != null && (
          <ImportWorkspaceDialog projectName={placing.meta.name} stamp={readStamp(placing.workspace)}
            onCancel={() => setPlacing(null)} bring={(target) => bringInto(placing, target)} />
        )}

        {pending != null && (
          <section className="cv-welcome-section cv-import-vault">
            <h2>{t('projectScreen.thisPackageAlsoCarries')}</h2>
            <p className="cv-help">
              {t('projectScreen.theyAreSealedWith')}
            </p>
            <div className="cv-discover-form">
              <label className="cv-field">
                <span>{t('projectScreen.passphraseOfTheExporting')}</span>
                <input
                  className="cv-input"
                  type="password"
                  value={vaultPassphrase}
                  autoComplete="off"
                  onChange={(e) => setVaultPassphrase(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && vaultPassphrase && importCredentials()}
                />
              </label>
              <button
                type="button"
                className="cv-btn cv-btn-start"
                onClick={importCredentials}
                disabled={!vaultPassphrase}
              >
                {t('projectScreen.importCredentials')}
              </button>
              <button type="button" className="cv-btn" onClick={skipCredentials}>
                {t('projectScreen.skipThem')}
              </button>
            </div>
            {vaultNote && <p className="cv-help cv-hostkey-message" role="alert">{vaultNote}</p>}
            {vaultFirst && <VaultForImport vault={vault} onOpened={importCredentials} onCancel={() => setVaultFirst(false)} />}
          </section>
        )}

        {/* Folders down the left, the projects as cards, the samples
            on the right. The crumbs, drag-and-drop, rename and delete of
            Are as they were, inside the middle column. */}
        {!firstRun && (
        <div className="cv-proj">
        <aside className="cv-proj-side" aria-label={t('projectScreen.folders')} data-region="project-folders">
          <span className="cv-proj-side-heading">{t('projectScreen.folders')}</span>
          {/* Each folder takes what is dropped on it, as its card does. */}
          <button type="button" className={`cv-proj-side-item${!showArchived && here === null && allProjectsPicked ? ' is-current' : ''}${isDropTarget(null) ? ' is-drop' : ''}`}
            aria-current={!showArchived && here === null ? 'true' : undefined} {...dropProps(null)}
            onClick={() => { setShowArchived(false); pickAllProjects(); }}>
            <span>{t('projectScreen.allProjects')}</span>
            <span className="cv-proj-side-count">{liveHere.length}</span>
          </button>
          {childFolders(tree, null).map((f) => {
            const current = !showArchived && (here === f.id || crumbs.some((c) => c.id === f.id));
            return (
              <button key={f.id} type="button" className={`cv-proj-side-item${current ? ' is-current' : ''}${isDropTarget(f.id) ? ' is-drop' : ''}`}
                aria-current={current ? 'true' : undefined} title={f.name} {...dropProps(f.id)}
                onClick={() => { setShowArchived(false); setHere(f.id); }}>
                <span><span className="cv-pfolder-glyph" aria-hidden="true"><ChromeIcon name="chevron-right" size={12} /></span>{f.name}</span>
                <span className="cv-proj-side-count">{projectCountWithin(tree, liveHere, f.id)}</span>
              </button>
            );
          })}
          <button type="button" className={`cv-proj-side-item${showArchived ? ' is-current' : ''}`}
            aria-current={showArchived ? 'true' : undefined}
            onClick={() => { setShowArchived(true); unpickAllProjects(); }}>
            <span>{t('projectScreen.archived')}</span>
            <span className="cv-proj-side-count">{projects.filter((p) => p.archived && inWorkspace(p)).length}</span>
          </button>
          {/* The customer workspaces, each a way to narrow the list. */}
          <div className="cv-proj-side-group" role="group" aria-label={t('workspaces.title')} data-region="project-workspaces">
            <span className="cv-proj-side-heading">{t('workspaces.title')}</span>
            {grouped && (
              <button type="button" className={`cv-proj-side-item${wsHere === null && allWorkspacesPicked ? ' is-current' : ''}`}
                aria-current={wsHere === null ? 'true' : undefined} data-workspace=""
                onClick={pickAllWorkspaces}>
                <span>{t('workspaces.all')}</span>
              </button>
            )}
            {grouped && wsTree.workspaces.map((w) => (
              <button key={w.id} type="button" className={`cv-proj-side-item${wsHere === w.id ? ' is-current' : ''}`}
                aria-current={wsHere === w.id ? 'true' : undefined} data-workspace={w.id}
                title={w.unassigned ? t('workspaces.unassignedHint') : workspaceLabel(w)}
                onClick={() => setWsHere(wsHere === w.id ? null : w.id)}>
                <span>{workspaceLabel(w)}</span>
                <span className="cv-proj-side-count">{wsCounts[w.id] ?? 0}</span>
              </button>
            ))}
            {!grouped && <p className="cv-help cv-proj-side-hint" data-hint="workspaces-first">{t('workspaces.firstHint')}</p>}
            {isDesktop && (
              <button type="button" className="cv-btn cv-btn-small" data-action="workspace-new" onClick={() => setMakingWorkspace(true)}>
                {t('workspaces.new')}
              </button>
            )}
          </div>
        </aside>
        <div className="cv-proj-main">
        <input className="cv-input cv-proj-search" type="search" value={search} placeholder={t('projectScreen.search')}
          aria-label={t('projectScreen.search')} title={t('projectScreen.searchHint')}
          onChange={(e) => setSearch(e.target.value)} />
        <section className="cv-welcome-section" data-region="projects">
          <div className="cv-pfolder-head">
            <h2>{showArchived ? 'Archived projects' : crumbs.length ? crumbs[crumbs.length - 1]!.name : 'Recent projects'}</h2>
            {!showArchived && isDesktop && newFolder === null && (
              <button type="button" className="cv-btn cv-btn-small" onClick={() => { closeForms(); setNewFolder(''); }}>
                {t('folders.new')}
              </button>
            )}
          </div>

          {/* Where this is, and the way back up. Each crumb is also a
              place to drop a project or a folder. */}
          {!showArchived && crumbs.length > 0 && (
            <nav className="cv-pfolder-crumbs" aria-label={t('folders.path')}>
              <button type="button" className={`cv-pfolder-crumb${isDropTarget(null) ? ' is-drop' : ''}`}
                onClick={() => setHere(null)} {...dropProps(null)}>
                {t('folders.top')}
              </button>
              {crumbs.map((f, i) => (
                <span key={f.id} className="cv-pfolder-crumb-step">
                  <span aria-hidden="true"> › </span>
                  {i === crumbs.length - 1 ? (
                    <span className="cv-pfolder-crumb is-here" aria-current="page">{f.name}</span>
                  ) : (
                    <button type="button" className={`cv-pfolder-crumb${isDropTarget(f.id) ? ' is-drop' : ''}`}
                      onClick={() => setHere(f.id)} {...dropProps(f.id)}>
                      {f.name}
                    </button>
                  )}
                </span>
              ))}
            </nav>
          )}

          {newFolder !== null && (
            <div className="cv-pfolder-new">
              <input className="cv-input" autoFocus value={newFolder} maxLength={FOLDER_NAME_MAX}
                aria-label={t('folders.name')} placeholder={t('folders.name')}
                onChange={(e) => setNewFolder(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') createFolder();
                  if (e.key === 'Escape') closeForms();
                }} />
              <button type="button" className="cv-btn cv-btn-small cv-btn-start" disabled={!newFolder.trim()} onClick={createFolder}>
                {t('folders.create')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" onClick={closeForms}>{t('folders.cancel')}</button>
              <span className="cv-help cv-name-limit">{t('names.limit', { count: FOLDER_NAME_MAX })}</span>
            </div>
          )}
          {folderProblem && <p className="cv-error cv-pfolder-problem">{folderProblem}</p>}
          {wsNotice && <p className="cv-help" role="status" data-region="workspace-notice">{wsNotice}</p>}

          {visible.length === 0 && folders.length === 0 && groups.length === 0 ? (
            <p className="cv-help">
              {showArchived
                ? 'Nothing archived.'
                : here
                  ? t('folders.empty')
                  : 'No projects yet. Create one, or open a sample below to see how validation works.'}
            </p>
          ) : (
            <ul className="cv-project-list">
              {folders.map((f) => {
                const targets = destinations(tree, f.id).filter((d) => d.id !== here);
                return (
                <li key={f.id} className={`cv-pfolder-row${isDropTarget(f.id) ? ' is-drop' : ''}`} data-folder={f.id}
                  draggable={renaming?.id !== f.id}
                  onDragStart={(e) => {
                    e.dataTransfer.setData('application/x-corelens-folder', f.id);
                    e.dataTransfer.effectAllowed = 'move';
                  }}
                  {...dropProps(f.id)}>
                  {renaming?.id === f.id ? (
                    <div className="cv-pfolder-new">
                      <input className="cv-input" autoFocus value={renaming.name} maxLength={FOLDER_NAME_MAX} aria-label={t('folders.name')}
                        onChange={(e) => setRenaming({ id: f.id, name: e.target.value })}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') renameFolder();
                          if (e.key === 'Escape') closeForms();
                        }} />
                      <button type="button" className="cv-btn cv-btn-small cv-btn-start" disabled={!renaming.name.trim()} onClick={renameFolder}>
                        {t('folders.rename')}
                      </button>
                      <button type="button" className="cv-btn cv-btn-small" onClick={closeForms}>{t('folders.cancel')}</button>
                      <span className="cv-help cv-name-limit">{t('names.limit', { count: FOLDER_NAME_MAX })}</span>
                    </div>
                  ) : (
                    <button type="button" className="cv-project-open cv-pfolder-open" onClick={() => setHere(f.id)}>
                      <span className="cv-project-title"><span className="cv-pfolder-glyph" aria-hidden="true"><ChromeIcon name="chevron-right" size={12} /></span>{f.name}</span>
                      <span className="cv-project-meta">
                        {t('folders.contents', { count: projectCountWithin(tree, liveHere, f.id) })}
                        {childFolders(tree, f.id).length > 0 && ` · ${t('folders.subfolders', { count: childFolders(tree, f.id).length })}`}
                      </span>
                    </button>
                  )}
                  <div className="cv-project-tools">
                    {/* The only folder there is has nowhere to go. */}
                    {(here !== null || targets.length > 0) && (
                    <select className="cv-input cv-pfolder-move" value="" aria-label={t('folders.moveFolder', { name: f.name })}
                      onChange={(e) => {
                        const to = e.target.value;
                        if (to) folderAction(() => ipc.moveProjectFolder(f.id, to === '\u0000top' ? null : to));
                      }}>
                      <option value="">{t('folders.moveTo')}</option>
                      {here !== null && <option value={'\u0000top'}>{t('folders.top')}</option>}
                      {targets.map((d) => <option key={d.id} value={d.id}>{d.label}</option>)}
                    </select>
                    )}
                    <button type="button" className="cv-btn cv-btn-small" onClick={() => { closeForms(); setRenaming({ id: f.id, name: f.name }); }}>
                      {t('folders.rename')}
                    </button>
                    <button type="button" className="cv-btn cv-btn-small is-danger" onClick={() => setConfirmFolder(f)}>
                      {t('folders.delete')}
                    </button>
                  </div>
                </li>
                );
              })}
              {needle && shown.length === 0 && !foundByName && (
                <li className="cv-help">{t('projectScreen.noMatch')}</li>
              )}
              {(grouped ? groups : [{ workspace: null, projects: shown }]).map((g) => {
                const below = g.workspace ? inFoldersBelow(g.workspace) : [];
                const says = g.workspace && g.projects.length === 0 ? underHeading(g.workspace) : null;
                return (
                <Fragment key={g.workspace?.id ?? ''}>
                {g.workspace && (
                  <li className="cv-ws-group" data-workspace={g.workspace.id}>
                    {renamingWs?.id === g.workspace.id ? (
                      <div className="cv-pfolder-new">
                        <input className="cv-input" autoFocus value={renamingWs.name} maxLength={WORKSPACE_NAME_MAX} aria-label={t('workspaces.name')}
                          onChange={(e) => setRenamingWs({ id: renamingWs.id, name: e.target.value })}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter') renameWorkspace();
                            if (e.key === 'Escape') closeForms();
                          }} />
                        <button type="button" className="cv-btn cv-btn-small cv-btn-start" data-action="workspace-rename-confirm" disabled={!renamingWs.name.trim()} onClick={renameWorkspace}>
                          {t('workspaces.rename')}
                        </button>
                        <button type="button" className="cv-btn cv-btn-small" onClick={closeForms}>{t('workspaces.cancel')}</button>
                        <span className="cv-help cv-name-limit">{t('names.limit', { count: WORKSPACE_NAME_MAX })}</span>
                      </div>
                    ) : (
                      <h3 className="cv-ws-group-name">
                        {workspaceLabel(g.workspace)}
                        <span className="cv-proj-side-count">
                          {[
                            g.projects.length > 0 || below.length === 0 ? t('workspaces.projectCount', { count: g.projects.length }) : null,
                            below.length > 0 ? t('workspaces.inFolders', { count: below.length }) : null,
                          ].filter(Boolean).join(' · ')}
                        </span>
                      </h3>
                    )}
                    {!g.workspace.unassigned && renamingWs?.id !== g.workspace.id && (
                      <div className="cv-project-tools">
                        <button type="button" className="cv-btn cv-btn-small" data-action="workspace-rename"
                          aria-label={t('workspaces.renameLabel', { name: g.workspace.name })}
                          onClick={() => { closeForms(); setRenamingWs({ id: g.workspace!.id, name: g.workspace!.name }); }}>
                          {t('workspaces.rename')}
                        </button>
                        <button type="button" className="cv-btn cv-btn-small is-danger" data-action="workspace-delete"
                          aria-label={t('workspaces.deleteLabel', { name: g.workspace.name })}
                          onClick={() => { setWsNotice(null); setDeletingWs(g.workspace); }}>
                          {t('workspaces.delete')}
                        </button>
                      </div>
                    )}
                  </li>
                )}
                {says && (
                  <li className="cv-help cv-ws-empty">
                    {says === 'inFolders'
                      ? t('workspaces.emptyInFolders', {
                          count: below.length,
                          folders: childFolders(tree, here).filter((f) => projectCountWithin(tree, below, f.id) > 0).map((f) => f.name).join(', '),
                        })
                      : says === 'elsewhere' ? t('workspaces.emptyHere')
                        : says === 'noneArchived' ? t('workspaces.noneArchived')
                          : says === 'allArchived' ? t('workspaces.allArchived')
                            : t('workspaces.emptyGroup')}
                  </li>
                )}
                {g.projects.map((p) => (
                <li key={p.id} data-project={p.id} className="cv-project-card"
                  draggable={!showArchived && tree.folders.length > 0}
                  onDragStart={(e) => {
                    e.dataTransfer.setData('application/x-corelens-project', p.id);
                    e.dataTransfer.effectAllowed = 'move';
                  }}>
                  <button
                    type="button"
                    className="cv-project-open"
                    onClick={() => void useStore.getState().openProject(p.id)}
                  >
                    <span className="cv-project-title">{p.name}</span>
                    <span className="cv-project-meta">
                      {[p.customer, p.site, p.ticket].filter(Boolean).join(' · ') || 'No metadata'}
                      {whereFiled(p.id)}
                    </span>
                    {/* How it stood when it was last saved here. */}
                    <ProjectHealth id={p.id} />
                    <span className="cv-project-date">
                      Modified {times.when(p.updatedAt, false)}
                    </span>
                  </button>
                  <div className="cv-project-tools">
                    {grouped && (
                      <select className="cv-input cv-pfolder-move" value="" data-field="workspace-move" aria-label={t('workspaces.moveProject', { name: p.name })}
                        onChange={(e) => {
                          const to = wsTree.workspaces.find((w) => w.id === e.target.value);
                          if (to) setMoving({ project: p, to });
                        }}>
                        <option value="">{t('workspaces.moveTo')}</option>
                        {wsTree.workspaces
                          .filter((w) => w.id !== workspaceOf(wsTree, p.id))
                          .map((w) => <option key={w.id} value={w.id}>{workspaceLabel(w)}</option>)}
                      </select>
                    )}
                    {!showArchived && tree.folders.length > 0 && (
                      <select className="cv-input cv-pfolder-move" value="" aria-label={t('folders.moveProject', { name: p.name })}
                        onChange={(e) => {
                          const to = e.target.value;
                          if (to) folderAction(() => ipc.moveProjectToFolder(p.id, to === '\u0000top' ? null : to));
                        }}>
                        <option value="">{t('folders.moveTo')}</option>
                        {moveTargets(tree, p.id).top && <option value={'\u0000top'}>{t('folders.top')}</option>}
                        {moveTargets(tree, p.id).folders.map((d) => <option key={d.id} value={d.id}>{d.label}</option>)}
                      </select>
                    )}
                    <button
                      type="button"
                      className="cv-btn cv-btn-small"
                      onClick={() => void useStore.getState().duplicateProject(p.id)}
                    >
                      Duplicate
                    </button>
                    <button
                      type="button"
                      className="cv-btn cv-btn-small"
                      onClick={() =>
                        void ipc
                          .setArchived(p.id, !p.archived)
                          .then(() => useStore.getState().refreshProjects())
                      }
                    >
                      {p.archived ? 'Restore' : 'Archive'}
                    </button>
                    <button
                      type="button"
                      className="cv-btn cv-btn-small is-danger"
                      onClick={() => setConfirmDelete(p)}
                    >
                      Delete
                    </button>
                  </div>
                </li>
                ))}
                </Fragment>
                );
              })}
            </ul>
          )}
        </section>
        </div>

        {/* Once there are projects of your own, the samples step back to a
            short row of names. */}
        <aside className="cv-proj-samples">
        <section className="cv-welcome-section">
          <h2>{t('projectScreen.startFromASample')}</h2>
          <div className="cv-sample-chips">
            {SAMPLES.map((s) => (
              <button key={s.name} type="button" className="cv-sample is-chip" title={s.description} onClick={() => openSample(s)}>
                <span className="cv-sample-title">{s.name.replace('Sample — ', '')}</span>
              </button>
            ))}
          </div>
        </section>
        </aside>
        </div>
        )}

        {/* What the company keeps in its shared folder, when one is chosen. */}
        <SharedProjectsSection />
        </>
        )}

        <footer className="cv-welcome-foot">
          {t('projectScreen.corelensRunsEveryCheck')}
        </footer>
      </div>

      {creating && <CreateDialog workspace={wsHere} onClose={() => setCreating(false)} />}
      {makingWorkspace && <NewWorkspaceDialog onClose={() => setMakingWorkspace(false)} onMade={(w) => { setMakingWorkspace(false); setWsHere(w.id); }} />}
      {moving && (
        <MoveToWorkspaceDialog project={moving.project} from={wsById(workspaceOf(wsTree, moving.project.id))} to={moving.to} onClose={() => setMoving(null)} />
      )}
      {deletingWs && (
        <DeleteWorkspaceDialog workspace={deletingWs}
          projects={projects.filter((p) => workspaceOf(wsTree, p.id) === deletingWs.id)}
          onClose={() => setDeletingWs(null)}
          onDeleted={(count) => {
            setWsNotice(t('workspaces.deleted', { name: deletingWs.name, count }));
            if (wsHere === deletingWs.id) setWsHere(null);
            setDeletingWs(null);
          }} />
      )}
      {/* A folder is deleted; nothing in it is. */}
      {confirmFolder && (() => {
        const inside = subtreeIds(tree, confirmFolder.id);
        const sub = inside.size - 1;
        const count = projectCountWithin(tree, projects, confirmFolder.id);
        const parent = pathLabel(tree, confirmFolder.parentId) || t('folders.top');
        return (
          <div className="cv-modal-backdrop" role="presentation">
            <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-label={t('folders.confirmDelete')}>
              <h2>{t('folders.deleteTitle', { name: confirmFolder.name })}</h2>
              <p>{t('folders.deleteBody', { projects: t('folders.projectCount', { count }), folders: t('folders.folderCount', { count: sub }), parent })}</p>
              <div className="cv-modal-actions">
                <button type="button" className="cv-btn" data-escape onClick={() => setConfirmFolder(null)}>{t('folders.keep')}</button>
                <button type="button" className="cv-btn is-danger" onClick={() => {
                  const id = confirmFolder.id;
                  setConfirmFolder(null);
                  folderAction(() => ipc.deleteProjectFolder(id));
                }}>
                  {t('folders.deleteConfirm')}
                </button>
              </div>
            </div>
          </div>
        );
      })()}
      {confirmDelete && <DeleteProjectDialog project={confirmDelete} onClose={() => setConfirmDelete(null)} />}
    </div>
  );
}

/**
 * Deleting a project, asked about first. Its records in the ledger stay
 * with their content erased, so the dialog says so and offers to save the
 * project's chain, content included, before anything goes.
 */
function DeleteProjectDialog({ project, onClose }: { project: ProjectMeta; onClose: () => void }) {
  const [exported, setExported] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // Where the team's copy of it is, for one kept in the shared folder: it
  // is not this deletion's to take away, and that is said. The folder is
  // remembered whether or not a copy can be read there; with none, this one
  // may be the last, and that is said instead.
  const [kept, setKept] = useState<{ folder: string; exists: boolean } | null>(null);
  useEffect(() => {
    let gone = false;
    void ipc.keptProjectStatus(project.id).then((s) => { if (!gone) setKept(s); }).catch(() => undefined);
    return () => { gone = true; };
  }, [project.id]);
  const exportLedger = async () => {
    setProblem(null);
    try {
      const text = await ipc.auditExport(project.id);
      // Asked from the start screen, where no project is open: no folder.
      // Saved only where a place was chosen for it: a dialog that was
      // cancelled wrote nothing, and what is deleted next cannot be saved.
      if (await saveExport(`${slug(project.name)}-ledger.jsonl`, text, 'application/x-ndjson', null)) setExported(true);
    } catch (e) {
      setProblem(problemText(e));
    }
  };
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-label={t('projectScreen.confirmDelete')} data-region="project-delete">
        <h2>Delete “{project.name}”?</h2>
        <p>
          {t('projectScreen.thisRemovesTheDiagram')}
        </p>
        {kept && <p data-hint="project-delete-shared">{t(kept.exists ? 'projectScreen.deleteShared' : 'projectScreen.deleteSharedGone', { folder: kept.folder })}</p>}
        {isDesktop && (
          <>
            <p className="cv-help" data-hint="project-delete-ledger">{t('projectScreen.deleteLedger')}</p>
            <div className="cv-row">
              <button type="button" className="cv-btn cv-btn-small" data-action="project-delete-export-ledger" onClick={() => void exportLedger()}>
                {t('projectScreen.exportLedgerFirst')}
              </button>
              {exported && <span className="cv-help" role="status">{t('projectScreen.ledgerExported')}</span>}
            </div>
            {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
          </>
        )}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-escape onClick={onClose}>
            {t('projectScreen.keepProject')}
          </button>
          <button
            type="button"
            className="cv-btn is-danger"
            data-action="project-delete-confirm"
            onClick={() => {
              setProblem(null);
              useStore.getState().deleteProject(project.id).then(onClose, (e: unknown) => setProblem(problemText(e)));
            }}
          >
            {t('projectScreen.deletePermanently')}
          </button>
        </div>
      </div>
    </div>
  );
}

/** The card's lines on what the project holds and how its checks last stood
 *  here, with when that was: they are not running now. */
function ProjectHealth({ id }: { id: string }) {
  const times = useTimes();
  const s = readSummary(id);
  if (!s) return null;
  const part = (status: 'healthy' | 'warning' | 'down', n: number) => (
    <span className="cv-project-health-part">
      <i className="cv-health-dot" style={{ background: STATUS_COLOR[status] }} aria-hidden="true" /> {t(`projectScreen.health.${status}`, { count: n })}
    </span>
  );
  return (
    <span className="cv-project-health" data-region="project-health">
      <span className="cv-project-counts">
        <span>{t('projectScreen.counts', { count: s.devices })}</span> · <span>{t('projectScreen.pages', { count: s.pages })}</span>
      </span>
      {s.checkedAt !== null ? (
        <span className="cv-project-checks">
          {part('healthy', s.healthy)} · {part('warning', s.warning)} · {part('down', s.down)}
          {s.unknown > 0 && <> · <span className="cv-project-health-part">{t('projectScreen.health.unknown', { count: s.unknown })}</span></>}
          {' · '}<span className="cv-project-health-part">{t('projectScreen.health.asOf', { when: times.when(s.checkedAt, false) })}</span>
        </span>
      ) : (
        s.unknown > 0 && <span className="cv-project-checks">{t('projectScreen.health.none')}</span>
      )}
    </span>
  );
}

function CreateDialog({ workspace, onClose }: { workspace: string | null; onClose: () => void }) {
  const create = useStore((s) => s.createProject);
  // Which workspace it goes in: the one the list is narrowed to, else
  // Unassigned, or one made here.
  const wsTree = useStore((s) => s.workspaceTree);
  const [into, setInto] = useState<WorkspaceChoice>(choiceOf(workspace));
  const [problem, setProblem] = useState<string | null>(null);
  const [form, setForm] = useState({
    name: '',
    customer: '',
    site: '',
    ticket: '',
    engineer: '',
    description: '',
  });
  // What the first page starts with.
  const [template, setTemplate] = useState('blank');
  const chosen = templateById(template);
  // Kept in the company folder from its first save, when one is chosen.
  const sharedFolder = useStore((s) => s.settings.sharedProjectsFolder);
  const [keepShared, setKeepShared] = useState(true);

  const ready = Boolean(form.name.trim()) && choiceReady(into);
  // Once: Enter held down is one press, and the dialog closes only when the
  // workspace is there.
  const sent = useRef(false);
  const submit = () => {
    if (!ready || sent.current) return;
    sent.current = true;
    setProblem(null);
    // A new workspace is made first; if that is refused (a name already
    // used), the dialog stays and says why.
    void workspaceFor(into).then(
      (workspaceId) => {
        onClose();
        return create(form, template === 'blank' ? undefined : chosen?.build(), { keepShared: Boolean(sharedFolder) && keepShared, workspaceId });
      },
      (e: unknown) => {
        sent.current = false;
        setProblem(problemText(e));
      },
    );
  };
  // A press beside the dialog puts away one that was only looked at. One
  // with something in it is left by its own Cancel, or by Escape.
  const filled = [...Object.values(form), into.newName].some((v) => v.trim() !== '');
  // Enter in a line of text is the button, as in any form. Not in the
  // description, where it is a new line, and not while an input method is
  // still composing.
  const onEnter = (e: React.KeyboardEvent) => {
    if (e.key !== 'Enter' || e.nativeEvent.isComposing || !(e.target instanceof HTMLInputElement) || e.target.type !== 'text') return;
    e.preventDefault();
    submit();
  };

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
    setForm({ ...form, [k]: e.target.value });

  return (
    <div className="cv-modal-backdrop" onClick={filled ? undefined : onClose} role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" onClick={(e) => e.stopPropagation()} onKeyDown={onEnter} role="dialog" aria-label={t('projectScreen.createProject')}>
        <h2>{t('projectScreen.newProject')}</h2>
        <label className="cv-field">
          <span className="cv-field-label">{t('projectScreen.projectName')}</span>
          <input className="cv-input" autoFocus value={form.name} maxLength={PROJECT_NAME_MAX} onChange={set('name')} />
          <span className="cv-help">{t('names.limit', { count: PROJECT_NAME_MAX })}</span>
        </label>
        <div className="cv-row">
          <label className="cv-field">
            <span className="cv-field-label">{t('projectScreen.customer')}</span>
            <input className="cv-input" value={form.customer} onChange={set('customer')} />
          </label>
          <label className="cv-field">
            <span className="cv-field-label">{t('projectScreen.site')}</span>
            <input className="cv-input" value={form.site} onChange={set('site')} />
          </label>
        </div>
        <div className="cv-row">
          <label className="cv-field">
            <span className="cv-field-label">{t('projectScreen.changeTicket')}</span>
            <input className="cv-input" value={form.ticket} onChange={set('ticket')} />
          </label>
          <label className="cv-field">
            <span className="cv-field-label">{t('projectScreen.engineer')}</span>
            <input className="cv-input" value={form.engineer} onChange={set('engineer')} />
          </label>
        </div>
        <label className="cv-field">
          <span className="cv-field-label">{t('projectScreen.description')}</span>
          <textarea className="cv-input" rows={3} value={form.description} onChange={set('description')} />
        </label>
        <label className="cv-field">
          <span className="cv-field-label">{t('projectScreen.startFrom')}</span>
          <select className="cv-input" value={template} onChange={(e) => setTemplate(e.target.value)}>
            {TEMPLATES.map((t) => (
              <option key={t.id} value={t.id}>
                {t.name}
              </option>
            ))}
          </select>
          <span className="cv-help">
            {chosen?.description} Names and addresses are placeholders from the documentation ranges; nothing is monitored until you add it.
          </span>
        </label>
        <WorkspacePicker tree={wsTree} value={into} onChange={setInto} />
        {sharedFolder && (
          <label className="cv-check" data-region="create-keep-shared" title={sharedFolder}>
            <input type="checkbox" checked={keepShared} onChange={(e) => setKeepShared(e.target.checked)} />
            {t('projectScreen.keepShared')}
          </label>
        )}
        {problem && <p className="cv-error" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-escape onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="cv-btn cv-btn-start"
            data-action="project-create"
            disabled={!ready}
            onClick={submit}
          >
            {t('projectScreen.createProject')}
          </button>
        </div>
      </div>
    </div>
  );
}

/** A sample's picture, drawn from its own devices and links: a dot per
 *  device in its family's colour, a line per link. No artwork. */
function SampleThumbnail({ index }: { index: number }) {
  const thumb = useMemo(() => sampleThumb(SAMPLES[index]!.build()), [index]);
  return (
    <svg className="cv-sample-thumb" viewBox={`0 0 ${thumb.width} ${thumb.height}`} aria-hidden="true" data-region="sample-thumb">
      {thumb.lines.map((l, i) => (
        <line key={i} x1={l.x1} y1={l.y1} x2={l.x2} y2={l.y2} />
      ))}
      {thumb.dots.map((d, i) => (
        <circle key={i} cx={d.x} cy={d.y} r={4} fill={FAMILY_TINT_DARK[d.family]} />
      ))}
    </svg>
  );
}
