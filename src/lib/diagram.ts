/**
 * Drawing the topology as an SVG, from the document model.
 *
 * The obvious implementation — serialise the live `.react-flow__viewport` —
 * produces a file that opens blank. React Flow lays nodes out as absolutely
 * positioned HTML `<div>`s inside that viewport; the only real SVG in there is
 * the edge layer. Wrapping HTML in an `<svg>` element and saving it yields a
 * document whose node markup no renderer will draw, and the failure is silent:
 * the file is valid SVG, the edges and title block appear, and every device is
 * missing.
 *
 * So the diagram is drawn here instead, from nodes, edges and statuses. That
 * costs a second implementation of the node's appearance, and buys three
 * things: the export works, it does not depend on what is currently mounted or
 * scrolled into view, and it is a pure function that can be tested without a
 * browser.
 */
import { textWidth, widthOnScreen } from './textWidth';
import { noteBlocks, plainLine } from './noteMarkdown';
import { inkMarkup, type InkStroke } from './ink';
import { backdropFills, fillAt, labelInkOn } from './backdrop';
import {
  SHEET_SECTION_TINT,
  sheetFor,
  type Sheet,
  canvasPalette,
  deviceColor,
  notePalette,
  statusColors,
  statusMark,
  type Ground,
  linkMarkColours,
} from '../theme';
import { blueprintGlyphMarkup, glyphMarkup } from './glyphSvg';
import {
  BLUEPRINT, BLUEPRINT_THEME, DOWN_STYLE, EDGE_ROLE_STYLE, FILE_INK, WAN_BOLT_PATH, starMarkup, blueprintCaps, blueprintKind, blueprintStroke,
  type CanvasTheme, type LinkEnd,
} from '../themes/blueprint-classic';
import { type Point, jumpPass, overPageLimit, withJumps } from './lineJumps';
import { MAX_EDGES_FOR_JUMPS } from '../components/edges/pathRegistry';
import { drawsStacked } from './stacked';
import { LABEL_LINE, centreLines, labelObstacles, labelSize, placeLabels, sceneOf, spotOf, type LabelShift, type LabelSpot } from './linkLabels';
import { pointAtFraction } from './pathMeasure';
import { printFriendly } from './printTheme';
import { obstaclesFor } from './avoidRoute';
import { linkPath } from './linkPath';
import { CLOUD_PATH, type LinkLayout, layoutLinks, outlineOf } from './linkLayout';
import { alignedX, fontStack, safeColour, sizeOf as textSizeOf, svgTextAttrs } from './textStyle';
import { BOUNDARIES, boundaryChip, boundaryTitle, isBoundaryKind } from './boundaries';
import { CAPTION_SIZE, captionPlace, type CaptionPlace } from './areaCaption';
import { capPath, capsFor, doubleStroke, strokeFor } from './linkStyle';
import { doublePath } from './doublePath';
import { lineColourOf } from './drawnLinks';
import { diagramLegend, legendLabel, type LegendEntry } from './diagramLegend';
import { layoutSheet } from './paper';
import { chipObstacles, layoutPortLabels, nameBlockHeight, ranksByStart, shortPortLabel, type PlacedPortLabel, type PortLabelLink, type PortLabelMode } from './portLabels';
import type { TopoEdge, TopoNode } from '../state/store';
import type {
  DeviceNodeData,
  HealthStatus,
  LinkData,
  NoteNodeData,
  ProjectMeta,
} from '../types/domain';
import { SHAPE_DEVICE_TYPES, STATUS_GLYPH, STATUS_LABEL } from '../types/domain';
import { stackLevels } from './drawOrder';
import { foldsOf, worstStatus } from './bundles';
import { t } from '../i18n';
import { formatDay, formatTime, type SheetTime } from './timeFormat';
import { foldOpening, overlayColours, overlaySvg } from './diagnosisOverlay';
import type { DiagnoseReport } from './ipc';

/** Default node box, matching what the palette and samples create. */
const NODE_W = 176;
const NODE_H = 96;
const PAD = 48;
const HEADER_H = 86;


/**
 * What the exported sheet is painted on.
 *
 * The export used to be dark whatever the operator was working on, so a
 * diagram drawn for a document came out as a black rectangle in the middle of
 * a white page. It now follows the ground on screen, which also means the
 * colours are the ones that were chosen against that ground.
 */

const round2 = (n: number) => Math.round(n * 100) / 100;
const round4 = (n: number) => Math.round(n * 10000) / 10000;

/** An edge id as something an `id` attribute and a `url(#…)` can both carry. */
function cssId(id: string): string {
  return id.replace(/[^A-Za-z0-9_-]/g, '_');
}


export interface DiagramInput {
  meta: ProjectMeta;
  nodes: TopoNode[];
  edges: TopoEdge[];
  /** Status per node id. Resolved by the caller so this stays pure. */
  nodeStatus: (id: string) => HealthStatus;
  /** Status per edge id. */
  linkStatus: (id: string) => HealthStatus;
  includeTitleBlock: boolean;
  /** The legend of what the links are drawn as, as the canvas shows it.
   *  On unless the page hides it. */
  legend?: boolean;
  /** Mirrors the canvas setting, so the file matches the screen. */
  nodeStyle?: 'glyph' | 'card';
  /** Which ground the diagram is drawn on. The export follows it, so a
   *  diagram prepared for a document does not come out as a black rectangle
   *  in the middle of a white page. */
  ground?: Ground;
  /** The sheet to place the diagram on. Absent means the file is sized to the
   *  diagram, which is right for the screen and wrong for a document. */
  page?: { width: number; height: number; margin?: number };
  /** Render exactly this rect — the on-screen page — rather than shrink-wrap
   *  the content. What you see on the sheet is what the file holds. */
  sheetRect?: { x: number; y: number; w: number; h: number };
  /** One sheet of a multi-sheet export: the diagram-space rectangle
   *  this sheet shows, at full size. The drawing is clipped to it so a device
   *  straddling two sheets is not drawn whole on both. */
  tile?: { x: number; y: number; w: number; h: number };
  /** Hops where links cross. Mirrors the page's canvas setting, so
   *  the file matches the screen; on unless it is turned off. */
  lineJumps?: boolean;
  /** When port labels show, as the project draws them. A picture cannot be
   *  pointed at: only `always` (the default) writes them into the file. */
  portLabels?: PortLabelMode;
  /** Outline or solid device glyphs, as the page draws them. */
  glyphVariant?: 'outline' | 'solid';
  /** Parallel links folded into one line labelled with their count, as
   *  the page draws them. A picture cannot open a fold; a file meant to be
   *  edited is never given this. */
  foldParallel?: boolean;
  /** The folds opened by hand on the canvas, by fold id: drawn link by
   *  link, as they are on the screen. */
  openFolds?: ReadonlySet<string>;
  /** Print-friendly: greys on white, whatever the ground. */
  print?: boolean;
  /** The canvas theme, so the file is drawn as the screen is. Blueprint
   *  Classic is drawn on white with its own art, link colours and a title
   *  block along the foot of the sheet. */
  theme?: CanvasTheme;
  /** Freehand ink to draw over the diagram, when it is shown. */
  ink?: InkStroke[];
  /** Injected so the output is deterministic in tests. */
  now?: Date;
  /** How the sheet's own dates are written: the Times setting. A sheet
   *  drawn with none uses the 24-hour clock in the machine's zone. */
  timeFormat?: SheetTime;
  /** Which page this is, for Blueprint Classic's title block. */
  pageInfo?: { name: string; index: number; count: number };
  /** Wrap each object in `<g data-node="id">`, for a page that lets
   *  them be clicked. Off for files, which have no use for it. */
  tagNodes?: boolean;
  /** A diagnosis drawn over the page as the map draws it, with the rest
   *  faded. Only when given: an export draws one only while it is shown on
   *  the map, or for the map page of a diagnosis's own report. The report
   *  is read, never written into the drawing's document. */
  diagnosis?: DiagnoseReport | null;
}

function esc(s: string): string {
  return String(s).replace(/[&<>"']/g, (c) =>
    ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c] ?? c,
  );
}

/**
 * Cuts text to what fits in `width` pixels.
 *
 * SVG `<text>` neither wraps nor ellipsizes, so a long hostname would run
 * across the neighbouring device. Measuring properly needs a canvas and a
 * loaded font; the average advance of the UI face at these sizes is close
 * enough to 0.55em that a character count gets the same result without either.
 */
export function fit(text: string, width: number, fontSize: number): string {
  const max = Math.max(1, Math.floor(width / (fontSize * 0.55)));
  return text.length <= max ? text : `${text.slice(0, Math.max(1, max - 1))}…`;
}

export { textWidth };

/**
 * `text` on as many lines as it takes to stay within `width`, broken at its
 * spaces as the canvas breaks it; a single word wider than the line is
 * broken where the line ends.
 */
export function wrapText(
  text: string,
  width: number,
  fontSize: number,
  bold = false,
  widthOf: (t: string) => number = (t) => textWidth(t, fontSize, bold),
): string[] {
  const lines: string[] = [];
  let line = '';
  const fits = (t: string) => widthOf(t) <= width;
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const joined = line ? `${line} ${word}` : word;
    if (fits(joined)) {
      line = joined;
      continue;
    }
    if (line) lines.push(line);
    line = word;
    // A word that is a line and more by itself.
    while (!fits(line) && line.length > 1) {
      let cut = line.length - 1;
      while (cut > 1 && !fits(line.slice(0, cut))) cut--;
      lines.push(line.slice(0, cut));
      line = line.slice(cut);
    }
  }
  lines.push(line);
  return lines;
}

/**
 * How much of a note's width its lines are wrapped to. The widths above are
 * the window's own face; a file opened where the sans face is a wider one
 * (most Linux desktops) would run each full line past the note's edge. The
 * rest of the width, with the note's own padding, is the room for that.
 */
const NOTE_WRAP = 0.92;

/** A glyph's name is no wider than this on the canvas, and goes onto another
 *  line there when it is. */
const NAME_MAX = 190;
/** No name is written on more lines than this; the last is cut. */
const NAME_LINES = 4;
const NAME_LINE = 1.35;

