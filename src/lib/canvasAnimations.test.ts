import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * No keyframe animation sets an element apart in a layer of its own.
 *
 * An element whose transform, opacity or filter is animated is drawn in a
 * layer of its own while the animation runs. On the diagram that is not one
 * small layer: WebKit gives a layer to whatever is drawn after an element
 * that moves, because it cannot tell what the moving one will cover, and a
 * layer's picture is kept in memory whole. The mark that showed a status
 * change grew for a moment, on every device whose mark appeared, and the
 * ring on a device that had missed a check faded in and out for as long as
 * it went on missing them; measured, the page's process held several
 * hundred megabytes more for either on a page of 150 devices, and gigabytes
 * on a page of a thousand. Both are drawn now with what is only painted: a
 * shadow, a colour.
 *
 * This reads the stylesheet and fails on the next one.
 */
const sheet = (path: string): string => readText(fileURLToPath(new URL(path, import.meta.url))).replace(/\/\*[\s\S]*?\*\//g, '');
const css = sheet('../styles.css');
/** The canvas theme's own sheet: rules for the same devices and links. */
const themeCss = sheet('../themes/blueprint-classic.css');

/** What gives an element a layer of its own while it is animated. */
const LAYERED = ['transform', 'translate', 'scale', 'rotate', 'opacity', 'filter', 'backdrop-filter'];

/** Every set of keyframes in the file, by name, with the properties its
 *  frames change. */
function keyframes(): Map<string, Set<string>> {
  const out = new Map<string, Set<string>>();
  const re = /@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(css))) {
    const changed = new Set<string>();
    for (const frame of m[2]!.matchAll(/\{([^{}]*)\}/g)) {
      for (const declaration of frame[1]!.split(';')) {
        const property = declaration.split(':')[0]!.trim().toLowerCase();
        if (property) changed.add(property);
      }
    }
    out.set(m[1]!, changed);
  }
  return out;
}

describe('keyframe animations', () => {
  it('are found at all, the two on the diagram among them', () => {
    const found = keyframes();
    expect([...found.keys()]).toEqual(expect.arrayContaining(['cv-status-pop', 'cv-missed']));
    for (const [name, changed] of found) expect(changed.size, name).toBeGreaterThan(0);
  });

  it('change nothing that sets their element apart in a layer of its own', () => {
    const offenders: string[] = [];
    for (const [name, changed] of keyframes()) {
      for (const property of LAYERED) if (changed.has(property)) offenders.push(`${name} animates ${property}`);
    }
    expect(offenders).toEqual([]);
  });

  it('are every animation there is: none is named that the file does not define', () => {
    const defined = keyframes();
    const named = new Set<string>();
    for (const m of css.matchAll(/animation(?:-name)?\s*:\s*([^;}]+)/g)) {
      for (const word of m[1]!.split(/[\s,]+/)) if (/^cv-[\w-]+$/.test(word)) named.add(word);
    }
    expect(named.size).toBeGreaterThan(0);
    for (const name of named) expect(defined.has(name), name).toBe(true);
  });

  it('move in steps when they never end, so the window is not painted on every frame for as long as one runs', () => {
    const endless = [...css.matchAll(/animation\s*:\s*([^;}]*\binfinite\b[^;}]*)/g)].map((m) => m[1]!.trim());
    expect(endless.length).toBeGreaterThanOrEqual(2);
    for (const animation of endless) expect(animation, animation).toMatch(/\bsteps\(\s*\d+/);
  });

  it('stop for the application\'s own Reduce motion as they do for the system\'s', () => {
    expect(css).toMatch(/\.is-reduce-motion \.cv-status-pulse\s*\{\s*animation:\s*none;?\s*\}/);
    expect(css).toMatch(/\.is-reduce-motion \.cv-glyph-node\.is-failing::before\s*\{\s*animation:\s*none;/);
  });
});

