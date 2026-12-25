/**
 * A write a link or a device does not care about gives it back what it had.
 *
 * Each link and device reads the store through one selector, compared field
 * by field. That only pays if every field is the same value after a write
 * elsewhere — a fresh array or object anywhere in it re-renders every link
 * on the page for any write at all.
 */
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it } from 'vitest';
import { shallow } from 'zustand/shallow';

import { GLOW_LINKS, deviceViewOf, linkViewOf, manyLinksSelected, sameFields, type LinkAsk } from './canvasSelectors';
import { useStore } from './store';
import { LiveCard } from '../components/nodes/DeviceNode';

const dev = (id: string, x: number, data: Record<string, unknown> = {}, over: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y: 0 }, data: { label: id, deviceType: 'router', tags: [], addresses: [], ...data }, ...over }) as never;
const shape = (id: string) =>
  dev(id, -500, { deviceType: 'rectangle', style: { background: '#123456' } }, { width: 2000, height: 400 });
const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}) =>
  ({ id, source, target, type: 'live', data }) as never;
const probe = (id: string, objectId: string) =>
  ({ id, objectId, kind: 'icmp', target: '192.0.2.1', intervalMs: 5000, timeoutMs: 1000, enabled: true, isPrimary: true }) as never;

function page(nodes: unknown[], edges: unknown[], probes: unknown[] = []) {
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      probes: probes as never,
      pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)),
    },
    past: [],
    future: [],
    dirty: false,
    selectedNodeId: null,
    selectedEdgeId: null,
    runtime: new Map(),
  }));
}
afterEach(() => page([], []));

const ask: LinkAsk = { id: 'e1', source: 'a', target: 'b', leader: false, portChips: true, labelled: true };
const linkNow = () => linkViewOf(useStore.getState(), ask);
const deviceNow = () => deviceViewOf(useStore.getState(), 'a');

/** Each a write somewhere else on the page, or off it. */
const unrelated: [string, () => void][] = [
  ['another device moved', () => {
    const st = useStore.getState();
    useStore.setState({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: p.nodes.map((x) => (x.id === 'far' ? { ...x, position: { x: 900, y: 50 } } : x)) } : p)) },
    });
  }],
  ['another device selected', () => useStore.getState().select('far', null)],
  ['another probe answered', () => {
    const runtime = new Map(useStore.getState().runtime);
    runtime.set('p-far', { status: 'healthy', lastRttMs: 3, history: [] } as never);
    useStore.setState({ runtime });
  }],
  ['the project marked changed', () => useStore.setState({ dirty: true })],
  // Typed into the inspector: the link's own end gets a new node object,
  // though nothing the link draws has changed.
  ['a note typed on the far end of the link', () => {
    const st = useStore.getState();
    useStore.setState({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: p.nodes.map((x) => (x.id === 'b' ? { ...x, data: { ...x.data, notes: 'patch panel 4' } } as never : x)) } : p)) },
    });
  }],
  ['a probe added to another device', () => {
    const st = useStore.getState();
    useStore.setState({ doc: { ...st.doc, probes: [...st.doc.probes, probe('p-far2', 'far')] } });
  }],
];

