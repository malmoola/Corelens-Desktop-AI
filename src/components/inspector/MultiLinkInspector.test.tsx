/**
 * Several links selected: the inspector offers the label's font and text
 * size beside cable, path, line and width, and shows a value the links
 * disagree on as mixed. Rendered to markup, without a DOM.
 */
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it } from 'vitest';

import { Inspector } from './Inspector';
import { useStore, type TopoNode } from '../../state/store';

const blank = { doc: useStore.getState().doc, meta: useStore.getState().meta };

const dev = (id: string) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id, deviceType: 'router', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } }) as TopoNode;
const link = (id: string, labelStyle?: Record<string, unknown>) => ({
  id, source: 'a', target: 'b', type: 'live', selected: true, data: { enabled: true, label: id, ...(labelStyle ? { labelStyle } : {}) },
});

function selected(edges: ReturnType<typeof link>[]) {
  useStore.setState((st) => ({
    meta: { id: 'p', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false },
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [dev('a'), dev('b')], edges: edges as never } : p)) },
  }));
  return render(<Inspector />);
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
  useStore.setState(blank);
});

/** The opening tag of the control labelled `label`. */
const control = (html: string, tag: 'select' | 'input', label: string) =>
  new RegExp(`<${tag}\\b[^>]*aria-label="${label}"[^>]*>`).exec(html)?.[0] ?? '';

describe('devices and links selected together', () => {
  const both = (devices: string[]) => {
    useStore.setState((st) => ({
      meta: { id: 'p', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false },
      selectedNodeId: devices.length === 1 ? devices[0]! : null,
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: ['a', 'b', 'c'].map((id) => ({ ...dev(id), selected: devices.includes(id) })), edges: [link('l1')] as never } : p)) },
    }));
    return render(<Inspector />).replace(/<!-- -->/g, '');
  };

  it('counts the links in the heading, and says how many of each', () => {
    const html = both(['a', 'b', 'c']);
    expect(html).toContain('4 selected');
    expect(html).toContain('3 devices, 1 link');
  });

  it('names a link selected beside one device', () => {
    expect(both(['a'])).toContain('Selected with it: 1 link');
  });
});

describe('several links selected', () => {
  it('offers the label font and text size for all of them, with the values they share', () => {
    const html = selected([link('l1', { font: 'mono', size: 14 }), link('l2', { font: 'mono', size: 14 }), link('l3', { font: 'mono', size: 14 })]);
    expect(html).toContain('3 links selected');
    const font = /<select\b[^>]*aria-label="Label font of every selected link"[^>]*>([\s\S]*?)<\/select>/.exec(html);
    expect(font, 'a font for every selected link').not.toBeNull();
    expect(font![1]).toMatch(/<option value="mono" selected="">/);
    expect(control(html, 'input', 'Label text size of every selected link')).toContain('value="14"');
  });

  it('shows a font and a size the links disagree on as mixed', () => {
    const html = selected([link('l1', { font: 'serif', size: 12 }), link('l2', { font: 'mono' }), link('l3')]);
    const font = /<select\b[^>]*aria-label="Label font of every selected link"[^>]*>([\s\S]*?)<\/select>/.exec(html);
    expect(font![1]).toMatch(/<option value="__mixed" disabled="" selected="">/);
    const size = control(html, 'input', 'Label text size of every selected link');
    expect(size).toContain('value=""');
    expect(size).toContain('placeholder="Mixed"');
  });
});
