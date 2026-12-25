/**
 * The members of a unit (a redundant pair, a set of peers) stand side by side
 * in the order of their names, and so do those of the unit over it or under
 * it. Where a cable of the one then crosses a cable of the other and need
 * not, as between two provider routers and the two cores each is cabled to
 * one of, the unit with the fewer cables is put in the order of what it is
 * cabled to.
 */
import type { Footprint } from './layoutFootprint';
import { anyOverlap, type Point } from './layoutPieces';

/** Pages of more devices than this are left in the order of their names. */
const UNCROSS_MOST = 400;
/** What stands within this much of a device up and down is looked at, for
 *  names that would come to lie on each other. */
const NEAR = 400;

export interface Row {
  members: readonly string[];
  /** The devices each is cabled to. */
  adj: ReadonlyMap<string, readonly string[]>;
}

/** The places with those put round; the same map where there are none.
 *  `keeps` says whether a drawing with two of them put round is no worse
 *  for its other links. */
export function uncrossed(at: ReadonlyMap<string, Point>, rows: readonly Row[], foot: (id: string) => Footprint, keeps: (now: ReadonlyMap<string, Point>, then: ReadonlyMap<string, Point>) => boolean): ReadonlyMap<string, Point> {
  if (at.size > UNCROSS_MOST) return at;
  let best = at;
  const cx = (pos: ReadonlyMap<string, Point>, id: string) => pos.get(id)!.x + foot(id).width / 2;
  const cables = (r: Row) => r.members.reduce((n, m) => n + r.adj.get(m)!.length, 0);
  const own = rows.filter((r) => r.members.length > 1 && r.members.every((m) => at.has(m)));
  for (const { members, adj } of [...own].sort((a, b) => cables(a) - cables(b))) {
    /** How many cables of two members cross on their way up, or down. */
    const crossed = (pos: ReadonlyMap<string, Point>): number => {
      const row = [...members].sort((a, b) => cx(pos, a) - cx(pos, b));
      const ends = row.map((m) => adj.get(m)!.filter((o) => pos.has(o) && !members.includes(o) && Math.abs(pos.get(o)!.y - pos.get(m)!.y) > foot(m).height).map((o) => ({ x: cx(pos, o), under: pos.get(o)!.y > pos.get(m)!.y })));
      let n = 0;
      for (let i = 0; i < row.length; i += 1) for (let k = i + 1; k < row.length; k += 1) {
        for (const p of ends[i]!) for (const q of ends[k]!) if (p.under === q.under && p.x > q.x + 1) n += 1;
      }
      return n;
    };
    let now = crossed(best);
    for (let better = now > 0; better; ) {
      better = false;
      const row = [...members].sort((a, b) => cx(best, a) - cx(best, b));
      for (let i = 1; i < row.length && !better; i += 1) {
        const [a, b] = [row[i - 1]!, row[i]!];
        const pos = new Map(best);
        pos.set(a, { x: Math.round(cx(best, b) - foot(a).width / 2), y: best.get(a)!.y });
        pos.set(b, { x: Math.round(cx(best, a) - foot(b).width / 2), y: best.get(b)!.y });
        const then = crossed(pos);
        if (then >= now || !keeps(best, pos)) continue;
        if (anyOverlap([...pos].filter(([, p]) => Math.abs(p.y - pos.get(a)!.y) < NEAR).map(([id, p]) => ({ at: p, foot: foot(id) })))) continue;
        best = pos;
        now = then;
        better = true;
      }
    }
  }
  return best;
}