/** A glyph's name as the lines it is written on. */
function glyphNameLines(d: DeviceNodeData): string[] {
  const fs = textSizeOf(d.labelStyle, 12);
  const all = wrapText(d.label ?? '', NAME_MAX, fs, true);
  if (all.length <= NAME_LINES) return all;
  return [...all.slice(0, NAME_LINES - 1), fit(all.slice(NAME_LINES - 1).join(' '), NAME_MAX, fs)];
}

/**
 * Text that knocks out what lies behind it: a line under the text in the
 * colour of what the text stands on, as the canvas's own halo does. Drawn
 * first by `paint-order`, so the letters keep their weight.
 */
function halo(colour: string): string {
  return ` paint-order="stroke" stroke="${colour}" stroke-width="3" stroke-linejoin="round"`;
}

/** The export's glyph icon: this wide, this far below the node's top, the
 *  name beneath it — `nodeMarkup` draws it and `anchor` meets it. */
export const GLYPH_ICON = 46;
export const GLYPH_ICON_TOP = 4;
/** A card's glyph: this wide, this far in from its left, centred down it. */
export const CARD_ICON = 30;
export const CARD_ICON_LEFT = 10;

/** Where a glyph's name block ends in the export, for the port
 *  chips to clear; null for anything not drawn as a glyph. */
function nameBottomOf(n: TopoNode, nodeStyle: 'glyph' | 'card'): number | null {
  if (!drawnRound(n, nodeStyle)) return null;
  const d = n.data as DeviceNodeData;
  const primary = (d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '') !== d.label
    && Boolean(d.addresses?.length);
  let bottom = n.position.y + GLYPH_ICON_TOP + GLYPH_ICON + 14 + 3;
  // Each further line of a wrapped name.
  bottom += (glyphNameLines(d).length - 1) * textSizeOf(d.labelStyle, 12) * NAME_LINE;
  if (d.showDetails) bottom += (primary ? 13 : 0) + 13 + (d.maintenance ? 13 : 0);
  return bottom;
}

export function sizeOf(n: TopoNode): { w: number; h: number } {
  const m = n as { width?: number; height?: number; measured?: { width?: number; height?: number } };
  return {
    w: m.width ?? m.measured?.width ?? NODE_W,
    h: m.height ?? m.measured?.height ?? NODE_H,
  };
}

/** Whether a node is drawn as a round glyph rather than a box — the same
 *  test `LiveEdge` makes, so an exported link meets a shape exactly where the
 *  canvas draws it meeting it. */
function drawnRound(n: TopoNode, nodeStyle: 'glyph' | 'card'): boolean {
  if (nodeStyle !== 'glyph' || n.type !== 'device') return false;
  return !SHAPE_DEVICE_TYPES.has((n.data as DeviceNodeData).deviceType);
}

/** The device glyph, as markup, tinted and placed. */
function iconMarkup(
  type: DeviceNodeData['deviceType'],
  color: string,
  x: number,
  y: number,
  size: number,
  stacked = false,
  solid = false,
): string {
  // The glyphs are authored on a 24x24 grid with stroke="currentColor"; a
  // nested <svg> scales one without touching its paths.
  return glyphMarkup(type, color, stacked, solid).replace(
    '<svg ',
    `<svg x="${x}" y="${y}" width="${size}" height="${size}" `,
  );
}

