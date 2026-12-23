import { memo, useEffect, useRef, useState } from 'react';

import { autosaveFailureSaid, useStore, type ProjectDocument } from '../state/store';
import { AUTOSAVE_TIMES, whenQuiet, windowHands } from '../lib/quietSave';
import { healthCounts } from '../state/chromeSelectors';
import { useFoldView } from '../state/foldView';
import { migrateDocument } from '../lib/migrate';
import { ipc } from '../lib/ipc';
import { openOutside } from '../lib/externalLink';
import { ChromeIcon, IconButton } from './chromeIcons';
import { formatTime, isLocalFormat, zoneLabel } from '../lib/timeFormat';
import { availabilityHtml, availabilityModel, monitoredSpans } from '../lib/availabilityReport';
import { isDesktop } from '../lib/ipc';
import { buildMarkdownReport, pageFileNames, saveExport, slug, svgToPng } from '../lib/exports';
import { cableSchedule, cableScheduleCsv } from '../lib/cableSchedule';
import { renderDiagramSvg } from '../lib/diagram';
import { PAPERS, describePage, paperById, sheetSize, sheetsFor, tileRects } from '../lib/paper';
import { eventsToCsv, linksToCsv, nodesToCsv } from '../lib/csv';
import { credentialsUsedBy } from '../lib/credentialScope';
import { documentForPages } from '../lib/pageScope';
import type { DeviceNodeData, HealthStatus, LinkData, NodeAddress, EventRow } from '../types/domain';
import { STATUS_LABEL } from '../types/domain';
import { activePage, allEdges, allNodes } from '../lib/pages';
import { effectivePage } from '../lib/pageRect';
import { PAGE_SIZES, PRINT_ACTUAL_ZOOM } from '../lib/pageSize';
import { SAVE_ACK_MS, saveIndicator } from '../lib/saveIndicator';
import { drawioFile } from '../lib/drawio';
import { visioExport } from '../lib/visioExport';
import { printedPage } from '../lib/printedPage';
import { netboxJson, netboxYaml } from '../lib/netboxExport';
import { JobsBar } from './JobsBar';
import { AiActivity } from './AiSettings';
import { WorkspaceSign } from './WorkspaceSign';
import { LiveSessionSign } from './Investigations';
import { interactiveHtml } from '../lib/htmlExport';
import { projectFolderFiles } from '../lib/projectFolder';
import { reportPages, type ReportSection, type ReportTemplate } from '../lib/reportPdf';
import { asBuiltView, documentableRuns, reportInput, runDiagram } from '../lib/reportData';
import { judgeBaselinesNow } from '../lib/baselines';
import type { AsBuilt, AsBuiltSummary, BackupRunSummary, CollectionRunSummary } from '../lib/ipc';
import { backupChecksView, beforeAfterModel, type BackupChecksView, type BeforeAfterModel } from '../lib/beforeAfterDoc';
import { isComplete, parseChecks } from '../lib/checks';
import { rolesByNameAndAddress } from './BackupChecks';
import { diffCrawls, wholeCrawls, diffSessions, type DiffRow } from '../lib/runDiff';
import { ReportDialog } from './ReportDialog';
import { DEVICE_LABEL } from './icons';
import { asBuiltCsv, asBuiltWorkbook, ipamCsv, portsCsv, probeResultsCsv, vlansCsv } from '../lib/tableCsv';
import { t } from '../i18n';
import type { ProjectPage } from '../state/store';
import { artworkSummary, vendorSafeDocument, vendorSafeNodes } from '../lib/thirdPartyArt';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { LicenceNotice, useLicence } from './LicenceSettings';
import { licenceNotice, licenceSentence } from '../lib/licence';
import { artSettled } from '../lib/artBitmap';
import { linksSettled } from './edges/linksSettled';

/** The one health strip's order: what is wrong first is read first. */
const STRIP: HealthStatus[] = ['healthy', 'warning', 'down', 'unknown'];

