/**
 * A row that names a drawn device leads to it.
 *
 * The inventory, the register and the guide are full screens drawn over
 * the diagram. Showing a device from one of them has to take the screen
 * away as well, or the device is selected behind it and nothing is seen
 * to happen.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

const initial = useStore.getState();
afterEach(() => useStore.setState(initial, true));

const pageId = () => useStore.getState().doc.activePageId;

describe('showing a device on the diagram', () => {
  it('closes the register, the tools screen or the guide in front of it', () => {
    for (const screen of ['registerOpen', 'toolsOpen', 'helpOpen'] as const) {
      useStore.setState({ registerOpen: false, toolsOpen: false, helpOpen: false, [screen]: true });
      useStore.getState().revealOnCanvas(pageId(), 'n1', null);
      const s = useStore.getState();
      expect([s.registerOpen, s.toolsOpen, s.helpOpen], screen).toEqual([false, false, false]);
    }
  });

  it('selects the device and asks the canvas to move to it', () => {
    const before = useStore.getState().revealRequest?.n ?? 0;
    useStore.getState().revealOnCanvas(pageId(), 'n1', 'e1');
    const s = useStore.getState();
    expect(s.selectedNodeId).toBe('n1');
    expect(s.selectedEdgeId).toBe('e1');
    expect(s.revealRequest).toEqual({ n: before + 1, nodeId: 'n1', edgeId: 'e1' });
  });
});
