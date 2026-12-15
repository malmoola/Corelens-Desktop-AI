/**
 * Automatic layouts beyond top-to-bottom tiers (allowed).
 *
 * Each runs only when asked, on the page or the selection, and returns where
 * things go; the store applies it as one undo step. Locked devices keep their
 * place — the radial and grid layouts leave their slot to them, the
 * force-directed one treats them as fixed points the rest arrange around.
 *
 * All three are deterministic: the same diagram laid out twice lands the same
 * way twice, so a layout can be undone, adjusted and redone without it
 * reshuffling for no reason.
 *
 * Each keeps the laid-out devices centred where they already were, so laying
 * out a selection does not throw it across the page.
 */

export interface LayoutNode {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
  locked?: boolean;
}

export interface LayoutEdge {
  source: string;
  target: string;
}

export type Positions = Map<string, { x: number; y: number }>;

/**
 * A mark of an arrangement: the same for the same devices in the same
 * places, of the same sizes, held or free as they were, with the same links
 * between them, and different (as good as always) once any of that changes.
 * Whoever lays a page out keeps the mark of what the layout left, and asked
 * for that layout again knows a page nothing has touched since.
 */
export function arrangementMark(nodes: readonly LayoutNode[], edges: readonly LayoutEdge[]): string {
  const ids = new Set(nodes.map((n) => n.id));
  const links = edges
    .filter((e) => ids.has(e.source) && ids.has(e.target))
    .map((e) => (e.source < e.target ? `${e.source}\u0001${e.target}` : `${e.target}\u0001${e.source}`))
    .sort();
  let a = 0x811c9dc5;
  let b = 0x01000193;
  const take = (text: string) => {
    for (let i = 0; i < text.length; i++) {
      const c = text.charCodeAt(i);
      a = Math.imul(a ^ c, 0x01000193);
      b = Math.imul(b + c, 0x5bd1e995) ^ (b >>> 13);
    }
    a = Math.imul(a ^ 0xff, 0x01000193);
    b = Math.imul(b + 0xff, 0x5bd1e995) ^ (b >>> 13);
  };
  take(String(nodes.length));
  for (const n of nodes) {
    take(n.id);
    take(`${Math.round(n.x)},${Math.round(n.y)},${Math.round(n.width)},${Math.round(n.height)},${n.locked ? 1 : 0}`);
  }
  for (const l of links) take(l);
  return `${(a >>> 0).toString(36)}${(b >>> 0).toString(36)}`;
}

function neighbours(nodes: readonly LayoutNode[], edges: readonly LayoutEdge[]): Map<string, string[]> {
  const ids = new Set(nodes.map((n) => n.id));
  const adj = new Map<string, string[]>(nodes.map((n) => [n.id, []]));
  for (const e of edges) {
    if (!ids.has(e.source) || !ids.has(e.target) || e.source === e.target) continue;
    adj.get(e.source)!.push(e.target);
    adj.get(e.target)!.push(e.source);
  }
  // Sorted, so the walk below does not depend on the order links were drawn.
  for (const list of adj.values()) list.sort();
  return adj;
}

function centroid(nodes: readonly LayoutNode[]): { x: number; y: number } {
  if (nodes.length === 0) return { x: 0, y: 0 };
  let x = 0;
  let y = 0;
  for (const n of nodes) {
    x += n.x + n.width / 2;
    y += n.y + n.height / 2;
  }
  return { x: x / nodes.length, y: y / nodes.length };
}

/** Top-left positions for the given centres, only for unlocked nodes. */
function toPositions(nodes: readonly LayoutNode[], centres: Map<string, { x: number; y: number }>): Positions {
  const out: Positions = new Map();
  for (const n of nodes) {
    if (n.locked) continue;
    const c = centres.get(n.id);
    if (c) out.set(n.id, { x: Math.round(c.x - n.width / 2), y: Math.round(c.y - n.height / 2) });
  }
  return out;
}

/** How many hops the farthest reachable node is from `id`. */
function eccentricity(id: string, adj: Map<string, string[]>): number {
  const seen = new Map<string, number>([[id, 0]]);
  const queue = [id];
  let far = 0;
  while (queue.length) {
    const at = queue.shift()!;
    const d = seen.get(at)!;
    far = Math.max(far, d);
    for (const next of adj.get(at)!) {
      if (!seen.has(next)) {
        seen.set(next, d + 1);
        queue.push(next);
      }
    }
  }
  return far;
}

/** Past this many nodes, the centre is picked by link count alone: finding the
 *  true centre walks the graph once per node. */
const EXACT_CENTRE_LIMIT = 600;

/**
 * The order a breadth-first walk visits everything, starting each component
 * from its centre — the node fewest hops from everything else in it, which on
 * a campus is the core even when an access switch has as many links. Ties go to
 * more links, then to the id, so the answer never depends on drawing order.
 */
