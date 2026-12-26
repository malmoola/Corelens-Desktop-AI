import { memo, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { Handle, NodeResizer, Position, type NodeProps } from '@xyflow/react';

import { DeviceGlyph } from '../icons';
import { isCollapsed } from '../../lib/collapse';
import { glyphExtent, glyphIsRound } from '../../lib/glyphExtents';
import { drawsStacked } from '../../lib/stacked';
import { cssOf } from '../../lib/textStyle';
import { BOUNDARIES, boundaryChip, boundaryIdProblem, isBoundaryKind } from '../../lib/boundaries';
import { canvasPalette, deviceColor, statusColors, statusMark } from '../../theme';
import { groupColour, keyForData } from '../../lib/tinting';
import { useStore } from '../../state/store';
import { deviceViewOf, useSameFields } from '../../state/canvasSelectors';
import { openThreads } from '../../lib/comments';
import { timeAgo } from '../../lib/timeAgo';
import { ipc } from '../../lib/ipc';
import { CROWDED_LINKS } from '../../lib/linkCounts';
import { CLOUD_PATH } from '../../lib/linkLayout';
import type { DeviceNodeData, HealthStatus, ProbeRuntime } from '../../types/domain';
import { SHAPE_DEVICE_TYPES, STATUS_GLYPH, STATUS_LABEL } from '../../types/domain';
import { t } from '../../i18n';
import { ChromeIcon } from '../chromeIcons';
import { areaCaptionOf, subscribeAreaCaptions } from './areaCaptions';
import { nameGrowthScale, nameRoomOf, subscribeNameGrowth } from './nameGrowth';
import { CANVAS_NAME_TEXT, cutName } from '../../lib/nameRoom';
import { BLUEPRINT_NAME_FACE, BLUEPRINT_THEME, blueprintKind } from '../../themes/blueprint-classic';
import { widthOnScreen } from '../../lib/textWidth';
import { BlueprintGlyph } from '../../themes/blueprint-classic/icons';
import { STAR_PATH } from '../../themes/blueprint-classic';
import { STAR_SIZE } from '../../lib/starMark';
import { useArtBitmap } from '../../lib/artBitmap';
import { sameDeviceProps } from '../../lib/flowMemo';


/** The star on a starred device: `STAR_SIZE` across at full size, and
 *  enlarged against the zoom by the canvas (`--cv-star-k`). */
/** The handles at the other three sides, which link nothing: elements only
 *  for a theme that shows a device's four on the device under the pointer. */
function OtherHandles() {
  return (
    <>
      <Handle type="source" position={Position.Right} id="r" className="cv-handle" isConnectable={false} />
      <Handle type="source" position={Position.Bottom} id="b" className="cv-handle" isConnectable={false} />
      <Handle type="source" position={Position.Left} id="l" className="cv-handle" isConnectable={false} />
    </>
  );
}

function StarMark({ className }: { className: string }) {
  return (
    <svg className={className} viewBox="-7.5 -7.5 15 15" width={STAR_SIZE} height={STAR_SIZE} aria-hidden="true">
      <path className="cv-star" d={STAR_PATH} />
    </svg>
  );
}

/** The monitored-objects table, brought to the cursor. While validation is
 *  running, the row for the probe this device's state is read from — last result, round-trip
 *  time, when it was checked — floats over the node on hover, so reading a
 *  device's health does not mean finding it again in the panel. Ticks once a
 *  second so "4s ago" does not silently go stale under a held cursor. */
export function LiveCard({ label, status, ink, live, result }: {
  label: string;
  status: HealthStatus;
  ink: string;
  live: ProbeRuntime;
  /** The last result, naming the check where it is not the primary one. */
  result: string;
}) {
  const [, setTick] = useState(0);
  useEffect(() => {
    const t = window.setInterval(() => setTick((n) => n + 1), 1000);
    return () => window.clearInterval(t);
  }, []);
  const checked = Math.max(live.lastSuccessMs ?? 0, live.lastFailureMs ?? 0);
  const rtt =
    live.lastRttMs == null ? '—' : live.lastRttMs < 1 ? '<1 ms' : `${live.lastRttMs.toFixed(0)} ms`;
  return (
    <div className="cv-livecard nodrag nopan" role="tooltip">
      <div className="cv-livecard-head">
        <span className="cv-livecard-name">{label}</span>
        <span style={{ color: ink }}>{STATUS_LABEL[status]}</span>
      </div>
      <dl>
        <dt>{t('deviceNode.lastResult')}</dt>
        <dd>{result || '—'}</dd>
        <dt>{t('deviceNode.rtt')}</dt>
        <dd>{rtt}</dd>
        <dt>{t('deviceNode.checked')}</dt>
        <dd>{checked ? timeAgo(checked) : 'not yet'}</dd>
      </dl>
    </div>
  );
}



/** Shapes a border and a border-radius cannot draw.
 *
 *  A rectangle, a rounded rectangle, a circle and a diamond are all a box with
 *  the right corners. A cloud is not, and it was quietly falling through to a
 *  plain rectangle — the shape was in the palette and drew a box on the
 *  canvas. These get a stretched outline drawn behind them instead. */
const OUTLINES: Partial<Record<string, string>> = {
  // Drawn in a 200x100 box and stretched to whatever the node is, so a wide
  // cloud looks like a wide cloud rather than a small one in a big box. The
  // links meet the same path.
  cloud: CLOUD_PATH,
};

/**
 * A node label that can be typed on directly.
 *
 * Renaming a device meant selecting it, finding the field in the inspector and
 * typing there — three places for one word. Double-click puts the caret on the
 * label where it is drawn, which is where the eye already is.
 *
 * `nodrag` and `nopan` keep React Flow from treating the caret and the text
 * selection as the start of a drag.
 */
function EditableLabel({
  value,
  shown,
  className,
  style,
  multiline = false,
  onCommit,
  startEditing = false,
  onStarted,
}: {
  value: string;
  /** What is written while the name is not being typed, where there is
   *  not the room for all of it. */
  shown?: string;
  className: string;
  /** The label's own bold, italic, size, colour, background, alignment. */
  style?: React.CSSProperties;
  /** Text that keeps its line breaks — a text box or callout. Edited in
   *  a box where Enter finishes and Shift+Enter starts a new line. */
  multiline?: boolean;
  onCommit: (next: string) => void;
  /** Straight into typing, for text that has just been put on the canvas.
   *  Making someone double-click the thing they just created to type in it is
   *  a step that exists for no reason. */
  startEditing?: boolean;
  onStarted?: () => void;
}) {
  const [editing, setEditing] = useState(startEditing);
  const [draft, setDraft] = useState(value);
  const input = useRef<HTMLInputElement & HTMLTextAreaElement>(null);

  useEffect(() => {
    if (!startEditing) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setDraft(value);
    setEditing(true);
    onStarted?.();
    // Deliberately not depending on the value: this fires when the node is
    // created, and re-running it whenever the label changes would drag the
    // cursor back into a field somebody had left.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [startEditing]);

  useEffect(() => {
    if (editing) {
      input.current?.focus();
      input.current?.select();
    }
  }, [editing]);

  const commit = () => {
    const next = draft.trim();
    // An empty name would leave an unidentifiable shape on the diagram.
    if (next && next !== value) onCommit(next);
    else setDraft(value);
    setEditing(false);
  };

  if (!editing) {
    return (
      <div
        className={className}
        style={multiline ? { whiteSpace: 'pre-wrap', ...style } : style}
        onDoubleClick={(e) => {
          e.stopPropagation();
          setDraft(value);
          setEditing(true);
        }}
        title={shown !== undefined && shown !== value ? t('deviceNode.cutName', { name: value }) : t('deviceNode.doubleClickToRename')}
      >
        {shown ?? value}
      </div>
    );
  }

  if (multiline) {
    return (
      <textarea
        ref={input}
        className={`${className} cv-inline-edit cv-inline-edit-multi nodrag nopan`}
        style={style}
        rows={Math.max(2, draft.split('\n').length)}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            commit();
          }
          if (e.key === 'Escape') {
            setDraft(value);
            setEditing(false);
          }
        }}
        onDoubleClick={(e) => e.stopPropagation()}
        onMouseDown={(e) => e.stopPropagation()}
      />
    );
  }

  return (
    <input
      ref={input}
      className={`${className} cv-inline-edit nodrag nopan`}
      style={style}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Enter') commit();
        if (e.key === 'Escape') {
          setDraft(value);
          setEditing(false);
        }
      }}
      onDoubleClick={(e) => e.stopPropagation()}
      onMouseDown={(e) => e.stopPropagation()}
    />
  );
}

