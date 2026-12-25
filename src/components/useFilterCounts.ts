import { useMemo } from 'react';

import { deviceCounts, filterActive, hidingUnmatched, litNodes, type DeviceCounts } from '../lib/canvasFilter';
import { activePage } from '../lib/pages';
import { useStore } from '../state/store';

export interface FilterCounts extends DeviceCounts {
  /** Whether what does not match is off the page rather than faint. */
  hiding: boolean;
}

/**
 * How many of the page's devices the filter and the focus leave, as one
 * count: the Types button, the Filter button, its panel and the line on the
 * canvas each worked out their own, of devices, of devices and texts, or of
 * whatever was drawn, and four numbers stood on one screen. Null with
 * nothing filtered.
 */
export function useFilterCounts(): FilterCounts | null {
  const nodes = useStore((s) => activePage(s.doc).nodes);
  const edges = useStore((s) => activePage(s.doc).edges);
  const filter = useStore((s) => s.canvasFilter);
  const focus = useStore((s) => s.focus);
  // Health is listened to only while the filter asks about it.
  const results = useStore((s) => (s.canvasFilter?.status ? s.runtime : null));
  return useMemo(() => {
    void results;
    if (!filterActive(filter) && !focus) return null;
    const lit = litNodes(nodes, edges, filter, focus, useStore.getState().nodeStatus);
    return lit && { ...deviceCounts(nodes, lit), hiding: hidingUnmatched(filter) };
  }, [nodes, edges, filter, focus, results]);
}
