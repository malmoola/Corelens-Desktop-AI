/**
 * Racks built from the devices leave what is already in a rack where it is.
 *
 * "Build racks from devices" gives a U to each device that names a rack and
 * has none. It looked only at the other devices: a U that a patch panel, a
 * PDU, a shelf or a reservation already held was given to a device as well.
 */
import { beforeEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

const device = (id: string, label: string, rack: string, rackUnits: number) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'switch', tags: [], addresses: [], rack, rackUnits } }) as never;
const u = (id: string) => (useStore.getState().doc.pages[0]!.nodes.find((n) => n.id === id)!.data as { rackU?: number }).rackU;

beforeEach(() => {
  useStore.setState((st) => ({ doc: { ...st.doc, racks: [], pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)) }, past: [], future: [], dirty: false }));
});

describe('building racks from devices', () => {
  it('does not place a device on a U a reservation holds', () => {
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        racks: [{ id: 'r', name: 'Rack A', units: 4, items: [{ id: 'res', kind: 'reserved', label: 'Reserved', units: 1, u: 4, face: 'front', depth: 'full' }] }] as never,
        pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [device('sw', 'SW', 'Rack A', 1)] } : p)),
      },
    }));
    useStore.getState().buildRacksFromDevices();
    expect(u('sw')).toBe(3);
  });

  it('says a rack is full where furniture leaves no room', () => {
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        racks: [{ id: 'r', name: 'Rack A', units: 2, items: [{ id: 'pp', kind: 'patch-panel', label: 'Panel', units: 2, u: 1, face: 'front', depth: 'full' }] }] as never,
        pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [device('sw', 'SW', 'Rack A', 1)] } : p)),
      },
    }));
    const said = useStore.getState().buildRacksFromDevices();
    expect(said.full).toEqual(['SW']);
    expect(u('sw')).toBeUndefined();
  });
});

describe('a rack item moved to another rack', () => {
  // It was made again in the other rack and taken out of this one: a bare
  // item of the same kind arrived, in two steps of undo, and its note, its
  // figures, its colour and its outlets stayed behind with nothing.
  it('is the same item, whole, in one step', () => {
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        racks: [
          { id: 'r1', name: 'RACK-01', units: 12, items: [{ id: 'res', kind: 'reserved', label: 'Reserved', units: 2, u: 10, face: 'front', depth: 'full', note: 'for the core pair', weightKg: 12 }] },
          { id: 'r2', name: 'RACK-02', units: 12, items: [{ id: 'pp', kind: 'patch-panel', label: 'Panel', units: 1, u: 5, face: 'front', depth: 'full' }] },
        ] as never,
      },
      past: [],
    }));
    expect(useStore.getState().moveFurniture('r1', 'res', 'r2', 8)).toBeNull();
    const [one, two] = useStore.getState().doc.racks!;
    expect(one!.items).toEqual([]);
    expect(two!.items!.find((f) => f.id === 'res')).toMatchObject({ kind: 'reserved', label: 'Reserved', units: 2, u: 8, note: 'for the core pair', weightKg: 12 });
    expect(useStore.getState().past).toHaveLength(1);
    // And it is refused where it would not fit, with nothing moved.
    expect(useStore.getState().moveFurniture('r2', 'res', 'r1', 20)).not.toBeNull();
    useStore.setState({ past: [] });
    useStore.getState().moveFurniture('r2', 'pp', 'r1', 3);
    expect(useStore.getState().moveFurniture('r2', 'res', 'r1', 3)).toMatch(/./);
    expect(useStore.getState().doc.racks![1]!.items!.map((f) => f.id)).toEqual(['res']);
  });
});

describe('filling heights from the imported templates', () => {
  const crawled = (id: string, label: string, model?: string) =>
    ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'switch', tags: ['discovered'], addresses: [], rack: 'Rack A', ...(model ? { model } : {}) } }) as never;
  const data = (id: string) => useStore.getState().doc.pages[0]!.nodes.find((n) => n.id === id)!.data as Record<string, unknown>;
  const template = (id: string, model: string, partNumber: string, units: number) =>
    ({ id, name: 'Example Networks ' + model, source: 'netbox', manufacturer: 'Example Networks', model, partNumber, units, depth: 'full', airflow: 'front-to-back' }) as never;

  it('gives every matched device its height in one step, says what matched nothing, and one undo takes it all back', () => {
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        deviceTemplates: [template('nb-48', 'EX Series 48P', 'EX-48P-R', 1), template('nb-96', 'EX Series 96P', 'EX-96P-R', 2)],
        pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [crawled('a', 'ACC-1', 'EX-48P-R'), crawled('b', 'ACC-2', 'ex 96p r'), crawled('c', 'CORE', 'ZZ-9000'), crawled('d', 'Unnamed')] } : p)),
      },
      past: [],
    }));
    const said = useStore.getState().fillHeightsFromTemplates();
    expect(said).toEqual({ filled: 2, unmatched: [{ label: 'CORE', model: 'ZZ-9000' }], noModel: 1, blocked: [] });
    expect(useStore.getState().past).toHaveLength(1);
    expect(data('a')).toMatchObject({ rackUnits: 1, rackDepth: 'full', airflow: 'front-to-back', vendor: 'Example Networks', model: 'EX-48P-R' });
    expect(data('b')).toMatchObject({ rackUnits: 2, model: 'ex 96p r' });
    expect(data('c').rackUnits).toBeUndefined();
    // With heights, the racks build themselves around them.
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ racks: 1, placed: 2 });

    useStore.getState().undo();
    useStore.getState().undo();
    for (const id of ['a', 'b']) {
      expect(data(id).rackUnits).toBeUndefined();
      expect(data(id).rackDepth).toBeUndefined();
      expect(data(id).airflow).toBeUndefined();
      expect(data(id).vendor).toBeUndefined();
    }
    // Nothing to fill is no step at all.
    useStore.setState((st) => ({ doc: { ...st.doc, deviceTemplates: [] }, past: [] }));
    expect(useStore.getState().fillHeightsFromTemplates()).toMatchObject({ filled: 0 });
    expect(useStore.getState().past).toHaveLength(0);
  });

  it('leaves a device already given a U unfilled where the template\'s height would not fit there', () => {
    // A sheet that gives a rack and a U but no height places a device that
    // has no height yet. A 2U template at U9 would reach U10, which NEIGH holds.
    const at = (id: string, label: string, rackU: number, over: Record<string, unknown>) =>
      ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'switch', tags: [], addresses: [], rack: 'Rack A', rackU, ...over } }) as never;
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        racks: [{ id: 'r', name: 'Rack A', units: 12 }] as never,
        deviceTemplates: [template('nb-96', 'EX Series 96P', 'EX-96P-R', 2)],
        pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [at('n', 'NEIGH', 10, { rackUnits: 1 }), at('y', 'TIGHT', 9, { model: 'EX-96P-R' }), at('z', 'ROOMY', 3, { model: 'EX-96P-R' }), at('w', 'TOP', 12, { model: 'EX-96P-R' })] } : p)),
      },
      past: [],
    }));
    const said = useStore.getState().fillHeightsFromTemplates();
    expect(said.filled).toBe(1);
    expect(said.blocked.map((b) => b.label)).toEqual(['TIGHT', 'TOP']);
    expect(data('y').rackUnits).toBeUndefined();
    expect(data('w').rackUnits).toBeUndefined();
    expect(data('z').rackUnits).toBe(2);
  });
});
