/**
 * Blueprint Classic: the canvas drawn as a printed network drawing.
 *
 * A white sheet on a grey desk, flat front-panel device art in black and two
 * blues, bold capital names, and links coloured by what they carry rather
 * than by whether anything is watching them. Presentation only: nothing here
 * changes what a device or a link is, and nothing is written to the document.
 *
 * Every colour, stroke and face the theme paints with is a token here. The
 * stylesheet `blueprint-classic.css` declares the same tokens as CSS
 * variables (a test holds the two together); components read the variables,
 * and the export, which writes a standalone file, reads the values.
 */
import type { DeviceType, LinkCap, LinkData } from '../types/domain';
import { STAR_SIZE } from '../lib/starMark';
import type { ColourBy } from '../lib/tinting';

export type CanvasTheme = 'standard' | 'blueprint-classic';
export const CANVAS_THEMES: readonly CanvasTheme[] = ['standard', 'blueprint-classic'];
export const BLUEPRINT_THEME: CanvasTheme = 'blueprint-classic';
/** The width a device's name wraps at in the theme (its stylesheet's
 *  `max-width` for `.cv-glyph-label`). */
export const BLUEPRINT_NAME_WRAP = 132;
/** The face its names are written in, in capitals (the stylesheet's
 *  `--bp-font`, weight and letter spacing for `.cv-glyph-label`): what a
 *  name is measured by where it is cut to its room. */
export const BLUEPRINT_NAME_FACE = { family: 'Arial, Helvetica, Inter, sans-serif', weight: 700, spacingEm: 0.01 } as const;

export function isCanvasTheme(v: unknown): v is CanvasTheme {
  return typeof v === 'string' && (CANVAS_THEMES as readonly string[]).includes(v);
}

/** The tokens, by name. The CSS variable for each is `--bp-` and the name
 *  in kebab case (`linkFabric` is `--bp-link-fabric`). */
export const BLUEPRINT = {
  canvas: '#FFFFFF',
  workspace: '#E9ECEF',
  grid: '#F1F3F5',
  text: '#111111',
  textMuted: '#333333',
  meta: '#1F3FBF',
  linkFabric: '#1A1A1A',
  linkAccess: '#5B5BD6',
  linkUntrust: '#D62828',
  linkTrust: '#2B9348',
  boundary: '#2BAE4A',
  wanBolt: '#F2C200',
  cloudFill: '#CFE3F5',
  cloudStroke: '#2B5C8A',
  router: '#1E88C7',
  core: '#0D6EAB',
  alarm: '#D32F2F',
  select: '#1E88C7',
  star: '#FFD43B',
  starStroke: '#5C4300',
  /** The sheet's edge, the minimap's and the controls' frame. */
  frame: '#1F2328',
  /** An annotation's dashed outline. */
  annotation: '#9AA5B1',
  font: 'Arial, Helvetica, Inter, sans-serif',
} as const;

export type BlueprintToken = keyof typeof BLUEPRINT;

/** `linkFabric` → `--bp-link-fabric`. */
export function bpVarName(token: BlueprintToken): string {
  return `--bp-${token.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`;
}

/** The token as a value a style property takes on the canvas. */
export function bpVar(token: BlueprintToken): string {
  return `var(${bpVarName(token)})`;
}

/** How a token is resolved: through the stylesheet on the canvas, as its
 *  value in a file written to disk. */
export type BlueprintInk = (token: BlueprintToken) => string;
export const CANVAS_INK: BlueprintInk = bpVar;
export const FILE_INK: BlueprintInk = (token) => BLUEPRINT[token];

// ---------------------------------------------------------------------------
// Links by role

export type LinkRole = 'fabric' | 'access' | 'untrust' | 'trust' | 'boundary';

export interface RoleStyle {
  token: BlueprintToken;
  width: number;
  dash?: string;
}

/**
 * One map for the stroke of every role. The links read it and the legend is
 * built from it, so the two cannot say different things.
 */
export const EDGE_ROLE_STYLE: Readonly<Record<LinkRole, RoleStyle>> = {
  fabric: { token: 'linkFabric', width: 1 },
  access: { token: 'linkAccess', width: 1.25 },
  untrust: { token: 'linkUntrust', width: 1.5 },
  trust: { token: 'linkTrust', width: 1.5 },
  boundary: { token: 'boundary', width: 2.5, dash: '8 6' },
};

export const LINK_ROLES: readonly LinkRole[] = ['fabric', 'access', 'untrust', 'trust', 'boundary'];

/** A link that is down: dashed, in the alarm colour, whatever its role. */
export const DOWN_STYLE = { token: 'alarm' as BlueprintToken, dash: '6 4' };

