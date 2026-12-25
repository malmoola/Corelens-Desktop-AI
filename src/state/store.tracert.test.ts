/**
 * A trace asked for from a device's menu.
 *
 * The menu item used to open a card of its own over the diagram, with its
 * own run and its own memory of the last one. It asks the Tracert tab now:
 * the tab is opened and the request is handed over once. The address
 * becomes the tab's own destination; the one the path tools share is left
 * as the person typed it.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { readText } from '../lib/sourceText.fixture';
import { useStore } from './store';

afterEach(() => {
  useStore.getState().requestTracert(null);
  useStore.getState().setTracertTo(null);
  useStore.getState().requestPanelTab(null);
  useStore.getState().setPathQuestion({ to: '', app: '', protocol: 'tcp', port: '', vrf: '' });
});

describe('a trace asked for from a device', () => {
  it('opens the Tracert tab and waits to be taken, leaving the shared question alone', () => {
    useStore.getState().setPathQuestion({ to: '198.51.100.1', port: '443', vrf: 'BLUE' });
    useStore.setState({ panelOpen: false });

    useStore.getState().requestTracert('192.0.2.10');

    const s = useStore.getState();
    expect(s.tracertRequest).toBe('192.0.2.10');
    expect(s.pathQuestion, 'the destination typed for Path-Trace is kept').toEqual({ to: '198.51.100.1', app: '', protocol: 'tcp', port: '443', vrf: 'BLUE' });
    expect(s.tracertTo, 'the tab sets its own destination when it takes the request').toBeNull();
    expect(s.panelRequest).toBe('tracert');
    expect(s.panelOpen, 'a closed dock is opened for it').toBe(true);
  });

  it('is cleared once taken', () => {
    useStore.getState().requestTracert('192.0.2.10');
    useStore.getState().requestTracert(null);
    expect(useStore.getState().tracertRequest).toBeNull();
  });
});

describe('the device menu', () => {
  const read = (file: string) => readText(new URL(`../components/${file}`, import.meta.url));

  it('sends Traceroute to the Tracert tab and draws no card of its own', () => {
    const canvas = read('Canvas.tsx');
    expect(canvas).toMatch(/label: 'Traceroute', onSelect: \(\) => useStore\.getState\(\)\.requestTracert\(primaryTarget\)/);
    expect(canvas).not.toContain('TraceroutePanel');
  });

  it('offers no Traceroute while presenting, which hides the dock', () => {
    expect(read('Canvas.tsx')).toMatch(/\.\.\.\(primaryTarget && !presenting\s*\n\s*\? \[\{ label: 'Traceroute'/);
  });

  it('is answered by the tab from this machine, whatever From was set to, once no trace is running', () => {
    const tab = read('TracertPanel.tsx');
    expect(tab).toMatch(/if \(requested === null \|\| asked === null \|\| st\.tracertRun\.busy\) return;\s*\n\s*st\.requestTracert\(null\);/);
    expect(tab).toMatch(/setSource\('machine'\);\s*\n\s*start\('machine', asked\);/);
    expect(tab).toMatch(/\}, \[requested, busy\]\);/);
  });
});