/**
 * No element of the diagram is set apart in a layer of its own by a style
 * of ours, and nothing the size of the sheet ever is.
 *
 * A layer's picture is kept in memory whole. One per device, link or label
 * is hundreds of megabytes on a page of a few hundred devices; and in WebKit
 * one is enough to start the rest, twice over. Whatever is painted after a
 * layer and touches it becomes a layer too. And the drawing itself, which
 * is moved and scaled as one element, becomes a layer as large as the sheet
 * the moment anything inside it is one: seen in the application's window on
 * a page of 640 devices, a single note whose text was longer than its box,
 * and so scrolled, made the drawing a layer of 5,212 by 15,260 pixels; sent
 * to the back of the page it made 272 layers, one for every device and
 * label drawn over it. So there is no small layer in the diagram. The
 * diagram is one layer, its host (see the rule on `.cv-canvas .react-flow`
 * in the stylesheet), and what it holds is only painted.
 *
 * This reads every rule whose selector names something the diagram draws,
 * in the stylesheet and in the canvas theme's own, and fails on a
 * declaration that makes a layer in WebKit or in Chromium: `will-change`, a
 * filter, a transform with depth, `perspective`, a hidden back face, a fade
 * or a slide (a transition of opacity or of a transform is a layer while it
 * runs), a position held against scrolling, a box that scrolls. What the
 * diagram draws is not a list kept here by hand: it is every class the
 * diagram's own components write, read from their source. One rule is let
 * through and named below: the drawing itself for as long as it is dragged
 * about, in Chromium only. In WebKit the pane is a layer for as long, grown
 * by a room that is bounded beforehand and cut off there, which has tests of
 * its own at the end (`lib/panSlide.ts`). The browser check `e2e/diagramlayers.mjs` asks
 * the same of what the page ends up with, styles written by components
 * included.
 */

/** A rule of the stylesheet: its selector, the at-rules it is under, and its
 *  declarations. */
interface Rule { selector: string; under: string[]; declarations: [string, string][] }

/** Every style rule of the file, those inside `@media` and `@supports`
 *  included; keyframes are not style rules and are left out. */
function rules(text: string = css, under: string[] = []): Rule[] {
  const out: Rule[] = [];
  let i = 0;
  while (i < text.length) {
    const open = text.indexOf('{', i);
    if (open < 0) break;
    let depth = 1;
    let close = open + 1;
    while (close < text.length && depth > 0) {
      if (text[close] === '{') depth++;
      else if (text[close] === '}') depth--;
      close++;
    }
    const head = text.slice(i, open).trim();
    const body = text.slice(open + 1, close - 1);
    if (/^@(?:media|supports|layer|container)\b/.test(head)) out.push(...rules(body, [...under, head]));
    else if (!head.startsWith('@')) {
      const declarations: [string, string][] = [];
      for (const declaration of body.split(';')) {
        const colon = declaration.indexOf(':');
        if (colon < 0) continue;
        declarations.push([declaration.slice(0, colon).trim().toLowerCase(), declaration.slice(colon + 1).trim()]);
      }
      out.push({ selector: head.replace(/\s+/g, ' '), under, declarations });
    }
    i = close;
  }
  return out;
}

/** The components that draw inside the diagram: a device and a note, a
 *  link and everything drawn along it, whatever puts its elements into the
 *  drawing through `flowLayers` (the sheet, the ink, the guides), and the
 *  chips and the breadcrumb over the pane. Found by where they are, so the
 *  next one is read without being named here. */
const COMPONENTS = fileURLToPath(new URL('../components/', import.meta.url));
function diagramComponents(): string[] {
  const within = (folder: string) => readdirSync(join(COMPONENTS, folder))
    .filter((name) => name.endsWith('.tsx') && !name.includes('.test.'))
    .map((name) => join(COMPONENTS, folder, name));
  const intoTheDrawing = within('.').filter((path) => /from '\.\/flowLayers'/.test(readText(path)));
  return [...within('nodes'), ...within('edges'), ...intoTheDrawing, join(COMPONENTS, 'ClusterChips.tsx')];
}

/** Every class of ours those components write. Comments are left out: a
 *  class named in one is not written on an element. */
function diagramClasses(): Set<string> {
  const out = new Set<string>();
  for (const path of diagramComponents()) {
    const source = readText(path).replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    for (const m of source.matchAll(/(?<![\w-])cv-[a-z0-9]+(?:-[a-z0-9]+)*(?![\w-])/g)) out.add(m[0]);
  }
  return out;
}