describe('one selector per link', () => {
  for (const [what, write] of unrelated) {
    it(`gives back equal fields when ${what}`, () => {
      page([dev('a', 0), dev('b', 200), dev('far', 800), shape('box')], [link('e1', 'a', 'b', { label: 'uplink', sourcePortLabel: 'g0/1' }), link('e2', 'far', 'b')], [probe('p-e1', 'e1'), probe('p-far', 'far')]);
      const before = linkNow();
      write();
      const after = linkNow();
      expect(after.fills.length, 'the filled shape under the label was not found').toBe(1);
      for (const key of Object.keys(before) as (keyof typeof before)[]) {
        expect(after[key], `${key} changed for a write elsewhere`).toBe(before[key]);
      }
      expect(shallow(before, after)).toBe(true);
    });
  }

  it('changes when the link itself is selected', () => {
    page([dev('a', 0), dev('b', 200)], [link('e1', 'a', 'b')]);
    const before = linkNow();
    useStore.getState().select(null, 'e1');
    expect(linkNow().picked).toBe('link');
    expect(shallow(before, linkNow())).toBe(false);
  });

  it('changes when an end device is selected', () => {
    page([dev('a', 0), dev('b', 200)], [link('e1', 'a', 'b', { sourcePortLabel: 'g0/1' })]);
    const before = linkNow();
    const st = useStore.getState();
    useStore.setState({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: p.nodes.map((x) => (x.id === 'b' ? { ...x, selected: true } : x)) } : p)) },
    });
    expect(shallow(before, linkNow())).toBe(false);
  });

  it('changes when an end device\'s name block grows', () => {
    page([dev('a', 0), dev('b', 200)], [link('e1', 'a', 'b', { sourcePortLabel: 'g0/1' })]);
    const before = linkNow();
    const st = useStore.getState();
    useStore.setState({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: p.nodes.map((x) => (x.id === 'a' ? { ...x, data: { ...x.data, showDetails: true } } as never : x)) } : p)) },
    });
    expect(shallow(before, linkNow())).toBe(false);
  });

  it('changes when its own probe answers', () => {
    page([dev('a', 0), dev('b', 200)], [link('e1', 'a', 'b')], [probe('p-e1', 'e1')]);
    const runtime = new Map(useStore.getState().runtime);
    const result = { status: 'healthy', lastRttMs: 2, history: [] } as never;
    runtime.set('p-e1', result);
    useStore.setState({ runtime });
    expect(linkNow().live).toBe(result);
  });
});

describe('one selector per device', () => {
  for (const [what, write] of unrelated) {
    it(`gives back equal fields when ${what}`, () => {
      page([dev('a', 0), dev('b', 200), dev('far', 800)], [link('e1', 'a', 'b')], [probe('p-a', 'a'), probe('p-far', 'far')]);
      const before = deviceNow();
      write();
      const after = deviceNow();
      for (const key of Object.keys(before) as (keyof typeof before)[]) {
        expect(after[key], `${key} changed for a write elsewhere`).toBe(before[key]);
      }
      expect(shallow(before, after)).toBe(true);
    });
  }

  it('reads its own primary probe\'s result', () => {
    page([dev('a', 0)], [], [probe('p-a', 'a')]);
    const runtime = new Map(useStore.getState().runtime);
    const result = { status: 'down', lastRttMs: null, history: [] } as never;
    runtime.set('p-a', result);
    useStore.setState({ runtime });
    expect(deviceNow().live).toBe(result);
    expect(deviceNow().links).toBe(0);
  });
});

describe('sameFields', () => {
  it('answers what shallow answers for the views', () => {
    page([dev('a', 0), dev('b', 200)], [link('e1', 'a', 'b')], [probe('p-a', 'a')]);
    const one = linkNow();
    const two = linkNow();
    expect(sameFields(one, two)).toBe(shallow(one, two));
    expect(sameFields(one, two)).toBe(true);
    useStore.getState().select('a', null);
    const three = linkNow();
    expect(sameFields(one, three)).toBe(shallow(one, three));
    expect(sameFields(one, three)).toBe(false);
  });

  it('tells a missing key from one holding undefined', () => {
    expect(sameFields({ a: 1, b: undefined }, { a: 1 })).toBe(false);
    expect(sameFields({ a: 1 }, { a: 1, b: undefined })).toBe(false);
    expect(sameFields({ a: 1, b: undefined }, { a: 1, b: undefined })).toBe(true);
    expect(sameFields({ a: NaN }, { a: NaN })).toBe(true);
    expect(sameFields({ a: 0 }, { a: -0 })).toBe(false);
  });
});

describe('statuses worked out once per state', () => {
  it('follow a new set of results, a stopped session and an edited document', () => {
    page([dev('a', 0), dev('b', 200)], [link('e1', 'a', 'b', { healthRule: { type: 'both-endpoints' } })], [probe('p-a', 'a'), probe('p-b', 'b')]);
    const answer = (id: string, status: string) => {
      const runtime = new Map(useStore.getState().runtime);
      runtime.set(id, { status, lastRttMs: 2, history: [] } as never);
      useStore.setState({ runtime });
    };
    useStore.setState({ session: { id: 's', state: 'running', startedAt: 1 } });
    answer('p-a', 'healthy');
    answer('p-b', 'healthy');
    expect(useStore.getState().nodeStatus('a')).toBe('healthy');
    expect(useStore.getState().linkStatus('e1')).toBe('healthy');
    answer('p-b', 'down');
    expect(useStore.getState().nodeStatus('b')).toBe('down');
    expect(useStore.getState().linkStatus('e1')).toBe('down');
    const st = useStore.getState();
    useStore.setState({ doc: { ...st.doc, probes: st.doc.probes.map((p) => (p.id === 'p-b' ? { ...p, enabled: false } : p)) } });
    expect(useStore.getState().nodeStatus('b')).toBe('disabled');
    useStore.setState({ session: { id: null, state: 'stopped', startedAt: null } });
    expect(useStore.getState().nodeStatus('a')).toBe('unknown');
    expect(useStore.getState().linkStatus('e1')).toBe('unknown');
  });
});

