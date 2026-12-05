/**
 * How many times the links of a diagram cross each other: the usual
 * measure of how readable a layout is, used to compare one arrangement
 * with another.
 *
 * Each link is taken as the straight line between the middles of its two
 * devices, whatever path it is drawn along, so the count compares the
 * arrangements and not the link routing on top of them. Parallel links
 * between the same two devices are one line; two links that share a device
 * never count as crossing; nor do lines that only touch.
 */
export interface CrossingNode {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface CrossingLink {
  source: string;
  target: string;
}

interface Segment {
  a: string;
  b: string;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

/** Which side of the line p→q the point r is on: -1, 0 or 1. */
function side(px: number, py: number, qx: number, qy: number, rx: number, ry: number): number {
  const v = (qx - px) * (ry - py) - (qy - py) * (rx - px);
  return Math.abs(v) < 1e-9 ? 0 : Math.sign(v);
}

function cross(s: Segment, t: Segment): boolean {
  const d1 = side(s.x1, s.y1, s.x2, s.y2, t.x1, t.y1);
  const d2 = side(s.x1, s.y1, s.x2, s.y2, t.x2, t.y2);
  const d3 = side(t.x1, t.y1, t.x2, t.y2, s.x1, s.y1);
  const d4 = side(t.x1, t.y1, t.x2, t.y2, s.x2, s.y2);
  return d1 * d2 < 0 && d3 * d4 < 0;
}

export function countCrossings(nodes: readonly CrossingNode[], links: readonly CrossingLink[]): number {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const seen = new Set<string>();
  const segments: Segment[] = [];
  for (const l of links) {
    const s = byId.get(l.source);
    const t = byId.get(l.target);
    if (!s || !t || s.id === t.id) continue;
    const key = s.id < t.id ? `${s.id}|${t.id}` : `${t.id}|${s.id}`;
    if (seen.has(key)) continue;
    seen.add(key);
    segments.push({
      a: s.id,
      b: t.id,
      x1: s.x + s.width / 2,
      y1: s.y + s.height / 2,
      x2: t.x + t.width / 2,
      y2: t.y + t.height / 2,
    });
  }
  let count = 0;
  for (let i = 0; i < segments.length; i += 1) {
    const s = segments[i]!;
    for (let j = i + 1; j < segments.length; j += 1) {
      const t = segments[j]!;
      if (s.a === t.a || s.a === t.b || s.b === t.a || s.b === t.b) continue;
      if (cross(s, t)) count += 1;
    }
  }
  return count;
}