function nodeMarkup(
  n: TopoNode,
  status: HealthStatus,
  nodeStyle: 'glyph' | 'card',
  sheet: Sheet,
  glyphVariant: 'outline' | 'solid' = 'outline',
  /** Ink for the name and the address where the sheet's own would not read:
   *  on a filled shape the device stands on, or on a shape's own fill. */
  labelInk?: { ink: string; muted: string } | null,
  /** What a glyph's name stands on, for its halo: the filled shape under
   *  it, or the sheet. */
  under?: string,
  /** Drawn in Blueprint Classic. */
  bp = false,
  /** Where an area says its name in it. */
  caption: CaptionPlace = 'bottom-left',
): string {
  const { w, h } = sizeOf(n);
  const { x, y } = n.position;
  // The page's variant unless the device sets its own.
  const solidOf = (d: DeviceNodeData) => (d.style?.glyphVariant ?? glyphVariant) === 'solid';

  if (n.type === 'note') {
    const d = n.data as NoteNodeData;
    const fs = bp ? 9 : d.fontSize || 12;
    // The same Markdown reading the note itself draws from, wrapped to the
    // note's width as the note wraps it. Each line used to be cut to the
    // width instead, so most of a note of sentences was three dots.
    const inner = Math.max(fs * 2, (w - 22) * NOTE_WRAP);
    const rows: { text: string; bold: boolean; dx: number }[] = [];
    const write = (text: string, bold: boolean, marker = '') => {
      // What follows a bullet, a number or a tick hangs beside its text.
      const hang = marker ? textWidth(marker, fs, bold) : 0;
      wrapText(text.slice(marker.length), Math.max(fs * 2, inner - hang), fs, bold).forEach((line, i) =>
        rows.push({ text: i === 0 ? marker + line : line, bold, dx: i === 0 ? 0 : hang }),
      );
    };
    if (d.title) write(d.title, true);
    for (const b of noteBlocks(d.body)) {
      const { text, bold } = plainLine(b);
      const marked = b.kind === 'bullet' || b.kind === 'check' || b.kind === 'number' || b.kind === 'quote';
      write(text, bold, marked ? text.slice(0, text.indexOf(' ') + 1) : '');
    }
    // The note scrolls on the canvas when its text is taller than it is.
    // Paper does not: what fits is written, and the last line says there
    // is more.
    const room = Math.max(1, Math.floor((h - 18) / (fs * 1.5)));
    const lines = rows.slice(0, room);
    if (rows.length > room) {
      const last = lines[room - 1]!;
      let kept = last.text;
      while (kept.length > 1 && textWidth(`${kept}…`, fs, last.bold) > inner - last.dx) kept = kept.slice(0, -1);
      lines[room - 1] = { ...last, text: `${kept.trimEnd()}…` };
    }
    const ink = bp
      ? { text: BLUEPRINT.text, background: BLUEPRINT.canvas, border: BLUEPRINT.annotation }
      : notePalette(d.variant ?? 'plain', 'light');
    const family = fontStack(d.font);
    const face = family ? ` font-family="${family}"` : '';
    const body = lines
      .map(({ text, bold, dx }, i) => {
        // A line that is nearly the note's width is held to the width it
        // was measured at: in a wider face than the window's it would run
        // past the note's edge, and a viewer narrows it to this instead.
        const measured = textWidth(text, fs, bold);
        const held = measured >= (inner - dx) * 0.8 ? ` textLength="${round2(measured)}" lengthAdjust="spacingAndGlyphs"` : '';
        return `<text x="${round2(x + 11 + dx)}" y="${y + 18 + i * fs * 1.5}" fill="${esc(d.textColor ?? ink.text)}" font-size="${fs}"${face}${bold ? ' font-weight="700"' : ''}${held}>${esc(text)}</text>`;
      })
      .join('');
    if (bp) {
      // An annotation: a dashed outline, the colours the theme gives it.
      return `<g><rect x="${x}" y="${y}" width="${w}" height="${h}" rx="4" fill="${ink.background}" stroke="${ink.border}" stroke-width="1" stroke-dasharray="4 3"/>${body}</g>`;
    }
    return `<g><rect x="${x}" y="${y}" width="${w}" height="${h}" rx="8" fill="${esc(d.background ?? ink.background)}" stroke="${esc(d.borderColor ?? ink.border)}" stroke-width="1.5"/>${body}</g>`;
  }

  const d = n.data as DeviceNodeData;
  // The same rule the canvas uses: what a device is, until something is
  // watching it.
  const color = deviceColor(d.deviceType, sheet.ground);
  const mark = statusMark(status, sheet.ground);
  const alarm = status === 'warning' || status === 'down';
  // Health, not the device's own paint — a blue switch must not read as
  // though blue said something about its state.
  const statusInk = status === 'unknown' ? sheet.inkDim : statusColors(sheet.ground)[status];
  const border = d.style?.border ?? color;
  const bg = d.style?.background ?? sheet.surface;
  const isShape = SHAPE_DEVICE_TYPES.has(d.deviceType);
  const isText = d.deviceType === 'text';
  // A device drawn as a card stands on its own card, whatever is behind it.
  const inked = nodeStyle === 'glyph' || isShape ? labelInk : null;
  const nameInk = inked?.ink ?? sheet.ink;
  const addressInk = inked?.muted ?? sheet.inkDim;
  // Not written again under a name that is the address itself, as the
  // canvas leaves it out there.
  const address = d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '';
  const primary = address === d.label ? '' : address;

  // The glyph presentation: symbol on top, name beneath, no box. Mirrors
  // DeviceNode so the exported diagram is the one on screen.
  if (nodeStyle === 'glyph' && !isShape && !isText) {
    const size = GLYPH_ICON;
    const cx = x + w / 2;
    const iconY = y + GLYPH_ICON_TOP;
    const parts: string[] = [
      d.imageDataUrl
        ? `<image x="${cx - size / 2}" y="${iconY}" width="${size}" height="${size}" href="${esc(d.imageDataUrl)}" preserveAspectRatio="xMidYMid meet"/>`
        : bp
          ? blueprintGlyphMarkup(d.deviceType, blueprintKind(d.deviceType, d.role, d.label), drawsStacked(d)).replace(
              '<svg ',
              `<svg x="${cx - size / 2}" y="${iconY}" width="${size}" height="${size}" `,
            )
          : iconMarkup(d.deviceType, d.style?.iconColor ?? color, cx - size / 2, iconY, size, drawsStacked(d), solidOf(d)),
    ];
    // Status beside the glyph, as on screen: a ring and a badge at the
    // bottom right for warning and down, a dot for healthy, nothing for a
    // device nobody has checked.
    if (mark && alarm && bp) {
      // The theme's alarm: a square outline and a small dot at the top right,
      // red when down; a warning keeps its own colour.
      const ring = status === 'down' ? BLUEPRINT.alarm : mark;
      parts.push(
        `<rect x="${cx - size / 2 - 3}" y="${iconY - 3}" width="${size + 6}" height="${size + 6}" fill="none" stroke="${ring}" stroke-width="2"/>` +
          `<circle cx="${cx + size / 2 + 3}" cy="${iconY - 3}" r="3" fill="${ring}"/>`,
      );
    } else if (mark && alarm) {
      parts.push(
        `<rect x="${cx - size / 2 - 6}" y="${iconY - 6}" width="${size + 12}" height="${size + 12}" rx="${(size + 12) / 2}" fill="none" stroke="${mark}" stroke-width="3" opacity="0.9"/>` +
          `<g><circle cx="${cx + size / 2 - 2}" cy="${iconY + size - 4}" r="7.5" fill="${mark}" stroke="${sheet.paper}" stroke-width="2"/>` +
          `<text x="${cx + size / 2 - 2}" y="${iconY + size - 0.5}" text-anchor="middle" fill="${sheet.onStatus}" font-size="9" font-weight="700">${esc(STATUS_GLYPH[status])}</text></g>`,
      );
    } else if (mark) {
      parts.push(`<circle cx="${cx + size / 2 - 2}" cy="${iconY + size - 4}" r="4" fill="${mark}" stroke="${sheet.paper}" stroke-width="1.5"/>`);
    }

    // A starred device: the star at the glyph's top right, as on screen.
    if (d.starred) parts.push(starMarkup(cx + size / 2 + 3, iconY - 1));

    let ty = iconY + size + 14;
    // Text may be wider than the node box, exactly as on screen.
    const textW = Math.max(w, 170);
    // The name as it is styled on the canvas.
    const fs = bp ? 10.5 : textSizeOf(d.labelStyle, 12);
    const at = alignedX(d.labelStyle?.align, cx, textW);
    // On as many lines as the canvas writes it on. It was cut to one, and a
    // name with its AS number or its role after it lost the end of it.
    const written = glyphNameLines(d);
    // With the halo it has on the canvas: a link that leaves a device
    // downward runs through its name, and is cut behind the letters there.
    // A name given a background of its own stands on that instead.
    const knock = halo(under ?? sheet.paper);
    const nameHalo = safeColour(d.labelStyle?.background) ? '' : knock;
    written.forEach((nameText, i) => {
      if (bp) {
        // Bold capitals, tight lines, a halo in the sheet's white.
        const lineY = round2(ty + i * fs * 1.05);
        parts.push(`<text x="${at.x}" y="${lineY}" text-anchor="${at.anchor}" fill="${BLUEPRINT.text}" font-size="${fs}" font-weight="700"${halo(BLUEPRINT.canvas)}>${esc(nameText.toUpperCase())}</text>`);
        return;
      }
      const lineY = round2(ty + i * fs * NAME_LINE);
      parts.push(
        labelBackground(d.labelStyle, at, lineY, nameText, fs) +
          `<text x="${at.x}" y="${lineY}" text-anchor="${at.anchor}"${svgTextAttrs(d.labelStyle, { size: fs, fill: nameInk, weight: 600 })}${nameHalo}>${esc(nameText)}</text>`,
      );
    });
    ty = round2(ty + (written.length - 1) * fs * NAME_LINE);
    if (d.showDetails) {
      if (primary) {
        ty += 13;
        parts.push(
          `<text x="${cx}" y="${ty}" text-anchor="middle" fill="${addressInk}" font-size="10" font-family="ui-monospace, SFMono-Regular, Menlo, monospace"${knock}>${esc(fit(primary, textW, 10))}</text>`,
        );
      }
      // A third line only when there is something to say.
      if (alarm) {
        ty += 13;
        parts.push(
          `<text x="${cx}" y="${ty}" text-anchor="middle" fill="${statusInk}" font-size="10" font-weight="600"${knock}>${esc(STATUS_LABEL[status])}</text>`,
        );
      }
      if (d.maintenance) {
        ty += 13;
        parts.push(
          `<text x="${cx}" y="${ty}" text-anchor="middle" fill="${statusColors(sheet.ground).maintenance}" font-size="10">In maintenance</text>`,
        );
      }
    }
    return `<g>${parts.join('')}</g>`;
  }

  // A section is an area, not a device: it carries its name in the corner,
  // has no health of its own, and everything else stands inside it.
  if (d.deviceType === 'zone' && bp) {
    // An area in the theme: a dashed boundary, no fill, its title large and
    // bold in the corner the canvas has it in.
    const title = boundaryTitle(d);
    const atRight = caption.endsWith('right');
    const ty = caption === 'above' ? y - 7 : caption.startsWith('top') ? y + 18 : y + h - 9;
    return (
      `<g><rect x="${x}" y="${y}" width="${w}" height="${h}" fill="none" stroke="${BLUEPRINT.boundary}" stroke-width="2.5" stroke-dasharray="8 6"/>` +
      (title ? `<text x="${atRight ? x + w - 10 : x + 10}" y="${ty}"${atRight ? ' text-anchor="end"' : ''} fill="${BLUEPRINT.text}" font-size="${CAPTION_SIZE}" font-weight="700">${esc(fit(title, w - 20, CAPTION_SIZE).toUpperCase())}</text>` : '') +
      `</g>`
    );
  }
  if (d.deviceType === 'zone') {
    const tint = SHEET_SECTION_TINT[sheet.ground];
    // A logical boundary leads with its chip and has its own dash.
    const chip = boundaryChip(d);
    const title = [chip, d.label].filter(Boolean).join('  ');
    const label = title ? esc(fit(title, w - 30, 12)) : '';
    const dash = isBoundaryKind(d.boundaryKind) ? BOUNDARIES[d.boundaryKind].dash : '6 4';
    return (
      // fill-opacity rather than an eight-digit hex: SVG 1.1 has no alpha in a
      // colour literal, and a renderer that does not understand one falls back
      // to black — which drew the section as a solid slab over its contents.
      `<g><rect x="${x}" y="${y}" width="${w}" height="${h}" rx="10" fill="${tint}" fill-opacity="0.05" ` +
      `stroke="${tint}" stroke-width="1.5" stroke-dasharray="${dash}"/>` +
      (label
        ? `<rect x="${x}" y="${y}" width="${Math.min(w, label.length * 7 + 20)}" height="21" rx="4" fill="${tint}" fill-opacity="0.14"/>` +
          `<text x="${x + 10}" y="${y + 15}" fill="${sheet.ink}" font-size="12" font-weight="600">${label}</text>`
        : '') +
      `</g>`
    );
  }

  let box: string;
  if (d.deviceType === 'circle') {
    box = `<ellipse cx="${x + w / 2}" cy="${y + h / 2}" rx="${w / 2}" ry="${h / 2}" fill="${esc(bg)}" stroke="${esc(border)}" stroke-width="1.5"/>`;
  } else if (d.deviceType === 'diamond') {
    // The node's box turned a quarter of a right angle about its centre, as
    // the canvas draws it — and as links meet it.
    const cx = x + w / 2;
    const cy = y + h / 2;
    const r = Math.SQRT1_2;
    const turned = (u: number, v: number) => `${round2(cx + (u - v) * r)},${round2(cy + (u + v) * r)}`;
    const pts = [turned(-w / 2, -h / 2), turned(w / 2, -h / 2), turned(w / 2, h / 2), turned(-w / 2, h / 2)].join(' ');
    box = `<polygon points="${pts}" fill="${esc(bg)}" stroke="${esc(border)}" stroke-width="1.5"/>`;
  } else if (d.deviceType === 'cloud') {
    // Drawn in a 200x100 box and stretched, exactly as the node does it — a
    // border and a radius cannot make a cloud.
    const sx = w / 200;
    const sy = h / 100;
    box =
      `<g transform="translate(${x},${y}) scale(${sx},${sy})">` +
      `<path d="${CLOUD_PATH}" fill="${esc(bg)}" stroke="${esc(border)}" ` +
      `stroke-width="1.5" vector-effect="non-scaling-stroke"/></g>`;
  } else if (isText) {
    box = '';
  } else {
    const rx = d.deviceType === 'rounded' ? 16 : 8;
    box = `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${rx}" fill="${esc(bg)}" stroke="${esc(border)}" stroke-width="1.5"/>`;
  }

  // Layout mirrors the node component: glyph on the left, text beside it,
  // centred when there is no glyph to sit next to.
  const iconSize = CARD_ICON;
  const showIcon = !isShape;
  const textX = showIcon ? x + CARD_ICON_LEFT + iconSize + 9 : x + w / 2;
  const anchorAttr = showIcon ? '' : ' text-anchor="middle"';
  const detail = d.showDetails && !isText;
  const primaryAddress = primary;
  const textW = showIcon ? w - (10 + iconSize + 9) - 10 : w - 16;

  // Vertical centring of the whole text block, so a node without details is
  // not top-heavy the way a fixed baseline would make it.
  // A text box or a callout keeps its line breaks and is broken where the
  // canvas breaks it, and all of it is written: it was cut to one line of
  // its box, and the drawing that was sent said "Cutover on Saturd…".
  const multiline = d.deviceType === 'text' || d.deviceType === 'callout';
  const nameSize = textSizeOf(d.labelStyle, 12);
  const label = bp && multiline ? d.label.toUpperCase() : d.label;
  const weight = d.labelStyle?.bold || bp ? 700 : d.deviceType === 'callout' ? 500 : 600;
  const boxW = w - (d.deviceType === 'callout' ? 20 : 23) - (safeColour(d.labelStyle?.background) ? 8 : 0);
  const widthOf = (s: string) => widthOnScreen(s, nameSize, weight, d.labelStyle?.italic, bp ? BLUEPRINT.font : fontStack(d.labelStyle?.font));
  const nameLines = multiline ? label.split('\n').flatMap((line) => wrapText(line, boxW, nameSize, true, widthOf)) : [label];
  const nameStep = Math.round(nameSize * 1.3);
  const rows = 1 + (detail ? (primaryAddress ? 1 : 0) + 1 + (d.maintenance ? 1 : 0) : 0);
  const blockH = 12 + (nameLines.length - 1) * nameStep + (rows - 1) * 14;
  let ty = y + h / 2 - blockH / 2 + 11;

  const parts: string[] = [box];
  // A starred device: the star on the card's top right corner, as on screen.
  if (d.starred && !isShape && !isText) parts.push(starMarkup(x + w - 2, y + 2));
  if (showIcon) {
    parts.push(
      d.imageDataUrl
        ? `<image x="${x + 10}" y="${y + h / 2 - iconSize / 2}" width="${iconSize}" height="${iconSize}" href="${esc(d.imageDataUrl)}" preserveAspectRatio="xMidYMid meet"/>`
        : iconMarkup(d.deviceType, d.style?.iconColor ?? color, x + 10, y + h / 2 - iconSize / 2, iconSize, drawsStacked(d), solidOf(d)),
    );
  }
  // The name as it is styled. A plain shape's text is centred in it, so
  // alignment moves it; beside an icon it keeps its place.
  // A text box's stands at its left, as on the canvas, unless it was moved.
  const nameAt = showIcon
    ? { x: textX, anchor: 'start' as const }
    : multiline
      ? alignedX(d.labelStyle?.align ?? 'left', textX, boxW)
      : alignedX(d.labelStyle?.align, textX, textW);
  nameLines.forEach((line, i) => {
    if (i > 0) ty += nameStep;
    const nameLine = multiline ? line : fit(line, textW, nameSize);
    parts.push(
      labelBackground(d.labelStyle, nameAt, ty, nameLine, nameSize) +
        `<text x="${nameAt.x}" y="${ty}"${showIcon ? anchorAttr : ` text-anchor="${nameAt.anchor}"`}${svgTextAttrs(d.labelStyle, { size: nameSize, fill: nameInk, weight: multiline ? weight : 600 })}>${esc(nameLine)}</text>`,
    );
  });
  if (detail) {
    if (primaryAddress) {
      ty += 14;
      parts.push(
        `<text x="${textX}" y="${ty}"${anchorAttr} fill="${addressInk}" font-size="10" font-family="ui-monospace, SFMono-Regular, Menlo, monospace">${esc(fit(primaryAddress, textW, 10))}</text>`,
      );
    }
    ty += 14;
    parts.push(
      `<text x="${textX}" y="${ty}"${anchorAttr} fill="${statusInk}" font-size="10" font-weight="600">${esc(STATUS_LABEL[status])}</text>`,
    );
    if (d.maintenance) {
      ty += 14;
      parts.push(
        `<text x="${textX}" y="${ty}"${anchorAttr} fill="${statusColors(sheet.ground).maintenance}" font-size="10">In maintenance</text>`,
      );
    }
  }

  if (!isText && mark && alarm) {
    // Status is never carried by colour alone; the badge repeats it as a glyph.
    parts.push(
      `<g><circle cx="${x + w}" cy="${y + h}" r="8.5" fill="${mark}" stroke="${sheet.paper}" stroke-width="2"/>` +
        `<text x="${x + w}" y="${y + h + 3.5}" text-anchor="middle" fill="${sheet.onStatus}" font-size="10" font-weight="700">${esc(STATUS_GLYPH[status])}</text></g>`,
    );
  } else if (!isText && mark) {
    parts.push(`<circle cx="${x + w}" cy="${y + h}" r="4.5" fill="${mark}" stroke="${sheet.paper}" stroke-width="1.5"/>`);
  }

  return `<g>${parts.join('')}</g>`;
}