// ---------------------------------------------------------------------------
// Devices by kind

export type BlueprintKind =
  | 'firewall'
  | 'router'
  | 'l3core'
  | 'spine'
  | 'leaf'
  | 'server'
  | 'bladeChassis'
  | 'storage'
  | 'switch'
  | 'cloud';

const CLOUDS = new Set<string>(['cloud', 'internet', 'mpls-cloud', 'private-cloud']);
const SWITCHES = new Set<string>(['distribution-switch', 'access-switch', 'l2-switch', 'l3-switch', 'wireless-controller']);

/** A word in the device's role, or failing that its name, that says where
 *  in a fabric it stands. Read as a whole word, any case. */
function fabricPlace(role: string | undefined, label: string | undefined): 'spine' | 'leaf' | 'core' | null {
  for (const text of [role, label]) {
    if (!text) continue;
    // A word, or one with a number after it (LEAF01), not a word inside
    // another (LEAFLETS).
    if (/\bspine(?![a-z])/i.test(text)) return 'spine';
    if (/\bleaf(?![a-z])/i.test(text)) return 'leaf';
    if (/\bcore(?![a-z])/i.test(text)) return 'core';
  }
  return null;
}

/**
 * What a device is drawn as. From its type, and for a switch from its role
 * (or, drawn by hand with no role, its name): a spine, a leaf or a core.
 * Null for a type the theme has no art of its own for; it keeps its usual
 * glyph, drawn in the theme's ink.
 */
export function blueprintKind(deviceType: DeviceType | string, role?: string, label?: string): BlueprintKind | null {
  if (deviceType === 'firewall' || deviceType === 'waf') return 'firewall';
  if (deviceType === 'router' || deviceType === 'vpn') return 'router';
  if (CLOUDS.has(deviceType)) return 'cloud';
  if (deviceType === 'server' || deviceType === 'vm-host' || deviceType === 'vm') return 'server';
  if (deviceType === 'blade-chassis') return 'bladeChassis';
  if (deviceType === 'storage') return 'storage';
  if (deviceType === 'core-switch' || SWITCHES.has(deviceType)) {
    const place = fabricPlace(role, label);
    if (place === 'spine') return 'spine';
    if (place === 'leaf') return 'leaf';
    if (place === 'core' || deviceType === 'core-switch') return 'l3core';
    return 'switch';
  }
  return null;
}

/** What one end of a link is, as the role rule needs it. */
export interface LinkEnd {
  kind: BlueprintKind | null;
  deviceType: string;
}

const ACCESS_ENDS = new Set<string>([
  'server', 'vm', 'vm-host', 'blade-chassis', 'storage', 'endpoint', 'ip-phone', 'printer', 'camera',
  'access-point', 'application', 'database',
]);
const OUTSIDE = new Set<BlueprintKind>(['router', 'cloud']);
const FABRIC = new Set<BlueprintKind>(['spine', 'leaf', 'l3core', 'switch']);

/**
 * A link's role, from what is at its two ends: the outside of a firewall
 * (towards a router or a carrier) is untrust and its inside trust; a link to
 * a server, storage or an endpoint is access; switch to switch is fabric.
 * Anything else is drawn as fabric. A boundary is not a link's role but an
 * area's (a zone is outlined in it); it is in the map for the legend.
 */
export function linkRole(a: LinkEnd, b: LinkEnd): LinkRole {
  const fw = a.kind === 'firewall' ? b : b.kind === 'firewall' ? a : null;
  if (fw) return fw.kind && OUTSIDE.has(fw.kind) ? 'untrust' : 'trust';
  if (ACCESS_ENDS.has(a.deviceType) || ACCESS_ENDS.has(b.deviceType)) return 'access';
  if (a.kind && b.kind && FABRIC.has(a.kind) && FABRIC.has(b.kind)) return 'fabric';
  return 'fabric';
}

/** The roles a person can give a link by hand, 'wan' among them. */
export const DRAWING_ROLES = ['fabric', 'access', 'untrust', 'trust', 'boundary', 'wan'] as const;
export type DrawingRole = (typeof DRAWING_ROLES)[number];

/** The role a link was given by hand, if any. A carrier circuit is drawn as
 *  fabric with a bolt. */
export function chosenRole(data: Pick<LinkData, 'drawingRole'>): LinkRole | null {
  const r = data.drawingRole;
  if (!r || r === 'auto') return null;
  return r === 'wan' ? 'fabric' : r;
}

/** A network drawing carries no arrowheads: a link's direction is not drawn
 *  in the theme. Ends chosen by hand, and the way a traced path runs, still
 *  are. */
