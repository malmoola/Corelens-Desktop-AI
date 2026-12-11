/**
 * The racks screen as it first draws: what the toolbar starts with and
 * what a device's faceplate carries. Rendered to markup, without a DOM.
 */
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it } from 'vitest';

import { RackPanel } from './RackPanel';
import { useStore, type TopoNode } from '../state/store';

const dev = (id: string, label: string, deviceType: string, over: Record<string, unknown> = {}) =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    width: 76,
    height: 76,
    data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...over },
  }) as TopoNode;

const blank = useStore.getState().doc;

function project(nodes: TopoNode[]) {
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      racks: [{ id: 'r1', name: 'RACK-A', units: 12 }],
      pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes, edges: [] } : p)),
    },
  }));
}

/** Markup rendered on the server reads the store's initial state, so the
 *  state a test set is put there while it renders, and taken back after. */
function render(element: React.ReactElement): string {
  const initial = useStore.getInitialState() as unknown as Record<string, unknown>;
  const was = { ...initial };
  Object.assign(initial, useStore.getState());
  try {
    return renderToStaticMarkup(element);
  } finally {
    Object.assign(initial, was);
  }
}

afterEach(() => {
  useStore.setState({ doc: blank });
});

/** The opening tag of the element carrying `marker`, and what follows it up to its close. */
function element(html: string, marker: string): string {
  const at = html.indexOf(marker);
  if (at < 0) return '';
  const start = html.lastIndexOf('<', at);
  const end = html.indexOf('</button>', at);
  return html.slice(start, end < 0 ? undefined : end);
}

describe('the racks screen', () => {
  it('starts with the Cables tick off, so cables are drawn only once it is ticked', () => {
    project([
      dev('a', 'SW-A', 'access-switch', { rack: 'RACK-A', rackU: 10, rackUnits: 1, portCount: 24 }),
      dev('b', 'SW-B', 'access-switch', { rack: 'RACK-A', rackU: 9, rackUnits: 1, portCount: 24 }),
    ]);
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, edges: [{ id: 'l1', source: 'a', target: 'b', type: 'live', data: { sourcePortLabel: 'Gi1/0/1', targetPortLabel: 'Gi1/0/2', enabled: true } }] as never } : p)),
      },
    }));
    const html = render(<RackPanel />);
    const label = /<label[^>]*title="[^"]*"[^>]*><input type="checkbox"([^>]*)\/>Cables<\/label>/.exec(html);
    expect(label, 'the Cables tick is on the toolbar').not.toBeNull();
    expect(label![1]).not.toContain('checked');
  });

  it('draws a switch with its uplinks and no copper-port squares, so its name has the room', () => {
    const long = 'access-switch-01.floor-2.building-a.example.net';
    project([dev('sw', long, 'access-switch', { rack: 'RACK-A', rackU: 10, rackUnits: 1, portCount: 48 })]);
    const html = render(<RackPanel />);
    const plate = element(html, 'data-device="sw"');
    expect(plate).toContain(`cv-rack-item-label">${long}<`);
    expect(plate).toContain('cv-fascia is-uplinks');
    expect(plate).not.toContain('cv-fascia is-ports');
  });

  it('draws a firewall with its lights and no copper-port squares', () => {
    project([dev('fw', 'EDGE-FW', 'firewall', { rack: 'RACK-A', rackU: 8, rackUnits: 1, portCount: 8 })]);
    const plate = element(render(<RackPanel />), 'data-device="fw"');
    expect(plate).toContain('cv-fascia is-leds');
    expect(plate).not.toContain('cv-fascia is-ports');
  });

  it('keeps a patch panel’s jacks, which are what it is', () => {
    project([dev('pp', 'PANEL-1', 'patch-panel', { rack: 'RACK-A', rackU: 6, rackUnits: 1, portCount: 24 })]);
    const plate = element(render(<RackPanel />), 'data-device="pp"');
    expect(plate).toContain('cv-fascia is-jacks');
  });
});