/** A styled label's background, sized to its text. */
function labelBackground(
  t: DeviceNodeData['labelStyle'],
  at: { x: number; anchor: 'start' | 'middle' | 'end' },
  baseline: number,
  text: string,
  size: number,
): string {
  const fill = safeColour(t?.background);
  if (!fill) return '';
  const w = text.length * size * 0.58 + 8;
  const left = at.anchor === 'start' ? at.x - 4 : at.anchor === 'end' ? at.x - w + 4 : at.x - w / 2;
  return `<rect x="${left}" y="${baseline - size}" width="${w}" height="${size + 5}" rx="3" fill="${fill}"/>`;
}

/** The page's link layout for an export: one pass per set of nodes, shared
 *  by every link drawn from it. */
const exportLayouts = new WeakMap<Map<string, TopoNode>, { edges: readonly TopoEdge[]; nodeStyle: string; outlines: ExportOutlines; layout: Map<string, LinkLayout> }>();

/** What a drawn shape's links meet: the outline drawn for it, as on the
 *  canvas and in a drawing export, or its box, for a format that draws every
 *  shape as its box (Visio). */
export type ExportOutlines = 'drawn' | 'box';

export function exportLayout(nodes: Map<string, TopoNode>, edges: readonly TopoEdge[], nodeStyle: 'glyph' | 'card', outlines: ExportOutlines = 'drawn'): Map<string, LinkLayout> {
  const hit = exportLayouts.get(nodes);
  if (hit && hit.edges === edges && hit.nodeStyle === nodeStyle && hit.outlines === outlines) return hit.layout;
  const all = [...nodes.values()];
  const layout = layoutLinks(all, edges, {
    // The ring round the icon the export draws (GLYPH_ICON wide,
    // GLYPH_ICON_TOP below the box's top); a box for everything else.
    shapeOf: (n) => {
      const { w, h } = sizeOf(n as TopoNode);
      const { x, y } = n.position;
      if (drawnRound(n as TopoNode, nodeStyle)) {
        return { x: x + w / 2 - GLYPH_ICON / 2, y: y + GLYPH_ICON_TOP, w: GLYPH_ICON, h: GLYPH_ICON, round: true };
      }
      // A circle, a diamond, a rounded box or a cloud is met on the outline
      // drawn for it, as on the canvas.
      const outline = n.type === 'device' && outlines === 'drawn' ? outlineOf((n.data as DeviceNodeData).deviceType) : 'box';
      return { x, y, w, h, round: false, ...(outline === 'box' ? {} : { outline }) };
    },
    // A hand-placed end is saved against the node's own box, and read as a
    // bearing from its centre: the glyph is drawn smaller than the box and
    // nearer its top, and the end leaves it at the angle the canvas has.
    anchorBoxOf: (n) => ({ x: n.position.x, y: n.position.y, ...sizeOf(n as TopoNode) }),
    obstacles: () => obstaclesFor(all),
  });
  exportLayouts.set(nodes, { edges, nodeStyle, outlines, layout });
  return layout;
}

/** Where a link runs in the export — its two ends and its plain path, before
 *  any hop. The same layout and the same path builder the canvas draws
 *  with, so an exported link meets its devices where the canvas shows it.
 *  `corners` is the run through its corners, ends included, before any
 *  corner is rounded; null for a curve, which only its path describes. */
export function linkGeometry(e: TopoEdge, nodes: Map<string, TopoNode>, nodeStyle: 'glyph' | 'card', siblings?: readonly TopoEdge[], outlines: ExportOutlines = 'drawn') {
  const lay = exportLayout(nodes, siblings ?? [e], nodeStyle, outlines).get(e.id);
  if (!lay) return null;
  const data = (e.data ?? {}) as LinkData;
  const drawn = linkPath(data.pathType, lay, data.waypoints ?? [], data.curvature);
  const { path, labelX, labelY } = drawn;
  const corners = drawn.corners?.map((p) => ({ x: p.x, y: p.y })) ?? null;
  return { a: lay.s, b: lay.t, path, labelX, labelY, corners };
}

/** Where a link's centre label would be written, and its size: the same
 *  answer the canvas works from. */
function centreSpot(e: TopoEdge, nodes: Map<string, TopoNode>, nodeStyle: 'glyph' | 'card', siblings?: readonly TopoEdge[]): LabelSpot | null {
  const lay = exportLayout(nodes, siblings ?? [e], nodeStyle).get(e.id);
  if (!lay) return null;
  const src = nodes.get(e.source);
  return spotOf(e.id, (e.data ?? {}) as LinkData, lay, src ? nameBottomOf(src, nodeStyle) : null);
}

/**
 * Where every port label on the page is written: the canvas's own
 * placement, at the labels' own size (a file is read at 100 %), on the
 * paths the export draws, kept off the shapes it draws: a glyph's icon
 * with its ring and the name under it, a card's or a shape's box; off the
 * labels on the middle of the links; and off every line but their own.
 */
function exportPortLabels(
  drawnEdges: readonly TopoEdge[],
  nodes: readonly TopoNode[],
  byId: Map<string, TopoNode>,
  nodeStyle: 'glyph' | 'card',
  siblings: readonly TopoEdge[],
  /** The labels on the middle of the links, where they are written. */
  labels: readonly { x: number; y: number; w: number; h: number }[],
): Map<string, PlacedPortLabel> {
  const paths = drawnEdges.flatMap((e) => {
    const g = linkGeometry(e, byId, nodeStyle, siblings);
    return g ? [{ e, path: g.path }] : [];
  });
  const ranks = ranksByStart(paths.map(({ e, path }) => ({ id: e.id, path })));
  const links: PortLabelLink[] = paths.map(({ e, path }) => {
    const data = (e.data ?? {}) as LinkData;
    const centre = centreLines(data);
    const end = (id: string, label: string | undefined, at: number | undefined) => {
      const n = byId.get(id);
      return { text: label ? shortPortLabel(label) : undefined, at, nameBottom: n ? nameBottomOf(n, nodeStyle) : null };
    };
    return {
      id: e.id,
      path,
      rank: ranks.get(e.id) ?? 0,
      centreW: centre.length ? labelSize(centre).w + 4 : 0,
      source: end(e.source, data.sourcePortLabel, data.sourcePortAt),
      target: end(e.target, data.targetPortLabel, data.targetPortAt),
    };
  });
  const obstacles = chipObstacles(
    nodes.map((n) => {
      const { w, h } = sizeOf(n);
      const { x, y } = n.position;
      const zone = n.type === 'device' && (n.data as DeviceNodeData).deviceType === 'zone';
      if (!drawnRound(n, nodeStyle)) return { x, y, w, h, round: false, zone };
      const top = y + GLYPH_ICON_TOP;
      const bottom = nameBottomOf(n, nodeStyle) ?? top + GLYPH_ICON;
      return {
        x: x + w / 2 - GLYPH_ICON / 2, y: top, w: GLYPH_ICON, h: GLYPH_ICON, round: true,
        nameH: bottom - (top + GLYPH_ICON), label: (n.data as DeviceNodeData).label ?? '',
      };
    }),
  );
  return layoutPortLabels(links, [...obstacles, ...labels]);
}

