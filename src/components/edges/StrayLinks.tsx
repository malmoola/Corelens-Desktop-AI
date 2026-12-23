/**
 * The links of a large page whose line is in the window while their two
 * devices are not (lib/flowCull.ts).
 *
 * React Flow keeps a link of such a page while the box round its two
 * devices is in the window, and lets go of the rest. A link that runs far
 * outside that box would go with its line still in sight. Those links, and
 * no others, are drawn here while React Flow does not draw them: in its own
 * layer, by the same component, answering the same clicks. The page stays
 * drawn only where it is in sight, whatever links are on it.
 */
import { memo, useCallback, type MouseEvent } from 'react';
import { createPortal } from 'react-dom';
import { Position, useStore as useFlowStore, useStoreApi, type EdgeProps, type ReactFlowState } from '@xyflow/react';

import { straysToDraw, type StrayLink } from '../../lib/flowCull';
import type { TopoEdge } from '../../state/store';
import { layerIn } from '../flowLayers';
import { LiveEdge } from './LiveEdge';

const linkLayer = (s: ReactFlowState) => layerIn(s.domNode, '.react-flow__edges');
const sameIds = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((id, i) => id === b[i]);

type OnLink = (event: MouseEvent, edge: TopoEdge) => void;
interface Answers {
  onClick: OnLink;
  onDoubleClick?: OnLink;
  onContextMenu?: OnLink;
}

const OneStray = memo(function OneStray({ id, onClick, onDoubleClick, onContextMenu }: Answers & { id: string }) {
  const edge = useFlowStore(useCallback((s: ReactFlowState) => s.edgeLookup.get(id), [id])) as TopoEdge | undefined;
  const store = useStoreApi();
  if (!edge || edge.hidden) return null;
  const clicked = (event: MouseEvent) => {
    const { addSelectedEdges, unselectNodesAndEdges, multiSelectionActive } = store.getState();
    store.setState({ nodesSelectionActive: false });
    if (edge.selected && multiSelectionActive) unselectNodesAndEdges({ nodes: [], edges: [edge] });
    else addSelectedEdges([id]);
    onClick(event, edge);
  };
  // The ends come from the page's layout, which every link here has.
  const props = {
    id, source: edge.source, target: edge.target, type: edge.type, selected: edge.selected, data: edge.data, style: edge.style,
    sourceX: 0, sourceY: 0, targetX: 0, targetY: 0, sourcePosition: Position.Bottom, targetPosition: Position.Top,
  } as unknown as EdgeProps;
  return (
    <svg style={{ zIndex: edge.zIndex }}>
      <g
        className={['react-flow__edge', 'react-flow__edge-live', 'nopan', 'selectable', edge.className, edge.selected ? 'selected' : ''].filter(Boolean).join(' ')}
        data-id={id}
        data-stray=""
        role="img"
        aria-roledescription="edge"
        aria-label={edge.ariaLabel}
        onClick={clicked}
        onDoubleClick={onDoubleClick && ((e) => onDoubleClick(e, edge))}
        onContextMenu={onContextMenu && ((e) => onContextMenu(e, edge))}
      >
        <LiveEdge {...props} />
      </g>
    </svg>
  );
});

export function StrayLinks({ strays, ...answers }: Answers & { strays: readonly StrayLink[] }) {
  const layer = useFlowStore(linkLayer);
  const ids = useFlowStore(
    useCallback((s: ReactFlowState) => straysToDraw(strays, s.nodeLookup, s.transform, s.width, s.height), [strays]),
    sameIds,
  );
  if (!layer || ids.length === 0) return null;
  return createPortal(ids.map((id) => <OneStray key={id} id={id} {...answers} />), layer);
}
