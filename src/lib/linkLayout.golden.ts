/** Saved link-end forms as documents hold them today. */
const SQ = 76;
export const glyphNode = (id: string, x: number, y: number, extra: Record<string, unknown> = {}) => ({
  id, type: 'device', position: { x, y }, width: SQ, height: SQ, data: { label: id, deviceType: 'access-switch', ...extra },
});
export const shapeNode = (id: string, x: number, y: number, deviceType = 'rectangle') => ({
  id, type: 'device', position: { x, y }, width: 168, height: 92, data: { label: id, deviceType },
});
export const edge = (id: string, source: string, target: string, data: Record<string, unknown> = {}, sh = 'b', th = 't') => ({
  id, source, target, sourceHandle: sh, targetHandle: th, data: { pathType: 'smoothstep', ...data },
});
type N = ReturnType<typeof glyphNode>;
type E = ReturnType<typeof edge>;
export const SCENARIOS: { name: string; nodes: N[]; edges: E[] }[] = [];
const add = (name: string, nodes: N[], edges: E[]) => SCENARIOS.push({ name, nodes, edges });
const ported = { portCount: 4, portNaming: 'Gi1/0/{n}' };
const kinds = ['straight', 'bezier', 'smoothstep', 'step'];
for (const pathType of kinds) {
  // A ring anchor outside 0..1 on a glyph, as the ring drag saved it.
  add(`ring anchor ${pathType}`, [glyphNode('a', 0, 0), glyphNode('b', 300, 200)], [
    edge('e1', 'a', 'b', { pathType, sourceAnchor: { x: 1.0567, y: 0.2 }, pinnedSides: true }),
    edge('e2', 'a', 'b', { pathType, targetAnchor: { x: -0.0789, y: 0.5 }, pinnedSides: true }),
  ]);
  // A perimeter anchor on a box, and the box's centre.
  add(`perimeter anchor ${pathType}`, [shapeNode('a', 0, 0), shapeNode('b', 400, 300)], [
    edge('e1', 'a', 'b', { pathType, sourceAnchor: { x: 1, y: 0.3 }, pinnedSides: true }),
    edge('e2', 'a', 'b', { pathType, targetAnchor: { x: 0.5, y: 0.5 }, pinnedSides: true }),
    edge('e3', 'b', 'a', { pathType, sourceAnchor: { x: 0.25, y: 0 }, targetAnchor: { x: 0.75, y: 1 }, pinnedSides: true }),
  ]);
  // A port end with both a coordinate and a label, the coordinate current:
  // port 3 of 4 along the bottom of an access switch's tile.
  add(`port end ${pathType}`, [glyphNode('a', 0, 0, ported), glyphNode('b', 300, 300)], [
    edge('e1', 'a', 'b', { pathType, sourceAnchor: { x: 0.6125, y: 0.7 }, sourcePortLabel: 'Gi1/0/3', pinnedSides: true }),
    edge('e2', 'b', 'a', { pathType, sourceAnchor: { x: 0, y: 0.5 }, targetAnchor: { x: 0.05, y: 0.45 }, targetPortLabel: 'Gi1/0/2', pinnedSides: true }),
  ]);
  // The same with a coordinate gone stale: the port has since moved.
  add(`port end stale ${pathType}`, [glyphNode('a', 0, 0, ported), glyphNode('b', 0, 300)], [
    edge('e1', 'a', 'b', { pathType, sourceAnchor: { x: 0.6375, y: 0.85 }, sourcePortLabel: 'Gi1/0/3', pinnedSides: true }),
  ]);
  // pinnedSides with handle ids and no anchor.
  add(`pinned sides ${pathType}`, [glyphNode('a', 0, 0), glyphNode('b', 300, 300)], [
    edge('e1', 'a', 'b', { pathType, pinnedSides: true }, 'r', 'l'),
    edge('e2', 'a', 'b', { pathType, pinnedSides: true }, 'b', 't'),
  ]);
  // Automatic ends, a fan and a pair.
  add(`automatic ${pathType}`, [glyphNode('a', 200, 0), glyphNode('b', 0, 300), glyphNode('c', 200, 300), glyphNode('d', 400, 300)], [
    edge('e1', 'a', 'b', { pathType }), edge('e2', 'a', 'c', { pathType }), edge('e3', 'a', 'd', { pathType }), edge('e4', 'a', 'd', { pathType }),
  ]);
  // Two hand ends within a slot's width of each other, to different devices.
  add(`hand ends overlapping ${pathType}`, [glyphNode('a', 0, 0), glyphNode('b', 300, 0), glyphNode('c', 300, 200)], [
    edge('e1', 'a', 'b', { pathType, sourceAnchor: { x: 1, y: 0.5 }, pinnedSides: true }),
    edge('e2', 'a', 'c', { pathType, sourceAnchor: { x: 1, y: 0.55 }, pinnedSides: true }),
  ]);
  // Hand ends far apart on one device.
  add(`hand ends apart ${pathType}`, [glyphNode('a', 0, 0), glyphNode('b', 300, 0), glyphNode('c', 0, 300)], [
    edge('e1', 'a', 'b', { pathType, sourceAnchor: { x: 1, y: 0.5 }, pinnedSides: true }),
    edge('e2', 'a', 'c', { pathType, sourceAnchor: { x: 0.5, y: 1 }, pinnedSides: true }),
  ]);
}