function edgeMarkup(
  e: TopoEdge,
  nodes: Map<string, TopoNode>,
  status: HealthStatus,
  sheet: Sheet,
  nodeStyle: 'glyph' | 'card',
  /** Draws the hops into the path; absent draws it plain. */
  hop?: (path: string) => string,
  /** Every link on the page, for the lane among those joining the same pair. */
  siblings?: readonly TopoEdge[],
  /** The filled shape a point lies on, if any: its label is inked for it. */
  fillUnder?: (x: number, y: number) => string | undefined,
  /** How far this link's label is written from its place, to lie on nothing
   *  it keeps off. */
  shift: LabelShift = { dx: 0, dy: 0 },
  /** Drawn in Blueprint Classic. */
  bp = false,
  /** On a line that stands for several links of the same cable: how many,
   *  as written (`3 links`). */
  count?: string,
  /** Whether the port labels are written: a picture cannot be pointed at,
   *  so only `always` writes them. */
  ports: PortLabelMode = 'always',
  /** Where every port label on the page went, keyed `<link id>:s`/`:t`. */
  portPlaces: ReadonlyMap<string, PlacedPortLabel> = new Map(),
): { line: string; labels: string } {
  const geometry = linkGeometry(e, nodes, nodeStyle, siblings);
  if (!geometry) return { line: '', labels: '' };
  const data = (e.data ?? {}) as LinkData;
  const { a, b, path } = geometry;
  // Where the canvas has the centre label: the middle, slid past the
  // source's name when it would sit on it, or the place along the link it
  // was dragged to, which used to be exported at the middle all the same.
  const spot = centreSpot(e, nodes, nodeStyle, siblings);
  const labelX = (spot?.x ?? geometry.labelX) + shift.dx;
  const labelY = (spot?.y ?? geometry.labelY) + shift.dy;
  const drawn = hop ? hop(path) : path;

  const color = status === 'unknown' ? canvasPalette(sheet.ground).linkNeutral : statusColors(sheet.ground)[status];
  // A link given a colour of its own keeps it, darkened only as far as the
  // ground needs — the same rule the canvas applies.
  // What the link is, in the stroke, as on the canvas.
  const plain = strokeFor(data, status);
  // Blueprint Classic: by what the link joins, as the canvas strokes it.
  const endOf = (id: string): LinkEnd => {
    const n = nodes.get(id);
    const d = n?.type === 'device' ? (n.data as DeviceNodeData) : null;
    return d ? { kind: blueprintKind(d.deviceType, d.role, d.label), deviceType: d.deviceType } : { kind: null, deviceType: '' };
  };
  const bps = bp && data.kind !== 'leader'
    ? blueprintStroke(data, status, endOf(e.source), endOf(e.target), FILE_INK, {
        own: (data.colorMode === 'fixed' && data.color) || data.drawnCheck === 'unmet' ? (safeColour(lineColourOf(data, sheet.ground) ?? undefined) ?? null) : null,
        warning: statusColors(sheet.ground).warning,
        kindDash: status === 'down' ? undefined : plain.dash,
      })
    : null;
  const lineColor = bps?.color ?? safeColour(lineColourOf(data, sheet.ground) ?? undefined) ?? color;
  const stroke = bps ? { ...plain, width: bps.width, dash: bps.dash } : plain;
  const width = stroke.width;
  const dash = stroke.dash;
  const caps = capsFor(bp ? blueprintCaps(data) : data);
  const capId = (which: 'start' | 'end') => `cv-cap-${cssId(e.id)}-${which}`;
  const startShape = capPath(caps.start);
  const endShape = capPath(caps.end);
  const arrowEnd = endShape ? ` marker-end="url(#${capId('end')})"` : '';
  const arrowStart = startShape ? ` marker-start="url(#${capId('start')})"` : '';

  const marker = (which: 'start' | 'end', shape: { d: string; filled: boolean }) =>
    `<marker id="${capId(which)}" markerWidth="12" markerHeight="12" refX="${
      which === 'end' ? 8 : 0
    }" refY="4" orient="${
      which === 'end' ? 'auto' : 'auto-start-reverse'
    }" markerUnits="strokeWidth"><path d="${shape.d}" fill="${
      shape.filled ? lineColor : 'none'
    }" stroke="${lineColor}" stroke-width="${shape.filled ? 0 : 1.4}"/></marker>`;

  // A bundle is two thin lines, drawn as the canvas draws them, and its
  // arrowheads are on a path of their own down the middle.
  const pair = stroke.double ? doubleStroke(width) : null;
  const opacity = status === 'disabled' ? ' opacity="0.55"' : '';
  const dashAttr = dash ? ` stroke-dasharray="${dash}"` : '';
  const parts = [
    startShape || endShape
      ? `<defs>${startShape ? marker('start', startShape) : ''}${
          endShape ? marker('end', endShape) : ''
        }</defs>`
      : '',
    pair
      ? `<path data-kind="bundle" d="${doublePath(drawn, pair.off)}" fill="none" stroke="${lineColor}" stroke-width="${round2(pair.width)}"${dashAttr}${opacity}/>` +
        (arrowEnd || arrowStart ? `<path d="${drawn}" fill="none" stroke="none" stroke-width="${width}"${arrowEnd}${arrowStart}/>` : '')
      : `<path d="${drawn}" fill="none" stroke="${lineColor}" stroke-width="${width}"${dashAttr}${opacity}${arrowEnd}${arrowStart}/>`,
  ];

  // What is written on a link is drawn apart from its line, after every
  // link's line: the canvas has its labels in a layer above the lines, and
  // here another link's line could be drawn through one.
  const labels: string[] = [];
  if (bps?.wan) {
    // A carrier circuit's bolt, at the middle of its line.
    labels.push(`<path transform="translate(${round2(geometry.labelX)} ${round2(geometry.labelY)})" d="${WAN_BOLT_PATH}" fill="${BLUEPRINT.wanBolt}" stroke="${BLUEPRINT.text}" stroke-width="1"/>`);
  }
  // Written as the canvas writes it: the text, with a halo in the colour of
  // what it stands on, and a box only where it was given a background. Each
  // label used to be an opaque box with a border; two near each other were
  // one box, and a long one was a bar across the drawing.
  const inkAt = (x: number, y: number) => {
    const fill = fillUnder?.(x, y);
    const on = labelInkOn(fill);
    return { ink: on?.ink ?? sheet.ink, halo: on && fill ? fill : sheet.paper };
  };

  // The centre label's width is worked out first because the port labels are
  // placed around it.
  // The cable tag leads the centre label, as on the canvas, and the breaks
  // typed into a label are its lines.
  const centre = centreLines(data);
  const centreW = labelSize(centre).w;

  // Port labels are where the canvas puts them, worked out for the whole
  // page at once by the same placement: beside the drawn line at its own
  // end, pushed along its own link clear of the other labels and of the
  // devices and their names, and left out where its link has no room.
  const portLabel = (full: string, place: PlacedPortLabel | undefined) => {
    if (!place || place.hidden) return '';
    // In the short form the canvas writes it in.
    const text = shortPortLabel(full);
    const px = round2(place.x);
    const py = round2(place.y);
    const w = round2(place.w);
    const ps = data.portLabelStyle;
    const on = inkAt(px, py);
    const filled = safeColour(ps?.background);
    // The port's name is read most and written smallest: full ink, as on
    // the canvas, not the muted tone.
    return `<g>${filled ? `<rect x="${round2(px - w / 2)}" y="${round2(py - 8)}" width="${w}" height="15" rx="3" fill="${filled}"/>` : ''}` +
      `<text x="${px}" y="${py + 3}" text-anchor="middle"${svgTextAttrs(ps, { size: 10, fill: on.ink, weight: 600 })}${fontStack(ps?.font) ? '' : ' font-family="ui-monospace, SFMono-Regular, Menlo, monospace"'}${filled ? '' : halo(on.halo)}>${esc(text)}</text></g>`;
  };
  if (ports === 'always' && data.sourcePortLabel) labels.push(portLabel(data.sourcePortLabel, portPlaces.get(`${e.id}:s`)));
  if (ports === 'always' && data.targetPortLabel) labels.push(portLabel(data.targetPortLabel, portPlaces.get(`${e.id}:t`)));

  // Text written straight on the line, where it was put along it. None of
  // it used to be exported.
  for (const t of data.texts ?? []) {
    if (!t.text.trim()) continue;
    const at = pointAtFraction(path, t.at) ?? { x: a.x + (b.x - a.x) * t.at, y: a.y + (b.y - a.y) * t.at };
    const on = inkAt(at.x, at.y);
    labels.push(
      `<text x="${round2(at.x)}" y="${round2(at.y + 3)}" text-anchor="middle" fill="${on.ink}" font-size="10" font-family="ui-monospace, SFMono-Regular, Menlo, monospace"${halo(on.halo)}>${esc(t.text)}</text>`,
    );
  }

  if (centre.length) {
    const on = inkAt(labelX, labelY);
    const filled = safeColour(data.labelStyle?.background);
    // The block of lines is centred on the label's place, the first line's
    // dot beside it; one line is written exactly where it always was.
    const top = labelY - ((centre.length - 1) * LABEL_LINE) / 2;
    const boxH = 18 + (centre.length - 1) * LABEL_LINE;
    labels.push(
      `<g>${filled ? `<rect x="${labelX - centreW / 2}" y="${labelY - boxH / 2}" width="${centreW}" height="${boxH}" rx="4" fill="${filled}"/>` : ''}` +
        // The link's state, hollow when nothing is watching it.
        `<circle cx="${labelX - centreW / 2 + 9}" cy="${top}" r="3" fill="${status === 'unknown' ? (filled ?? on.halo) : color}" stroke="${color}" stroke-width="1"/>` +
        centre
          .map((line, i) => `<text x="${labelX + 6}" y="${top + 4 + i * LABEL_LINE}" text-anchor="middle"${svgTextAttrs(data.labelStyle, { size: 11, fill: on.ink })}${filled ? '' : halo(on.halo)}>${esc(line)}</text>`)
          .join('') +
        '</g>',
    );
  }
  if (count) {
    // Where the canvas has it: at the label's place, under the label when
    // the link has one.
    const y = labelY + (centre.length ? (18 + (centre.length - 1) * LABEL_LINE) / 2 + 8 : 0);
    const on = inkAt(labelX, y);
    labels.push(`<text x="${round2(labelX)}" y="${round2(y + 3)}" text-anchor="middle" fill="${on.ink}" font-size="10" font-weight="600" font-family="ui-monospace, SFMono-Regular, Menlo, monospace"${halo(on.halo)}>${esc(count)}</text>`);
  }
  return { line: `<g>${parts.join('')}</g>`, labels: labels.join('') };
}