function walkOrder(nodes: readonly LayoutNode[], adj: Map<string, string[]>): { order: string[]; depth: Map<string, number>; parent: Map<string, string> } {
  const exact = nodes.length <= EXACT_CENTRE_LIMIT;
  const ecc = new Map(nodes.map((n) => [n.id, exact ? eccentricity(n.id, adj) : 0]));
  const byCentrality = [...nodes].sort(
    (a, b) =>
      ecc.get(a.id)! - ecc.get(b.id)! ||
      adj.get(b.id)!.length - adj.get(a.id)!.length ||
      (a.id < b.id ? -1 : 1),
  );
  const depth = new Map<string, number>();
  const parent = new Map<string, string>();
  const order: string[] = [];
  let base = 0;
  for (const start of byCentrality) {
    if (depth.has(start.id)) continue;
    depth.set(start.id, base);
    const queue = [start.id];
    let deepest = base;
    while (queue.length) {
      const id = queue.shift()!;
      order.push(id);
      for (const next of adj.get(id)!) {
        if (depth.has(next)) continue;
        const d = depth.get(id)! + 1;
        depth.set(next, d);
        parent.set(next, id);
        deepest = Math.max(deepest, d);
        queue.push(next);
      }
    }
    // A second component starts on the ring after the first one's outermost.
    base = deepest + 1;
  }
  return { order, depth, parent };
}

/** The most devices set out on one ring. A level with more is set out on
 *  several rings, one inside the next: sixty-four devices a spacing apart
 *  are a ring some 3,700 px across, and a level of five hundred on one ring
 *  was 28,000 px of circle round an empty middle. */
const RING_MOST = 64;

/**
 * Radial: the best-connected device in the middle — on a campus, the core —
 * and everything else on rings by how many links away it is, each placed near
 * the angle of what it hangs off. A level of more devices than a ring holds
 * fills as many rings as it needs, from one step beyond the level before, its
 * devices dealt round them in order, so that what hangs off one device stays
 * in one sector of the band.
 */
export function radialLayout(nodes: readonly LayoutNode[], edges: readonly LayoutEdge[], spacing = 180): Positions {
  const movable = nodes.filter((n) => !n.locked);
  if (movable.length === 0) return new Map();
  const adj = neighbours(nodes, edges);
  const { order, depth, parent } = walkOrder(nodes, adj);
  const centre = centroid(nodes);
  const rings = new Map<number, string[]>();
  for (const id of order) {
    const d = depth.get(id)!;
    if (!rings.has(d)) rings.set(d, []);
    rings.get(d)!.push(id);
  }
  const angle = new Map<string, number>();
  const centres = new Map<string, { x: number; y: number }>();
  let radius = 0;
  for (const d of [...rings.keys()].sort((a, b) => a - b)) {
    const ring = rings.get(d)!;
    if (d === 0 && ring.length === 1) {
      centres.set(ring[0]!, centre);
      angle.set(ring[0]!, 0);
      continue;
    }
    // Round the ring in the order of the angle each one's parent sits at, so
    // a branch stays together rather than crossing the diagram.
    const sorted = [...ring].sort((a, b) => {
      const pa = angle.get(parent.get(a) ?? '') ?? 0;
      const pb = angle.get(parent.get(b) ?? '') ?? 0;
      return pa - pb || (a < b ? -1 : 1);
    });
    const round = (ids: readonly string[], r: number, turned = 0) => {
      ids.forEach((id, i) => {
        const t = (2 * Math.PI * i) / ids.length - Math.PI / 2 + turned;
        angle.set(id, t);
        centres.set(id, { x: centre.x + r * Math.cos(t), y: centre.y + r * Math.sin(t) });
      });
    };
    if (sorted.length <= RING_MOST) {
      // Far enough out that the ring holds its devices a `spacing` apart,
      // and never nearer than one step beyond the last ring.
      radius = Math.max(radius + spacing, (sorted.length * spacing) / (2 * Math.PI));
      round(sorted, radius);
      continue;
    }
    // More than a ring holds: rings a step apart from one step beyond the
    // last, each holding what fits round it a `spacing` apart, as many as
    // the level needs.
    const holds: number[] = [];
    let room = 0;
    while (room < sorted.length) {
      const fits = Math.max(1, Math.floor((2 * Math.PI * (radius + (holds.length + 1) * spacing)) / spacing));
      holds.push(fits);
      room += fits;
    }
    // Each ring its share of the level by what it holds, and the devices
    // dealt in their order to whichever ring is furthest behind its share:
    // every ring then goes the whole way round, and a device is at about the
    // angle it would have had on one ring.
    const rows: string[][] = holds.map(() => []);
    sorted.forEach((id, i) => {
      let best = 0;
      let behind = -Infinity;
      for (let j = 0; j < holds.length; j++) {
        const lag = ((i + 1) * holds[j]!) / room - rows[j]!.length;
        if (rows[j]!.length < holds[j]! && lag > behind) {
          behind = lag;
          best = j;
        }
      }
      rows[best]!.push(id);
    });
    // The band turned so that each device's children are about it, and not
    // all to one side of it: by how far, on average, a device would stand
    // round from what it hangs off.
    let sin = 0;
    let cos = 0;
    sorted.forEach((id, i) => {
      const from = angle.get(parent.get(id) ?? '');
      if (from === undefined) return;
      const off = from - ((2 * Math.PI * i) / sorted.length - Math.PI / 2);
      sin += Math.sin(off);
      cos += Math.cos(off);
    });
    const turned = Math.hypot(sin, cos) > 1e-9 ? Math.atan2(sin, cos) : 0;
    for (const row of rows) {
      radius += spacing;
      round(row, radius, turned);
    }
  }
  return toPositions(nodes, centres);
}