/** Not the diagram's own although a component of the diagram writes it: the
 *  one canvas of the travelling dots, a picture the size of the pane for
 *  the whole page, which is what a layer is for; held by its own test in
 *  `the diagram's own layer` below. */
const NOT_DRAWN = new Set(['cv-link-dots']);

/** What the diagram draws once per device, link, label, chip or page, and
 *  the element that holds them all and moves with the pan: the engine's own
 *  elements, the families a class may be put together in (a status, a kind),
 *  and every class the diagram's components write. The canvas of the page
 *  drawn from far out (`cv-far-view`) is not here: one picture the size of
 *  the pane, as the travelling dots are. */
const WRITTEN = diagramClasses();
const DRAWN = [
  /\.react-flow__(?:viewport|nodes?|edges?|edge-[\w-]+|edgelabel-renderer|handle|connection[\w-]*|nodesselection|selection|resize-control)(?![\w-])/,
  /\.cv-(?:glyph|node|edge|handle|status|cluster|zone|card|star)(?:-[\w-]+)?(?![\w-])/,
  /\.cv-page(?:-grid)?(?![\w-])/,
];
const isDrawn = (selector: string): boolean => selector.split(',').some((part) =>
  DRAWN.some((re) => re.test(part))
  || [...part.matchAll(/\.(cv-[a-z0-9]+(?:-[a-z0-9]+)*)(?![\w-])/g)].some((m) => WRITTEN.has(m[1]!) && !NOT_DRAWN.has(m[1]!)));

