import { fileURLToPath } from 'url';
import { readdirSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

import { readText } from '../lib/sourceText.fixture';
import { renderDiagramSvg } from '../lib/diagram';
import { capsFor } from '../lib/linkStyle';
import type { TopoEdge, TopoNode } from '../state/store';
import type { ProjectMeta } from '../types/domain';
import {
  BLUEPRINT,
  EDGE_ROLE_STYLE,
  LINK_ROLES,
  blueprintCaps,
  blueprintKind,
  blueprintStroke,
  DRAWING_ROLES,
  bpVarName,
  groundFor,
  isWanLink,
  linkRole,
  type BlueprintToken,
  type LinkEnd,
} from './blueprint-classic';

const css = readText(fileURLToPath(new URL('./blueprint-classic.css', import.meta.url))).replace(/\/\*[\s\S]*?\*\//g, '');

describe('the tokens', () => {
  it('are declared in the stylesheet with the same values as in the module', () => {
    for (const [token, value] of Object.entries(BLUEPRINT)) {
      const name = bpVarName(token as BlueprintToken);
      const m = new RegExp(`${name}:\\s*([^;]+);`).exec(css);
      expect(m, `${name} is declared`).not.toBeNull();
      expect(m![1]!.trim().toLowerCase()).toBe(value.toLowerCase());
    }
  });

  it('declares no token the module does not have', () => {
    const names = new Set(Object.keys(BLUEPRINT).map((k) => bpVarName(k as BlueprintToken)));
    const declared = [...css.matchAll(/(--bp-[a-z-]+):/g)].map((m) => m[1]);
    expect(declared.filter((n) => !names.has(n!))).toEqual([]);
  });

  it('is the only place a colour is written: the theme’s components carry no hex value', () => {
    const dir = fileURLToPath(new URL('./blueprint-classic/', import.meta.url));
    for (const f of readdirSync(dir).filter((n) => n.endsWith('.tsx'))) {
      const src = readText(`${dir}${f}`).replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, '');
      expect(src.match(/#[0-9a-fA-F]{3,8}\b/g) ?? [], f).toEqual([]);
    }
  });
});

describe('the stylesheet leaves nothing behind', () => {
  it('scopes every rule to the theme’s canvas or to an element only the theme draws', () => {
    const selectors = [...css.matchAll(/([^{}]+)\{[^{}]*\}/g)].map((m) => m[1]!.trim());
    expect(selectors.length).toBeGreaterThan(20);
    const loose = selectors
      // Split on the commas between selectors, not the ones inside :is().
      .flatMap((s) => s.split(/,(?![^(]*\))/))
      .map((s) => s.trim())
      .filter((s) => !s.startsWith('.cv-canvas[data-theme="blueprint-classic"]') && !s.startsWith('.cv-bp-') && !/^\.react-flow:has\(\.cv-minimap\) \.cv-bp-/.test(s));
    expect(loose).toEqual([]);
  });
});

describe('what a device is drawn as', () => {
  it('follows the type, and for a switch its role or name', () => {
    expect(blueprintKind('firewall')).toBe('firewall');
    expect(blueprintKind('router')).toBe('router');
    expect(blueprintKind('internet')).toBe('cloud');
    expect(blueprintKind('mpls-cloud')).toBe('cloud');
    expect(blueprintKind('server')).toBe('server');
    expect(blueprintKind('blade-chassis')).toBe('bladeChassis');
    expect(blueprintKind('storage')).toBe('storage');
    expect(blueprintKind('core-switch')).toBe('l3core');
    expect(blueprintKind('distribution-switch', 'spine')).toBe('spine');
    expect(blueprintKind('access-switch', undefined, 'DC1-LEAF-01')).toBe('leaf');
    expect(blueprintKind('l3-switch', 'Core')).toBe('l3core');
    expect(blueprintKind('access-switch')).toBe('switch');
    // A word inside another word is not a place in a fabric.
    expect(blueprintKind('access-switch', undefined, 'LEAF01')).toBe('leaf');
    expect(blueprintKind('access-switch', undefined, 'LEAFLETS')).toBe('switch');
    expect(blueprintKind('access-switch', undefined, 'HARDCORE')).toBe('switch');
  });

  it('keeps its ordinary glyph where the theme has no art for it', () => {
    expect(blueprintKind('ip-phone')).toBeNull();
    expect(blueprintKind('generic')).toBeNull();
  });
});

describe('a link’s role', () => {
  const end = (deviceType: string, role?: string, label?: string): LinkEnd => ({ kind: blueprintKind(deviceType, role, label), deviceType });

  it('is untrust outside a firewall and trust inside it', () => {
    expect(linkRole(end('firewall'), end('router'))).toBe('untrust');
    expect(linkRole(end('internet'), end('firewall'))).toBe('untrust');
    expect(linkRole(end('firewall'), end('core-switch'))).toBe('trust');
  });

  it('is access to a server or an endpoint, and fabric between switches', () => {
    expect(linkRole(end('access-switch', 'leaf'), end('server'))).toBe('access');
    expect(linkRole(end('ip-phone'), end('access-switch'))).toBe('access');
    expect(linkRole(end('distribution-switch', 'spine'), end('access-switch', 'leaf'))).toBe('fabric');
    expect(linkRole(end('router'), end('router'))).toBe('fabric');
  });

  it('marks a carrier circuit for its bolt', () => {
    expect(isWanLink({ cableType: 'wan' }, end('router'), end('router'))).toBe(true);
    expect(isWanLink({}, end('router'), end('mpls-cloud'))).toBe(true);
    expect(isWanLink({}, end('router'), end('core-switch'))).toBe(false);
  });

  it('is stroked from the one map the legend is built from', () => {
    expect(Object.keys(EDGE_ROLE_STYLE).sort()).toEqual([...LINK_ROLES].sort());
    const ink = (t: BlueprintToken) => t;
    for (const [a, b, role] of [
      [end('firewall'), end('router'), 'untrust'],
      [end('firewall'), end('core-switch'), 'trust'],
      [end('access-switch', 'leaf'), end('server'), 'access'],
      [end('distribution-switch', 'spine'), end('access-switch', 'leaf'), 'fabric'],
    ] as const) {
      const s = blueprintStroke({}, 'healthy', a, b, ink);
      expect(s.role).toBe(role);
      expect(s.color).toBe(EDGE_ROLE_STYLE[role].token);
      expect(s.width).toBe(EDGE_ROLE_STYLE[role].width);
    }
  });

  it('is dashed in the alarm colour when down, and keeps a colour given by hand', () => {
    const ink = (t: BlueprintToken) => t;
    const down = blueprintStroke({}, 'down', end('firewall'), end('router'), ink);
    expect(down.color).toBe('alarm');
    expect(down.dash).toBeTruthy();
    expect(blueprintStroke({}, 'healthy', end('firewall'), end('router'), ink, { own: '#123456' }).color).toBe('#123456');
    expect(blueprintStroke({}, 'warning', end('firewall'), end('router'), ink, { warning: 'amber' }).color).toBe('amber');
  });
});

describe('a role given by hand', () => {
  const end = (deviceType: string): LinkEnd => ({ kind: blueprintKind(deviceType), deviceType });
  const ink = (t: BlueprintToken) => t;

  it('wins over the role the ends would give, for every role the legend shows', () => {
    for (const role of LINK_ROLES) {
      const s = blueprintStroke({ drawingRole: role }, 'healthy', end('router'), end('router'), ink);
      expect(s.role).toBe(role);
      expect(s.color).toBe(EDGE_ROLE_STYLE[role].token);
      expect(s.width).toBe(EDGE_ROLE_STYLE[role].width);
      expect(s.dash).toBe(EDGE_ROLE_STYLE[role].dash);
    }
  });

  it('makes a carrier circuit with a bolt, drawn as fabric', () => {
    const s = blueprintStroke({ drawingRole: 'wan' }, 'healthy', end('router'), end('core-switch'), ink);
    expect(s.wan).toBe(true);
    expect(s.role).toBe('fabric');
    expect(DRAWING_ROLES).toEqual(['fabric', 'access', 'untrust', 'trust', 'boundary', 'wan']);
  });

  it('wins over a colour the link carries for the standard look, but not over down', () => {
    expect(blueprintStroke({ drawingRole: 'trust' }, 'healthy', end('router'), end('router'), ink, { own: '#123456' }).color).toBe('linkTrust');
    expect(blueprintStroke({ drawingRole: 'auto' }, 'healthy', end('router'), end('router'), ink, { own: '#123456' }).color).toBe('#123456');
    expect(blueprintStroke({ drawingRole: 'trust' }, 'down', end('router'), end('router'), ink).color).toBe('alarm');
  });
});

describe('arrowheads', () => {
  it('are not drawn from a link’s direction in the theme, but ends chosen by hand and a traced path keep theirs', () => {
    expect(capsFor(blueprintCaps({ direction: 'forward' }))).toEqual({ start: 'none', end: 'none' });
    expect(capsFor(blueprintCaps({ direction: 'both', endCap: 'diamond' as const }))).toEqual({ start: 'none', end: 'diamond' });
    expect(capsFor(blueprintCaps({ direction: 'forward' }), 1)).toEqual({ start: 'none', end: 'arrow' });
  });
});

describe('the ground', () => {
  it('is white in the theme whatever the toggle says, and the toggle’s otherwise', () => {
    expect(groundFor('blueprint-classic', 'dark')).toBe('light');
    expect(groundFor('standard', 'dark')).toBe('dark');
    expect(groundFor('standard', 'light')).toBe('light');
  });
});

describe('the export', () => {
  const meta: ProjectMeta = {
    id: 'p', name: 'Two data centres', customer: 'Example Customer', site: '', ticket: '',
    engineer: 'A. Engineer', description: '', createdAt: Date.UTC(2026, 0, 2), updatedAt: Date.UTC(2026, 0, 3), archived: false,
  };
  const dev = (id: string, x: number, deviceType: string, label: string): TopoNode =>
    ({ id, type: 'device', position: { x, y: 0 }, width: 76, height: 76, data: { label, deviceType, tags: [], addresses: [] } }) as unknown as TopoNode;
  const edge = (id: string, source: string, target: string, over: Record<string, unknown> = {}): TopoEdge =>
    ({ id, source, target, data: { sourcePortLabel: '', targetPortLabel: '', label: '', pathType: 'straight', direction: 'none', width: 2, color: '#888888', enabled: true, maintenance: false, healthRule: { type: 'manual', manualStatus: 'unknown' }, ...over } }) as unknown as TopoEdge;
  const nodes = [dev('fw', 0, 'firewall', 'dc1-fw-01'), dev('r', 300, 'router', 'dc1-rtr-01'), dev('c', 600, 'mpls-cloud', 'Carrier A')];
  const edges = [edge('e1', 'fw', 'r'), edge('e2', 'r', 'c')];
  const render = (theme?: 'blueprint-classic') =>
    renderDiagramSvg({ meta, nodes, edges, nodeStatus: () => 'unknown', linkStatus: () => 'unknown', includeTitleBlock: true, nodeStyle: 'glyph', ground: 'dark', theme, now: new Date(0) });

  it('draws the theme: white sheet, its art, bold capital names, role colours, a bolt and the title block', () => {
    const svg = render('blueprint-classic');
    expect(svg).toContain(`fill="${BLUEPRINT.canvas}"`);
    expect(svg).toContain('DC1-FW-01');
    expect(svg).toContain(BLUEPRINT.linkUntrust);
    expect(svg).toContain(BLUEPRINT.wanBolt);
    expect(svg).toContain('Drawing title');
    expect(svg).toContain('Example Customer');
    expect(svg).toContain(BLUEPRINT.meta);
    // Standalone: no stylesheet variable survives into the file.
    expect(svg).not.toContain('var(--');
  });

  it('draws a role given by hand, no arrowhead from the direction, and the star', () => {
    const marked = [dev('a', 0, 'router', 'a'), { ...dev('b', 300, 'router', 'b'), data: { label: 'b', deviceType: 'router', tags: [], addresses: [], starred: true } } as unknown as TopoNode];
    const svg = renderDiagramSvg({
      meta, nodes: marked, edges: [edge('e', 'a', 'b', { drawingRole: 'untrust', direction: 'forward' })],
      nodeStatus: () => 'unknown', linkStatus: () => 'unknown', includeTitleBlock: false, nodeStyle: 'glyph', ground: 'dark', theme: 'blueprint-classic', now: new Date(0),
    });
    expect(svg).toContain(BLUEPRINT.linkUntrust);
    expect(svg).not.toContain('marker-end');
    expect(svg.match(/class="cv-star"/g)).toHaveLength(1);
    expect(svg).toContain(BLUEPRINT.star);
  });

  it('draws the star without the theme too, and no star where none was given', () => {
    const svg = renderDiagramSvg({
      meta, nodes: [{ ...dev('s', 0, 'router', 's'), data: { label: 's', deviceType: 'router', tags: [], addresses: [], starred: true } } as unknown as TopoNode],
      edges: [], nodeStatus: () => 'unknown', linkStatus: () => 'unknown', includeTitleBlock: false, nodeStyle: 'card', ground: 'dark', now: new Date(0),
    });
    expect(svg.match(/class="cv-star"/g)).toHaveLength(1);
    expect(render('blueprint-classic')).not.toContain('class="cv-star"');
  });

  it('draws none of it without the theme', () => {
    const svg = render();
    expect(svg).not.toContain(BLUEPRINT.wanBolt);
    expect(svg).not.toContain('Drawing title');
    expect(svg).not.toContain('DC1-FW-01');
  });
});