export function TopBar({ onExit }: { onExit: () => void }) {
  const meta = useStore((s) => s.meta);
  const dirty = useStore((s) => s.dirty);
  const recovery = useStore((s) => s.recovery);
  const lastSavedAt = useStore((s) => s.lastSavedAt);
  const savedAck = useStore((s) => s.savedAck);
  const settings = useStore((s) => s.settings);
  // Which page of how many, for a title block that says so.
  const pageInfoOf = (id: string) => {
    const pages = useStore.getState().doc.pages;
    const index = pages.findIndex((p) => p.id === id);
    return { name: pages[index]?.name ?? '', index: index + 1, count: pages.length };
  };
  // The dock's strip shows every job; this line stands in only while
  // a screen covers the dock and the strip is off-screen with it.
  const dockCovered = useStore((s) => s.registerOpen || s.toolsOpen || s.helpOpen);
  const linkStatus = useStore((s) => s.linkStatus);
  const nodeStatus = useStore((s) => s.nodeStatus);
  // The document, the events and the live results are read when an export
  // is asked for, not listened to: listening drew the whole bar again for
  // every click that selected a device, every device let go and every
  // letter typed, and four times a second while checks ran. The health
  // strip and the run pill, which do follow them, are components of their
  // own below.
  const docNow = () => useStore.getState().doc;
  const eventsNow = () => useStore.getState().events;
  const pageCount = useStore((s) => s.doc.pages.length);
  const exportMenu = useRef<HTMLDetailsElement>(null);
  // What the Export menu says about the page (the artwork it holds, the
  // sheets it prints on) is worked out while the menu is open, and follows
  // the document only then.
  const [exportOpen, setExportOpen] = useState(false);
  const menuDoc = useStore((s) => (exportOpen ? s.doc : null));
  // The Export menu's sections: one open at a time, the one used last
  // (remembered on this computer) or none; the browser harnesses that drive
  // every export ask for them all open.
  const [exportSection, setExportSection] = useState<string | null>(() => {
    if ((window as { __cvExportGroupsOpen?: boolean }).__cvExportGroupsOpen) return '*';
    try {
      return localStorage.getItem('cv.exportGroup');
    } catch {
      return null;
    }
  });
  const sectionOpen = (key: string) => exportSection === '*' || exportSection === key;
  const toggleSection = (key: string) => (e: React.MouseEvent) => {
    // The menu stays open: this opens a section, it does not choose.
    e.stopPropagation();
    const next = exportSection === key ? null : key;
    setExportSection(exportSection === '*' ? '*' : next);
    try {
      if (next) localStorage.setItem('cv.exportGroup', next);
      else localStorage.removeItem('cv.exportGroup');
    } catch {
      // Not kept: the menu opens with every section closed next time.
    }
  };
  const [about, setAbout] = useState(false);
  const updateWaiting = useStore((s) => (s.update.state === 'available' ? s.update.version : null));
  const [busy, setBusy] = useState<string | null>(null);
  // Replace imported stencils with built-in shapes in what is exported.
  const vendorSafe = useStore((s) => s.exportVendorSafe);
  const setVendorSafe = useStore((s) => s.setExportVendorSafe);
  // A diagnosis shown on the map is drawn in the picture exports too.
  const diagnosisShown = useStore((s) => s.diagnosis?.report ?? null);
  // Greys on white, for paper.
  const [printFriendly, setPrintFriendly] = useState(false);
  // Whether drawing exports cover the page in view or every page.
  const [pageScope, setPageScope] = useState<'page' | 'all'>('page');
  // The report dialog, and the collection runs it offers the as-built.
  const [reporting, setReporting] = useState(false);
  const [reportRuns, setReportRuns] = useState<CollectionRunSummary[]>([]);
  // And the backup runs it offers the before-and-after.
  const [reportBackupRuns, setReportBackupRuns] = useState<BackupRunSummary[]>([]);
  // For the project and not for each save of it: the project's details are
  // a new object after every save. Listed again when a run ends.
  const projectId = meta?.id;
  const runsEnded = useStore((s) => s.runsEnded);
  useEffect(() => {
    if (!reporting || !projectId || !isDesktop) return;
    let live = true;
    void collectedRuns(projectId).then((runs) => {
      if (live) setReportRuns(runs);
    });
    void ipc.listBackupRuns().catch(() => [] as BackupRunSummary[]).then((runs) => {
      if (live) setReportBackupRuns(runs);
    });
    return () => {
      live = false;
    };
  }, [reporting, projectId, runsEnded]);

  // Autosave. Runs only while a project is open and unsaved edits exist.
  // `auto` keeps it from claiming the green acknowledgement, which
  // belongs to a save somebody pressed for. It waits for a pause: writing
  // the project out in the middle of a drag made the drag stutter.
  useEffect(() => {
    if (!meta || !dirty) return;
    // One that could not be written is said by the store, which tries it
    // again: this timer is armed by a save coming back, and a failed one
    // leaves nothing to arm it. Any other rejection is still reported.
    return whenQuiet(
      () =>
        void useStore.getState().saveProject({ auto: true }).catch((err: unknown) => {
          if (!autosaveFailureSaid(err)) throw err;
        }),
      AUTOSAVE_TIMES,
      windowHands(),
    );
  }, [meta, dirty]);

  // The acknowledgement goes stale on a clock rather than on an
  // event, so something has to come back and repaint when it does. One timer
  // per save, cleared if another save lands first.
  const [, setAckTick] = useState(0);
  useEffect(() => {
    if (savedAck === null) return;
    const t = setTimeout(() => setAckTick((n) => n + 1), SAVE_ACK_MS + 50);
    return () => clearTimeout(t);
  }, [savedAck]);

  // eslint-disable-next-line react-hooks/purity -- the save indicator reads the clock; its own timer re-renders it
  const save = saveIndicator({ dirty, lastSavedAt, savedAck, now: Date.now() });

  // A bare <details> opens and then stays open: neither Escape nor a click
  // elsewhere closes it, so a menu sat over the canvas until its own summary
  // was clicked again. Every dropdown in the bar — Export, the "…" menu and
  // any other — closes on a pointer-down outside it and on Escape, so
  // opening one closes the rest.
  useEffect(() => {
    const openMenus = () => [...document.querySelectorAll<HTMLDetailsElement>('details.cv-dropdown[open]')];
    const away = (e: Event) => {
      for (const el of openMenus()) if (!el.contains(e.target as Node)) el.open = false;
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      const open = openMenus();
      if (open.length === 0) return;
      for (const el of open) el.open = false;
      // Focus goes back to the control that opened it, or it lands on <body>
      // and the next Tab restarts from the top of the page.
      open[0]?.querySelector('summary')?.focus();
    };
    document.addEventListener('pointerdown', away);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', away);
      document.removeEventListener('keydown', key);
    };
  }, []);

  if (!meta) return null;

  /** Runs an export and reports where it landed, or that it failed. */
  const paper = paperById(settings.paper);
  const sheet = sheetSize(paper, settings.orientation);
  // Named `pg` rather than `page` — this file already uses "page" to mean
  // the paper an export is sized to, a different thing from a Pages
  // ProjectPage, and the two must not be confused inside this one file.
  const pgNow = () => activePage(docNow());
  /** Said in the menu, because "A3 landscape" does not tell anyone whether
   *  their diagram will still be readable on it. */
  const pageNote = (() => {
    if (!menuDoc) return '';
    if (paper.width === 0) return 'The file is sized to the diagram.';
    const bounds = activePage(menuDoc).nodes.reduce(
      (acc, n) => ({
        w: Math.max(acc.w, n.position.x + (n.width ?? 176)),
        h: Math.max(acc.h, n.position.y + (n.height ?? 96)),
      }),
      { w: 1, h: 1 },
    );
    const tiles = sheetsFor({ width: bounds.w, height: bounds.h }, sheet);
    return tiles.total > 1
      ? `${describePage(paper, settings.orientation)} — shrunk to fit one sheet, ` +
        `or ${tiles.total} sheets at full size when printed.`
      : `${describePage(paper, settings.orientation)} — the diagram fits at full size.`;
  })();

  /** A page as it prints: hidden views and views set not to print
   *  left out. The active page is what is being looked at; Exports
   *  every page the same way. */
  const printedOf = (page: ProjectPage) => printedPage(page);
  /** The pages a drawing export covers. */
  const exportPages = () => (pageScope === 'all' ? docNow().pages : [pgNow()]);
  /** The document an export reads — every page, or the open one alone:
   *  its nodes, links and probes, with the project-wide rest. The tables
   *  and the package follow the same choice as the drawings. */
  // A stored document is brought up to date before it is scoped: one saved
  // before pages existed has no page list to narrow.
  const scopeOf = (d: ProjectDocument) => (pageScope === 'all' || d.pages.length <= 1 ? d : documentForPages(d, [pgNow().id]));
  const scopedDoc = () => scopeOf(docNow());
  /** A file name for one page of several, no two pages' the same. */
  const pageFile = (page: ProjectPage, ext: string) => {
    const pages = exportPages();
    // By id: the pages are read afresh, and a write while a long export runs
    // gives each a new object.
    return pageFileNames(meta.name, pages.map((p) => p.name), ext)[Math.max(0, pages.findIndex((p) => p.id === page.id))]!;
  };

  // What the project holds of other people's artwork. Every page: a
  // package carries them all.
  const artworkNow = () => artworkSummary(allNodes(docNow()));
  const artwork = menuDoc ? artworkSummary(allNodes(menuDoc)) : null;
  const exportNodesOf = (page: ProjectPage) => (vendorSafe ? vendorSafeNodes(printedOf(page).nodes) : printedOf(page).nodes);

  const runExport = async (
    filename: string,
    build: () => string | Uint8Array | null,
    mime: string,
    carriesArtwork = false,
  ) => {
    try {
      const content = build();
      if (content === null) return;
      const path = await saveExport(filename, content, mime, settings.exportFolder);
      const warn = path && carriesArtwork && !vendorSafe && artworkNow().devices > 0;
      useStore.getState().setStatusMessage(path ? t(warn ? 'export.savedWithArtwork' : 'export.saved', { path }) : null);
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    }
  };

  /** The diagram is drawn from the document, not from what is on screen, so a
   *  device scrolled out of view is still in the file. */
  const svgFor = (page: ProjectPage, options: { interactive?: boolean } = {}) => {
    const printed = printedOf(page);
    return renderDiagramSvg({
      meta,
      // What is on screen, not what is in the file: a view hidden to prepare a
      // document must not reappear in the document.
      nodes: exportNodesOf(page),
      edges: printed.edges,
      nodeStatus: (id) => nodeStatus(id),
      linkStatus: (id) => linkStatus(id),
      includeTitleBlock: true,
      // A legend hidden on the page stays out of its file.
      legend: page.canvas.legendHidden !== true,
      nodeStyle: page.canvas.nodeStyle ?? 'glyph',
      lineJumps: page.canvas.lineJumps ?? true,
      portLabels: useStore.getState().doc.portLabels,
      glyphVariant: page.canvas.glyphVariant ?? 'outline',
      foldParallel: page.canvas.foldParallel === true,
      openFolds: useFoldView.getState().open,
      ink: page.canvas.inkHidden ? [] : page.canvas.ink,
      print: printFriendly,
      // What you are looking at is what comes out. Exporting dark from a
      // white screen put a black rectangle in the middle of a white page.
      ground: settings.ground,
      theme: settings.canvasTheme,
      pageInfo: pageInfoOf(page.id),
      // A page on screen has no paper, and its devices can be clicked.
      page: sheet.w > 0 && !options.interactive ? { width: sheet.w, height: sheet.h } : undefined,
      tagNodes: options.interactive,
      diagnosis: diagnosisShown,
      // The on-screen sheet, computed from the same function the canvas
      // draws it with, and from the same visible nodes — hidden views do
      // not hold the exported sheet open either.
      sheetRect:
        (page.canvas.sheet ?? true)
          ? effectivePage(page.canvas.sheetRect, printed.nodes)
          : undefined,
    });
  };

  /** One file per page when every page is asked for — each through
   *  the save dialog unless an export folder is set. */
  const exportSvg = async () => {
    for (const page of exportPages()) {
      await runExport(pageFile(page, 'svg'), () => svgFor(page), 'image/svg+xml', true);
    }
  };

  // How many sheets the diagram spans at full size on the chosen paper.
  const contentBounds = () => {
    const pg = pgNow();
    const shown = printedOf(pg);
    if (pg.canvas.sheet ?? true) {
      const p = effectivePage(pg.canvas.sheetRect, shown.nodes);
      return { x: p.x, y: p.y, width: p.w, height: p.h };
    }
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const n of shown.nodes) {
      minX = Math.min(minX, n.position.x); minY = Math.min(minY, n.position.y);
      maxX = Math.max(maxX, n.position.x + (n.width ?? 176));
      maxY = Math.max(maxY, n.position.y + (n.height ?? 96));
    }
    if (!shown.nodes.length) return { x: 0, y: 0, width: 800, height: 600 };
    return { x: minX, y: minY, width: maxX - minX, height: maxY - minY };
  };
  const sheetTiles = () => tileRects(contentBounds(), sheet, 36);
  // Said on the menu's own button, so counted while the menu is open.
  const sheetsShown = menuDoc ? sheetTiles().length : 0;

  /** One SVG per sheet, each a full-size slice of the diagram. Needs
   *  an export folder so the files land somewhere without one dialog per
   *  sheet; when none is set, the single-sheet SVG is written instead. */
  const exportSheets = async () => {
    const tiles = sheetTiles();
    if (tiles.length <= 1 || !settings.exportFolder) {
      exportSvg();
      if (tiles.length > 1) {
        useStore.getState().setStatusMessage('Set an export folder to write one file per sheet.');
      }
      return;
    }
    setBusy('sheets');
    try {
      // The page as it is when the sheets are asked for, for every one of them.
      const pg = pgNow();
      const shown = printedOf(pg);
      const exportNodes = vendorSafe ? vendorSafeNodes(shown.nodes) : shown.nodes;
      let last: string | null = null;
      for (const t of tiles) {
        const svg = renderDiagramSvg({
          meta,
          nodes: exportNodes,
          edges: shown.edges,
          nodeStatus: (id) => nodeStatus(id),
          linkStatus: (id) => linkStatus(id),
          includeTitleBlock: true,
          legend: pg.canvas.legendHidden !== true,
          nodeStyle: pg.canvas.nodeStyle ?? 'glyph',
          lineJumps: pg.canvas.lineJumps ?? true,
          portLabels: useStore.getState().doc.portLabels,
          glyphVariant: pg.canvas.glyphVariant ?? 'outline',
          foldParallel: pg.canvas.foldParallel === true,
          openFolds: useFoldView.getState().open,
          ink: pg.canvas.inkHidden ? [] : pg.canvas.ink,
          print: printFriendly,
          ground: settings.ground,
          theme: settings.canvasTheme,
          pageInfo: pageInfoOf(pg.id),
          page: { width: sheet.w, height: sheet.h },
          tile: { x: t.x, y: t.y, w: t.w, h: t.h },
          diagnosis: diagnosisShown,
        });
        last = await saveExport(
          `${slug(meta.name)}-sheet-r${t.row + 1}c${t.col + 1}.svg`,
          svg,
          'image/svg+xml',
          settings.exportFolder,
        );
      }
      useStore.getState().setStatusMessage(last ? `Saved ${tiles.length} sheets to ${settings.exportFolder}` : null);
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  /** The same drawing the screen and the SVG export use, as a
   *  vector PDF — the format a change record or an approval wants. */
  const exportPdf = async () => {
    setBusy('pdf');
    try {
      // Every page asked for goes into one PDF, a page each.
      const pages = exportPages();
      const bytes = pages.length > 1 ? await ipc.diagramPdfPages(pages.map((p) => svgFor(p))) : await ipc.diagramPdf(svgFor(pgNow()));
      await runExport(`${slug(meta.name)}-diagram.pdf`, () => bytes, 'application/pdf', true);
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  /** The drawing as Visio shapes and connectors — what a colleague
   *  who does not have Corelens can actually open and edit. */
  const exportVisio = async () => {
    setBusy('vsdx');
    try {
      // Every page asked for, as it prints, each link where it is drawn.
      const drawing = visioExport(
        meta.name,
        exportPages(),
        { vendorSafe },
      );
      const bytes = await ipc.diagramVsdx(drawing);
      await runExport(
        `${slug(meta.name)}-diagram.vsdx`,
        () => bytes,
        'application/vnd.ms-visio.drawing',
        true,
      );
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  const exportPng = async () => {
    setBusy('png');
    try {
      for (const page of exportPages()) {
        // svgToPng returns a data: URL; the payload after the comma is the PNG.
        const dataUrl = await svgToPng(svgFor(page), settings.canvasTheme === 'blueprint-classic' ? 3 : 2);
        const bytes = Uint8Array.from(atob(dataUrl.slice(dataUrl.indexOf(',') + 1)), (c) =>
          c.charCodeAt(0),
        );
        await runExport(pageFile(page, 'png'), () => bytes, 'image/png', true);
      }
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  /** A PDF report from a template. Changes compare the last
   *  two validation sessions and the last two crawls, where there are two. */
  const makeReport = async (template: ReportTemplate, sections: ReportSection[], runId: string | null, modelSummary: { summary: AsBuiltSummary; reviewed: boolean } | null = null, pair: { before: string; after: string } | null = null) => {
    setBusy('report');
    try {
      // The as-built's sections are read from the chosen run, and its
      // diagram is the run's topology as the review would draw it.
      const asBuilt: AsBuilt | undefined = runId ? await ipc.asbuiltData(runId) : undefined;
      let diagrams: { name: string; svg: string; stamp?: string }[] = sections.includes('diagrams') ? exportPages().map((page) => ({ name: page.name, svg: svgFor(page) })) : [];
      if (asBuilt && template.id === 'asbuilt' && sections.includes('diagrams')) {
        const built = await ipc.collectionTopology(asBuilt.run.id, { collapseBundles: true, collapseStacks: true, placeholders: true, minConfidence: 0 });
        const { nodes, edges } = runDiagram(built, meta.id);
        const svg = renderDiagramSvg({ meta, nodes, edges, nodeStatus: () => 'unknown', linkStatus: () => 'unknown', includeTitleBlock: true, ground: 'light', print: printFriendly });
        diagrams = [{ name: t('asbuilt.diagramName', { run: asBuilt.run.id }), svg, stamp: asBuiltView(asBuilt).stamp }];
      }
      const diffs: { title: string; rows: DiffRow[]; note?: string; notCompared?: boolean }[] = [];
      // eslint-disable-next-line react-hooks/purity -- runs from an event handler, not during render
      const made = Date.now();
      if (sections.includes('diffs')) {
        const sessions = (await ipc.listSessions(meta.id)).slice().sort((a, b) => b.startedAt - a.startedAt);
        if (sessions.length >= 2) {
          const [after, before] = [await ipc.sessionSummary(sessions[0]!.id), await ipc.sessionSummary(sessions[1]!.id)];
          const probeName = (id: string) => {
            const doc = docNow();
            const p = doc.probes.find((x) => x.id === id);
            const owner = p ? (allNodes(doc).find((n) => n.id === p.objectId)?.data as DeviceNodeData | undefined)?.label : undefined;
            return p ? `${owner ?? 'Link'} — ${p.name}` : id;
          };
          diffs.push({ title: 'Validation sessions', rows: diffSessions(before, after, probeName) });
        }
        // The two newest crawls that ran to their end: one still running or
        // cut off holds part of the network, and every device it had not
        // reached would be reported gone.
        const crawls = await ipc.listCrawlRuns(meta.id);
        const { pair, whole, partial, later } = wholeCrawls(crawls);
        const day = (ms: number) => new Date(ms).toISOString().slice(0, 16).replace('T', ' ');
        if (pair) {
          const [after, before] = [await ipc.crawlRunResult(pair[0].id), await ipc.crawlRunResult(pair[1].id)];
          diffs.push({
            title: 'Crawls',
            rows: diffCrawls(before.devices, after.devices),
            note: t('report.crawlsCompared', { before: day(pair[1].takenAt), beforeDevices: t('plural.device', { count: pair[1].devices }), after: day(pair[0].takenAt), afterDevices: t('plural.device', { count: pair[0].devices }) })
              + (later ? ` ${t('report.crawlsLaterLeftOut', { count: later })}` : ''),
          });
        } else if (crawls.length >= 2 || partial > 0) {
          diffs.push({ title: 'Crawls', rows: [], notCompared: true, note: t('report.crawlsNotCompared', { whole, partial }) });
        }
      }
      // Each device against its group's golden configurations, judged now:
      // a backup or a collection since the Backups tab last judged counts.
      const baselines = sections.includes('baselines') && isDesktop ? await judgeBaselinesNow() : undefined;
      // Two backup runs compared, and the Backups tab's checks on the after
      // one, both masked: a report is made to be passed on.
      let beforeAfter: BeforeAfterModel | undefined;
      let backupChecks: BackupChecksView | undefined;
      if (pair && isDesktop && sections.includes('backupCompare')) {
        const compared = await ipc.compareBackupRuns(pair.before, pair.after, true);
        beforeAfter = beforeAfterModel(compared, pair, {
          subtitle: [meta.customer, meta.name, meta.site].filter(Boolean).join(' · '),
          made: new Date(made).toISOString().slice(0, 19).replace('T', ' ') + ' UTC',
        });
      }
      if (pair && isDesktop && sections.includes('backupChecks')) {
        const checks = parseChecks((await ipc.getSettings()).backupChecks).filter(isComplete);
        const roles = rolesByNameAndAddress(docNow().pages.flatMap((p) => p.nodes.map((n) => n.data as Parameters<typeof rolesByNameAndAddress>[0][number])));
        const results = checks.length ? await ipc.runBackupChecks(pair.after, checks, roles, true) : [];
        backupChecks = backupChecksView(pair.after, checks, results);
      }
      // What was recorded of the checks, for the results: all of it, not the
      // window of the session in progress, which is empty once checks stop.
      let history: { events: EventRow[]; sessions: ReturnType<typeof monitoredSpans>; now: number } | undefined;
      if (isDesktop && (sections.includes('results') || sections.includes('summary'))) {
        const [all, kept] = await Promise.all([ipc.listEvents(meta.id, 200_000).catch(() => eventsNow()), ipc.listSessions(meta.id).catch(() => [])]);
        const live = useStore.getState().session;
        history = { events: all, sessions: monitoredSpans(kept, all, live.state === 'running' ? live.id : null, made), now: made };
      }
      const svgs = reportPages(
        reportInput({
          meta, doc: docNow(), template, sections, generatedAt: new Date(made),
          runtime: useStore.getState().runtime, samples: useStore.getState().recentSamples, events: eventsNow(), history,
          nodeStatus: (id) => nodeStatus(id),
          typeLabel: (t) => DEVICE_LABEL[t as keyof typeof DEVICE_LABEL] ?? t,
          diagrams,
          diffs,
          baselines,
          beforeAfter,
          backupChecks,
          asBuilt,
          modelSummary: modelSummary ?? undefined,
        }),
      );
      const bytes = await ipc.diagramPdfPages(svgs);
      await runExport(`${slug(meta.name)}-${template.id}-report.pdf`, () => bytes, 'application/pdf', sections.includes('diagrams'));
      useStore.getState().noteGuide('report');
      setReporting(false);
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(null);
    }
  };

  /** The as-built workbook: the drawing's tables, and the newest collection
   *  run's, each of its rows with the facts it rests on. Where the run's
   *  cannot be read, the drawing's are still written, and the status line
   *  says why the run's are not there. */
  const exportWorkbook = async () => {
    let run: AsBuilt | undefined;
    let leftOut: string | null = null;
    if (isDesktop) {
      const newest = (await collectedRuns(meta.id))[0];
      try {
        run = newest ? await ipc.asbuiltData(newest.id) : undefined;
      } catch (err) {
        leftOut = t('asbuilt.workbookRunLeftOut', { run: newest!.id, error: err instanceof Error ? err.message : String(err) });
      }
    }
    await runExport(`${slug(meta.name)}-as-built.xlsx`, () => asBuiltWorkbook(scopedDoc(), new Date(), run ? asBuiltView(run) : undefined), 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet');
    if (leftOut) {
      const saved = useStore.getState().statusMessage;
      useStore.getState().setStatusMessage(saved ? `${saved}. ${leftOut}` : leftOut);
    }
  };

  /** The pages asked for as one HTML file that works offline. */
  const exportHtml = () => {
    const facts = (d: DeviceNodeData): [string, string][] => [
      ['Vendor', d.vendor ?? ''], ['Model', d.model ?? ''], ['Serial', d.serial ?? ''], ['Asset tag', d.assetTag ?? ''],
      ['Role', d.role ?? ''], ['Site', d.site ?? ''], ['Rack', [d.rack, d.rackU !== undefined ? `U${d.rackU}` : ''].filter(Boolean).join(' ')],
      ['Hostname', d.hostname ?? ''], ['MAC', d.mac ?? ''], ['Software', d.osVersion ?? ''], ['Tags', (d.tags ?? []).join(', ')], ['Notes', d.notes ?? ''],
    ];
    void runExport(
      `${slug(meta.name)}-diagram.html`,
      () =>
        interactiveHtml(
          meta.name,
          [meta.customer, meta.site, meta.ticket].filter(Boolean).join(' · '),
          exportPages().map((page) => ({
            name: page.name,
            svg: svgFor(page, { interactive: true }),
            devices: exportNodesOf(page)
              .filter((n) => n.type === 'device')
              .map((n) => {
                const d = n.data as DeviceNodeData;
                return {
                  id: n.id,
                  label: d.label,
                  type: DEVICE_LABEL[d.deviceType] ?? d.deviceType,
                  status: STATUS_LABEL[nodeStatus(n.id)],
                  addresses: (d.addresses ?? []).map((a) => a.address).filter(Boolean),
                  facts: facts(d),
                };
              }),
          })),
        ),
      'text/html',
      true,
    );
  };

  /** The pages asked for as one draw.io file. */
  const exportDrawio = () => {
    void runExport(
      `${slug(meta.name)}-diagram.drawio`,
      () => drawioFile(exportPages().map((page) => ({ name: page.name, nodes: exportNodesOf(page), edges: printedOf(page).edges }))),
      'application/vnd.jgraph.mxfile',
      true,
    );
  };

  const exportCsv = () => {
    void runExport(`${slug(meta.name)}-events.csv`, () => eventsToCsv(eventsNow()), 'text/csv');
  };

  /** What every check did, organised for a customer: the whole recorded
   *  history, not only what the dock has loaded. */
  const exportAvailability = async () => {
    const history = isDesktop ? await ipc.listEvents(meta.id, 200_000).catch(() => eventsNow()) : eventsNow();
    // When checks were running. A check's last state says nothing of the
    // night after they were stopped, and is not counted through it.
    const kept = isDesktop ? await ipc.listSessions(meta.id).catch(() => []) : [];
    const live = useStore.getState().session;
    const made = Date.now();
    const model = availabilityModel(history, made, monitoredSpans(kept, history, live.state === 'running' ? live.id : null, made));
    if (model.checks.length === 0) {
      useStore.getState().setStatusMessage(t('export.availabilityNone'));
      return;
    }
    const format = settings.timeFormat;
    const local = isLocalFormat(format);
    // The report reads as a document: twelve- or 24-hour as the operator
    // chose, in their zone, but never the military date-time group.
    const shown = format === 'dtg-local' ? 'local-24' : format === 'dtg-zulu' ? 'local-24' : format;
    const when = (ms: number) => (local ? formatTime(ms, shown) : new Date(ms).toISOString().replace('T', ' ').slice(0, 19));
    void runExport(`${slug(meta.name)}-availability.html`, () =>
      availabilityHtml(model, {
        title: t('export.availabilityTitle'),
        subtitle: [meta.customer, meta.name, meta.site].filter(Boolean).join(' · '),
        zone: local ? zoneLabel() : 'Zulu (UTC)',
        when,
        clock: (ms) => when(ms).slice(11),
      }), 'text/html');
  };

  /** The diagram as the two files the importer reads back. Every page:
   *  this is an inventory, not a drawing, and a device missing
   *  from it because the wrong tab was open would be a real surprise. */
  /** Every cable between devices, on the pages chosen. */
  const exportCableSchedule = () => {
    const rows = cableSchedule(scopedDoc());
    if (rows.length === 0) {
      useStore.getState().setStatusMessage('There are no links between devices to list.');
      return;
    }
    void runExport(`${slug(meta.name)}-cable-schedule.csv`, () => cableScheduleCsv(rows), 'text/csv');
  };

  const exportTopologyCsv = () => {
    const scoped = scopedDoc();
    const devices = allNodes(scoped).filter((n) => n.type === 'device');
    const nameOf = new Map(
      devices.map((n) => [n.id, String((n.data as DeviceNodeData).label ?? '')]),
    );
    const probeFor = (nodeId: string) =>
      scoped.probes.find((p) => p.objectKind === 'node' && p.objectId === nodeId);

    const rows = devices.map((n) => {
      const d = n.data as DeviceNodeData;
      const probe = probeFor(n.id);
      return {
        label: d.label,
        type: d.deviceType,
        address:
          d.addresses?.find((a: NodeAddress) => a.isPrimary)?.address ??
          d.addresses?.[0]?.address ??
          '',
        probeType: probe?.kind ?? 'manual',
        port: probe?.kind === 'tcp' ? (probe.tcpPort ?? undefined) : undefined,
        notes: d.notes ?? '',
        tags: d.tags ?? [],
        vendor: d.vendor,
        model: d.model,
        serial: d.serial,
        assetTag: d.assetTag,
        // Everything discovery learned, not only what the importer
        // needs to rebuild a diagram. This file is read for profiling.
        hostname: d.hostname,
        mac: d.mac,
        vlan: d.vlan,
        osVersion: d.osVersion,
        switchPort: d.switchPort,
        openPorts: d.openPorts,
        discoveredVia: d.discoveredVia,
        site: d.site,
        rack: d.rack,
        role: d.role,
        // A stack profiles like anything else.
        stackKind: d.stackKind,
        stackMembers: d.stackMembers,
      };
    });
    void runExport(`${slug(meta.name)}-devices.csv`, () => nodesToCsv(rows), 'text/csv');

    // Links reference devices by name, because that is what the importer
    // matches on and what a person reading the file can follow.
    const links = allEdges(scoped)
      .filter((e) => nameOf.has(e.source) && nameOf.has(e.target))
      .map((e) => {
        const d = (e.data ?? {}) as LinkData;
        return {
          source: nameOf.get(e.source) ?? '',
          target: nameOf.get(e.target) ?? '',
          sourcePort: d.sourcePortLabel ?? '',
          targetPort: d.targetPortLabel ?? '',
          label: d.label ?? '',
          healthRule: d.healthRule?.type ?? 'both-endpoints',
        };
      });
    void runExport(`${slug(meta.name)}-links.csv`, () => linksToCsv(links), 'text/csv');
  };

  /**
   * Print on paper, which is white.
   *
   * The colours on the canvas are chosen against the ground they are drawn on
   * and half of them are set from script, so a diagram printed straight from
   * the dark ground comes out as pale grey lines on a white page. Switching
   * the ground first is the only way the printed sheet is the one that was
   * designed; it is put back afterwards, so nothing about the session changes.
   */
  const printOnPaper = async () => {
    if (useStore.getState().refuseViewOnly()) return;
    // The page choice has to reach the print job, and only `@page` can carry
    // it — a stylesheet cannot be told a paper size any other way.
    const style = document.createElement('style');
    // A page drawn as a paper size prints on that paper; at 1:1 the
    // canvas is given the sheet's size on paper and the viewport is set by
    // the canvas (PRINT_ACTUAL_ZOOM) while `printing` is on.
    const pg = pgNow();
    const drawn = pg.canvas.pageSize;
    const sheetName = drawn ? `${PAGE_SIZES.find((x) => x.id === drawn.id)?.name ?? 'A4'} ${drawn.orientation}` : paper.width === 0 ? '' : `${paper.name} ${settings.orientation}`;
    const actual = settings.printScale === 'actual';
    const sheet = effectivePage(pg.canvas.sheetRect, pg.nodes);
    style.textContent =
      `@page { ${sheetName ? `size: ${sheetName}; ` : ''}margin: ${actual ? 0 : 10}mm; }` +
      (actual
        ? ` @media print { .cv-canvas { width: ${Math.round(sheet.w * PRINT_ACTUAL_ZOOM)}px !important; height: ${Math.round(sheet.h * PRINT_ACTUAL_ZOOM)}px !important; overflow: hidden !important; } }`
        : '');
    document.head.appendChild(style);

    const was = settings.ground;
    if (was !== 'light') useStore.getState().setSettings({ ground: 'light' });
    // Views set not to print come off the canvas for the print job.
    useStore.getState().setPrinting(true);
    // Two frames: one for React to render the new ground, one for the
    // browser to paint it. Printing before the paint captures the old one.
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    // On paper a device's drawing is its vector, not the picture of it the
    // screen is drawn with: the drawings are waited for.
    await artSettled();
    // A large page keeps off the screen what is out of sight, and has just
    // drawn all of it for paper: the links that were not there find their
    // hops and push their port chips apart a moment after they are drawn.
    await linksSettled();
    try {
      // In WebView2 this returns when the print dialog has closed. On a Mac
      // the page has no print of its own and this is the application's,
      // which answers later with a promise: not waited for, the page was
      // put back as it was before anything had been printed.
      const asked = window.print() as unknown;
      if (asked instanceof Promise) {
        await asked;
        // The application has only been asked: the page is read for the
        // paper a moment after. Not measured on a Mac.
        await new Promise((r) => setTimeout(r, 500));
      }
    } finally {
      useStore.getState().setPrinting(false);
      if (was !== 'light') useStore.getState().setSettings({ ground: was });
      style.remove();
    }
  };

  const exportReport = () => {
    const session = useStore.getState().session;
    const md = buildMarkdownReport({
      meta,
      events: eventsNow(),
      counts: healthCounts(useStore.getState()),
      // Every page: a validation report is a record, not a drawing.
      nodeCount: allNodes(scopedDoc()).filter((n) => n.type === 'device').length,
      linkCount: allEdges(scopedDoc()).length,
      sessionStart: session.startedAt,
      // eslint-disable-next-line react-hooks/purity -- runs from an event handler, not during render
      sessionEnd: session.state === 'stopped' ? Date.now() : null,
      cables: cableSchedule(docNow()),
      // The pages asked for, drawn into the report.
      diagrams: exportPages().map((page) => ({ name: page.name, svg: svgFor(page) })),
    });
    void runExport(`${slug(meta.name)}-report.md`, () => md, 'text/markdown');
  };

  /** The project as a folder of JSON and YAML, for version control. */
  const exportFolder = async () => {
    if (useStore.getState().refuseViewOnly()) return;
    try {
      // The chosen export folder, or the folder dialog Rust shows.
      const folder = settings.exportFolder || null;
      // What is on screen, not what was last saved.
      if (dirty) await useStore.getState().saveProject();
      const loaded = await ipc.loadProject(meta.id);
      if (!loaded) return;
      const pkg = { ...loaded, document: scopeOf(migrateDocument(loaded.document).doc) };
      const project = vendorSafe ? { ...pkg, document: vendorSafeDocument(pkg.document) } : pkg;
      // The workspace it is in travels by name with its two switches, so
      // wherever it is brought in it is offered that workspace again and
      // never lands less private than it was.
      const stamp = await ipc.projectWorkspaceStamp(meta.id);
      const { json, yaml } = projectFolderFiles({ ...project, ...(stamp ? { workspace: stamp } : {}) } as unknown as Record<string, unknown>);
      // The folder is a token a dialog (or the chosen export folder) gave.
      const target = await ipc.pickExportFolder(folder);
      if (!target) return;
      const dir = await ipc.saveProjectFolder(target.token, slug(meta.name) || 'project', json, yaml);
      useStore.getState().setStatusMessage(`Saved ${dir} — project.corelens opens in Corelens; project.yaml is the readable copy`);
    } catch (err) {
      useStore.getState().setStatusMessage(err instanceof Error ? err.message : String(err));
    }
  };

  const exportPackage = async (withCredentials = false) => {
    if (useStore.getState().refuseViewOnly()) return;
    // What is on screen, not what was last saved: a package is what is
    // handed on, and an edit of a moment ago, still waiting for its
    // autosave, used to be missing from it. Where the save is refused
    // (another window saved this project), the package is still of what
    // is on this screen, taken as it stands.
    if (useStore.getState().dirty) await useStore.getState().saveProject();
    const now = useStore.getState();
    const loaded = now.dirty && now.meta?.id === meta.id ? { meta: now.meta, documentVersion: 1, document: now.doc } : await ipc.loadProject(meta.id);
    if (!loaded) return;
    // "This page" makes a one-page project of it, which imports as one.
    const pkg = { ...loaded, document: scopeOf(migrateDocument(loaded.document).doc) };
    // Credentials are app-wide rather than part of a project, so they are
    // never in an export unless asked for. A project package is the thing
    // people send to each other, and quietly including every saved password
    // in it is how they escape — and when they are asked for, only the ones
    // this project refers to go: a package once carried the whole vault,
    // other projects' logins included.
    // A vendor-safe package holds no imported artwork on any page.
    const project = vendorSafe ? { ...pkg, document: vendorSafeDocument(pkg.document) } : pkg;
    const wanted = [...credentialsUsedBy(project.document as ProjectDocument)];
    // The workspace's name and its two switches, and nothing else of it.
    const stamp = await ipc.projectWorkspaceStamp(meta.id);
    const stamped = stamp ? { ...project, workspace: stamp } : project;
    const payload = withCredentials
      ? { ...stamped, vault: await ipc.exportVault(wanted) }
      : stamped;
    if (withCredentials) {
      useStore.getState().setStatusMessage(
        wanted.length
          ? `The package carries ${wanted.length} saved ${wanted.length === 1 ? 'credential' : 'credentials'} — the ones this project refers to, and no other project's.`
          : 'This project refers to no saved credential, so the package carries none.',
      );
    }
    await runExport(
      withCredentials ? `${slug(meta.name)}-with-credentials.corelens` : `${slug(meta.name)}.corelens`,
      () => JSON.stringify(payload, null, 2),
      'application/json',
      true,
    );
  };

  return (
    <div className="cv-topbar-wrap">
      {recovery && (
        <div className="cv-recovery" role="alert">
          <span>
            Unsaved work from {new Date(recovery.savedAt).toLocaleTimeString()} was found —
            this session ended before it could be saved.
          </span>
          <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().restoreRecovery()}>
            Restore it
          </button>
          <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().discardRecovery()}>
            Keep what was saved
          </button>
        </div>
      )}
    <header className="cv-topbar">
      <div className="cv-topbar-left">
        {/* The mark, drawn rather than imported, beside the name. */}
        <span className="cv-brand" title="Corelens Desktop AI — © 2026 Ritaj LLC">
          <svg className="cv-brand-mark" viewBox="0 0 512 512" aria-hidden focusable="false">
            <g stroke="currentColor" strokeWidth="26" strokeLinecap="round" fill="none">
              <path d="M256 196V150M256 316v46M196 256h-46M316 256h46" />
            </g>
            <path d="M256 168 332 212v88l-76 44-76-44v-88z" fill="none" stroke="currentColor"
              strokeWidth="26" strokeLinejoin="round" />
            <path d="M256 214 296 237v46l-40 23-40-23v-46z" fill="currentColor" />
            <g fill="currentColor" opacity="0.75">
              <rect x="206" y="66" width="100" height="84" rx="18" />
              <rect x="362" y="206" width="100" height="84" rx="18" />
              <rect x="206" y="362" width="100" height="84" rx="18" />
              <rect x="50" y="206" width="100" height="84" rx="18" />
            </g>
          </svg>
          <span className="cv-sr">Corelens Desktop AI</span>
        </span>
        <span className="cv-project-name" title={meta.description}>
          {meta.name}
        </span>
        {(meta.customer || meta.site) && (
          <span className="cv-project-sub" title={[meta.customer, meta.site].filter(Boolean).join(' · ')}>
            {[meta.customer, meta.site].filter(Boolean).join(' · ')}
          </span>
        )}
        {meta.ticket && <span className="cv-ticket">{meta.ticket}</span>}
        {/* What is running, beside the save state, one line each —
            Only while a screen hides the dock and its strip. */}
        {dockCovered && <JobsBar compact />}
        {/* Claude using Corelens through MCP: the tool and the device, while it runs. */}
        <AiActivity />
        {/* What the project's workspace allows: local only, or assistants in or out. */}
        <WorkspaceSign />
        {/* A live session, while it is on: the time left and Stop. */}
        <LiveSessionSign />
        <span
          className={`cv-save-state is-${save.tone}`}
          data-tone={save.tone}
          /* Spoken aloud when it changes, so the confirmation is not only a
             colour: a colour alone is no confirmation to a screen reader, nor
             to anybody who cannot tell this green from this grey. */
          role="status"
          aria-live="polite"
        >
          {save.tone === 'acknowledged' && <span className="cv-save-tick" aria-hidden="true"><ChromeIcon name="check" size={12} /></span>}
          {/* In an element of its own: the state is a row of a tick and
              this, and only a block of text can end in an ellipsis. */}
          <span className="cv-save-text">{save.at === null ? save.label : `${save.label} ${new Date(save.at).toLocaleTimeString()}`}</span>
        </span>
        {/* The document's own verbs, beside its save state. */}
        <span className="cv-doc-verbs" role="group" aria-label={t('topbar.document')}>
          <IconButton icon="save" label={t('topbar.save')} shortcut="Ctrl+S" region="save" onClick={() => void useStore.getState().saveProject()} />
          <IconButton icon="undo" label={t('topbar.undo')} shortcut="Ctrl+Z" region="undo" onClick={() => useStore.getState().undo()} />
          <IconButton icon="redo" label={t('topbar.redo')} shortcut="Ctrl+Y" region="redo" onClick={() => useStore.getState().redo()} />
        </span>
      </div>

      {/* One row. The centre is the health strip — the four numbers you
          look at all day, dim when zero — and the one filled primary, which
          becomes the running pill while checks run. What acts on the canvas
          is on the canvas (CanvasToolbar); the machine preferences are in
          Settings. */}
      <div className="cv-topbar-centre">
<HealthStrip />
        <RunControl />
      </div>

      <div className="cv-topbar-actions">
        {/* The trial's days, an expiry close by, or read-only. */}
        <LicenceNotice compact />
        {/* Said once a check has found a newer release — by the button, or
            at start under the setting. Never shown otherwise. */}
        {updateWaiting && (
          <button type="button" className="cv-btn cv-btn-start cv-btn-update" data-action="update-available"
            title={t('topbar.updateAvailableTitle')}
            onClick={() => void useStore.getState().openUpdateFromProject()}>
            {t('topbar.updateAvailable', { version: updateWaiting })}
          </button>
        )}
        <IconButton icon="search" className="cv-btn-search" label={t('topbar.search')} shortcut="Ctrl+K" region="search"
          onClick={() => useStore.getState().requestCommandPalette(true)} />

        <button type="button" className="cv-btn" data-action="diagnose-open" title={t('diagnose.open')} onClick={() => useStore.getState().requestDiagnose({ scope: 'project' }, false)}>
          <ChromeIcon name="pulse" /> <span className="cv-diagnose-label">{t('diagnose.button')}</span>
        </button>
        <button type="button" className="cv-btn" data-region="import" onClick={() => useStore.getState().setImportOpen('choose')}>
          {t('import.open')}
        </button>
        <details className="cv-dropdown" ref={exportMenu} onToggle={(e) => setExportOpen(e.currentTarget.open)}>
          <summary className="cv-btn">Export</summary>
          <div
            className="cv-dropdown-menu"
            onClick={() => {
              if (exportMenu.current) exportMenu.current.open = false;
            }}
          >
            {/* The operator is responsible for imported artwork
                leaving the organisation, so the menu says it is there. */}
            {artwork && artwork.devices > 0 && (
              <div className="cv-dropdown-field cv-export-artwork" onClick={(e) => e.stopPropagation()}>
                <p className="cv-help" role="note">
                  <ChromeIcon name="alert" size={12} /> {t('plural.deviceUses', { count: artwork.devices })} imported stencils —
                  exports may include third-party artwork.
                  {artwork.licences.length > 0 && <> Licences: {artwork.licences.join('; ')}.</>}
                  {artwork.undescribed > 0 && <> {artwork.undescribed} with no licence statement.</>}
                </p>
                <label className="cv-check">
                  <input
                    type="checkbox"
                    checked={vendorSafe}
                    onChange={(e) => setVendorSafe(e.target.checked)}
                  />
                  Vendor-safe export — built-in shapes instead
                </label>
                {vendorSafe && (
                  <span className="cv-help">Applies to the diagram files and the project package. Printing shows the canvas as it is.</span>
                )}
              </div>
            )}
            <label className="cv-check cv-dropdown-field" onClick={(e) => e.stopPropagation()}>
              <input
                type="checkbox"
                checked={printFriendly}
                onChange={(e) => setPrintFriendly(e.target.checked)}
              />
              Print-friendly — greys on white, less ink
            </label>
            {pageCount > 1 && (
              <label className="cv-dropdown-field" onClick={(e) => e.stopPropagation()}>
                Pages
                <select className="cv-input" aria-label="Pages to export" value={pageScope} onChange={(e) => setPageScope(e.target.value as 'page' | 'all')}>
                  <option value="page">This page</option>
                  <option value="all">All {pageCount} pages</option>
                </select>
              </label>
            )}
            <div className="cv-dropdown-group" data-group="diagram" data-open={sectionOpen('diagram')}>
              <button type="button" className="cv-dropdown-section" aria-expanded={sectionOpen('diagram')} onClick={toggleSection('diagram')}>
                {t('export.group.diagram')}
              </button>
              {sectionOpen('diagram') && (
                <>
                <button type="button" onClick={exportPng} disabled={busy === 'png'}>
                  {t('export.png')}
                </button>
                <button type="button" onClick={() => void exportSvg()}>
                  {t('export.svg')}
                </button>
                <button type="button" onClick={() => void exportPdf()} disabled={busy === 'pdf'}>
                  {t('export.pdf')}
                </button>
                <button type="button" onClick={() => void exportVisio()} disabled={busy === 'vsdx'}>
                  {t('export.visio')}
                </button>
                <button type="button" onClick={exportDrawio}>
                  {t('export.drawio')}
                </button>
                <button type="button" onClick={exportHtml} title={t('export.htmlHint')}>
                  {t('export.html')}
                </button>
                <button type="button" onClick={() => void exportSheets()} disabled={busy === 'sheets'}>
                  {sheetsShown > 1 ? t('export.sheetsCount', { count: sheetsShown }) : t('export.sheets')}
                </button>
                <div className="cv-dropdown-field" onClick={(e) => e.stopPropagation()}>
                  <label>
                    Page
                    <select
                      className="cv-input"
                      value={settings.paper}
                      onChange={(e) => useStore.getState().setSettings({ paper: e.target.value })}
                    >
                      {PAPERS.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  {paper.width > 0 && (
                    <label>
                      Way round
                      <select
                        className="cv-input"
                        value={settings.orientation}
                        onChange={(e) =>
                          useStore.getState().setSettings({
                            orientation: e.target.value as 'portrait' | 'landscape',
                          })
                        }
                      >
                        <option value="landscape">Landscape</option>
                        <option value="portrait">Portrait</option>
                      </select>
                    </label>
                  )}
                  {/* Scaled to the paper, or 1:1. */}
                  <label>
                    Print scale
                    <select
                      className="cv-input"
                      aria-label="Print scale"
                      value={settings.printScale}
                      onChange={(e) => useStore.getState().setSettings({ printScale: e.target.value === 'actual' ? 'actual' : 'fit' })}
                    >
                      <option value="fit">Fit the paper</option>
                      <option value="actual">1:1 — the page's own size</option>
                    </select>
                  </label>
                  <span className="cv-help">{pageNote}</span>
                </div>

                <button type="button" onClick={() => void printOnPaper()}>
                  Print / save as PDF
                </button>
                </>
              )}
            </div>
            <div className="cv-dropdown-group" data-group="tables" data-open={sectionOpen('tables')}>
              <button type="button" className="cv-dropdown-section" aria-expanded={sectionOpen('tables')} onClick={toggleSection('tables')}>
                {t('export.group.tables')}
              </button>
              {sectionOpen('tables') && (
                <>
                <button type="button" onClick={exportCsv}>
                  Events as CSV
                </button>
                <button
                  type="button"
                  onClick={exportTopologyCsv}
                  title="Two files — devices and links — in the same columns the CSV import reads"
                >
                  Devices and links as CSV
                </button>
                <button
                  type="button"
                  onClick={() => void runExport(`${slug(meta.name)}-as-built-devices.csv`, () => asBuiltCsv(scopedDoc()), 'text/csv')}
                  title="One row per device: identity, site and rack, addresses, software, and what it is cabled to"
                >
                  Device details for as-builts (CSV)
                </button>
                <button
                  type="button"
                  onClick={() => void exportWorkbook()}
                  title="One Excel file with a tab each for devices, links, ports, VLANs and addresses, and the newest collection run's tables with the source of every row"
                >
                  As-built workbook (Excel)
                </button>
                <button type="button" onClick={exportCableSchedule}>
                  Cable schedule as CSV
                </button>
                {/* The rest of the project's tables. */}
                <button type="button" onClick={() => void runExport(`${slug(meta.name)}-ports.csv`, () => portsCsv(scopedDoc()), 'text/csv')}>
                  Ports as CSV
                </button>
                <button type="button" onClick={() => void runExport(`${slug(meta.name)}-vlans.csv`, () => vlansCsv(scopedDoc()), 'text/csv')}>
                  VLANs as CSV
                </button>
                <button type="button" onClick={() => void runExport(`${slug(meta.name)}-probe-results.csv`, () => probeResultsCsv(scopedDoc(), useStore.getState().runtime, useStore.getState().recentSamples), 'text/csv')}>
                  Probe results as CSV
                </button>
                {/* The address register. */}
                <button type="button" onClick={() => void runExport(`${slug(meta.name)}-addresses.csv`, () => ipamCsv(scopedDoc()), 'text/csv')}>
                  Addresses as CSV
                </button>
                {/* Devices, interfaces, addresses, cables and VLANs the
                    way NetBox and Nautobot read them, which is also what the NetBox import
                    reads back in. */}
                <button type="button" onClick={() => void runExport(`${slug(meta.name)}-netbox.json`, () => netboxJson(docNow(), meta), 'application/json')}>
                  For NetBox (JSON)
                </button>
                <button type="button" onClick={() => void runExport(`${slug(meta.name)}-netbox.yaml`, () => netboxYaml(docNow(), meta), 'application/yaml')}>
                  For NetBox (YAML)
                </button>
                </>
              )}
            </div>
            <div className="cv-dropdown-group" data-group="reports" data-open={sectionOpen('reports')}>
              <button type="button" className="cv-dropdown-section" aria-expanded={sectionOpen('reports')} onClick={toggleSection('reports')}>
                {t('export.group.reports')}
              </button>
              {sectionOpen('reports') && (
                <>
                <button type="button" onClick={exportReport}>
                  Validation report (Markdown)
                </button>
                <button type="button" onClick={() => setReporting(true)}>
                  Report as PDF…
                </button>
                <button type="button" data-export="availability" onClick={() => void exportAvailability()} title={t('export.availabilityHint')}>
                  {t('export.availability')}
                </button>
                </>
              )}
            </div>
            <div className="cv-dropdown-group" data-group="project" data-open={sectionOpen('project')}>
              <button type="button" className="cv-dropdown-section" aria-expanded={sectionOpen('project')} onClick={toggleSection('project')}>
                {t('export.group.project')}
              </button>
              {sectionOpen('project') && (
                <>
                <button type="button" onClick={() => void exportFolder()} title="project.corelens and a readable project.yaml, in a folder of their own — for Git. Never includes saved credentials.">
                  Project as a folder (for version control)
                </button>
                <button type="button" onClick={() => void exportPackage(false)}>
                  Project package (.corelens)
                </button>
                <button
                  type="button"
                  className="cv-menu-danger"
                  title="Includes every saved credential, still encrypted. Whoever opens it needs your vault passphrase."
                  onClick={() => void exportPackage(true)}
                >
                  Project package with saved credentials
                </button>
                </>
              )}
            </div>
          </div>
        </details>

        {/* The guide is in the app, not only in the repository. */}
        <IconButton icon="help" className="cv-btn-help" label={t('help.open')} region="help"
          onClick={() => useStore.getState().setHelpOpen(true)} />
        <details className="cv-dropdown cv-more">
          <summary className="cv-icon-btn" title={t('topbar.more')} aria-label={t('topbar.more')}><ChromeIcon name="more" /></summary>
          <div className="cv-dropdown-menu" onClick={(e) => { (e.currentTarget.parentElement as HTMLDetailsElement).open = false; }}>
            <button type="button" onClick={() => setAbout(true)}>About</button>
            <button
              type="button"
              onClick={() => {
                // Leave only when it closed — a failed save keeps it open
                // and the status line says why.
                void useStore.getState().closeProject().then(() => {
                  if (!useStore.getState().meta) onExit();
                });
              }}
            >
              Close project
            </button>
          </div>
        </details>
        <Clock />
      </div>

      {about && <AboutDialog onClose={() => setAbout(false)} />}
      {reporting && (
        <ReportDialog pages={pageScope === 'all' ? pageCount : 1} runs={reportRuns} backupRuns={reportBackupRuns} busy={busy === 'report'} onMake={(t, sections, runId, summary, pair) => void makeReport(t, sections, runId, summary, pair)} onSummarise={(runId) => ipc.asbuiltSummary(runId)} onClose={() => setReporting(false)} />
      )}
    </header>
    </div>
  );
}

/** A project's collection runs an as-built may be read from, newest first. */
async function collectedRuns(projectId: string): Promise<CollectionRunSummary[]> {
  const runs = await ipc.listCollectionRuns(projectId).catch(() => [] as CollectionRunSummary[]);
  return documentableRuns(Array.isArray(runs) ? runs : []);
}

/**
 * The four numbers looked at all day, dim when zero. A component of its own,
 * drawn again when one of the numbers changes and for nothing else: the bar
 * round it is 1,300 lines and used to be drawn again with it.
 */
const HealthStrip = memo(function HealthStrip() {
  const counts = useStore(healthCounts);
  return (
    <div className="cv-counts" role="group" aria-label={t('topbar.health')}>
      {STRIP.map((st) => (
        <button key={st} type="button" data-region={`count-${st}`}
          className={`cv-count is-${st}${counts[st] > 0 ? ' is-hot' : ''}`}
          title={t('topbar.countFilter', { status: STATUS_LABEL[st] })}
          onClick={() => {
            const s = useStore.getState();
            s.setPanelOpen(true);
            // Down to the Down list; Warning to problems; the rest just
            // open the full list the count stands for.
            s.requestDockFilter(st === 'down' ? 'down' : st === 'warning' ? 'problems' : 'all');
          }}>
          <span className="cv-count-dot" aria-hidden="true" />
          <span className="cv-sr">{STATUS_LABEL[st]} </span>
          {counts[st]}
        </button>
      ))}
    </div>
  );
});

/** Start checks, which becomes the running pill while they run. */
const RunControl = memo(function RunControl() {
  const state = useStore((s) => s.session.state);
  const running = state === 'running' || state === 'stopping' || state === 'starting';
  // How many are checked and how often, read only while the pill says so.
  const checkedCount = useStore((s) => {
    if (s.session.state !== 'running') return 0;
    const counts = healthCounts(s);
    return counts.healthy + counts.warning + counts.down + counts.unknown;
  });
  const probes = useStore((s) => s.doc.probes);
  if (!running) {
    return (
      <button
        type="button"
        className="cv-btn cv-btn-primary cv-btn-start"
        onClick={() => void useStore.getState().startValidation()}
        title={state === 'error' ? t('topbar.sessionError') : t('topbar.startChecksHint')}
      >
        {t('topbar.startChecks')}
      </button>
    );
  }
  const every = Math.min(...(probes.length ? probes.map((p) => p.intervalSeconds) : [5]));
  return (
    <span className={`cv-run-pill is-${state}`} data-region="run-pill">
      <span className="cv-run-state">
        <span className="cv-run-dot" aria-hidden="true" />
        {state === 'running'
          ? t('topbar.checking', { count: checkedCount, seconds: every })
          : state === 'starting' ? t('topbar.starting') : t('topbar.stopping')}
      </span>
      <button type="button" className="cv-run-stop" onClick={() => void useStore.getState().stopValidation()} disabled={state !== 'running'}>
        {t('topbar.stop')}
      </button>
    </span>
  );
});

/** Now, in the format chosen under Settings, always in sight; a click
 *  copies it, which is what a change record wants. */
function Clock() {
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, []);
  const text = formatTime(now, timeFormat, false);
  return (
    <button
      type="button"
      className="cv-clock cv-mono"
      title={t('topbar.clockHint')}
      onClick={() => {
        navigator.clipboard?.writeText(text).then(
          () => useStore.getState().setStatusMessage(t('topbar.clockCopied', { time: text })),
          () => undefined,
        );
      }}
    >
      {text}
    </button>
  );
}

function AboutDialog({ onClose }: { onClose: () => void }) {
  const [info, setInfo] = useState<{ version: string; dataDir: string; edition?: 'direct' | 'store' } | null>(null);
  useEffect(() => {
    void ipc.appInfo().then(setInfo);
  }, []);
  // The licence state as Rust worked it out; the App Store's copy is
  // licensed by Apple and needs no licence file.
  const [licence] = useLicence();
  const licenceTone = licenceNotice(licence)?.tone;
  const bought = info?.edition === 'store';

  return (
    <div className="cv-modal-backdrop" onClick={onClose} role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" onClick={(e) => e.stopPropagation()} role="dialog" aria-label="About Corelens Desktop AI">
        <h2>About Corelens Desktop AI</h2>
        <p className="cv-mono cv-help">
          Version {info?.version ?? '…'} · built {__BUILT_ON__}
        </p>
        <h3>Publisher</h3>
        <p>
          Ritaj LLC ·{' '}
          <a href="https://github.com/Ritaj-LLC/corelens-desktop-ai-public" target="_blank" rel="noreferrer noopener" onClick={openOutside}>
            github.com/Ritaj-LLC/corelens-desktop-ai-public
          </a>
        </p>
        <h3>{t('about.licence')}</h3>
        {/* The App Store's copy says where it came from in its own lead below. */}
        {licence && typeof licence.state === 'string' && !(bought && licence.state === 'notRequired') && (
          <p className={`cv-licence-state${licenceTone ? ` is-${licenceTone}` : ''}`} data-field="about-licence-state" data-state={licence.state}>
            {licenceSentence(licence)}
          </p>
        )}
        {bought ? (
          <>
            <p>
              <strong>{t('about.licence.storeLead')}</strong> {t('about.licence.storeBody')}
            </p>
            <p>
              <strong>{t('about.licence.storeNotPassed')}</strong> {t('about.licence.storeWhere')}
            </p>
          </>
        ) : (
          <p>
            <strong>{t('about.licence.lead')}</strong> {t('about.licence.body')}
          </p>
        )}
        {/* LICENSE does not cover the App Store's copy, so it is not pointed at. */}
        <p className="cv-help">{t(bought ? 'about.licence.storeReserved' : 'about.licence.reserved')}</p>
        <h3>{t('about.components')}</h3>
        <p className="cv-help">{t('about.components.body')}</p>
        <p className="cv-help" data-field="about-trademarks">{t('about.trademarks')}</p>
        <h3>Where your data lives</h3>
        <p className="cv-mono cv-help">{info?.dataDir ?? '…'}</p>
        <h3>Privacy</h3>
        <p>
          Diagrams, notes, probe configuration and results stay on this machine. Corelens has no
          account, no cloud sync and no telemetry.{' '}
          {bought
            ? 'It makes no request that you did not point at your own network or at an AI provider you chose: the App Store keeps this copy up to date, and Corelens itself never checks for updates.'
            : 'The one request it can make that you did not point at your own network or at an AI provider you chose is a check for a newer release at the publisher’s update address, updates.ritajit.com, and the download of that release if you install it. The check is made only when you press the button under Settings or switch on the automatic check there, which is off until you do.'}
        </p>
        <h3>What a green link actually means</h3>
        <p>
          Every check runs from this machine. A passing check proves this host reached the
          configured target with the configured method at that moment. It does not prove that each
          drawn line in the path is healthy, and it does not prove end-to-end application traffic.
          Each link shows status according to the health rule you selected for it.
        </p>
        <button type="button" className="cv-btn" onClick={onClose}>
          Close
        </button>
      </div>
    </div>
  );
}