/** Why a declaration would set its element apart in a layer, or null. */
function layerOf(property: string, value: string): string | null {
  const v = value.replace(/\s*!important\s*$/, '').trim().toLowerCase();
  switch (property) {
    case 'will-change':
      return v === 'auto' ? null : 'asks for a layer';
    case 'filter':
    case 'backdrop-filter':
    case '-webkit-backdrop-filter':
      return v === 'none' ? null : 'a filter is a layer in WebKit';
    case 'transform':
      return /(?:translatez|translate3d|scalez|scale3d|rotatex|rotatey|rotate3d|matrix3d|perspective)\s*\(/.test(v) ? 'a transform with depth is a layer' : null;
    case 'perspective':
      return v === 'none' ? null : 'perspective is a layer';
    case 'backface-visibility':
    case '-webkit-backface-visibility':
      return v === 'hidden' ? 'a hidden back face is a layer' : null;
    case 'transition':
    case 'transition-property': {
      if (v === 'none') return null;
      // A transition that names no property is one of every property.
      const named = v.split(',').map((part) => part.trim().split(/\s+/).find((word) => /^[a-z-]+$/.test(word) && !/^(?:ease|ease-in|ease-out|ease-in-out|linear|step-start|step-end|allow-discrete|normal)$/.test(word)) ?? 'all');
      const layered = named.filter((name) => name === 'all' || LAYERED.includes(name));
      return layered.length ? `a transition of ${layered.join(', ')} is a layer while it runs` : null;
    }
    case 'position':
      return v === 'fixed' || v === 'sticky' ? `position ${v} is a layer in WebKit` : null;
    case 'overflow':
    case 'overflow-x':
    case 'overflow-y':
      return /\b(?:auto|scroll)\b/.test(v) ? 'a box that scrolls is a layer in WebKit' : null;
    default:
      return null;
  }
}

/** The one rule that asks for a layer inside the diagram's own: the drawing
 *  for as long as a pan's drag lasts, by the middle button or by the hand
 *  held with space, where the engine is Chromium and the page is not drawn
 *  from far out. */
const SLID = ':root[data-engine="blink"] .react-flow:not([data-far]) .react-flow__pane.dragging .react-flow__viewport, '
  + ':root[data-engine="blink"] .react-flow[data-hand]:not([data-far]) .react-flow__viewport';

/** And the one that asks for it in WebKit: the pane, not what it holds. */
const SLID_PANE = ':root[data-engine="webkit"] .react-flow[data-slid] .react-flow__pane';

describe('what the diagram draws', () => {
  const drawn = [...rules(css), ...rules(themeCss)].filter((rule) => isDrawn(rule.selector));

  it('is read from the components that draw it: a device, a note, a link and what is drawn along one, the sheet, the ink, the chips', () => {
    const files = diagramComponents().map((path) => path.slice(COMPONENTS.length).replace(/\\/g, '/').replace(/^\//, ''));
    expect(files).toEqual(expect.arrayContaining([
      'nodes/DeviceNode.tsx', 'nodes/NoteNode.tsx', 'edges/LiveEdge.tsx', 'edges/LinkBands.tsx', 'edges/DiagnosisOverlay.tsx',
      'CanvasFlow.tsx', 'Page.tsx', 'InkLayer.tsx', 'ClusterChips.tsx',
    ]));
    for (const name of [
      'cv-note', 'cv-note-body', 'cv-inline-edit', 'cv-inline-edit-multi', 'cv-glyph-node', 'cv-edge-label', 'cv-diag-badge', 'cv-link-band',
      'cv-livecard', 'cv-ink', 'cv-boundary-chip', 'cv-cable-tag', 'cv-port-ticks', 'cv-comment-badge', 'cv-lock', 'cv-cluster-chip', 'cv-page',
    ]) {
      expect(WRITTEN.has(name), name).toBe(true);
    }
    expect(WRITTEN.size).toBeGreaterThan(80);
  });

  it('is found in the stylesheets: devices, links, labels, notes, the sheet, and the theme\'s own rules for them', () => {
    const selectors = drawn.map((rule) => rule.selector).join('\n');
    for (const name of [
      '.react-flow__node', '.react-flow__edge', '.react-flow__handle', '.cv-glyph-node', '.cv-glyph-label', '.cv-edge-hit', '.cv-status-pulse',
      '.cv-cluster-chip', '.cv-page', '.cv-note', '.cv-inline-edit-multi', '.cv-livecard', '.cv-link-band', '.cv-diag-badge',
      '.cv-canvas[data-theme="blueprint-classic"] .cv-glyph-node',
    ]) {
      expect(selectors, name).toContain(name);
    }
    expect(drawn.length).toBeGreaterThan(250);
  });

  it('has no style that sets an element apart in a layer of its own, but the drawing while it is dragged about in Chromium', () => {
    const offenders: string[] = [];
    for (const rule of drawn) {
      for (const [property, value] of rule.declarations) {
        const why = layerOf(property, value);
        if (why) offenders.push(`${rule.selector} { ${property}: ${value} }`);
      }
    }
    // The one layer inside the diagram's own: the drawing for as long as a
    // pan's drag lasts, which is what lets Chromium move it without
    // painting it again (the stylesheet says what that was measured to be
    // worth, and what it cost in WebKit). Never kept after the drag, and
    // never on a page drawn from far out.
    expect(offenders).toEqual([`${SLID} { will-change: transform }`]);
  });

  it('holds no box that scrolls: a note shows what its box has room for, and so does a text box while it is typed into', () => {
    const declared = (selector: string, property: string) => rules().filter((rule) => rule.selector === selector)
      .flatMap((rule) => rule.declarations).filter(([name]) => name === property).map(([, value]) => value);
    expect(declared('.cv-note', 'overflow')).toEqual(['hidden']);
    // A field of several lines scrolls unless it is told not to, and no
    // rule of ours would show that: said here by name.
    expect(declared('.cv-inline-edit-multi', 'overflow')).toEqual(['hidden']);
  });

  it('reads a declaration for what it is', () => {
    expect(layerOf('will-change', 'transform')).not.toBeNull();
    expect(layerOf('will-change', 'auto')).toBeNull();
    expect(layerOf('filter', 'drop-shadow(0 0 0 transparent)')).not.toBeNull();
    expect(layerOf('transform', 'translateZ(0)')).not.toBeNull();
    expect(layerOf('transform', 'translate(-50%, 0) scale(1.2)')).toBeNull();
    expect(layerOf('transition', 'opacity 160ms ease')).not.toBeNull();
    expect(layerOf('transition', 'background 120ms, transform 120ms')).not.toBeNull();
    expect(layerOf('transition', '120ms ease')).not.toBeNull();
    expect(layerOf('transition', 'stroke-width 120ms ease, color 120ms')).toBeNull();
    expect(layerOf('position', 'sticky')).not.toBeNull();
    expect(layerOf('overflow', 'hidden auto')).not.toBeNull();
    expect(layerOf('overflow', 'visible')).toBeNull();
  });
});

describe('the diagram\'s own layer', () => {
  const hosts = rules().filter((rule) => rule.selector === '.cv-canvas .react-flow');

  it('is its host, by a depth of one pixel, which holds whatever the engine decides about memory', () => {
    const onScreen = hosts.filter((rule) => rule.under.length === 0);
    expect(onScreen).toHaveLength(1);
    expect(onScreen[0]!.declarations).toEqual([['transform', 'translateZ(1px)']]);
  });

  it('is not made on paper', () => {
    const onPaper = hosts.filter((rule) => rule.under.some((at) => /^@media\s+print\b/.test(at)));
    expect(onPaper).toHaveLength(1);
    expect(onPaper[0]!.declarations).toEqual([['transform', 'none']]);
  });

  it('holds one more while the view is dragged, the drawing in Chromium and the pane in WebKit, beside the one picture of the travelling dots', () => {
    const asks = rules().filter((rule) => rule.declarations.some(([property, value]) => property === 'will-change' && value !== 'auto'));
    expect(asks.map((rule) => rule.selector)).toEqual([SLID, SLID_PANE, '.cv-link-dots.is-live']);
  });

  it('is in WebKit a pane cut off at its own edge, of a size worked out from the pane alone, and only while the page says it slides', () => {
    const pane = rules().filter((rule) => rule.selector === SLID_PANE);
    expect(pane).toHaveLength(1);
    // Never on paper.
    expect(pane[0]!.under).toEqual(['@media screen']);
    const said = (property: string) => pane[0]!.declarations.filter(([name]) => name === property).map(([, value]) => value);
    // Without these the layer is as large as whatever is drawn. The first
    // is what an engine without the second reads.
    expect(said('overflow')).toEqual(['hidden', 'clip']);
    expect(said('width')).toEqual(['calc(100% + 2 * var(--slide-x)) !important']);
    expect(said('height')).toEqual(['calc(100% + 2 * var(--slide-y)) !important']);
    // And its room is not handed down to every device and link.
    for (const name of ['--slide-x', '--slide-y', '--slide-at', '--slide-frame']) expect(css).toMatch(new RegExp(`@property ${name} \\{[^}]*inherits: false;`));
  });

  it('holds still in that pane both things React Flow places by the view: the drawing, and the frame a selection box left', () => {
    const held = (part: string) => rules().filter((rule) => rule.selector === `:root[data-engine="webkit"] .react-flow[data-slid] ${part}`)
      .flatMap((rule) => rule.declarations).filter(([name]) => name === 'transform' || name === '--slide-frame');
    expect(held('.react-flow__viewport')).toEqual([['transform', 'var(--slide-at) !important']]);
    expect(held('.react-flow__nodesselection')).toEqual([['--slide-frame', 'inherit'], ['transform', 'var(--slide-frame) !important']]);
  });

  it('never has the drawing in a layer of its own in WebKit: no rule moves it apart without naming Chromium', () => {
    // In the application's window on Linux that layer was the whole sheet
    // whatever the zoom, 300 MB by the engine's count on a page of 640
    // devices, and the drag drew four or five frames in three seconds.
    const onTheDrawing = [...rules(css), ...rules(themeCss)].filter((rule) => /\.react-flow__viewport(?![\w-])/.test(rule.selector)
      && rule.declarations.some(([property, value]) => layerOf(property, value) !== null));
    expect(onTheDrawing.map((rule) => rule.selector)).toEqual([SLID]);
    for (const rule of onTheDrawing) for (const part of rule.selector.split(', ')) expect(part.startsWith(':root[data-engine="blink"] ')).toBe(true);
  });
});
