/**
 * How much room a device takes on the page with its name: what the layouts
 * space devices by.
 *
 * A device is drawn as its symbol with its name under it, and the name is
 * often the wider of the two: a 76 px symbol under a 190 px name. Spacing
 * by the symbol alone put names on each other, so every layout reads the
 * same estimate from here. The mesh keeps its own measures.
 *
 * The estimate follows what the canvas draws under a symbol: the name at
 * 12 px, semi-bold, on as many lines as it takes to stay within 190 px;
 * then how many links the device has, when that is more than its port
 * names can be read round; then its address, when details are shown.
 * Lines are 1.35 times their size high.
 */
import { SIBLING_GAP } from './hierarchyLayout';
import { textWidth } from './textWidth';
import { CROWDED_LINKS } from './linkCounts';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData } from '../types/domain';

/** A name is no wider than this, and goes onto another line when it is. */
export const NAME_MAX = 190;
/** The gap between a symbol and the name under it. */
export const NAME_GAP = 6;
/** The clear space kept between one name and the next, side by side. */
export const NAME_CLEAR = 16;
/** The clear space kept between a name and the symbol of the row below. */
export const ROW_CLEAR = 12;
/** The room each symbol is given beside it, whatever its name. */
export const SYMBOL_GAP = SIBLING_GAP;

/** How a page draws its devices: each as its symbol with its name under it,
 *  or as a card that holds its text. */
export type NodeStyle = 'glyph' | 'card';
/** A device's own box in either style, as the page draws it when nobody has
 *  resized it. What stores a new device stores it at this size, so that the
 *  page, a layout and the project read again agree on it. */
const DRAWN: Record<NodeStyle, { width: number; height: number }> = {
  glyph: { width: 76, height: 76 },
  card: { width: 176, height: 96 },
};
export const drawnSize = (style: NodeStyle | undefined): { width: number; height: number } => ({ ...DRAWN[style ?? 'glyph'] });

const NAME_LINE = 12 * 1.35;
const SMALL_LINE = 10 * 1.35;
/** The mono face's advance at 10 px. */
const MONO_ADVANCE = 6.02;
/**
 * The widths in `textWidth.ts` are those of the face the window is drawn in.
 * Where the sans face is a wider one (most Linux desktops) a name is this
 * much wider, and wraps sooner: room is kept for that, since a name given
 * too little room lies on its neighbour and one given too much does not.
 */
const WIDER_FACE = 1.16;

/** What the estimate is made from. */
export interface FootprintSource {
  width: number;
  height: number;
  /** The name as written under the symbol; empty for none. */
  label: string;
  /** The address shown under the name; empty when none is shown. */
  address: string;
  /** How many links the device has. */
  links: number;
  /** A line saying it is in maintenance. */
  maintenance: boolean;
  /** The name's own size, when one was set. */
  nameSize?: number;
  /** Whether the name stands under the symbol. A device drawn as a card,
   *  or a drawn box, holds its text inside itself. */
  under: boolean;
}

export interface Footprint {
  width: number;
  height: number;
  /** The block of text under the symbol as it is drawn, centred under it,
   *  `NAME_GAP` below it. Both are 0 when nothing stands under the symbol. */
  labelW: number;
  labelH: number;
  /** The room the device is given in a row: its symbol and what is beside
   *  it, or its name and the clear space beside that. */
  slotW: number;
  /** The room a row of such devices is given: the symbol, the text under
   *  it with room for one more line (the answer time a running check adds),
   *  and the clear space under that. */
  slotH: number;
}

const wide = (text: string, size: number, bold: boolean) => textWidth(text, size, bold) * WIDER_FACE;

/** How wide a name is written on one line at a size, by the same measure. */
export const nameWidth = (text: string, size = 12): number => wide(text, size, true);

/**
 * A name as the lines the canvas writes it on: broken at its spaces, and
 * after a hyphen that a letter follows, where the line would pass 190 px.
 * A part with nowhere to break stays on one line, however long.
 * `max` is that width where a theme writes names narrower.
 */