/**
 * How wide a name comes out on the canvas at a size, in the face the theme
 * writes it in: what a name cut to its room is cut by. The interface's own
 * face is the body's; the canvas's is the theme's a moment after a switch.
 */
function nameMeasureFor(theme: string | undefined, style: DeviceNodeData['labelStyle']): (text: string, size: number) => number {
  if (theme === BLUEPRINT_THEME) {
    const { family, weight, spacingEm } = BLUEPRINT_NAME_FACE;
    return (text, size) => widthOnScreen(text.toUpperCase(), size, weight, Boolean(style?.italic), family) + [...text].length * size * spacingEm;
  }
  const family = typeof document === 'undefined' ? undefined : getComputedStyle(document.body).fontFamily;
  return (text, size) => widthOnScreen(text, size, style?.bold ? 700 : 600, Boolean(style?.italic), family);
}

/** The side of the drawing on a card, in CSS pixels (`.cv-node-image`). */
const CARD_ART = 30;

function DeviceNodeInner({ id, data, selected, width, height }: NodeProps) {
  const d = data as DeviceNodeData;
  const caption = useSyncExternalStore(subscribeAreaCaptions, () => areaCaptionOf(id));
  // Far enough out for names to grow, this one's room: all it needs, or a
  // line of so many pixels.
  const nameRoom = useSyncExternalStore(subscribeNameGrowth, () => nameRoomOf(id));
  const nameK = useSyncExternalStore(subscribeNameGrowth, nameGrowthScale);
  const cut = nameRoom > 0 && nameRoom !== Infinity;
  // Everything this device reads from the store, in one selector compared
  // field by field, so a write about something else re-renders nothing.
  // Its probe result is its own primary probe's, so an answer from anywhere
  // else leaves it alone. A device with more links than its
  // chips can be read round says how many it has (`links`); the chips wait
  // to be asked for, and close up the stylesheet hides this again.
  const {
    status, running, nodeStyle, glyphVariant: pageGlyphVariant, ground, theme, editingNow, hit, dimmed,
    colourBy, links, live, result,
  } = useStore(useSameFields((s) => deviceViewOf(s, id)));
  // The card waits a beat so a cursor crossing the canvas does not strobe
  // cards, and a drag never grows one mid-move.
  const [hover, setHover] = useState(false);
  const hoverTimer = useRef<number | null>(null);
  const cardEnter = () => {
    if (hoverTimer.current) window.clearTimeout(hoverTimer.current);
    hoverTimer.current = window.setTimeout(() => setHover(true), 250);
  };
  const cardLeave = () => {
    if (hoverTimer.current) window.clearTimeout(hoverTimer.current);
    hoverTimer.current = null;
    setHover(false);
  };
  useEffect(() => () => {
    if (hoverTimer.current) window.clearTimeout(hoverTimer.current);
  }, []);
  const beginEditing = (nodeId: string | null) => useStore.getState().beginEditing(nodeId);
  // A name changed on the canvas is a step to undo, like one typed in the panel.
  const rename: ReturnType<typeof useStore.getState>['editNodeData'] = (...args) => useStore.getState().editNodeData(...args);
  const openLink = () => {
    if (d.link) ipc.openExternalUrl(d.link).catch((err: unknown) => console.error(err));
  };

  // A stack, a chassis pair or a device marked HA reads as several
  // boxes at a glance.
  const stacked = drawsStacked(d);
  // Outline or solid, the page's choice unless the device has its own.
  const solid = (d.style?.glyphVariant ?? pageGlyphVariant) === 'solid';
  // Health when something is watching, otherwise what the device is. A
  // diagram nobody has pointed at anything yet is a drawing, and an all-grey
  // drawing is a worse drawing.
  // Health is the default and is what the app is for. Colouring by subnet or
  // by tag answers a different question, and while it is on it wins — a
  // diagram cannot say two things with one colour.
  const isShape = SHAPE_DEVICE_TYPES.has(d.deviceType);
  const grouped = colourBy !== 'health' && !isShape ? keyForData(d, colourBy) : null;
  const color = grouped
    ? groupColour(colourBy, grouped, ground)
    : deviceColor(d.deviceType, ground);
  // Status is drawn beside the glyph, never on its stroke: a ring and a
  // badge for warning and down, a dot for healthy, nothing for a device
  // nobody has checked.
  const mark = statusMark(status, ground);
  const alarm = status === 'warning' || status === 'down';
  const statusInk = mark ?? 'var(--text-faint)';
  const amber = statusColors(ground).warning;
  const card =
    running && live && hover ? (
      <LiveCard label={d.label} status={status} ink={statusInk} live={live} result={result} />
    ) : null;
  // The native tooltip yields to the card — both at once says one thing twice.
  // A shape nobody checks has no status to give: it is not "not checked".
  const hoverTitle = running && live ? undefined : isShape && status === 'unknown' ? d.label || undefined : `${d.label} — ${STATUS_LABEL[status]}`;
  const address =
    d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '';
  // A device with no name of its own is labelled with its address, and showing
  // that address again underneath is the same string twice.
  const primaryAddress = address === d.label ? '' : address;

  // A device that has stopped answering but has not yet failed enough times
  // to be called down. It is still drawn as healthy, because that is what the
  // rule says — but drawn as *confirmed* healthy it is a claim the app cannot
  // stand behind, and for the fifteen seconds the default thresholds take, a
  // device someone has just unplugged looks perfectly fine.
  // Past the threshold the count says nothing more: a second check that has
  // failed is a warning on the device, not "25 of 3 missed".
  const missed = live && live.consecutiveFailures > 0 && live.consecutiveFailures < live.failureThreshold ? live.consecutiveFailures : 0;
  const failing = missed > 0 && status !== 'down' && status !== 'disabled';
  // A folded site's box is drawn, not kept: it has no size to pull.
  const sizable = Boolean(selected) && !d.locked && !isCollapsed(id);
  const missedLabel = failing ? `${missed} of ${live?.failureThreshold ?? '?'} missed` : null;

  const isText = d.deviceType === 'text';
  // The annotation shapes are boxes by definition — a rectangle drawn as a
  // glyph is not a rectangle — so they keep the drawn form either way.
  const glyph = nodeStyle === 'glyph' && !isShape && !isText;
  // A drawing somebody chose is shown as a picture of it made once at the
  // size it is drawn, which every device with that drawing shares; the
  // vector itself close up and on paper (lib/artBitmap.ts).
  const art = useArtBitmap(d.imageDataUrl, glyph ? Math.max(width ?? 76, height ?? 76) : CARD_ART);
  // What can be clicked is what is drawn — the glyph's own extent on
  // its grid, round for a round glyph and a rounded tile for the rest — so
  // the hit area ends where the links now end. An operator's image keeps
  // the whole square.
  const hitStyle = useMemo<React.CSSProperties>(() => {
    if (d.imageDataUrl) return {};
    const g = glyphExtent(d.deviceType);
    // A grid unit of margin all round, and a low tile — a 1U switch is under
    // half the square tall — grown to 14 units so it is still easy to grab
    // where the link passing through its air would otherwise take the pointer.
    const MIN = 14;
    const growY = Math.max(0, (MIN - g.h) / 2);
    const growX = Math.max(0, (MIN - g.w) / 2);
    const e = {
      x: Math.max(0, g.x - 1 - growX),
      y: Math.max(0, g.y - 1 - growY),
      right: Math.min(24, g.x + g.w + 1 + growX),
      bottom: Math.min(24, g.y + g.h + 1 + growY),
    };
    const pct = (n: number) => `${((n / 24) * 100).toFixed(2)}%`;
    return {
      inset: `${pct(e.y)} ${pct(24 - e.right)} ${pct(24 - e.bottom)} ${pct(e.x)}`,
      borderRadius: glyphIsRound(d.deviceType) ? '50%' : '22%',
    };
  }, [d.imageDataUrl, d.deviceType]);

  if (glyph) {
    return (
      <div
        className={`cv-glyph-node ${selected ? 'is-selected' : ''}${hit ? ' is-hit' : ''}${dimmed ? ' is-dimmed' : ''}${failing ? ' is-failing' : ''}`}
        title={hoverTitle}
        onMouseEnter={cardEnter}
        onMouseLeave={cardLeave}
      >
        {card}
        {/* What the pointer actually lands on.
            A glyph is a symbol drawn inside a square box, and the box used to
            capture the pointer across the whole of it — corners and margins
            included, where nothing is drawn. A link running behind a device
            was unreachable there, which is why one crossing a device could not
            be selected. This is the device's hit area, and it is round,
            matching the ring that marks it as selected: what you can click is
            what looks like the device. The corners fall through to whatever is
            underneath, which is the link. */}
        <div className="cv-glyph-hit" style={hitStyle} />
        <NodeResizer
          isVisible={sizable}
          keepAspectRatio
          minWidth={36}
          minHeight={36}
          lineClassName="cv-resize-line"
          handleClassName="cv-resize-handle"
        />
        {/* One handle, the first and the one React Flow ends every link on:
            it draws no link to a device without one. Where a link's end is
            drawn is the layout's. The other three are elements only where
            a theme shows them. */}
        <Handle type="source" position={Position.Top} id="t" className="cv-handle" isConnectable={false} />
        {theme === BLUEPRINT_THEME && <OtherHandles />}

        {/* The drawing, the marks on it and the lines of text under it are
            all this element's own children: a wrapper round the drawing and
            another round the text were two more boxes per device for the
            engine to lay out and hit-test, and they held nothing up. */}
        {alarm && mark && <span className={`cv-glyph-ring is-${status}`} style={{ borderColor: mark }} aria-hidden="true" />}
        {d.imageDataUrl ? (
          <img className={`cv-glyph-art is-${status}`} src={art} alt="" />
        ) : theme === BLUEPRINT_THEME ? (
          // The theme's own art; a colour picked for the device belongs to
          // the standard look and is not painted over it.
          <BlueprintGlyph
            className={`cv-glyph-art is-${status}`}
            kind={blueprintKind(d.deviceType, d.role, d.label)}
            type={d.deviceType}
            stacked={stacked}
          />
        ) : (
          <DeviceGlyph
            className={`cv-glyph-art is-${status}`}
            style={{ color: d.style?.iconColor ?? color }}
            type={d.deviceType}
            stacked={stacked}
            solid={solid}
            color={d.style?.iconColor ?? color}
          />
        )}
        {alarm && mark && (
          <span
            key={status}
            className={`cv-glyph-badge cv-status-pulse is-${status}`}
            style={{ background: mark }}
            title={`${STATUS_LABEL[status]}${result ? ` — ${result}` : ''}`}
          >
            <span aria-hidden>{STATUS_GLYPH[status]}</span>
            <span className="cv-sr">{STATUS_LABEL[status]}</span>
          </span>
        )}
        {!alarm && mark && (
          <span
            key={status}
            className="cv-glyph-dot cv-status-pulse"
            style={{ background: mark }}
            title={`${STATUS_LABEL[status]}${result ? ` — ${result}` : ''}`}
          >
            <span className="cv-sr">{STATUS_LABEL[status]}</span>
          </span>
        )}
        {d.starred && <StarMark className="cv-glyph-star" />}
        {d.locked && <span className="cv-glyph-lock" title={t('deviceNode.locked')} aria-label={t('deviceNode.locked')}><ChromeIcon name="lock" size={12} /></span>}
        {openThreads(d.comments) > 0 && (
          <span className="cv-comment-badge" title={t('deviceNode.openComments')} aria-label={`${openThreads(d.comments)} open comments`}>
            <ChromeIcon name="comment" size={12} /> {openThreads(d.comments)}
          </span>
        )}
        {d.link && (
          <span
            className="cv-glyph-link nodrag nopan"
            title={d.link}
            aria-label={`Open ${d.link}`}
            role="button"
            onClick={(e) => {
              e.stopPropagation();
              openLink();
            }}
          >
            <ChromeIcon name="link" size={12} />
          </span>
        )}

        {/* Text sits under the glyph and is allowed to be wider than it, so
            adding an address moves nothing and resizes nothing. */}
        <EditableLabel
          className={`cv-glyph-label${nameRoom > 0 ? ' has-room' : ''}${cut ? ' is-cut' : ''}`}
          style={cut ? { ...cssOf(d.labelStyle), maxWidth: `${nameRoom}px` } : cssOf(d.labelStyle)}
          value={d.label}
          shown={cut ? cutName(d.label, nameRoom - 1, CANVAS_NAME_TEXT * nameK, nameMeasureFor(theme, d.labelStyle)) : undefined}
          onCommit={(label) => rename(id, { label })}
          startEditing={editingNow}
          onStarted={() => beginEditing(null)}
        />
        {links > CROWDED_LINKS && !isText && (
          <div className="cv-node-links" data-region="node-links">{t('deviceNode.links', { count: links })}</div>
        )}
        {d.showDetails && (
          <>
            {primaryAddress && <div className="cv-glyph-addr">{primaryAddress}</div>}
            {/* A third line only when there is something to say: what is
                wrong, a check that went unanswered, or the time a healthy
                answer took. "Unknown" under every node said nothing. */}
            {(alarm || failing || (status === 'healthy' && live?.lastRttMs != null)) && (
              <div className="cv-glyph-status" style={{ color: failing ? amber : statusInk }}>
                {failing
                  ? missedLabel
                  : status === 'down'
                    ? STATUS_LABEL[status]
                    : live?.lastRttMs != null
                      ? `${status === 'warning' ? `${STATUS_LABEL[status]} · ` : ''}${live.lastRttMs < 1 ? '<1' : live.lastRttMs.toFixed(0)} ms`
                      : STATUS_LABEL[status]}
              </div>
            )}
            {d.maintenance && <div className="cv-node-maint">{t('deviceNode.inMaintenance')}</div>}
          </>
        )}
      </div>
    );
  }

  const isZone = d.deviceType === 'zone';
  const outline = OUTLINES[d.deviceType];
  const strokeColor = selected ? canvasPalette(ground).selection : (d.style?.border ?? color);

  return (
    <div
      className={`cv-node ${isShape ? 'cv-node-shape' : ''} ${isZone ? 'cv-zone' : ''} ${
        selected ? 'is-selected' : ''
      }${hit ? ' is-hit' : ''}${dimmed ? ' is-dimmed' : ''}`}
      data-shape={d.deviceType}
      data-boundary={isZone && isBoundaryKind(d.boundaryKind) ? d.boundaryKind : undefined}
      style={{
        // A shape with its own outline must not also draw the box's border,
        // and an inline colour would beat the stylesheet rule that hides it.
        borderColor: outline || isText ? 'transparent' : strokeColor,
        // Each kind of boundary has its own dash, so kinds differ
        // without relying on colour. CSS cannot draw a dash pattern on a
        // border, so the pattern is carried to the outline below.
        ...(isZone && isBoundaryKind(d.boundaryKind) ? { borderStyle: 'none' } : {}),
        background: outline ? 'transparent' : (d.style?.background ?? undefined),
      }}
      title={hoverTitle}
      onMouseEnter={cardEnter}
      onMouseLeave={cardLeave}
    >
      {card}
      {isZone && isBoundaryKind(d.boundaryKind) && (
        <svg className="cv-boundary-outline" aria-hidden>
          <rect
            x="0"
            y="0"
            width="100%"
            height="100%"
            rx="10"
            fill="none"
            stroke={strokeColor}
            strokeWidth={selected ? 2.5 : 1.5}
            strokeDasharray={selected ? undefined : BOUNDARIES[d.boundaryKind].dash}
          />
        </svg>
      )}
      {outline && (
        <svg
          className="cv-node-outline"
          viewBox="0 0 200 100"
          preserveAspectRatio="none"
          aria-hidden
        >
          <path
            d={outline}
            fill={d.style?.background ?? 'none'}
            stroke={strokeColor}
            strokeWidth={selected ? 3 : 2}
            vectorEffect="non-scaling-stroke"
          />
        </svg>
      )}
      <NodeResizer
        isVisible={sizable}
        minWidth={80}
        minHeight={56}
        lineClassName="cv-resize-line"
        handleClassName="cv-resize-handle"
      />

      {/* A label is not something a cable plugs into. */}
      {!isText && (
        <>
          <Handle type="source" position={Position.Top} id="t" className="cv-handle" isConnectable={false} />
          {theme === BLUEPRINT_THEME && <OtherHandles />}
        </>
      )}

      {!isText && mark && (
        <span
          // Re-keying on status remounts the badge, which retriggers the CSS
          // pulse below. A state change gets a brief, cheap acknowledgement.
          key={status}
          className={`cv-status-badge cv-status-pulse${alarm ? '' : ' is-dot'}`}
          style={{ background: mark }}
          title={`${STATUS_LABEL[status]}${result ? ` — ${result}` : ''}`}
        >
          <span aria-hidden>{STATUS_GLYPH[status]}</span>
          <span className="cv-sr">{STATUS_LABEL[status]}</span>
        </span>
      )}

      {d.locked && (
        <span className="cv-lock" title={t('deviceNode.locked')} aria-label={t('deviceNode.locked')}>
          <ChromeIcon name="lock" size={12} />
        </span>
      )}
      {d.link && (
        <span
          className="cv-node-link nodrag nopan"
          title={d.link}
          aria-label={`Open ${d.link}`}
          role="button"
          onClick={(e) => {
            e.stopPropagation();
            openLink();
          }}
        >
          <ChromeIcon name="link" size={12} />
        </span>
      )}

      {d.starred && !isShape && <StarMark className="cv-card-star" />}
      <div className="cv-node-body">
        {!isShape && (
          <div className="cv-node-icon" style={{ color: d.style?.iconColor ?? color }}>
            {d.imageDataUrl ? (
              <img src={art} alt="" className="cv-node-image" />
            ) : theme === BLUEPRINT_THEME ? (
              <BlueprintGlyph kind={blueprintKind(d.deviceType, d.role, d.label)} type={d.deviceType} stacked={stacked} />
            ) : (
              <DeviceGlyph type={d.deviceType} stacked={stacked} solid={solid} color={d.style?.iconColor ?? color} />
            )}
          </div>
        )}
        <div className="cv-node-text" data-caption={isZone ? caption : undefined}>
          {/* What kind of area, and which one. */}
          {isZone && boundaryChip(d) && (
            <span
              className={`cv-boundary-chip${
                isBoundaryKind(d.boundaryKind) && boundaryIdProblem(d.boundaryKind, d.boundaryId) ? ' is-invalid' : ''
              }`}
            >
              {boundaryChip(d)}
            </span>
          )}
          <EditableLabel
            className="cv-node-label"
            style={cssOf(d.labelStyle)}
            multiline={d.deviceType === 'text' || d.deviceType === 'callout'}
            value={d.label}
            onCommit={(label) => rename(id, { label })}
            startEditing={editingNow}
            onStarted={() => beginEditing(null)}
          />
          {links > CROWDED_LINKS && !isText && !isShape && !isZone && (
            <div className="cv-node-links" data-region="node-links">{t('deviceNode.links', { count: links })}</div>
          )}
          {d.showDetails && !isText && (
            <div className="cv-node-detail">
              {primaryAddress && <div className="cv-mono">{primaryAddress}</div>}
              <div className="cv-node-status-line" style={{ color: failing ? amber : statusInk }}>
                {STATUS_LABEL[status]}
                {missedLabel
                  ? ` · ${missedLabel}`
                  : live?.lastRttMs != null && status !== 'down'
                    ? ` · ${live.lastRttMs < 1 ? '<1' : live.lastRttMs.toFixed(0)} ms`
                    : ''}
              </div>
              {d.maintenance && <div className="cv-node-maint">{t('deviceNode.inMaintenance')}</div>}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

// Not for where it stands or whether it is held: see lib/flowMemo.ts.
export const DeviceNode = memo(DeviceNodeInner, sameDeviceProps);