/** How far apart two devices of one connected part still push each other,
 *  in spacings. Past it they are not each other's business, which is what
 *  keeps a large part from spreading without end and the work per pass in
 *  proportion to the devices, not to their square. */
const PUSH_REACH = 3;
/** The room each device of a crowd wants round it, beyond its own box, as a
 *  share of a spacing. */
const ELBOW = 0.25;
/** The squares after a square, of the eight round it: with the square
 *  itself, every pair of neighbouring squares once. */
const AFTER: readonly (readonly [number, number])[] = [[1, -1], [1, 0], [1, 1], [0, 1]];
/** Squares are numbered across by this many. */
const SIDE = 2_097_152;

/** How many passes a connected part is given: this many at least, and more
 *  for a small part, which settles completely for the price of a few passes
 *  over a large one. */
const PASSES = 300;
const MOST_PASSES = 1200;
const PASS_WORK = 120_000;
/** How far across a settled part comes to, about, as a share of a spacing
 *  for each device's worth of area: what a part strewn far wider is drawn in
 *  to before it is settled, and how much wider than that counts as strewn. */
const SETTLED_SPREAD = 0.6;
const STREWN = 3;
/** How hard two devices near enough to touch are pushed apart as boxes, and
 *  the space between their corners that counts as near enough. */
const FIRM = 8;
const BESIDE = 24;
/** The clear space between two connected parts, in spacings, and the
 *  directions beside its own a part may be brought in along. */
const PART_CLEAR = 0.75;
const TURNS: readonly number[] = [1, -1, 2, -2, 3, -3, 4, -4].map((n) => (n * Math.PI) / 8);
/** The clear space kept between two devices' boxes, whatever the forces say. */
const CLEAR = 2;

/**
 * Force-directed: links pull, devices near each other push, locked devices
 * hold still, for a mesh, where there is no top and no middle. Starts from
 * where things are, so a diagram already roughly arranged keeps its broad
 * shape.
 *
 * Each connected part is settled on its own and stays where it was; the
 * parts, and the devices with no links, are then brought beside the largest
 * of them (or beside what is locked), each from the side it was on. Nothing
 * pushes one part away from another, and a device with no link is pulled by
 * nothing, so with every device pushing every other they drifted apart, and
 * further at every asking. Laid out this way a diagram comes to a size of its
 * own, and asking again leaves it there.
 */
export function forceLayout(nodes: readonly LayoutNode[], edges: readonly LayoutEdge[], spacing = 220): Positions {
  const n = nodes.length;
  if (n === 0 || nodes.every((x) => x.locked)) return new Map();
  const adj = neighbours(nodes, edges);
  const index = new Map(nodes.map((node, i) => [node.id, i]));
  const links: number[][] = nodes.map((node) => adj.get(node.id)!.map((other) => index.get(other)!));
  const px = new Float64Array(n);
  const py = new Float64Array(n);
  nodes.forEach((node, i) => {
    px[i] = node.x + node.width / 2;
    py[i] = node.y + node.height / 2;
  });
  const start = centroid(nodes);
  // Nodes sitting exactly on top of each other have no direction to push in;
  // a small, fixed spread gives them one without any randomness.
  const seen = new Map<string, number>();
  nodes.forEach((node, i) => {
    const key = `${Math.round(px[i]!)},${Math.round(py[i]!)}`;
    const k = seen.get(key) ?? 0;
    seen.set(key, k + 1);
    if (k > 0 && !node.locked) {
      px[i] = px[i]! + Math.cos(k * 2.399) * spacing * 0.3 * Math.sqrt(k);
      py[i] = py[i]! + Math.sin(k * 2.399) * spacing * 0.3 * Math.sqrt(k);
    }
  });

  // The connected parts, each in the order its devices were given.
  const partOf = new Int32Array(n).fill(-1);
  const parts: number[][] = [];
  for (let i = 0; i < n; i++) {
    if (partOf[i] !== -1) continue;
    const members = [i];
    partOf[i] = parts.length;
    for (let at = 0; at < members.length; at++) {
      for (const j of links[members[at]!]!) {
        if (partOf[j] !== -1) continue;
        partOf[j] = parts.length;
        members.push(j);
      }
    }
    members.sort((a, b) => a - b);
    parts.push(members);
  }

  const locked = (i: number) => Boolean(nodes[i]!.locked);
  for (const members of parts) {
    if (members.length > 1) settle(members, nodes, links, px, py, locked, spacing);
  }
  // The devices with no links, as one block: nothing holds them to each
  // other or to anything, so they are set out in rows where they stand,
  // and the block is brought beside the rest like any other part.
  const loose = parts.filter((members) => members.length === 1 && !locked(members[0]!)).map((members) => members[0]!);
  const together = parts.filter((members) => members.length > 1 || locked(members[0]!));
  if (loose.length > 0) {
    block(loose, nodes, px, py, spacing);
    together.push(loose);
  }
  gather(together, nodes, px, py, locked, spacing);

  // Back to where the group was, unless something locked anchors it already.
  const anchored = nodes.some((x) => x.locked);
  const centres = new Map<string, { x: number; y: number }>();
  let cx = 0;
  let cy = 0;
  for (let i = 0; i < n; i++) {
    cx += px[i]!;
    cy += py[i]!;
  }
  const shiftX = anchored ? 0 : start.x - cx / n;
  const shiftY = anchored ? 0 : start.y - cy / n;
  nodes.forEach((node, i) => centres.set(node.id, { x: px[i]! + shiftX, y: py[i]! + shiftY }));
  return toPositions(nodes, centres);
}