export function blueprintCaps<T extends { direction?: string; startCap?: LinkCap; endCap?: LinkCap }>(data: T): T & { direction: 'none' } {
  return { ...data, direction: 'none' };
}

/** Whether a link is a carrier circuit, marked with a bolt at its middle:
 *  one given the WAN cable type, or one that reaches a cloud. */
export function isWanLink(data: Pick<LinkData, 'cableType'>, a: LinkEnd, b: LinkEnd): boolean {
  return data.cableType === 'wan' || a.kind === 'cloud' || b.kind === 'cloud';
}

/** A five-pointed star of radius 7, centred on 0,0: the mark on a starred
 *  device. */
export const STAR_PATH =
  'M0 -7 L1.65 -2.27 L6.66 -2.16 L2.67 0.87 L4.11 5.66 L0 2.8 L-4.11 5.66 L-2.67 0.87 L-6.66 -2.16 L-1.65 -2.27 Z';

/** The star as a standalone mark, centred on x,y, in a file's own colours:
 *  `STAR_SIZE` across, as on the canvas at full size, outlined dark so it
 *  stands off a white sheet as well as a dark one. */
export function starMarkup(x: number, y: number): string {
  const k = Math.round((STAR_SIZE / 14) * 1000) / 1000;
  return `<path class="cv-star" transform="translate(${x} ${y}) scale(${k})" d="${STAR_PATH}" fill="${BLUEPRINT.star}" stroke="${BLUEPRINT.starStroke}" stroke-width="1" stroke-linejoin="round"/>`;
}

/** A lightning bolt on a 12-unit square, centred on 0,0, for the middle of a
 *  WAN link. */
export const WAN_BOLT_PATH = 'M1.5 -6 L-3.5 0.8 L-0.4 0.8 L-1.5 6 L3.5 -0.8 L0.4 -0.8 Z';

/** The machine preference, kept like the other view settings. */
export const THEME_KEY = 'corelens.view.canvasTheme';
export const TITLE_BLOCK_KEY = 'corelens.view.blueprintTitleBlock';

export function readCanvasTheme(): CanvasTheme {
  try {
    const v = localStorage.getItem(THEME_KEY);
    return isCanvasTheme(v) ? v : 'standard';
  } catch {
    return 'standard';
  }
}

export function readTitleBlock(): boolean {
  try {
    return localStorage.getItem(TITLE_BLOCK_KEY) !== '0';
  } catch {
    return true;
  }
}

/** The ground the canvas's own colours are taken from: the theme is drawn on
 *  white, whatever the ground toggle says. */
export function groundFor(theme: CanvasTheme, ground: 'dark' | 'light'): 'dark' | 'light' {
  return theme === 'blueprint-classic' ? 'light' : ground;
}

/** What a page's devices are coloured by in a theme: Blueprint Classic draws
 *  each in the colours of its own art, so there it is nothing of the page's. */
export function colouringFor(theme: CanvasTheme, by: ColourBy | undefined): ColourBy {
  return theme === 'blueprint-classic' ? 'health' : by ?? 'health';
}

/** How a link is stroked in the theme. */
export interface BlueprintStroke {
  role: LinkRole;
  color: string;
  width: number;
  dash: string | undefined;
  /** A carrier circuit: a bolt goes at its middle. */
  wan: boolean;
}

/**
 * A link's stroke in the theme: its role's colour and width, dashed in the
 * alarm colour when it is down. `own` is a colour the link was given by hand
 * (or a drawn link no device confirms), which stays: it was chosen, and a
 * role is only inferred. A warning keeps the warning colour, which still means
 * what it means. `kindDash` is the dash what the link is already draws (a
 * tunnel, a logical hop), kept over the role's.
 */
export function blueprintStroke(
  data: Pick<LinkData, 'cableType' | 'drawingRole'>,
  status: string,
  a: LinkEnd,
  b: LinkEnd,
  ink: BlueprintInk,
  opts: { own?: string | null; warning?: string; kindDash?: string } = {},
): BlueprintStroke {
  const chosen = chosenRole(data);
  const role = chosen ?? linkRole(a, b);
  const style = EDGE_ROLE_STYLE[role];
  const wan = data.drawingRole === 'wan' || isWanLink(data, a, b);
  if (status === 'down') return { role, color: ink(DOWN_STYLE.token), width: style.width, dash: DOWN_STYLE.dash, wan };
  // A role chosen for this link was chosen for this drawing, so it wins over
  // a colour the link carries for the standard look.
  const own = chosen ? null : opts.own;
  const color = own ?? (status === 'warning' && opts.warning ? opts.warning : ink(style.token));
  return { role, color, width: style.width, dash: opts.kindDash ?? style.dash, wan };
}
