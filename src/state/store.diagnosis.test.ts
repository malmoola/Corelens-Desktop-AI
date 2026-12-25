/**
 * A diagnosis on the map shares the canvas's highlight with the other tools
 * that light it: whichever asked last owns it, and letting go clears only
 * one's own.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

const report = (id: string, over: Record<string, unknown> = {}) =>
  ({
    id,
    scope: { kind: 'path', src: 'A', dst: 'B' },
    depth: 'quick',
    symptom: null,
    startedMs: 0,
    finishedMs: 0,
    cancelled: false,
    summary: [],
    devices: [],
    causes: [],
    findings: [],
    passed: [],
    notChecked: [],
    plan: [],
    diff: null,
    path: { src: 'A', dst: 'B', hops: [{ device: 'A', inPort: '', outPort: '', checks: [] }], firstBreak: null, probe: [], note: '' },
    playbooks: [],
    ...over,
  }) as never;

afterEach(() => useStore.setState({ diagnosis: null, canvasHighlight: null, highlightOwner: null, drawer: null, canvasPath: null }));

describe('the diagnosis on the map and the highlight', () => {
  it('a traced path taking the highlight takes the diagnosis off the map', () => {
    const s = useStore.getState();
    s.showDiagnosis(report('d1'));
    s.setCanvasHighlight(new Set(['n1']), 'diagnosis');
    expect(useStore.getState().diagnosis?.report.id).toBe('d1');
    expect(useStore.getState().highlightOwner).toBe('diagnosis');

    s.setCanvasHighlight(new Set(['n9']), 'path');
    expect(useStore.getState().diagnosis).toBeNull();
    expect(useStore.getState().highlightOwner).toBe('path');
    expect([...useStore.getState().canvasHighlight!]).toEqual(['n9']);
  });

  it("clearing lets go only of one's own", () => {
    const s = useStore.getState();
    s.setCanvasHighlight(new Set(['n1']), 'path');
    s.setCanvasHighlight(null, 'filter');
    expect(useStore.getState().canvasHighlight).not.toBeNull();
    s.clearDiagnosis();
    expect(useStore.getState().canvasHighlight).not.toBeNull();
    s.setCanvasHighlight(null, 'path');
    expect(useStore.getState().canvasHighlight).toBeNull();
  });

  it('taking the diagnosis off the map releases its highlight and closes its drawer, and only for that run', () => {
    const s = useStore.getState();
    s.showDiagnosis(report('d1'));
    s.setCanvasHighlight(new Set(['n1']), 'diagnosis');
    s.openDrawer({ kind: 'diagnoseHop', runId: 'd1', leg: 0, hop: 0 });
    s.clearDiagnosis('d2');
    expect(useStore.getState().diagnosis).not.toBeNull();
    s.clearDiagnosis('d1');
    expect(useStore.getState().diagnosis).toBeNull();
    expect(useStore.getState().canvasHighlight).toBeNull();
    expect(useStore.getState().drawer).toBeNull();
  });

  it('opens on the page holding the break and asks for a fit each time it is shown', () => {
    const doc = useStore.getState().doc;
    const pg = doc.pages[0]!;
    const devicePage = (id: string, labels: string[]) => ({ ...pg, id, name: id, nodes: labels.map((l, i) => ({ id: `${id}-${i}`, type: 'device', position: { x: 0, y: 0 }, data: { label: l, deviceType: 'switch', tags: [] } })), edges: [] });
    useStore.setState({ doc: { ...doc, pages: [devicePage('p1', ['A', 'B', 'C']), devicePage('p2', ['C2', 'BRK'])] as never, activePageId: 'p1' } });
    const r = report('d3', {
      path: {
        src: 'A', dst: 'BRK', firstBreak: 3, probe: [], note: '',
        hops: ['A', 'B', 'C', 'BRK'].map((device) => ({ device, inPort: '', outPort: '', checks: [] })),
      },
    });
    useStore.getState().showDiagnosis(r);
    expect(useStore.getState().doc.activePageId).toBe('p2');
    const fit = useStore.getState().diagnosis!.fit;
    useStore.getState().showDiagnosis(r);
    expect(useStore.getState().diagnosis!.fit).toBe(fit + 1);
  });

  it("a filter brought up to date after an edit does not take a diagnosis's highlight", () => {
    const s = useStore.getState();
    s.setCanvasHighlight(new Set(['n1']), 'filter');
    s.showDiagnosis(report('d1'));
    s.setCanvasHighlight(new Set(['n2']), 'diagnosis');
    // The dock's filter re-runs on a page switch or a moved device, its
    // words unchanged: it lets go of its own and lights its matches again.
    s.setCanvasHighlight(null, 'filter');
    s.setCanvasHighlight(new Set(['n1']), 'filter', { refresh: true });
    expect(useStore.getState().diagnosis?.report.id).toBe('d1');
    expect(useStore.getState().highlightOwner).toBe('diagnosis');
    expect([...useStore.getState().canvasHighlight!]).toEqual(['n2']);
    // Brought up to date with nothing else lit, or over its own, it lights.
    s.clearDiagnosis();
    s.setCanvasHighlight(new Set(['n1']), 'filter', { refresh: true });
    expect(useStore.getState().highlightOwner).toBe('filter');
    s.setCanvasHighlight(new Set(['n3']), 'filter', { refresh: true });
    expect([...useStore.getState().canvasHighlight!]).toEqual(['n3']);
    // New words typed take it, from a diagnosis too.
    s.showDiagnosis(report('d2'));
    s.setCanvasHighlight(new Set(['n4']), 'filter');
    expect(useStore.getState().diagnosis).toBeNull();
    expect(useStore.getState().highlightOwner).toBe('filter');
  });

  it('letting go of a highlight that nobody holds tells nobody', () => {
    // The dock's filter lets go of the highlight whenever its matches are
    // worked out again with no words in it: after every edit and every
    // monitoring result. Nothing is lit then, and every subscriber on the
    // canvas being woken for it is work for nothing.
    let told = 0;
    const off = useStore.subscribe(() => {
      told += 1;
    });
    try {
      useStore.getState().setCanvasHighlight(null);
      useStore.getState().setCanvasHighlight(null, 'path');
      expect(told).toBe(0);
      useStore.getState().setCanvasHighlight(new Set(['n1']));
      useStore.getState().setCanvasHighlight(null);
      expect(told).toBe(2);
      expect(useStore.getState().canvasHighlight).toBeNull();
      expect(useStore.getState().highlightOwner).toBeNull();
    } finally {
      off();
    }
  });

  it("a traced path's arrows go with its highlight when a diagnosis or a filter takes it", () => {
    const s = useStore.getState();
    s.setCanvasHighlight(new Set(['a', 'b']), 'path');
    s.setCanvasPath(new Map([['ab', 1]]));
    s.showDiagnosis(report('d1'));
    expect(useStore.getState().canvasPath).toBeNull();
    s.clearDiagnosis();
    expect(useStore.getState().canvasPath).toBeNull();

    s.setCanvasHighlight(new Set(['a', 'b']), 'path');
    s.setCanvasPath(new Map([['ab', 1]]));
    s.setCanvasHighlight(new Set(['a']), 'filter');
    expect(useStore.getState().canvasPath).toBeNull();
    // The path lighting itself again keeps its arrows.
    s.setCanvasHighlight(new Set(['a', 'b']), 'path');
    s.setCanvasPath(new Map([['ab', 1]]));
    s.setCanvasHighlight(new Set(['a', 'b', 'c']), 'path');
    expect(useStore.getState().canvasPath).toEqual(new Map([['ab', 1]]));
  });
});