describe('what a diagnosis lights, on paper', () => {
  afterEach(() => useStore.setState({ canvasHighlight: null, highlightOwner: null, printing: false }));

  it('prints nothing faded for a diagnosis, whose marks are not printed', () => {
    page([dev('a', 0), dev('b', 200)], []);
    useStore.setState({ canvasHighlight: new Set(['b']), highlightOwner: 'diagnosis' });
    expect(deviceViewOf(useStore.getState(), 'a').dimmed).toBe(true);
    useStore.setState({ printing: true });
    expect(deviceViewOf(useStore.getState(), 'a').dimmed).toBe(false);
    expect(deviceViewOf(useStore.getState(), 'b').hit).toBe(false);
    // A filter's highlight is the drawing's own, and prints as it is.
    useStore.setState({ highlightOwner: 'filter' });
    expect(deviceViewOf(useStore.getState(), 'a').dimmed).toBe(true);
  });
});

describe('how selected links are lit', () => {
  const nodes = Array.from({ length: 12 }, (_, i) => dev(`n${i}`, i * 100));
  const links = (selected: number) =>
    Array.from({ length: 11 }, (_, i) => ({ ...(link(`l${i}`, `n${i}`, `n${i + 1}`) as object), selected: i < selected }) as never);

  it('each by a glow of its own while they are few', () => {
    page(nodes, links(0));
    expect(manyLinksSelected(useStore.getState())).toBe(false);
    page(nodes, links(1));
    expect(manyLinksSelected(useStore.getState())).toBe(false);
    page(nodes, links(GLOW_LINKS));
    expect(manyLinksSelected(useStore.getState())).toBe(false);
  });

  it('and without one each once a box has selected more than that', () => {
    page(nodes, links(GLOW_LINKS + 1));
    expect(manyLinksSelected(useStore.getState())).toBe(true);
    // Let go of, they are few again.
    useStore.getState().selectNone();
    expect(manyLinksSelected(useStore.getState())).toBe(false);
  });

  it('is counted once for a list of links, however many ask', () => {
    let reads = 0;
    const watched = (links(GLOW_LINKS + 3) as { selected?: boolean }[]).map((l) => {
      const flag = l.selected;
      return Object.defineProperty({ ...l }, 'selected', { get: () => { reads += 1; return flag; }, enumerable: true });
    });
    page(nodes, watched);
    const st = useStore.getState();
    expect(manyLinksSelected(st)).toBe(true);
    const first = reads;
    expect(first).toBeLessThanOrEqual(GLOW_LINKS + 1);
    for (let i = 0; i < 500; i++) manyLinksSelected(st);
    expect(reads).toBe(first);
  });
});

describe('the result a device shows', () => {
  const checks = (web: string) => {
    page([dev('a', 0)], [], [probe('p1', 'a'), { ...(probe('p2', 'a') as object), kind: 'tcp', name: 'Web', isPrimary: false }]);
    const ran = (status: string, lastSummary: string) => ({ status, lastSummary, lastRttMs: 2, lastSuccessMs: 1, lastFailureMs: null, consecutiveFailures: 0, failureThreshold: 3, history: [] });
    useStore.setState({ runtime: new Map([['p1', ran('healthy', 'Reply')], ['p2', ran(web, 'Connection refused on port 443')]]) as never });
    const seen = deviceNow();
    return renderToStaticMarkup(createElement(LiveCard, { label: 'EDGE-1', status: seen.status, ink: '#fff', live: seen.live!, result: seen.result }));
  };

  it('names the check it is of, on the card too, where that is not the primary one', () => {
    expect(checks('down')).toContain('<dd>Web: Connection refused on port 443</dd>');
    expect(checks('healthy')).toContain('<dd>Reply</dd>');
  });
});
