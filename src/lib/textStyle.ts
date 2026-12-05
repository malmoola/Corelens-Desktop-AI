/**
 * Rich text on labels: bold, italic, size, colour, background and
 * alignment, for a device's name, a link's centre label and its port labels.
 *
 * One style, read two ways — as CSS on the canvas and as SVG attributes in the
 * export — so a label looks the same in both. Values are checked on the way
 * out: a size outside 8–48 is clamped, and only `#rrggbb` colours are used, so
 * nothing typed into a style can put anything else into a stylesheet or an
 * exported file.
 */
import type { CSSProperties } from 'react';
import type { TextFont } from '../types/domain';

export type TextAlign = 'left' | 'center' | 'right';
export type { TextFont };

/**
 * The typefaces a label or a note can be given. Kept to three, each a face
 * every export draws as it is drawn here: Arial, Times New Roman and
 * Consolas are on every Windows and Mac machine and are the names Visio
 * opens, and Liberation Sans, Serif and Mono, metric-compatible with them,
 * stand in on Linux, where the PDF is drawn from the machine's own fonts.
 * Each stack ends in its generic family, so a machine with none of the named
 * faces still draws the text in the right kind of face rather than dropping
 * it. Unset is the application's own sans, as it always was.
 */
export const TEXT_FONTS: readonly TextFont[] = ['sans', 'serif', 'mono'];

const FONT_STACK: Record<TextFont, string> = {
  sans: "Arial, 'Liberation Sans', Helvetica, sans-serif",
  serif: "'Times New Roman', 'Liberation Serif', Times, serif",
  mono: "Consolas, 'Liberation Mono', 'Courier New', monospace",
};

/** The face Visio is told to use for each. */
const VISIO_FACE: Record<TextFont, string> = {
  sans: 'Arial',
  serif: 'Times New Roman',
  mono: 'Consolas',
};

export function isTextFont(value: unknown): value is TextFont {
  return typeof value === 'string' && (TEXT_FONTS as readonly string[]).includes(value);
}

/** The CSS / SVG font stack for a chosen face; undefined for the default. */
export function fontStack(font: TextFont | undefined): string | undefined {
  return isTextFont(font) ? FONT_STACK[font] : undefined;
}

/** The size a note's text is made at. A note always carries a size, so
 *  an export treats this one as the note's default and leaves the file's
 *  own default in its place, as it did before a note's text was styled. */
export const NOTE_DEFAULT_SIZE = 13;

/** The face name a Visio file carries for a chosen face. */
export function visioFace(font: TextFont | undefined): string | undefined {
  return isTextFont(font) ? VISIO_FACE[font] : undefined;
}

export interface TextStyle {
  bold?: boolean;
  italic?: boolean;
  /** Pixels. */
  size?: number;
  color?: string;
  background?: string;
  align?: TextAlign;
  font?: TextFont;
}

const HEX = /^#[0-9a-f]{6}$/i;

export const MIN_TEXT_SIZE = 8;
export const MAX_TEXT_SIZE = 48;

export function safeColour(value: string | undefined): string | undefined {
  return value && HEX.test(value) ? value : undefined;
}

export function safeSize(value: number | undefined): number | undefined {
  if (value === undefined || !Number.isFinite(value)) return undefined;
  return Math.round(Math.min(MAX_TEXT_SIZE, Math.max(MIN_TEXT_SIZE, value)));
}

/** Whether a style changes anything at all. */
export function isStyled(t: TextStyle | undefined): boolean {
  return Boolean(
    t && (t.bold || t.italic || isTextFont(t.font) || safeSize(t.size) || safeColour(t.color) || safeColour(t.background) || (t.align && t.align !== 'center')),
  );
}

/** The style as CSS, over whatever the label already has. */
export function cssOf(t: TextStyle | undefined): CSSProperties {
  if (!t) return {};
  const out: CSSProperties = {};
  if (t.bold) out.fontWeight = 700;
  if (t.italic) out.fontStyle = 'italic';
  const size = safeSize(t.size);
  if (size) out.fontSize = `${size}px`;
  const color = safeColour(t.color);
  if (color) out.color = color;
  const background = safeColour(t.background);
  if (background) {
    out.background = background;
    out.padding = '0 4px';
    out.borderRadius = '3px';
  }
  if (t.align) out.textAlign = t.align;
  const family = fontStack(t.font);
  if (family) out.fontFamily = family;
  return out;
}

/**
 * The style as attributes on an SVG `<text>`, given the label's own defaults.
 * `fill` and the size are always written, so the caller's defaults need not be
 * repeated in the markup. A chosen face is written as `font-family`; a caller
 * with a family of its own writes it only when this has not (`fontStack`).
 */
export function svgTextAttrs(t: TextStyle | undefined, defaults: { size: number; fill: string; weight?: number }): string {
  const size = safeSize(t?.size) ?? defaults.size;
  const fill = safeColour(t?.color) ?? defaults.fill;
  const weight = t?.bold ? 700 : defaults.weight;
  return (
    ` fill="${fill}" font-size="${size}"` +
    (weight ? ` font-weight="${weight}"` : '') +
    (t?.italic ? ' font-style="italic"' : '') +
    (fontStack(t?.font) ? ` font-family="${fontStack(t?.font)}"` : '')
  );
}

/** The size a styled label is drawn at, for measuring it. */
export function sizeOf(t: TextStyle | undefined, fallback: number): number {
  return safeSize(t?.size) ?? fallback;
}

/**
 * Where a single line of text goes along its box for an alignment: the x to
 * draw at and the matching `text-anchor`. `left`/`right` hold the text against
 * that edge of a box `width` wide centred on `centreX`.
 */
export function alignedX(align: TextAlign | undefined, centreX: number, width: number): { x: number; anchor: 'start' | 'middle' | 'end' } {
  if (align === 'left') return { x: centreX - width / 2, anchor: 'start' };
  if (align === 'right') return { x: centreX + width / 2, anchor: 'end' };
  return { x: centreX, anchor: 'middle' };
}