function markerDefs(sheet: Sheet): string {
  const colors = statusColors(sheet.ground);
  return (Object.keys(colors) as HealthStatus[])
    .map((s) => {
      const c = colors[s];
      return (
        `<marker id="cv-arrow-${s}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">` +
        `<path d="M0 0 L10 5 L0 10 z" fill="${c}"/></marker>` +
        `<marker id="cv-arrow-rev-${s}" viewBox="0 0 10 10" refX="1" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">` +
        `<path d="M10 0 L0 5 L10 10 z" fill="${c}"/></marker>`
      );
    })
    .join('');
}

/** The key of health states the standard title block carries: five
 *  entries 104 wide, on the right of a wide header and on rows of their own
 *  under the text of a narrow one. */
const KEY_ITEM_W = 104;
const KEY_W = KEY_ITEM_W * 5;
/** A header this wide has room for the key beside its text. */
const WIDE_HEADER = 900;
const KEY_ROW_H = 22;

function keyPerRow(width: number): number {
  return Math.max(1, Math.min(5, Math.floor((width - 24) / KEY_ITEM_W)));
}

/** The standard title block's height at this width. */
function headerHeight(width: number): number {
  return width >= WIDE_HEADER ? HEADER_H : 80 + Math.ceil(5 / keyPerRow(width)) * KEY_ROW_H;
}

function healthKey(width: number, sheet: Sheet): string {
  const items: HealthStatus[] = ['healthy', 'warning', 'down', 'unknown', 'maintenance'];
  const colors = statusColors(sheet.ground);
  const wide = width >= WIDE_HEADER;
  const perRow = wide ? 5 : keyPerRow(width);
  return items
    .map((s, i) => {
      const x = wide ? width - KEY_W + i * KEY_ITEM_W : 24 + (i % perRow) * KEY_ITEM_W;
      const cy = wide ? 46 : 92 + Math.floor(i / perRow) * KEY_ROW_H;
      // The glyph as well as the colour: a key of five dots is five
      // identical dots once printed in greys, or read by someone who cannot
      // tell the colours apart.
      return `<g><circle cx="${x}" cy="${cy}" r="6" fill="${colors[s]}"/><text x="${x}" y="${cy + 3}" text-anchor="middle" fill="${sheet.onStatus}" font-size="8" font-weight="700">${esc(STATUS_GLYPH[s])}</text><text x="${x + 12}" y="${cy + 4}" fill="${sheet.inkDim}" font-size="11">${STATUS_LABEL[s]}</text></g>`;
    })
    .join('');
}

/** The standard title block, `width` wide, its top-left at 0,0. */
function standardHeader(meta: ProjectMeta, width: number, sheet: Sheet, now: Date, timeFormat: SheetTime, page?: { name: string; index: number; count: number }): string {
  const wide = width >= WIDE_HEADER;
  const subtitle = [meta.customer, meta.site, meta.ticket, meta.engineer].filter(Boolean).join('  ·  ');
  // The project, and of a project of several pages the page: a file of all
  // of them had one heading on every sheet. A long project name gives way to
  // the page's, which is what tells the sheets apart.
  const room = Math.max(12, width - 36);
  const onPage = page && page.count > 1 ? ` · ${fit(page.name, room * 0.6, 18)}` : '';
  const heading = `${fit(meta.name, Math.max(12, room - textWidth(onPage, 18, true)), 18)}${onPage}`;
  return `<g font-family="ui-sans-serif, Segoe UI, sans-serif">
    <rect x="0" y="0" width="${width}" height="${headerHeight(width)}" fill="${sheet.header}"/>
    <text x="18" y="30" fill="${sheet.ink}" font-size="18" font-weight="600">${esc(heading)}</text>
    <text x="18" y="52" fill="${sheet.inkDim}" font-size="12">${esc(fit(subtitle, Math.max(12, wide ? width - KEY_W - 30 : width - 36), 12))}</text>
    <text x="18" y="72" fill="${sheet.inkDim}" font-size="11">${esc(fit(`Exported ${formatTime(now.getTime(), timeFormat)} · Status reflects checks run from the exporting machine`, Math.max(12, width - 36), 11))}</text>
    ${healthKey(width, sheet)}
  </g>`;
}

/** The legend's cells: each entry a swatch, its name and how many. */
const LEGEND_ITEM_W = 220;
const LEGEND_ROW = 18;
const LEGEND_PAD = 8;
const LEGEND_HEAD = 16;
/** Where the legend stands off the drawing's edge in a file sized to it. */
const LEGEND_INSET = 12;

/** A line of the legend's note: what the drawing leaves out, under the
 *  entries, or alone where there are none. */
const LEGEND_NOTE_SIZE = 10;
const LEGEND_NOTE_LINE = 13;

/** The legend's size, `cols` across, when it may be at most `maxWidth`
 *  wide (0: one column), and its note's lines at that width, with room for
 *  the wider of the faces a file may be opened with. */
function legendSize(count: number, maxWidth: number, note = ''): { cols: number; w: number; h: number; lines: string[] } {
  const cols = maxWidth > 0 ? Math.max(1, Math.min(count, Math.floor((maxWidth - LEGEND_PAD * 2) / LEGEND_ITEM_W))) : 1;
  const rows = Math.ceil(count / cols);
  const lines = note ? wrapText(note, cols * LEGEND_ITEM_W * 0.85, LEGEND_NOTE_SIZE) : [];
  const entries = count > 0 ? LEGEND_HEAD + rows * LEGEND_ROW : 0;
  return { cols, w: cols * LEGEND_ITEM_W + LEGEND_PAD * 2, h: LEGEND_PAD + entries + lines.length * LEGEND_NOTE_LINE + LEGEND_PAD - (lines.length > 0 ? 0 : 4), lines };
}

/** How many links a drawing says it has no room to name the ports of. */
export function portsLeftOut(svg: string): number {
  return Number(/ data-ports-left-out="(\d+)"/.exec(svg)?.[1] ?? 0);
}

/** The line an entry stands for, as the drawing strokes it, 28 wide from x. */
function legendSwatch(e: LegendEntry, x: number, y: number, sheet: Sheet): string {
  const line = (colour: string, width: number, dash?: string, cap = 'square') =>
    `<line x1="${x + 1}" y1="${y}" x2="${x + 27}" y2="${y}" stroke="${colour}" stroke-width="${width}"${dash ? ` stroke-dasharray="${dash}"` : ''} stroke-linecap="${cap}"/>`;
  if (e.kind === 'mark') return line(linkMarkColours(sheet.ground)[e.key], 3, undefined, 'round');
  if (e.kind === 'down') return line(FILE_INK(DOWN_STYLE.token), 1.5, DOWN_STYLE.dash);
  if (e.kind === 'wan') {
    return line(FILE_INK('linkFabric'), 1) +
      `<path transform="translate(${x + 14} ${y})" d="${WAN_BOLT_PATH}" fill="${BLUEPRINT.wanBolt}" stroke="${BLUEPRINT.text}" stroke-width="1"/>`;
  }
  const style = EDGE_ROLE_STYLE[e.key];
  return line(FILE_INK(style.token), style.width, style.dash);
}

/** The diagram's legend, its top-left at 0,0: what the links on the page
 *  are drawn as, and only what is there (`diagramLegend`), as the canvas
 *  shows it; and how many links have no room for their port labels, which
 *  a picture cannot be pointed at to see. */
function legendMarkup(entries: readonly LegendEntry[], cols: number, sheet: Sheet, font: string, note = '', left = 0): string {
  const { w, h, lines } = legendSize(entries.length, cols * LEGEND_ITEM_W + LEGEND_PAD * 2, note);
  const parts = [
    `<rect x="0.5" y="0.5" width="${w - 1}" height="${h - 1}" fill="${sheet.paper}" stroke="${sheet.line}" stroke-width="1"/>`,
  ];
  if (entries.length > 0) parts.push(
    `<text x="${LEGEND_PAD}" y="${LEGEND_PAD + 9}" fill="${sheet.inkDim}" font-size="9" font-weight="700" letter-spacing="0.6">${esc(t('drawn.legend').toUpperCase())}</text>`,
  );
  entries.forEach((e, i) => {
    const x = LEGEND_PAD + (i % cols) * LEGEND_ITEM_W;
    const y = LEGEND_PAD + LEGEND_HEAD + Math.floor(i / cols) * LEGEND_ROW + LEGEND_ROW / 2;
    parts.push(
      legendSwatch(e, x, y, sheet) +
        `<text x="${x + 36}" y="${y + 4}" fill="${sheet.ink}" font-size="11">${esc(fit(legendLabel(e), LEGEND_ITEM_W - 36 - 30, 11))}</text>` +
        `<text x="${x + LEGEND_ITEM_W - 10}" y="${y + 4}" text-anchor="end" fill="${sheet.inkDim}" font-size="10">${e.count}</text>`,
    );
  });
  lines.forEach((line, i) => {
    const y = h - LEGEND_PAD - (lines.length - 1 - i) * LEGEND_NOTE_LINE - 2;
    parts.push(`<text x="${LEGEND_PAD}" y="${y}" fill="${sheet.inkDim}" font-size="${LEGEND_NOTE_SIZE}">${esc(line)}</text>`);
  });
  return `<g font-family="${font}"${left > 0 ? ` data-ports-left-out="${left}"` : ''}>${parts.join('')}</g>`;
}

/** The whole diagram as a standalone SVG document. */
export function renderDiagramSvg(input: DiagramInput): string {
  // Print is drawn on the light sheet and then taken to greys.
  if (input.print) return printFriendly(renderInColour({ ...input, ground: 'light' }));
  return renderInColour(input);
}

/** Blueprint Classic's sheet: its tokens in the places the export paints. */
const BLUEPRINT_SHEET: Sheet = {
  ground: 'light',
  paper: BLUEPRINT.canvas,
  ink: BLUEPRINT.text,
  inkDim: BLUEPRINT.textMuted,
  surface: BLUEPRINT.canvas,
  line: BLUEPRINT.frame,
  header: BLUEPRINT.canvas,
  onStatus: BLUEPRINT.canvas,
};
/** The height of Blueprint Classic's title block. */
const BP_TITLE_H = 40;

/** Blueprint Classic's title block: one row of cells in a one-pixel grid,
 *  labels in black, values in the theme's blue. */