/**
 * One connected part, settled where it stands: links pull, devices within
 * reach of each other push, and the steps shrink until nothing moves.
 */
function settle(
  members: readonly number[],
  nodes: readonly LayoutNode[],
  links: readonly number[][],
  px: Float64Array,
  py: Float64Array,
  locked: (i: number) => boolean,
  spacing: number,
): void {
  const m = members.length;
  const k = spacing;
  const reach = PUSH_REACH * k;
  const fixed = members.filter(locked);
  const free = members.filter((i) => !locked(i));
  if (free.length === 0) return;
  const middle = (of: readonly number[]) => {
    let x = 0;
    let y = 0;
    for (const i of of) {
      x += px[i]!;
      y += py[i]!;
    }
    return { x: x / of.length, y: y / of.length };
  };
  const was = middle(members);

  // A part strewn far wider than its devices could need is drawn in first,
  // about its middle (or about what is locked in it): a step is at most a
  // couple of spacings, and devices tens of thousands of pixels out would
  // not be home by the time the steps have shrunk to nothing. Across and
  // down are drawn in each by its own measure, to as wide as tall: a part
  // strewn along a row would otherwise still be a row when the passes ran
  // out, and go on rounding itself at every later asking.
  const about = fixed.length > 0 ? middle(fixed) : was;
  let wide = 0;
  let tall = 0;
  for (const i of free) {
    wide += (px[i]! - about.x) ** 2;
    tall += (py[i]! - about.y) ** 2;
  }
  const far = Math.sqrt((wide + tall) / free.length);
  wide = Math.sqrt(wide / free.length);
  tall = Math.sqrt(tall / free.length);
  const settled = SETTLED_SPREAD * k * Math.sqrt(m);
  let long = 0;
  let count = 0;
  for (const i of members) {
    for (const j of links[i]!) {
      if (j <= i) continue;
      long += Math.hypot(px[i]! - px[j]!, py[i]! - py[j]!);
      count += 1;
    }
  }
  if (far > STREWN * settled && count > 0 && long / count > 3 * k) {
    const each = settled / Math.SQRT2;
    const byX = Math.min(1, each / Math.max(wide, 1));
    const byY = Math.min(1, each / Math.max(tall, 1));
    for (const i of free) {
      px[i] = about.x + (px[i]! - about.x) * byX;
      py[i] = about.y + (py[i]! - about.y) * byY;
    }
  }

  // The part's own devices, by their place in it.
  const x = new Float64Array(m);
  const y = new Float64Array(m);
  const held = new Uint8Array(m);
  /** Half of each device's box from corner to corner, and a little over:
   *  two devices nearer than the sum of theirs may be touching. */
  const round = new Float64Array(m);
  const slot = new Map<number, number>();
  members.forEach((i, a) => {
    slot.set(i, a);
    x[a] = px[i]!;
    y[a] = py[i]!;
    held[a] = locked(i) ? 1 : 0;
    round[a] = Math.hypot(nodes[i]!.width, nodes[i]!.height) / 2 + BESIDE / 2;
  });
  // Each link once, from the earlier of its two devices, with the length it
  // pulls toward: a spacing, and more for a link to a device with many
  // links. Everything on such a device is pulled to it, and pulled as hard
  // as ever when there is no room left beside it: a switch with hundreds of
  // devices on it drew them onto one another. The pull on each is eased
  // until, at the edge of the ground that many boxes cover, it is no more
  // than a link of ordinary length pulls with.
  let boxes = 0;
  for (const i of members) boxes += (nodes[i]!.width + ELBOW * k) * (nodes[i]!.height + ELBOW * k);
  const ground = boxes / m / (Math.PI * k * k);
  const linked: number[][] = [];
  const natural: number[][] = [];
  members.forEach((i, a) => {
    const to: number[] = [];
    const lengths: number[] = [];
    for (const j of links[i]!) {
      const b = slot.get(j)!;
      if (b <= a) continue;
      to.push(b);
      lengths.push(k * Math.max(1, Math.max(links[i]!.length, links[j]!.length) * ground));
    }
    linked.push(to);
    natural.push(lengths);
  });

  const dx = new Float64Array(m);
  const dy = new Float64Array(m);
  // How sharply the pull and push on each device change as it moves. A step
  // is the force over this: a device with hundreds of links moves a little
  // for a large force and one with a single link moves freely, so the part
  // comes to rest instead of being shaken at every pass, and comes to the
  // same rest when it is settled again.
  const stiff = new Float64Array(m);
  const reach2 = reach * reach;
  const k2 = k * k;
  const push = (a: number, b: number) => {
    let ddx = x[a]! - x[b]!;
    let ddy = y[a]! - y[b]!;
    const d2 = ddx * ddx + ddy * ddy;
    if (d2 >= reach2) return;
    let dist = Math.sqrt(d2);
    if (dist < 1) {
      ddx = 1;
      ddy = 0;
      dist = 1;
    }
    // Falls to nothing at the edge of its reach, so a device does not jump
    // as another passes in or out of it.
    let force = k2 / dist - k2 / reach;
    let sharp = k2 / (dist * dist);
    // The push takes devices for points. Where many are drawn onto one
    // device it gives way before their boxes are clear of each other, so two
    // near enough to touch are pushed as boxes as well, the harder the
    // further in.
    const touching = round[a]! + round[b]!;
    if (dist < touching) {
      force += (FIRM * k * (touching - dist)) / touching;
      sharp += (FIRM * k) / touching;
    }
    const fx = (ddx / dist) * force;
    const fy = (ddy / dist) * force;
    dx[a] = dx[a]! + fx;
    dy[a] = dy[a]! + fy;
    dx[b] = dx[b]! - fx;
    dy[b] = dy[b]! - fy;
    stiff[a] = stiff[a]! + sharp;
    stiff[b] = stiff[b]! + sharp;
  };

  // Squares as wide as the reach, each a chain of the devices in it: a
  // device is compared with those in its own square and in the squares
  // after it, so each pair is met once, in a fixed order.
  const square = new Float64Array(m);
  const first = new Map<number, number>();
  const next = new Int32Array(m);

  const passes = Math.max(PASSES, Math.min(MOST_PASSES, Math.round(PASS_WORK / m)));
  let temperature = spacing * 2;
  for (let pass = 0; pass < passes; pass++) {
    dx.fill(0);
    dy.fill(0);
    stiff.fill(0);
    if (m <= 48) {
      for (let a = 0; a < m; a++) for (let b = a + 1; b < m; b++) push(a, b);
    } else {
      first.clear();
      for (let a = 0; a < m; a++) {
        const key = Math.floor(x[a]! / reach) * SIDE + Math.floor(y[a]! / reach);
        square[a] = key;
        next[a] = first.get(key) ?? -1;
        first.set(key, a);
      }
      for (let a = 0; a < m; a++) {
        const key = square[a]!;
        for (let b = next[a]!; b !== -1; b = next[b]!) push(a, b);
        for (let n = 0; n < AFTER.length; n++) {
          for (let b = first.get(key + AFTER[n]![0] * SIDE + AFTER[n]![1]) ?? -1; b !== -1; b = next[b]!) push(a, b);
        }
      }
    }
    for (let a = 0; a < m; a++) {
      const to = linked[a]!;
      for (let n = 0; n < to.length; n++) {
        const b = to[n]!;
        const ddx = x[a]! - x[b]!;
        const ddy = y[a]! - y[b]!;
        const dist = Math.max(1, Math.sqrt(ddx * ddx + ddy * ddy));
        const length = natural[a]![n]!;
        const force = (dist * dist) / length;
        const fx = (ddx / dist) * force;
        const fy = (ddy / dist) * force;
        dx[a] = dx[a]! - fx;
        dy[a] = dy[a]! - fy;
        dx[b] = dx[b]! + fx;
        dy[b] = dy[b]! + fy;
        const sharp = (2 * dist) / length;
        stiff[a] = stiff[a]! + sharp;
        stiff[b] = stiff[b]! + sharp;
      }
    }
    let most = 0;
    for (let a = 0; a < m; a++) {
      if (held[a]) continue;
      const len = Math.sqrt(dx[a]! * dx[a]! + dy[a]! * dy[a]!);
      if (len === 0) continue;
      // Half the way to where the forces on it would balance, the other
      // device of each pair moving the other half.
      const step = Math.min(len / (2 * Math.max(stiff[a]!, 1e-3)), temperature);
      most = Math.max(most, step);
      x[a] = x[a]! + (dx[a]! / len) * step;
      y[a] = y[a]! + (dy[a]! / len) * step;
    }
    // Settled: nothing is being asked to move as far as a pixel is wide.
    if (most < 0.5) break;
    temperature = Math.max(1, temperature * 0.99);
  }
  members.forEach((i, a) => {
    px[i] = x[a]!;
    py[i] = y[a]!;
  });

  apart(members, nodes, px, py, locked);

  // The part stays where it was, unless something locked holds it already.
  if (fixed.length > 0) return;
  const now = middle(members);
  for (const i of members) {
    px[i] = px[i]! + was.x - now.x;
    py[i] = py[i]! + was.y - now.y;
  }
}

