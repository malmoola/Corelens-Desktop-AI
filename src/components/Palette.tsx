import { useMemo, useState } from 'react';
import { deviceColor } from '../theme';
import { useStore } from '../state/store';
import { ipc, isDesktop } from '../lib/ipc';
import { jobCount } from '../lib/jobs';
import { DEVICE_LABEL, ICONS, PALETTE_GROUPS } from './icons';
import { BOUNDARIES, BOUNDARY_KINDS } from '../lib/boundaries';
import { STENCIL_CLASSES } from '../lib/shapeCatalog';
import { activePage } from '../lib/pages';
import { matchesSearch, PALETTE_NOTES, searchOf } from '../lib/paletteSearch';
import type { DeviceNodeData, DeviceType } from '../types/domain';
import type { IconLibEntry } from '../lib/ipc';
import { t } from '../i18n';
import { ChromeIcon } from './chromeIcons';
import { Layers } from './Layers';
import { keepKeyboardIn } from '../lib/keptKeyboard';

export function Palette() {
  const iconLibraryDir = useStore((s) => s.iconLibraryDir);
  const [query, setQuery] = useState('');
  const q = searchOf(query);
  // What each group lists under the search. Worked out here as well as in
  // the groups that draw themselves, so that a search nothing matches can
  // say so in one place.
  const ownShapes = useStore((s) => s.doc.customShapes);
  const bundled = useStore((s) => s.bundledIcons);
  const library = useStore((s) => s.iconLibrary);
  const packs = useStore((s) => s.stencilPacks);
  const classGroups = PALETTE_GROUPS.map((group) => ({
    title: group.title,
    items: group.items.filter((type) => matchesSearch(q, DEVICE_LABEL[type], type)),
  })).filter((group) => group.items.length > 0);
  const boundaryKinds = BOUNDARY_KINDS.filter((k) => matchesSearch(q, BOUNDARIES[k].label, k));
  const notes = PALETTE_NOTES.filter((n) => matchesSearch(q, t(n.label), n.payload));
  const nothing =
    Boolean(q) &&
    classGroups.length === 0 &&
    boundaryKinds.length === 0 &&
    notes.length === 0 &&
    !(ownShapes ?? []).some((shape) => matchesSearch(q, shape.name)) &&
    !bundled.some((i) => matchesSearch(q, i.name, i.id, i.category)) &&
    !packs.some((p) => matchesSearch(q, p.name)) &&
    !library.some((i) => matchesSearch(q, i.name, i.id, i.category));

  const drag = (e: React.DragEvent, payload: string) => {
    e.dataTransfer.setData('application/corelens', payload);
    e.dataTransfer.effectAllowed = 'move';
  };

  return (
    <aside className="cv-palette" aria-label={t('palette.devicePalette')}>
      <input
        className="cv-input cv-palette-search"
            aria-label={t('palette.searchShapes')}
        placeholder={t('palette.searchShapes')}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />

      {/* Above the shapes: which views are on decides what the whole canvas
          is showing, whatever is selected — so it lives here, where it can
          be reached with a device open in the inspector, and the diagram
          summary only reports it. */}
      <Layers />

      {/* A search nothing matches says so, where the first group would be. */}
      {nothing && (
        <p className="cv-muted cv-palette-note" role="status" data-region="palette-none">
          {t('palette.nothingMatches', { query: query.trim() })}
        </p>
      )}

      {classGroups.map(({ title, items }) => {
        return (
          <div className="cv-palette-group" key={title}>
            <h3>{title}</h3>
            <div className="cv-palette-grid">
              {items.map((type) => {
                const Icon = ICONS[type as DeviceType];
                return (
                  <button
                    key={type}
                    type="button"
                    className="cv-palette-item"
                    draggable
                    onDragStart={(e) => drag(e, type)}
                    title={`Drag ${DEVICE_LABEL[type]} on to the canvas`}
                  >
                    <Icon
                      className="cv-palette-icon"
                      /* The colour it has on the dark page, so the palette
                         is a preview rather than a list of grey outlines.
                         Whatever the page's ground: the panel is dark, and
                         the colours made for white are lost on it. */
                      style={{ color: deviceColor(type, 'dark') }}
                    />
                    {DEVICE_LABEL[type]}
                  </button>
                );
              })}
            </div>
          </div>
        );
      })}
      {/* Sections that say what kind of area they are. */}
      {(() => {
        const kinds = boundaryKinds;
        if (kinds.length === 0) return null;
        const Icon = ICONS.zone;
        return (
          <div className="cv-palette-group">
            <h3>{t('palette.logicalBoundaries')}</h3>
            <div className="cv-palette-grid">
              {kinds.map((k) => (
                <button
                  key={k}
                  type="button"
                  className="cv-palette-item"
                  draggable
                  onDragStart={(e) => drag(e, `boundary:${k}`)}
                  title={`Drag a ${BOUNDARIES[k].label} on to the canvas`}
                >
                  <Icon
                    className="cv-palette-icon"
                    style={{ color: deviceColor('zone', 'dark'), strokeDasharray: BOUNDARIES[k].dash }}
                  />
                  {BOUNDARIES[k].label}
                </button>
              ))}
            </div>
          </div>
        );
      })()}
      <CustomShapesSection query={q} onDrag={drag} />

      <BundledShapesSection query={q} onDrag={drag} />

      <StencilPacksSection query={q} />

      {/* The notes, searched like every other group. */}
      {notes.length > 0 && (
        <div className="cv-palette-group">
          <h3>{t('palette.annotation')}</h3>
          <div className="cv-palette-grid">
            {notes.map((n) => (
              <button key={n.payload} type="button" className="cv-palette-item" draggable onDragStart={(e) => drag(e, n.payload)}>
                <span className="cv-palette-glyph"><ChromeIcon name={n.glyph} size={20} /></span>
                {t(n.label)}
              </button>
            ))}
          </div>
        </div>
      )}
      {/* Your own icons, one folded row at the foot, open once a folder is
          loaded: a search then lists what it finds there. With no folder
          there is nothing of it to search, and a search does not unfold the
          row to say how one is loaded. In a browser the folder cannot be
          read and the button says so, but the row stays, so clearing a
          library leaves the way to choose another. */}
      <details className="cv-palette-fold" data-region="icon-library" open={Boolean(iconLibraryDir) || undefined}>
        <summary className="cv-palette-sub">{t('palette.yourIcons')}</summary>
        <IconLibrarySection query={q} onDrag={drag} />
      </details>

      <p className="cv-palette-hint">{t('palette.dragAnItemOn')}</p>
    </aside>
  );
}

