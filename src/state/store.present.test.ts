/**
 * What the canvas keeps while it is presented, and with the project.
 *
 * A presentation shows the page alone: what is selected is let go for as
 * long as it lasts and selected again after it. The ground the diagram is
 * drawn on is the project's own, kept with it like when its port labels
 * show, and another project opened is drawn on its own.
 */
import { beforeEach, describe, expect, it } from 'vitest';

import { emptyDocument, useStore } from './store';

const device = (id: string, selected = false) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, selected, data: { label: id, deviceType: 'router', tags: [], addresses: [] } }) as never;
const page = () => useStore.getState().doc.pages[0]!;
const marked = () => [...page().nodes, ...page().edges].filter((o) => o.selected).map((o) => o.id);

beforeEach(() => {
  useStore.setState({ doc: emptyDocument(), presenting: false, viewOnly: false, dirty: false, past: [], future: [], selectedNodeId: null, selectedEdgeId: null });
});

describe('presenting', () => {
  beforeEach(() => {
    useStore.setState((st) => ({
      doc: { ...st.doc, pages: st.doc.pages.map((p) => ({ ...p, nodes: [device('a', true), device('b', true), device('c')], edges: [{ id: 'e', source: 'a', target: 'b', selected: true, data: {} } as never] })) },
      selectedNodeId: 'a',
    }));
  });

  it('lets go of what is selected, and selects it again after', () => {
    useStore.getState().setPresenting(true);
    expect(marked()).toEqual([]);
    expect(useStore.getState().selectedNodeId).toBeNull();
    useStore.getState().setPresenting(false);
    expect(marked()).toEqual(['a', 'b', 'e']);
    expect(useStore.getState().selectedNodeId).toBe('a');
    expect(useStore.getState().dirty).toBe(false);
    expect(useStore.getState().past).toHaveLength(0);
  });

  it('leaves nothing selected on another page than the one it began on', () => {
    useStore.getState().setPresenting(true);
    useStore.setState((st) => ({ doc: { ...st.doc, pages: [...st.doc.pages, { ...st.doc.pages[0]!, id: 'p2', nodes: [device('z')], edges: [] }], activePageId: 'p2' } }));
    useStore.getState().setPresenting(false);
    expect(marked()).toEqual([]);
    expect(useStore.getState().selectedNodeId).toBeNull();
  });
});

describe('the ground', () => {
  it('is kept with the project, and is the dark one where none was chosen', () => {
    useStore.getState().setGround('light');
    expect(useStore.getState().settings.ground).toBe('light');
    expect(useStore.getState().doc.ground).toBe('light');
    expect(useStore.getState().dirty).toBe(true);
    const saved = useStore.getState().doc;
    // Another project, and this one again.
    useStore.setState({ doc: emptyDocument() });
    expect(useStore.getState().settings.ground).toBe('dark');
    useStore.setState({ doc: JSON.parse(JSON.stringify(saved)) });
    expect(useStore.getState().settings.ground).toBe('light');
    useStore.getState().setGround('dark');
    expect('ground' in JSON.parse(JSON.stringify(useStore.getState().doc))).toBe(false);
  });

  it('view only, it is looked at and not saved', () => {
    useStore.setState({ viewOnly: true });
    useStore.getState().setGround('light');
    expect(useStore.getState().settings.ground).toBe('light');
    expect(useStore.getState().doc.ground).toBeUndefined();
    expect(useStore.getState().dirty).toBe(false);
  });

  it('printing on white leaves the project on its own', () => {
    useStore.getState().setSettings({ ground: 'light' });
    expect(useStore.getState().doc.ground).toBeUndefined();
    useStore.getState().setSettings({ ground: 'dark' });
  });
});