/**
 * No two devices of a part left on one another. The forces keep devices
 * apart by pushing, which leaves a crowded part (hundreds of devices on one
 * switch, drawn in from far away) with a few pairs still overlapping when
 * the passes run out. Each such pair is moved apart along the line between
 * them until their boxes are clear, a locked device staying where it is.
 */
function apart(
  members: readonly number[],
  nodes: readonly LayoutNode[],
  px: Float64Array,
  py: Float64Array,
  locked: (i: number) => boolean,
): void {
  const m = members.length;
  let widest = 0;
  for (const i of members) widest = Math.max(widest, nodes[i]!.width, nodes[i]!.height);
  const side = widest + CLEAR;
  for (let round = 0; round < 400; round++) {
    let moved = false;
    const part = (i: number, j: number) => {
      const needX = (nodes[i]!.width + nodes[j]!.width) / 2 + CLEAR;
      const needY = (nodes[i]!.height + nodes[j]!.height) / 2 + CLEAR;
      let ddx = px[i]! - px[j]!;
      let ddy = py[i]! - py[j]!;
      if (Math.abs(ddx) >= needX || Math.abs(ddy) >= needY) return;
      if (locked(i) && locked(j)) return;
      if (Math.hypot(ddx, ddy) < 1) {
        ddx = 1;
        ddy = 0;
      }
      // Along the line between them, as far as clears the nearer of the two
      // edges they would have to pass.
      const grow = Math.min(Math.abs(ddx) > 1e-9 ? needX / Math.abs(ddx) : Infinity, Math.abs(ddy) > 1e-9 ? needY / Math.abs(ddy) : Infinity);
      const by = (grow - 1) * 1.02 + 0.01;
      const share = locked(i) || locked(j) ? 1 : 0.5;
      if (!locked(i)) {
        px[i] = px[i]! + ddx * by * share;
        py[i] = py[i]! + ddy * by * share;
      }
      if (!locked(j)) {
        px[j] = px[j]! - ddx * by * share;
        py[j] = py[j]! - ddy * by * share;
      }
      moved = true;
    };
    if (m <= 48) {
      for (let a = 0; a < m; a++) for (let b = a + 1; b < m; b++) part(members[a]!, members[b]!);
    } else {
      const squares = new Map<number, number[]>();
      for (const i of members) {
        const key = Math.floor(px[i]! / side) * SIDE + Math.floor(py[i]! / side);
        const list = squares.get(key);
        if (list) list.push(i);
        else squares.set(key, [i]);
      }
      for (const [key, list] of squares) {
        for (let u = 0; u < list.length; u++) for (let v = u + 1; v < list.length; v++) part(list[u]!, list[v]!);
        for (const [ox, oy] of AFTER) {
          const beside = squares.get(key + ox * SIDE + oy);
          if (!beside) continue;
          for (const i of list) for (const j of beside) part(i, j);
        }
      }
    }
    if (!moved) return;
  }
}

