/**
 * How wide a run of text comes out, without a canvas or a loaded font to
 * measure it with: what the export wraps names by and what the layouts
 * space devices by. It stands by itself so that both can read it.
 */

/**
 * How far each character advances, in ems, in the interface's sans face.
 *
 * Wrapping needs more than `fit`'s one average: a line of capitals and a
 * line of `i`s the same number of characters long differ by a factor of
 * three, and a name is wrapped where the canvas wraps it only if its
 * capitals and digits are counted as wide as they are. Measured from the
 * face the window is drawn in; the others the export may be opened with are
 * close to it.
 */
const ADVANCE: Record<string, number> = {
  ' ': 0.27, '.': 0.22, ',': 0.22, ':': 0.22, ';': 0.22, '!': 0.28, '|': 0.24, "'": 0.23, '"': 0.39, '`': 0.27,
  '(': 0.3, ')': 0.3, '[': 0.3, ']': 0.3, '{': 0.3, '}': 0.3, '/': 0.39, '\\': 0.38, '-': 0.4, '_': 0.42, '*': 0.42,
  '+': 0.68, '=': 0.68, '<': 0.68, '>': 0.68, '~': 0.68, '#': 0.59, '$': 0.54, '%': 0.82, '&': 0.8, '@': 0.95, '?': 0.45,
  a: 0.51, b: 0.59, c: 0.46, d: 0.59, e: 0.52, f: 0.31, g: 0.59, h: 0.57, i: 0.24, j: 0.24, k: 0.5, l: 0.24, m: 0.86,
  n: 0.57, o: 0.59, p: 0.59, q: 0.59, r: 0.35, s: 0.42, t: 0.34, u: 0.57, v: 0.48, w: 0.72, x: 0.46, y: 0.48, z: 0.45,
  A: 0.65, B: 0.57, C: 0.62, D: 0.7, E: 0.51, F: 0.49, G: 0.69, H: 0.71, I: 0.27, J: 0.36, K: 0.58, L: 0.47, M: 0.9,
  N: 0.75, O: 0.75, P: 0.56, Q: 0.75, R: 0.6, S: 0.53, T: 0.52, U: 0.69, V: 0.62, W: 0.93, X: 0.58, Y: 0.55, Z: 0.57,
};

/** The width `text` takes at `fontSize`, to within what wrapping needs. */
export function textWidth(text: string, fontSize: number, bold = false): number {
  let em = 0;
  for (const ch of text) {
    const known = ADVANCE[ch];
    if (known !== undefined) em += known;
    else if (ch >= '0' && ch <= '9') em += 0.54;
    // Ideographs and the like are a full square; arrows, bullets and other
    // marks sit between a letter and that.
    else em += (ch.codePointAt(0) ?? 0) >= 0x2e80 ? 1 : 0.62;
  }
  return em * fontSize * (bold ? 1.05 : 1);
}

let measuring: CanvasRenderingContext2D | null | undefined;

/**
 * The width `text` takes in the face this window really draws it in, so that
 * a text box is exported on the lines it is read on: the window's face is
 * another on each system, and one of them breaks a line where the next does
 * not. Outside a window, by the table above. `family` is a chosen face; the
 * interface's own without one.
 */
export function widthOnScreen(text: string, fontSize: number, weight: number, italic = false, family?: string): number {
  if (measuring === undefined) {
    measuring = typeof document === 'undefined' || typeof CanvasRenderingContext2D === 'undefined' ? null : document.createElement('canvas').getContext('2d');
  }
  if (!measuring) return textWidth(text, fontSize, weight >= 600);
  const face = family ?? getComputedStyle(document.querySelector('.cv-canvas') ?? document.body).fontFamily;
  measuring.font = `${italic ? 'italic ' : ''}${weight} ${fontSize}px ${face}`;
  return measuring.measureText(text).width;
}