export function nameLines(label: string, size = 12, max = NAME_MAX): { lines: number; width: number } {
  const text = label.trim();
  if (!text) return { lines: 0, width: 0 };
  const space = wide(' ', size, true);
  let lines = 1;
  let line = 0;
  let widest = 0;
  for (const word of text.split(/\s+/)) {
    // After a hyphen, unless a digit follows: `ROW-04` stays whole.
    const parts = word.split(/(?<=-)(?=[^\d-])/);
    parts.forEach((part, i) => {
      const w = wide(part, size, true);
      const joined = line === 0 ? w : line + (i === 0 ? space : 0) + w;
      if (line > 0 && joined > max) {
        widest = Math.max(widest, line);
        lines += 1;
        line = w;
      } else {
        line = joined;
      }
    });
  }
  widest = Math.max(widest, line);
  // A wrapped name's block is as wide as a name may be.
  return { lines, width: lines > 1 ? Math.max(max, widest) : widest };
}

export function footprintOf(src: FootprintSource): Footprint {
  const { width, height } = src;
  if (!src.under) {
    return { width, height, labelW: 0, labelH: 0, slotW: width + SYMBOL_GAP, slotH: height + NAME_GAP + ROW_CLEAR + 30 };
  }
  const size = src.nameSize ?? 12;
  const name = nameLines(src.label, size);
  const nameH = name.lines * NAME_LINE * (size / 12);
  const crowded = src.links > CROWDED_LINKS;
  const linksW = crowded ? wide(`${src.links} links`, 10, false) : 0;
  const addressW = src.address ? src.address.length * MONO_ADVANCE : 0;
  const maintenanceW = src.maintenance ? wide('In maintenance', 10, false) : 0;
  const labelW = Math.max(name.width, linksW, addressW, maintenanceW);
  const under = (src.address ? SMALL_LINE : 0) + (src.maintenance ? SMALL_LINE : 0);
  const labelH = nameH + (crowded ? SMALL_LINE : 0) + under;
  // One line more than the name and what stands under it: the count of
  // links today, or the time a check took once checks run.
  const kept = Math.max(labelH, nameH + SMALL_LINE + under);
  return {
    width,
    height,
    labelW,
    labelH,
    slotW: Math.max(width + SYMBOL_GAP, labelW + NAME_CLEAR),
    slotH: height + NAME_GAP + kept + ROW_CLEAR,
  };
}

/** The footprint of a node of the page, given how many links it has and how
 *  the page draws its devices. */
export function footprintOfNode(
  node: { width?: number | null; height?: number | null; data: unknown },
  links: number,
  nodeStyle: 'glyph' | 'card' = 'glyph',
): Footprint {
  const d = node.data as Partial<DeviceNodeData>;
  const label = String(d.label ?? '');
  const address = d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '';
  return footprintOf({
    width: node.width ?? 76,
    height: node.height ?? 76,
    label,
    address: d.showDetails && address && address !== label ? address : '',
    links,
    maintenance: Boolean(d.showDetails && d.maintenance),
    nameSize: (d.labelStyle as { size?: number } | undefined)?.size,
    under: nodeStyle === 'glyph' && !SHAPE_DEVICE_TYPES.has(String(d.deviceType ?? '')),
  });
}

/** The text under a device, as a box on the page; null when there is none. */
export function labelBox(at: { x: number; y: number }, f: Footprint): { x: number; y: number; w: number; h: number } | null {
  if (f.labelW <= 0 || f.labelH <= 0) return null;
  return { x: at.x + (f.width - f.labelW) / 2, y: at.y + f.height + NAME_GAP, w: f.labelW, h: f.labelH };
}

/** The device with the text under it, as one box on the page. */
export function footprintBox(at: { x: number; y: number }, f: Footprint): { x: number; y: number; w: number; h: number } {
  const w = Math.max(f.width, f.labelW);
  return { x: at.x + (f.width - w) / 2, y: at.y, w, h: f.height + (f.labelH > 0 ? NAME_GAP + f.labelH : 0) };
}