/**
 * Devices with no links set out in rows, in the order they stood in reading
 * across and down, about the middle of where they were. Devices already set
 * out so are found in the same rows again.
 */
function block(loose: readonly number[], nodes: readonly LayoutNode[], px: Float64Array, py: Float64Array, spacing: number): void {
  if (loose.length < 2) return;
  let widest = 0;
  let tallest = 0;
  let mx = 0;
  let my = 0;
  let top = Infinity;
  for (const i of loose) {
    widest = Math.max(widest, nodes[i]!.width);
    tallest = Math.max(tallest, nodes[i]!.height);
    mx += px[i]!;
    my += py[i]!;
    top = Math.min(top, py[i]!);
  }
  mx /= loose.length;
  my /= loose.length;
  const stepX = widest + spacing / 2;
  const stepY = tallest + spacing / 2;
  const across = Math.max(1, Math.round(Math.sqrt((loose.length * stepY) / stepX)));
  const row = (i: number) => Math.round((py[i]! - top) / stepY);
  const order = [...loose].sort((a, b) => row(a) - row(b) || px[a]! - px[b]! || (nodes[a]!.id < nodes[b]!.id ? -1 : 1));
  // Set out from nothing, then moved so its middle is the middle they had.
  let nx = 0;
  let ny = 0;
  order.forEach((i, n) => {
    px[i] = (n % across) * stepX;
    py[i] = Math.floor(n / across) * stepY;
    nx += px[i]!;
    ny += py[i]!;
  });
  nx /= order.length;
  ny /= order.length;
  for (const i of order) {
    px[i] = px[i]! + mx - nx;
    py[i] = py[i]! + my - ny;
  }
}