/** Shapes captured from a device already on the canvas — kept with
 *  this project, not a shared library, so they drag onto the canvas again
 *  the same way any other shape does. Removing one is a normal undoable
 *  edit, unlike a stencil pack's permanent disk deletion: nothing left this
 *  machine, so there is nothing here a confirm modal needs to guard. */
function CustomShapesSection({
  query,
  onDrag,
}: {
  query: string;
  onDrag: (e: React.DragEvent, payload: string) => void;
}) {
  // Read the possibly-undefined field itself, not `?? []` inline: that
  // fallback would build a new array every time Zustand's snapshot check
  // calls this selector, which it does more than once per render — a
  // reference that never compares equal to itself is exactly what sent the
  // palette into the infinite-update loop this comment now warns about.
  const rawShapes = useStore((s) => s.doc.customShapes);
  const removeShape = useStore((s) => s.removeCustomShape);
  const shapes = rawShapes ?? [];
  const shown = shapes.filter((s) => matchesSearch(query, s.name));
  // A group the search finds nothing in is not listed, like every other.
  if (shown.length === 0) return null;
  return (
    <div className="cv-palette-group">
      <h3>{t('palette.yourShapes')}</h3>
      <div className="cv-palette-grid">
        {shown.map((shape) => (
          <div key={shape.id} className="cv-palette-item-wrap">
            <button
              type="button"
              className="cv-palette-item"
              draggable
              onDragStart={(e) => onDrag(e, `icon:${shape.id}`)}
              title={`Drag ${shape.name} on to the canvas`}
            >
              <img
                className="cv-palette-icon"
                alt=""
                src={`data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(shape.svg)))}`}
              />
              {shape.name}
            </button>
            <button
              type="button"
              className="cv-palette-item-remove"
              title={`Remove ${shape.name} from this project's shapes`}
              aria-label={`Remove ${shape.name}`}
              onClick={() => removeShape(shape.id)}
            >
              ×
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}

/** Stencils bundled as a resource. None ship — Corelens's own
 *  shapes are the palette groups above — so this section shows only if a
 *  build carries some. Absent in the browser build, where there is no
 *  resource to read. */
function BundledShapesSection({
  query,
  onDrag,
}: {
  query: string;
  onDrag: (e: React.DragEvent, payload: string) => void;
}) {
  const icons = useStore((s) => s.bundledIcons);
  const shown = icons.filter((i) => matchesSearch(query, i.name, i.id, i.category));
  const grouped = useMemo(() => {
    const by = new Map<string, typeof shown>();
    for (const icon of shown) {
      const list = by.get(icon.category);
      if (list) list.push(icon);
      else by.set(icon.category, [icon]);
    }
    return [...by.entries()].sort(([a], [b]) => a.localeCompare(b));
  }, [shown]);
  // None ship, and a search that finds none of them lists no library.
  if (shown.length === 0) return null;
  return (
    <div className="cv-palette-group">
      {/* The whole built-in library behind one collapsed header —
          hundreds of shapes across nine categories were taking the panel.
          Open only while searching, and the categories nest one level in. */}
      <details open={Boolean(query)}>
        <summary className="cv-palette-lib">
          Shape library <span className="cv-palette-count">{icons.length}</span>
        </summary>
        {grouped.map(([category, items]) => (
          <details key={category} className="cv-palette-nested" open={Boolean(query)}>
            <summary className="cv-palette-sub">
              {category} <span className="cv-palette-count">{items.length}</span>
            </summary>
            <div className="cv-palette-grid">
              {items.slice(0, 400).map((icon) => (
                <button
                  key={icon.id}
                  type="button"
                  className="cv-palette-item"
                  draggable
                  onDragStart={(e) => onDrag(e, `icon:${icon.id}`)}
                  title={`${icon.name} — ${icon.category}`}
                >
                  <img className="cv-palette-icon" alt="" loading="lazy" decoding="async" src={iconSrc(icon)} />
                  {icon.name}
                </button>
              ))}
            </div>
          </details>
        ))}
      </details>
    </div>
  );
}

/** Removing a bundled stencil pack — none ship — frees the space
 *  it takes on disk. Permanent: reinstalling the app is what brings it back,
 *  the same trade as the by-hand removal of the Tripp Lite pack, now a
 *  button instead of something only done in the repo. */
function StencilPacksSection({ query }: { query: string }) {
  const installed = useStore((s) => s.stencilPacks);
  const removePack = useStore((s) => s.removeStencilPack);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // Searched like every other group, by the packs' names: under a search
  // none of them matches, the row is not listed beside the line that says
  // nothing was found. A pack being removed stays until that is settled.
  const packs = installed.filter((p) => matchesSearch(query, p.name));
  if (packs.length === 0 && !confirming) return null;

  return (
    <div className="cv-palette-group">
      <details className="cv-layers">
        <summary className="cv-palette-sub">
          Built-in stencil packs <span className="cv-palette-count">{packs.length}</span>
        </summary>
        <div className="cv-layers-list">
          {packs.map((p) => (
            <div key={p.name} className="cv-layer">
              <span className="cv-layer-name">{p.name}</span>
              <button
                type="button"
                className="cv-layer-remove"
                title={`Remove the ${p.name} pack — permanent, frees the space it uses`}
                aria-label={`Remove the ${p.name} pack`}
                onClick={() => setConfirming(p.name)}
              >
                ×
              </button>
            </div>
          ))}
        </div>
      </details>

      {confirming && (
        <div className="cv-modal-backdrop" role="presentation">
          <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-label={t('palette.confirmRemove')}>
            <h2>Remove the “{confirming}” stencil pack?</h2>
            <p>
              {t('palette.itsShapesDisappearFrom')}
            </p>
            {problem && <p className="cv-warn">{problem}</p>}
            <div className="cv-modal-actions">
              <button type="button" className="cv-btn" data-escape onClick={() => setConfirming(null)} disabled={busy}>
                {t('palette.keepIt')}
              </button>
              <button
                type="button"
                className="cv-btn is-danger"
                disabled={busy}
                onClick={() => {
                  setBusy(true);
                  setProblem(null);
                  void removePack(confirming)
                    .then(() => setConfirming(null))
                    // Swallowing this is what made the button look dead: a
                    // read-only install refuses the delete, the dialog closed,
                    // and nothing appeared to happen. Whatever went wrong, the
                    // person who pressed it is the one who needs to know.
                    .catch((e: unknown) =>
                      setProblem(e instanceof Error ? e.message : String(e)),
                    )
                    .finally(() => setBusy(false));
                }}
              >
                {busy ? 'Removing…' : 'Remove permanently'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

/** An icon's picture as the `src` of an `<img>`, worked out once per icon:
 *  a library of thousands re-encoded every one of them on each keystroke in
 *  the search box. */
const iconSources = new WeakMap<object, string>();
function iconSrc(icon: { svg: string }): string {
  let src = iconSources.get(icon);
  if (!src) {
    src = `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(icon.svg)))}`;
    iconSources.set(icon, src);
  }
  return src;
}

/** How many icons one open group draws, and how many a search draws across
 *  every group: past these the panel says so and the search narrows it. */
const GROUP_CAP = 400;
const SEARCH_CAP = 240;

type LibIcon = IconLibEntry;

/** One family of a library, drawn only while it is open: a closed group
 *  of a folder of stencils is a count, not a few hundred pictures. */
function IconGroup({
  category,
  items,
  total,
  forced,
  initiallyOpen,
  onDrag,
  setup,
  onSetup,
}: {
  category: string;
  items: LibIcon[];
  total: number;
  forced: boolean;
  initiallyOpen: boolean;
  onDrag: (e: React.DragEvent, payload: string) => void;
  /** The icon whose setup is open, if any. */
  setup: string | null;
  onSetup: (id: string | null) => void;
}) {
  const [open, setOpen] = useState(initiallyOpen);
  const shown = open || forced;
  const drawn = forced ? items : items.slice(0, GROUP_CAP);
  return (
    <details open={shown} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary className="cv-palette-sub">
        {category} <span className="cv-palette-count">{total}</span>
      </summary>
      {shown && (
        <div className="cv-palette-grid">
          {drawn.map((icon) => (
            <div key={icon.id} className="cv-palette-item-wrap">
              <button
                type="button"
                className="cv-palette-item"
                draggable
                onDragStart={(e) => onDrag(e, `icon:${icon.id}`)}
                title={`${icon.name} — ${icon.category}`}
              >
                <img className="cv-palette-icon" alt="" loading="lazy" decoding="async" src={iconSrc(icon)} />
                {icon.name}
              </button>
              <button
                type="button"
                className="cv-palette-item-set"
                title={t('palette.iconSetup', { name: icon.name })}
                aria-label={t('palette.iconSetup', { name: icon.name })}
                aria-expanded={setup === icon.id}
                onClick={() => onSetup(setup === icon.id ? null : icon.id)}
              >
                <ChromeIcon name="settings" size={12} />
              </button>
              {setup === icon.id && <IconSetup icon={icon} />}
            </div>
          ))}
        </div>
      )}
      {shown && !forced && items.length > GROUP_CAP && (
        <p className="cv-muted cv-palette-note">{t('iconLibrary.groupCapped', { count: items.length, shown: GROUP_CAP })}</p>
      )}
    </details>
  );
}

/** Icons indexed from a folder the operator chose; nothing is copied into
 *  the app. Reading a folder of stencils takes a while, so the section says
 *  where it is and offers Stop, and afterwards says what it made of the
 *  folder, one thing per line. */
function IconLibrarySection({
  query,
  onDrag,
}: {
  query: string;
  onDrag: (e: React.DragEvent, payload: string) => void;
}) {
  const icons = useStore((s) => s.iconLibrary);
  const dir = useStore((s) => s.iconLibraryDir);
  const error = useStore((s) => s.iconLibraryError);
  const report = useStore((s) => s.iconLibraryReport);
  const loading = useStore((s) => s.iconLibraryLoading);
  const job = useStore((s) => s.jobs.find((j) => j.kind === 'icon-scan'));
  const load = useStore((s) => s.loadIconLibrary);
  const clear = useStore((s) => s.clearIconLibrary);
  const [path, setPath] = useState('');
  const [setup, setSetup] = useState<string | null>(null);

  const shown = useMemo(
    () =>
      icons.filter((i) => matchesSearch(query, i.name, i.id, i.category)),
    [icons, query],
  );

  const grouped = useMemo(() => {
    const by = new Map<string, LibIcon[]>();
    for (const icon of shown) {
      const list = by.get(icon.category);
      if (list) list.push(icon);
      else by.set(icon.category, [icon]);
    }
    return [...by.entries()].sort(([a], [b]) => a.localeCompare(b));
  }, [shown]);

  // A search draws its first matches across the groups, in order, and says
  // how many more there are.
  const searchDrawn = useMemo(() => {
    if (!query) return null;
    let left = SEARCH_CAP;
    return grouped.map(([category, items]) => {
      const take = items.slice(0, Math.max(0, left));
      left -= take.length;
      return [category, take, items.length] as const;
    });
  }, [grouped, query]);

  return (
    <div className="cv-palette-group">

      {!dir && !loading && (
        <div className="cv-palette-note">
          <p className="cv-muted">
            {t('palette.pointCorelensAtA')}
          </p>
          <p className="cv-muted" data-region="vendor-icon-sets">
            {t('palette.vendorIconSets')}
          </p>
          <input
            className="cv-input"
            placeholder={t('palette.pathToIcons')}
            aria-label={t('palette.iconLibraryFolder')}
            value={path}
            onChange={(e) => setPath(e.target.value)}
            spellCheck={false}
          />
          <button
            type="button"
            className="cv-btn"
            disabled={!isDesktop || !path.trim()}
            title={isDesktop ? undefined : t('palette.desktopOnlyHint')}
            onClick={() => load(path.trim())}
          >
            {t('palette.loadFolder')}
          </button>
        </div>
      )}

      {loading && (
        <p className="cv-muted cv-palette-note" role="status" data-region="icon-library-progress">
          {job ? t('iconLibrary.progress', { phase: job.phase, count: jobCount(job) }) : t('iconLibrary.reading')}{' '}
          {job && (
            <button type="button" className="cv-link" onClick={() => void ipc.cancelJob(job.id).catch(() => false)}>
              {t('iconLibrary.stop')}
            </button>
          )}
        </p>
      )}

      {dir && !loading && (
        <p className="cv-muted cv-palette-note">
          {t('iconLibrary.loaded', { count: icons.length, n: new Intl.NumberFormat().format(icons.length) })}{' '}
          <span className="cv-mono">{dir}</span>{' '}
          <button type="button" className="cv-link" onClick={() => load(dir)}>
            {t('iconLibrary.reload')}
          </button>{' '}
          <button type="button" className="cv-link" onClick={() => void clear()}>
            {t('iconLibrary.clear')}
          </button>
        </p>
      )}

      {error && <p className="cv-warn cv-palette-note">{error}</p>}

      {report && !loading && (
        <div className="cv-palette-note" data-region="icon-library-report">
          {report.lines.length > 0 && (
            <ul className="cv-palette-report">
              {report.lines.map((line) => <li key={line}>{line}</li>)}
            </ul>
          )}
          {report.problems.length > 0 && (
            <details className="cv-palette-problems">
              <summary>{t('iconLibrary.problems', { count: report.problems.length })}</summary>
              <ul className="cv-palette-report">
                {report.problems.map((line, i) => <li key={`${i}-${line}`}>{line}</li>)}
              </ul>
            </details>
          )}
        </div>
      )}

      {/* Grouped, because a real shape library is hundreds of icons and one
          alphabetical list of them is not something anyone finds anything in.
          A group is collapsed until it is opened, and a closed one draws
          nothing, so a library of thousands costs a list of names. */}
      {searchDrawn
        ? searchDrawn
            .filter(([, items]) => items.length > 0)
            .map(([category, items, total]) => (
              <IconGroup
                key={`q:${category}`}
                category={category}
                items={items}
                total={total}
                forced
                initiallyOpen
                onDrag={onDrag}
                setup={setup}
                onSetup={setSetup}
              />
            ))
        : grouped.map(([category, items], index) => (
            <IconGroup
              key={category}
              category={category}
              items={items}
              total={items.length}
              forced={false}
              initiallyOpen={grouped.length === 1 || index === 0}
              onDrag={onDrag}
              setup={setup}
              onSetup={setSetup}
            />
          ))}

      {query && shown.length > SEARCH_CAP && (
        <p className="cv-muted cv-palette-note">{t('iconLibrary.searchCapped', { count: shown.length, shown: SEARCH_CAP })}</p>
      )}

      {dir && shown.length === 0 && (
        <p className="cv-muted cv-palette-note">{t('palette.noIconMatchesThat')}</p>
      )}
    </div>
  );
}

/** What an imported icon stands for, and drawing every device of that
 *  kind on the page with it. The class is this computer's, kept in its
 *  settings; the person's folder is never written to. */
function IconSetup({ icon }: { icon: IconLibEntry }) {
  const chosen = useStore((s) => s.iconClasses[icon.id]);
  const setIconClass = useStore((s) => s.setIconClass);
  const applyIconToType = useStore((s) => s.applyIconToType);
  const setStatusMessage = useStore((s) => s.setStatusMessage);
  // A manifest's class stands until the person chooses another.
  const manifest = STENCIL_CLASSES.includes(icon.meta?.class as DeviceType) ? (icon.meta?.class as DeviceType) : undefined;
  const cls = chosen ?? manifest;
  const count = useStore((s) =>
    cls ? activePage(s.doc).nodes.filter((n) => n.type === 'device' && (n.data as DeviceNodeData).deviceType === cls).length : 0,
  );
  const type = cls ? DEVICE_LABEL[cls] : '';
  return (
    <div className="cv-icon-setup" role="group" aria-label={t('palette.iconSetup', { name: icon.name })}>
      <label className="cv-icon-setup-row">
        <span>{t('palette.iconClass')}</span>
        <select
          className="cv-input"
          value={cls ?? ''}
          onChange={(e) => setIconClass(icon.id, (e.target.value || null) as DeviceType | null)}
        >
          <option value="">{t('palette.iconClassNone')}</option>
          {STENCIL_CLASSES.filter((c) => c !== 'generic').map((c) => (
            <option key={c} value={c}>
              {DEVICE_LABEL[c]}
            </option>
          ))}
        </select>
      </label>
      <p className="cv-muted cv-icon-setup-hint">{t('palette.iconClassHint')}</p>
      <button
        type="button"
        className="cv-btn"
        disabled={!cls || count === 0}
        onClick={() => {
          if (!cls) return;
          const changed = applyIconToType(icon.id, cls, t('palette.useIconUndo', { type }));
          setStatusMessage(
            changed > 0
              ? t('palette.usedIcon', { count: changed, name: icon.name })
              : t('palette.usedIconAlready', { name: icon.name, type }),
          );
        }}
      >
        {cls ? t('palette.useIconForEvery', { count, type }) : t('palette.useIconNoClass')}
      </button>
    </div>
  );
}
