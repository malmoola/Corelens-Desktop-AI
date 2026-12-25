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

describe('building racks from devices that say no height', () => {
  const drawn = (id: string, label: string, over: Record<string, unknown> = {}) =>
    ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'access-switch', tags: ['discovered'], addresses: [], rack: 'R1', model: 'ZZ-48P', ...over } }) as never;
  const draw = (nodes: never[], over: Record<string, unknown> = {}) => useStore.setState((st) => ({
    doc: { ...st.doc, deviceTemplates: [], racks: [], ...over, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes } : p)) },
    past: [],
  }));
  const data = (id: string) => useStore.getState().doc.pages[0]!.nodes.find((n) => n.id === id)!.data as Record<string, unknown>;

  // No discovery says a height, so three switches that named their rack made
  // none, and the message said every one of them was already in it.
  it('places them at one unit, names them, and one undo takes it all back', () => {
    draw([drawn('a', 'ACC-1'), drawn('b', 'ACC-2'), drawn('c', 'ACC-3')]);
    const said = useStore.getState().buildRacksFromDevices();
    expect(said).toMatchObject({ racks: 1, placed: 3, full: [], assumed: ['ACC-1', 'ACC-2', 'ACC-3'], stacked: [], unsaid: [], blocked: [] });
    expect(useStore.getState().doc.racks!.map((r) => r.name)).toEqual(['R1']);
    expect(['a', 'b', 'c'].map((id) => [data(id).rackUnits, data(id).rackU])).toEqual([[1, 42], [1, 41], [1, 40]]);
    // Built again, there is nothing to add and nothing is taken for granted.
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ racks: 0, placed: 0, assumed: [], named: 3 });
    useStore.getState().undo();
    expect(data('a').rackUnits).toBeUndefined();
    expect(useStore.getState().doc.racks ?? []).toEqual([]);
  });

  it('takes the height an imported template or the stack\'s own members give', () => {
    draw([
      drawn('t', 'CORE', { model: 'EX-96P-R' }),
      drawn('s', 'STACK', { stackKind: 'StackWise', stackMembers: '1 active FOC0000TEST\n2 standby FOC0001TEST\n3 member FOC0002TEST' }),
      drawn('h', 'HALF', { stackKind: 'StackWise Virtual', stackSplit: true, stackMembers: '1 active FOC0003TEST\n2 standby FOC0004TEST' }),
    ], { deviceTemplates: [{ id: 'nb', name: 'EX 96P', source: 'netbox', manufacturer: 'Example Networks', model: 'EX Series 96P', partNumber: 'EX-96P-R', units: 2, depth: 'full' }] });
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ placed: 3, assumed: ['HALF'], stacked: [{ label: 'STACK', units: 3 }] });
    expect(data('t')).toMatchObject({ rackUnits: 2, rackU: 41, rackDepth: 'full' });
    expect(data('s')).toMatchObject({ rackUnits: 3, rackU: 38 });
    expect(data('h')).toMatchObject({ rackUnits: 1, rackU: 37 });
  });

  it('takes no height for granted on what is not mounted in a rack, and says which those are', () => {
    // The field is Rack / room: an access point may name a room by it.
    draw([drawn('p', 'AP-1', { deviceType: 'access-point', rack: 'Room 2' }), drawn('q', 'PDU-1', { deviceType: 'pdu' })]);
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ racks: 0, placed: 0, unsaid: ['AP-1', 'PDU-1'], named: 2 });
    expect(data('p').rackUnits).toBeUndefined();
    expect(useStore.getState().past).toHaveLength(0);
  });

  it('keeps the U a device already says, and leaves one alone that does not fit there', () => {
    draw([drawn('n', 'NEIGH', { rackUnits: 1, rackU: 10 }), drawn('x', 'SAME-U', { rackU: 10 }), drawn('y', 'ROOMY', { rackU: 3 })]);
    const said = useStore.getState().buildRacksFromDevices();
    expect(said).toMatchObject({ placed: 1, assumed: ['ROOMY'] });
    expect(said.blocked.map((b) => b.label)).toEqual(['SAME-U']);
    expect(data('y')).toMatchObject({ rackUnits: 1, rackU: 3 });
    expect(data('x').rackUnits).toBeUndefined();
    expect(data('x').rackU).toBe(10);
  });

  it('gives no height to a device its rack has no room for', () => {
    draw([drawn('a', 'ACC-1'), drawn('b', 'ACC-2')], { racks: [{ id: 'r', name: 'R1', units: 1 }] });
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ placed: 1, full: ['ACC-2'], assumed: ['ACC-1'] });
    expect(data('b').rackUnits).toBeUndefined();
  });

  it('makes the rack a zero-U device alone names', () => {
    draw([drawn('q', 'PDU-1', { deviceType: 'pdu', rackUnits: 0 })]);
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ racks: 1, placed: 0, unsaid: [] });
  });

  it('says that no device names a rack where none does', () => {
    draw([drawn('a', 'ACC-1', { rack: '' })]);
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ racks: 0, placed: 0, named: 0 });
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
    // With heights, the racks build themselves around them; the two that no
    // template gave one stand as 1U, and are named.
    expect(useStore.getState().buildRacksFromDevices()).toMatchObject({ racks: 1, placed: 4, assumed: ['CORE', 'Unnamed'] });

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

describe('undoing work in the racks', () => {
  const said = () => useStore.getState().statusMessage;
  const rack = { id: 'r', name: 'Rack A', units: 10, items: [] };
  const start = () => useStore.setState((st) => ({
    doc: { ...st.doc, racks: [rack] as never, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [device('sw', 'SW-1', '', 1), device('sx', 'SX-1', '', 1)] } : p)) },
    past: [], future: [], statusMessage: null, toolsOpen: false, registerOpen: false,
  }));

  it('is said on the diagram, where nothing of it is seen, with what it was about', () => {
    start();
    useStore.getState().placeInRack('sw', 'r', 4);
    expect(u('sw')).toBe(4);
    useStore.getState().undo();
    expect(u('sw')).toBeUndefined();
    expect(said()).toBe('Undone in Racks: SW-1.');
    useStore.getState().redo();
    expect(u('sw')).toBe(4);
    expect(said()).toBe('Done again in Racks: SW-1.');
    useStore.getState().addRack('Rack B', 12);
    useStore.getState().undo();
    expect(said()).toBe('Undone in Racks: Rack B.');
  });

  it('is not said on the racks themselves, nor is an edit the diagram shows', () => {
    start();
    useStore.setState({ toolsOpen: true, toolsView: 'racks' });
    useStore.getState().placeInRack('sw', 'r', 4);
    useStore.setState({ statusMessage: null });
    useStore.getState().undo();
    expect(said()).toBeNull();
    useStore.setState({ toolsOpen: false });
    useStore.getState().commit();
    useStore.getState().updateNodeData('sw', { label: 'SW-ONE' });
    useStore.setState({ statusMessage: null });
    useStore.getState().undo();
    expect(said()).toBeNull();
  });
});