/**
 * The connected parts brought together: the largest stays where it is, with
 * any part that has a locked device in it, and each of the others slides in
 * along the line from the largest's middle to its own, as near as it can
 * come with a spacing left clear between it and what is already placed.
 * Nearest first, so the order and the sides they were on are kept, and a
 * part already in its place is found there again.
 */
function gather(
  parts: readonly number[][],
  nodes: readonly LayoutNode[],
  px: Float64Array,
  py: Float64Array,
  locked: (i: number) => boolean,
  spacing: number,
): void {
  if (parts.length < 2) return;
  interface Box { x: number; y: number; w: number; h: number }
  const boxOf = (members: readonly number[]): Box => {
    let x1 = Infinity;
    let y1 = Infinity;
    let x2 = -Infinity;
    let y2 = -Infinity;
    for (const i of members) {
      x1 = Math.min(x1, px[i]! - nodes[i]!.width / 2);
      y1 = Math.min(y1, py[i]! - nodes[i]!.height / 2);
      x2 = Math.max(x2, px[i]! + nodes[i]!.width / 2);
      y2 = Math.max(y2, py[i]! + nodes[i]!.height / 2);
    }
    return { x: (x1 + x2) / 2, y: (y1 + y2) / 2, w: x2 - x1, h: y2 - y1 };
  };
  // By what never depends on the order devices were drawn in.
  const name = (members: readonly number[]) => members.reduce((least, i) => (nodes[i]!.id < least ? nodes[i]!.id : least), nodes[members[0]!]!.id);
  const all = parts.map((members) => ({ members, box: boxOf(members), held: members.some(locked), name: name(members) }));
  const held = all.filter((p) => p.held);
  const bySize = (a: (typeof all)[number], b: (typeof all)[number]) => b.members.length - a.members.length || (a.name < b.name ? -1 : 1);
  const centrepiece = [...(held.length > 0 ? held : all)].sort(bySize)[0]!;
  const middle = { x: centrepiece.box.x, y: centrepiece.box.y };
  const placed: Box[] = held.length > 0 ? held.map((p) => p.box) : [centrepiece.box];
  const clear = spacing * PART_CLEAR;
  const rest = all
    .filter((p) => !p.held && p !== centrepiece)
    .map((p) => ({ ...p, away: Math.hypot(p.box.x - middle.x, p.box.y - middle.y) }))
    .sort((a, b) => a.away - b.away || (a.name < b.name ? -1 : 1));

  /** How far out along a direction from the middle the part first fits. */
  const fits = (part: { box: Box }, ux: number, uy: number): number => {
    // For each thing already placed, the stretch of the line along which
    // this part would be on it or nearer than the clear space between parts.
    const shut: [number, number][] = [];
    for (const b of placed) {
      const ex = (part.box.w + b.w) / 2 + clear;
      const ey = (part.box.h + b.h) / 2 + clear;
      const ox = middle.x - b.x;
      const oy = middle.y - b.y;
      let from = -Infinity;
      let to = Infinity;
      if (Math.abs(ux) < 1e-9) {
        if (Math.abs(ox) >= ex) continue;
      } else {
        const a = (-ex - ox) / ux;
        const z = (ex - ox) / ux;
        from = Math.max(from, Math.min(a, z));
        to = Math.min(to, Math.max(a, z));
      }
      if (Math.abs(uy) < 1e-9) {
        if (Math.abs(oy) >= ey) continue;
      } else {
        const a = (-ey - oy) / uy;
        const z = (ey - oy) / uy;
        from = Math.max(from, Math.min(a, z));
        to = Math.min(to, Math.max(a, z));
      }
      if (to > from && to > 0) shut.push([from, to]);
    }
    shut.sort((a, b) => a[0] - b[0]);
    // The nearest place on the line outside every such stretch. A pixel of
    // give, so that a part found resting against one neighbour is not sent
    // round another that the rounding of its place has brought that close.
    let t = 0;
    for (const [from, to] of shut) {
      if (from > t - 1) break;
      if (to > t) t = to;
    }
    return t;
  };

  rest.forEach((part, nth) => {
    // Its own direction from the middle; one sitting exactly on the middle
    // is given a direction by its turn, evenly round.
    const own = part.away > 1e-6 ? Math.atan2(part.box.y - middle.y, part.box.x - middle.x) : nth * 2.399;
    let ux = Math.cos(own);
    let uy = Math.sin(own);
    let t = fits(part, ux, uy);
    // Parts that lie the same way from the middle would queue up along one
    // line, each a clear space beyond the last. A direction a little to one
    // side is taken instead where it is a good deal nearer in; not for a
    // small gain, or a part in its place would be moved at the next asking.
    let reach = t;
    for (const turn of TURNS) {
      const vx = Math.cos(own + turn);
      const vy = Math.sin(own + turn);
      const there = fits(part, vx, vy);
      if (there * 1.25 + clear < reach) {
        reach = there * 1.25 + clear;
        ux = vx;
        uy = vy;
        t = there;
      }
    }
    const moveX = middle.x + ux * t - part.box.x;
    const moveY = middle.y + uy * t - part.box.y;
    for (const i of part.members) {
      px[i] = px[i]! + moveX;
      py[i] = py[i]! + moveY;
    }
    placed.push({ ...part.box, x: part.box.x + moveX, y: part.box.y + moveY });
  });
}