function blueprintTitleBlock(meta: ProjectMeta, y: number, width: number, timeFormat: SheetTime, page?: { name: string; index: number; count: number }): string {
  const date = (ms: number) => (ms ? formatDay(ms, timeFormat) : '');
  const cells: { label: string; value: string; w: number; centred?: boolean }[] = [
    { label: t('blueprint.createdOn'), value: date(meta.createdAt), w: 0.12 },
    { label: t('blueprint.createdBy'), value: meta.engineer, w: 0.14 },
    { label: t('blueprint.lastModified'), value: date(meta.updatedAt), w: 0.12 },
    { label: t('blueprint.customer'), value: meta.customer, w: 0.22, centred: true },
    { label: t('blueprint.drawingTitle'), value: [meta.name, page && page.count > 1 ? page.name : ''].filter(Boolean).join(' · '), w: 0.3, centred: true },
    { label: t('blueprint.page'), value: t('blueprint.pageOf', { page: page?.index ?? 1, pages: page?.count ?? 1 }), w: 0.1 },
  ];
  let x = 0;
  const parts: string[] = [`<rect x="0.5" y="${y + 0.5}" width="${width - 1}" height="${BP_TITLE_H - 1}" fill="${BLUEPRINT.canvas}" stroke="${BLUEPRINT.text}" stroke-width="1"/>`];
  cells.forEach((c, i) => {
    const w = Math.round(width * c.w);
    if (i > 0) parts.push(`<line x1="${x + 0.5}" y1="${y}" x2="${x + 0.5}" y2="${y + BP_TITLE_H}" stroke="${BLUEPRINT.text}" stroke-width="1"/>`);
    const tx = c.centred ? x + w / 2 : x + 7;
    const anchor = c.centred ? ' text-anchor="middle"' : '';
    parts.push(
      `<text x="${round2(tx)}" y="${y + 13}"${anchor} fill="${BLUEPRINT.text}" font-size="9" font-weight="700">${esc(c.label)}</text>` +
        `<text x="${round2(tx)}" y="${y + 29}"${anchor} fill="${BLUEPRINT.meta}" font-size="11">${esc(fit(c.value, w - 12, 11))}</text>`,
    );
    x += w;
  });
  return `<g font-family="${BLUEPRINT.font}">${parts.join('')}</g>`;
}