/**
 * Orthogonal: devices on a strict grid, as a tree of blocks — the centre at the
 * top, what hangs off each device in the cells under it, and a device's hosts
 * wrapped into a compact block rather than one long row — so links run down
 * and along the grid, the look of an MDF or IDF drawing. Unlike the
 * top-to-bottom arrangement it goes by the links alone, not by what
 * kind of device each is.
 */
export function orthogonalLayout(nodes: readonly LayoutNode[], edges: readonly LayoutEdge[], gapX = 200, gapY = 170): Positions {
  const movable = nodes.filter((n) => !n.locked);
  if (movable.length === 0) return new Map();
  const adj = neighbours(movable, edges);
  const { order, depth, parent } = walkOrder(movable, adj);
  const cellW = Math.max(gapX, ...movable.map((n) => n.width + 60));
  const cellH = Math.max(gapY, ...movable.map((n) => n.height + 60));

  const children = new Map<string, string[]>(order.map((id) => [id, []]));
  const roots: string[] = [];
  for (const id of order) {
    const p = parent.get(id);
    if (p !== undefined) children.get(p)!.push(id);
    else roots.push(id);
  }

  // Each subtree's footprint in whole cells.
  const size = new Map<string, { w: number; h: number }>();
  const measure = (id: string): { w: number; h: number } => {
    const kids = children.get(id)!;
    let s: { w: number; h: number };
    if (kids.length === 0) s = { w: 1, h: 1 };
    else if (kids.every((k) => children.get(k)!.length === 0)) {
      const cols = Math.ceil(Math.sqrt(kids.length));
      s = { w: Math.max(1, cols), h: 1 + Math.ceil(kids.length / cols) };
    } else {
      const parts = kids.map(measure);
      s = { w: parts.reduce((a, p) => a + p.w, 0), h: 1 + Math.max(...parts.map((p) => p.h)) };
    }
    size.set(id, s);
    return s;
  };
  for (const r of roots) measure(r);

  // Cells, from each block's top-left.
  const cell = new Map<string, { c: number; r: number }>();
  const place = (id: string, c: number, r: number) => {
    const s = size.get(id)!;
    cell.set(id, { c: c + Math.floor((s.w - 1) / 2), r });
    const kids = children.get(id)!;
    if (kids.length === 0) return;
    if (kids.every((k) => children.get(k)!.length === 0)) {
      kids.forEach((k, i) => cell.set(k, { c: c + (i % s.w), r: r + 1 + Math.floor(i / s.w) }));
      return;
    }
    let at = c;
    for (const k of kids) {
      place(k, at, r + 1);
      at += size.get(k)!.w;
    }
  };
  let at = 0;
  for (const r of roots) {
    place(r, at, 0);
    at += size.get(r)!.w + 1;
  }

  const cols = Math.max(...[...cell.values()].map((v) => v.c)) + 1;
  const rowsN = Math.max(...[...cell.values()].map((v) => v.r)) + 1;
  const centre = centroid(movable);
  const left = centre.x - ((cols - 1) * cellW) / 2;
  const top = centre.y - ((rowsN - 1) * cellH) / 2;
  // Cells a locked device already covers are left to it: a device moves along
  // its row to the next free cell.
  const locked = nodes.filter((n) => n.locked);
  const takenBy = (cx: number, cy: number) =>
    locked.some((l) => Math.abs(l.x + l.width / 2 - cx) < cellW / 2 && Math.abs(l.y + l.height / 2 - cy) < cellH / 2);
  const used = new Set<string>();
  const centres = new Map<string, { x: number; y: number }>();
  for (const id of order) {
    const { r } = cell.get(id)!;
    let { c } = cell.get(id)!;
    while (used.has(`${r},${c}`) || takenBy(left + c * cellW, top + r * cellH)) c += 1;
    used.add(`${r},${c}`);
    centres.set(id, { x: left + c * cellW, y: top + r * cellH });
  }
  void depth;
  return toPositions(nodes, centres);
}