function renderInColour(input: DiagramInput): string {
  const { meta, nodes, edges, includeTitleBlock } = input;
  const bp = input.theme === BLUEPRINT_THEME;
  const sheet = bp ? BLUEPRINT_SHEET : sheetFor(input.ground ?? 'dark');
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const style = input.nodeStyle ?? 'glyph';
  // Labels keep off the devices, the names under them, each other and the
  // other links' lines, by the rule the canvas uses.
  const laid = exportLayout(byId, edges, style);

  // Bounds: the on-screen sheet when the caller passes it — what you see on
  // the page is what the file holds — otherwise shrink-wrapped to the model,
  // so the export never depends on what is scrolled into view.
  let minX: number, minY: number, contentW: number, contentH: number;
  if (input.tile) {
    minX = input.tile.x + PAD;
    minY = input.tile.y + PAD;
    contentW = input.tile.w;
    contentH = input.tile.h;
  } else if (input.sheetRect) {
    minX = input.sheetRect.x + PAD;
    minY = input.sheetRect.y + PAD;
    contentW = input.sheetRect.w;
    contentH = input.sheetRect.h;
  } else {
    // Everything drawn, not the objects' boxes alone: a name under a glyph
    // is wider and lower than the glyph, a link routed round a device runs
    // outside both of its own, and ink is drawn wherever it was drawn. The
    // margin is then a margin, with nothing of the drawing cut by the edge.
    minX = Infinity; minY = Infinity;
    let maxX = -Infinity, maxY = -Infinity;
    const take = (x: number, y: number) => {
      minX = Math.min(minX, x);
      minY = Math.min(minY, y);
      maxX = Math.max(maxX, x);
      maxY = Math.max(maxY, y);
    };
    for (const n of nodes) {
      const { w, h } = sizeOf(n);
      // A diamond is its box turned about its centre, and its tips reach
      // outside the box: half the box's width and height together, over √2.
      const reach = n.type === 'device' && (n.data as DeviceNodeData).deviceType === 'diamond' ? ((w + h) / 2) * Math.SQRT1_2 : 0;
      const cx = n.position.x + w / 2;
      const cy = n.position.y + h / 2;
      take(Math.min(n.position.x, cx - reach), Math.min(n.position.y, cy - reach));
      take(Math.max(n.position.x + w, cx + reach), Math.max(n.position.y + h, cy + reach));
      const nameBottom = nameBottomOf(n, style);
      if (nameBottom !== null) {
        const d = n.data as DeviceNodeData;
        const fs = textSizeOf(d.labelStyle, 12);
        const half = Math.max(0, ...glyphNameLines(d).map((line) => textWidth(line, fs, true))) / 2;
        take(cx - half, nameBottom);
        take(cx + half, nameBottom);
      }
    }
    for (const lay of laid.values()) {
      for (const p of lay.points ?? [lay.s, lay.t]) take(p.x, p.y);
    }
    for (const stroke of input.ink ?? []) {
      for (let i = 0; i + 1 < stroke.points.length; i += 2) take(stroke.points[i]!, stroke.points[i + 1]!);
    }
    if (!Number.isFinite(minX)) { minX = 0; minY = 0; maxX = 800; maxY = 600; }
    // Wide enough for the title block's legend (520px) and a
    // subtitle beside it, when there is a title block.
    contentW = Math.max(includeTitleBlock ? 900 : 560, Math.round(maxX - minX) + PAD * 2);
    contentH = Math.max(360, Math.round(maxY - minY) + PAD * 2);
  }
  // Blueprint Classic's title block is along the foot of the sheet, as a
  // drawing's is; the standard one heads it.
  const hasHeader = includeTitleBlock && !bp;
  const hasFooter = includeTitleBlock && bp;
  const now = input.now ?? new Date();
  const timeFormat = input.timeFormat ?? 'local-24';
  const font = bp ? BLUEPRINT.font : 'ui-sans-serif, Segoe UI, Roboto, sans-serif';
  // The legend the canvas shows, unless the page hides it.
  const legendEntries = input.legend === false ? [] : diagramLegend(nodes, edges, { theme: input.theme, linkStatus: input.linkStatus });

  // Edges first, so a line never covers the device it lands on.
  // Sections first, then links, then devices. A section drawn over its
  // contents makes a sheet of empty boxes, and a line drawn over a device
  // makes it look connected to the middle of the box.
  // Folded, each group of parallel links is drawn as its middle link, laid
  // out among all of them as on the canvas, with their count for a label
  // and the worst of their colours.
  // The canvas's own rule: a fold opened by hand, one with a member
  // selected, and one the diagnosis shown is on are drawn link by link.
  const folds = input.foldParallel ? foldsOf(edges, byId, input.openFolds, foldOpening({ nodes, edges }, input.diagnosis)) : [];
  const foldOf = new Map(folds.map((f) => [f.middle, f]));
  const folded = new Set(folds.flatMap((f) => f.members.filter((m) => m !== f.middle)));
  // A cable written into the page several times is one line, as on the
  // canvas: the first of its links is drawn, with their count and the worst
  // of their colours, and the others are not drawn under it. A fold's middle
  // link is drawn as the fold whichever of them it is.
  const drawnAsAnother = (e: TopoEdge) => !foldOf.has(e.id) && laid.get(e.id)?.under !== undefined;
  const sameOf = (e: TopoEdge) => (foldOf.has(e.id) ? undefined : laid.get(e.id)?.same);
  /** The links a drawn line stands for: a fold's, a repeated cable's, or
   *  the link itself. */
  const membersOf = (e: TopoEdge): readonly string[] => {
    const same = sameOf(e);
    return foldOf.get(e.id)?.members ?? (same ? [e.id, ...same] : [e.id]);
  };
  const drawnEdges = (folds.length === 0 ? edges : edges.filter((e) => !folded.has(e.id)))
    .filter((e) => !drawnAsAnother(e))
    .map((e) => {
      const f = foldOf.get(e.id);
      if (!f) return e;
      return { ...e, data: { ...(e.data ?? {}), label: t('link.fold', { count: f.members.length }), cableType: undefined, sourcePortLabel: '', targetPortLabel: '', waypoints: undefined } } as TopoEdge;
    });
  // Hops where links cross, by the canvas's own rule — every link's
  // plain path is something the others may hop over, a leader never hops
  // itself, and on a diagram past MAX_EDGES_FOR_JUMPS none are drawn. A
  // link drawn as another of its cable is not a line of its own: it is not
  // counted toward that size, nor its hops toward the page's.
  const plainPaths = new Map<string, string>();
  if (input.lineJumps ?? true) {
    for (const e of edges) {
      if (drawnAsAnother(e)) continue;
      const g = linkGeometry(e, byId, input.nodeStyle ?? 'glyph', edges);
      if (g) plainPaths.set(e.id, g.path);
    }
  }
  const hopsDrawn = plainPaths.size > 0 && plainPaths.size <= MAX_EDGES_FOR_JUMPS;
  // Every link's crossings found together, as the canvas finds them.
  const crossings = jumpPass(hopsDrawn ? plainPaths : []);
  crossings.step(Infinity);
  // Sized to the line, as on the canvas.
  const hopRadius = (e: TopoEdge) => Math.max(5, (((e.data ?? {}) as LinkData).width ?? 2) * 2.6);
  // And no more of them than the canvas draws on a page: past that, the
  // links with the most crossings are drawn plain.
  const hopsOf = new Map<string, Point[]>();
  if (hopsDrawn) {
    for (const e of edges) {
      if (((e.data ?? {}) as LinkData).kind === 'leader' || !plainPaths.has(e.id)) continue;
      hopsOf.set(e.id, crossings.jumpsOf(e.id, hopRadius(e) * 2));
    }
    for (const id of overPageLimit([...hopsOf].map(([id, points]) => [id, points.length] as const))) hopsOf.delete(id);
  }
  const hopFor = (e: TopoEdge): ((path: string) => string) | undefined => {
    const points = hopsOf.get(e.id);
    if (!points) return undefined;
    const radius = hopRadius(e);
    return (path) => withJumps(path, points, radius);
  };
  const tag = (n: TopoNode, markup: string) => (input.tagNodes ? `<g data-node="${esc(n.id)}">${markup}</g>` : markup);
  // The same order as the canvas: sections and the shapes at the back of
  // the stack, then the links, then everything else.
  const levels = stackLevels(nodes);
  const behind = (i: number) => (levels.nodes[i] ?? 0) < Math.max(levels.links, 1);
  // As on the canvas: a name on a filled shape is written in ink chosen
  // for that fill, not for the sheet.
  const fills = backdropFills(input.nodes);
  // What an area of Blueprint Classic keeps its caption off.
  const taken = bp
    ? chipObstacles(nodes.map((n) => {
        const d = n.data as DeviceNodeData;
        const round = style === 'glyph' && n.type === 'device' && !SHAPE_DEVICE_TYPES.has(d.deviceType);
        const { w, h } = sizeOf(n);
        return { x: n.position.x, y: n.position.y, w, h, round, zone: n.type === 'device' && d.deviceType === 'zone', ...(round ? { nameH: nameBlockHeight(d), label: d.label } : {}) };
      }))
    : [];
  const captionOf = (n: TopoNode) =>
    bp && (n.data as DeviceNodeData).deviceType === 'zone' ? captionPlace({ ...n.position, ...sizeOf(n) }, boundaryTitle(n.data as DeviceNodeData), taken) : undefined;
  const draw = (n: TopoNode) => {
    const fill = fills.get(n.id);
    const on = fill ? labelInkOn(fill) : null;
    const markup = tag(n, nodeMarkup(n, input.nodeStatus(n.id), input.nodeStyle ?? 'glyph', sheet, input.glyphVariant, on, on ? fill : undefined, bp, captionOf(n)));
    return drawn && n.type === 'device' && !litNodes.has(n.id) ? faded(markup) : markup;
  };
  const under = nodes
    .map((n, i) => ({ n, i }))
    .filter(({ i }) => behind(i))
    .sort((a, b) => (levels.nodes[a.i] ?? 0) - (levels.nodes[b.i] ?? 0) || a.i - b.i);
  // A line that stands for several links is in the colour of the worst.
  const statusOf = (e: TopoEdge) => {
    const members = membersOf(e);
    return members.length === 1 ? input.linkStatus(e.id) : worstStatus(members.map((m) => input.linkStatus(m)));
  };
  // Two labels at one place are one smear of letters now that neither has
  // a box to hide the other in. Each is given a line of space of its own,
  // by the rule the canvas uses; one placed by hand stays where it is.
  // A fold's count is written where the canvas's count button is, at the
  // middle of its line, and nothing moves it or keeps off it: it is not one
  // of the labels placed.
  const spots = drawnEdges
    .filter((e) => !foldOf.has(e.id))
    .map((e) => centreSpot(e, byId, style, edges))
    .filter((s): s is LabelSpot => s !== null);
  const shapeOfExport = (n: TopoNode) => {
    const { w, h } = sizeOf(n);
    const kind = (n.data as { deviceType?: string }).deviceType;
    return { x: n.position.x, y: n.position.y, w, h, round: style === 'glyph' && n.type === 'device' && !SHAPE_DEVICE_TYPES.has(kind as never) && kind !== 'text' };
  };
  const scene = spots.some((sp) => sp.movable)
    ? sceneOf(nodes, drawnEdges, laid, shapeOfExport as never, (n) => nameBlockHeight(n.data as DeviceNodeData))
    : undefined;
  const shifts = placeLabels(spots, scene);
  const portPlaces = (input.portLabels ?? 'always') === 'always' ? exportPortLabels(drawnEdges, nodes, byId, style, edges, labelObstacles(spots, shifts)) : new Map<string, PlacedPortLabel>();
  // The links whose port labels found no room, which the drawing says.
  const left = new Set([...portPlaces].filter(([, p]) => p.hidden).map(([k]) => k.slice(0, k.lastIndexOf(':')))).size;
  const note = left > 0 ? t('export.portsLeftOut', { count: left }) : '';
  const hasLegend = legendEntries.length > 0 || note !== '';
  for (const e of drawnEdges) {
    if (!foldOf.has(e.id)) continue;
    const g = linkGeometry(e, byId, style, edges);
    const sp = centreSpot(e, byId, style, edges);
    if (g && sp) shifts.set(e.id, { dx: g.labelX - sp.x, dy: g.labelY - sp.y });
  }
  // A diagnosis over the drawing: its own marks, and what it is about kept
  // at full strength while every other device and link fades, as on the map.
  const edgesById = new Map(edges.map((e) => [e.id, e]));
  const overlay = input.diagnosis
    ? overlaySvg(
        input.diagnosis,
        { nodes, edges },
        {
          box: (id) => {
            const n = byId.get(id);
            return n ? { x: n.position.x, y: n.position.y, ...sizeOf(n) } : undefined;
          },
          link: (id) => {
            const e = edgesById.get(id);
            return e ? (linkGeometry(e, byId, style, edges)?.path ?? null) : null;
          },
        },
        overlayColours(sheet.ground),
      )
    : null;
  const drawn = overlay && overlay.svg ? overlay : null;
  const litNodes = new Set(drawn?.nodeIds ?? []);
  const litEdges = new Set(drawn?.edgeIds ?? []);
  const faded = (markup: string) => (markup ? `<g opacity="0.3">${markup}</g>` : markup);
  // A line is lit when any link it stands for is.
  const isLit = (e: TopoEdge) => membersOf(e).some((m) => litEdges.has(m));
  const links = drawnEdges.map((e) => {
    const same = sameOf(e);
    return edgeMarkup(e, byId, statusOf(e), sheet, style, hopFor(e), edges, (x, y) => fillAt(input.nodes, x, y), shifts.get(e.id), bp,
      same ? t('link.fold', { count: same.length + 1 }) : undefined, input.portLabels, portPlaces);
  });
  const body =
    under.map(({ n }) => draw(n)).join('') +
    links.map((l, i) => (drawn && !isLit(drawnEdges[i]!) ? faded(l.line) : l.line)).join('') +
    // What is written on the links: over every line, so that no other
    // link's line runs through a label, and under the devices and notes,
    // which is where the canvas has it (a note lying on a label covers it
    // there too).
    links.map((l, i) => (drawn && !isLit(drawnEdges[i]!) ? faded(l.labels) : l.labels)).join('') +
    nodes
      .filter((_, i) => !behind(i))
      .map(draw)
      .join('') +
    // The diagnosis over the devices, as the map draws it.
    (drawn?.svg ?? '') +
    // Ink over everything, as on the canvas.
    inkMarkup(input.ink ?? []);

  const clipId = input.tile ? `cv-tile-${Math.round(minX)}-${Math.round(minY)}` : null;
  /** The drawing, its sheet's top-left at 0,`top`; a tile clipped to it. */
  const diagramAt = (top: number) => {
    const clipDef = clipId ? `<clipPath id="${clipId}"><rect x="0" y="${top}" width="${contentW}" height="${contentH}"/></clipPath>` : '';
    const clipAttr = clipId ? ` clip-path="url(#${clipId})"` : '';
    return {
      defs: `  <defs>${markerDefs(sheet)}${clipDef}</defs>\n`,
      body: `<g${clipAttr} transform="translate(${PAD - minX}, ${top + PAD - minY})">${body}</g>`,
    };
  };
  const svgOpen = (w: number, h: number) =>
    `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" font-family="${font}">
  <rect width="100%" height="100%" fill="${sheet.paper}"/>
`;

  // On a sheet when one was asked for: the title block and the legend at
  // their own size inside the margins, and the drawing fitted, as a whole,
  // to the room they leave, so nothing inside it has to know it is on paper.
  if (input.page) {
    const margin = input.page.margin ?? 36;
    const lay = layoutSheet(
      { width: contentW, height: contentH },
      { w: input.page.width, h: input.page.height },
      margin,
      {
        header: hasHeader ? headerHeight(input.page.width - margin * 2) : undefined,
        footer: hasFooter ? BP_TITLE_H : undefined,
        legend: hasLegend ? (maxWidth) => legendSize(legendEntries.length, maxWidth, note) : undefined,
      },
    );
    if (lay) {
      const k = lay.blockScale;
      const at = (box: { x: number; y: number }, markup: string) =>
        `  <g transform="translate(${round2(box.x)}, ${round2(box.y)})${k < 1 ? ` scale(${round4(k)})` : ''}">${markup}</g>\n`;
      const d = diagramAt(0);
      return (
        svgOpen(lay.width, lay.height) +
        d.defs +
        `  <g transform="translate(${round2(lay.x)}, ${round2(lay.y)}) scale(${round4(lay.scale)})">${d.body}</g>\n` +
        (lay.header ? at(lay.header, standardHeader(meta, lay.header.w / k, sheet, now, timeFormat, input.pageInfo)) : '') +
        (lay.footer ? at(lay.footer, blueprintTitleBlock(meta, 0, lay.footer.w / k, timeFormat, input.pageInfo)) : '') +
        (lay.legend ? at(lay.legend, legendMarkup(legendEntries, legendSize(legendEntries.length, lay.legend.w / k + 0.5).cols, sheet, font, note, left)) : '') +
        '</svg>'
      );
    }
  }

  // Sized to the drawing: the title block across it, the legend under it
  // at its right, on the drawing's own scale.
  const headerH = hasHeader ? headerHeight(contentW) : 0;
  const legendBox = hasLegend ? legendSize(legendEntries.length, contentW - LEGEND_INSET * 2, note) : null;
  const legendH = legendBox ? legendBox.h + LEGEND_INSET : 0;
  const footerH = hasFooter ? BP_TITLE_H : 0;
  const totalH = headerH + contentH + legendH + footerH;
  const d = diagramAt(headerH);
  return (
    svgOpen(contentW, totalH) +
    d.defs +
    (hasHeader ? `  ${standardHeader(meta, contentW, sheet, now, timeFormat, input.pageInfo)}\n` : '') +
    `  ${d.body}\n` +
    (legendBox
      ? `  <g transform="translate(${Math.max(0, contentW - LEGEND_INSET - legendBox.w)},${headerH + contentH})">${legendMarkup(legendEntries, legendBox.cols, sheet, font, note, left)}</g>\n`
      : '') +
    (hasFooter ? `  ${blueprintTitleBlock(meta, headerH + contentH + legendH, contentW, timeFormat, input.pageInfo)}\n` : '') +
    '</svg>'
  );
}
