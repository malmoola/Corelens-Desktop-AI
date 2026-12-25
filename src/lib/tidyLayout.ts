/**
 * Tidying a diagram without rearranging it.
 *
 * A diagram gets untidy for ordinary reasons: devices put down by eye stand
 * a few pixels off the row they belong to, and names grown longer since
 * lie on their neighbours. Tidy mends those two things and nothing else.
 * What was above stays above and what was left stays left; a row that is
 * not crowded keeps its places. It is predictable, which matters more than
 * clever: a person has to be able to press it without bracing.
 *
 * 1. **Rows.** Devices put down by eye in a row stand up to half a symbol
 *    off it: going down the page, each whose middle is within 38 px of
 *    the one before belongs with it, and what is gathered so is a row
 *    where it is no taller than a symbol. Where it is taller it is not
 *    one row, and only those within 12 px of each other are. A row takes
 *    the height of its middle device; of the devices among them that
 *    stand where a layout put them, where there are any; and of a locked
 *    device before all. Devices a layout put down and nobody has moved
 *    are a row only where they stand at one height, and are not levelled
 *    again: tidying an arranged page moves nothing that is not in the way.
 *    On a page that stands as a mesh or a star left it nothing is a row.
 * 2. **Along a row**, in the order they stand: where two are nearer than
 *    their names and 16 px allow, they are moved apart by the least that
 *    makes room, shared between everything that has to give way. A locked
 *    device does not move, and the others make room round it.
 * 3. **What still lies on something else** is moved clear of it and no
 *    further. A row stays a row: the lower of two rows goes down by what
 *    is missing, and every row under it by as much. A row that holds a
 *    locked device stays, and the row above it goes up instead. A device that is in no row moves the nearer way, along or
 *    down, and two such share the move. Two that are in no row are in
 *    the way only where a symbol or a name of one is on a symbol or a
 *    name of the other; the empty corner beside a symbol is not. A
 *    drawing that is not rows, a mesh, keeps its shape: where it is too
 *    crowded for that, it is opened evenly about its middle, a little at
 *    a time.
 *
 * The three are gone through again until a round changes nothing, and
 * what is given back is what that round went through, so that one press
 * is the whole of it and a second finds nothing to do.
 *
 * The devices of a section are tidied together, apart from the rest, and a
 * section that comes to lie on another, or over a device that is not its
 * own, is moved clear.
 */
import { footprintBox, labelBox, type Footprint } from './layoutFootprint';

/** Going down the page, a middle this near the one before is in its row. */
export const ROW_NEAR = 38;
/** What is gathered so is one row while it is no taller than this. */
export const ROW_TALL = 76;
/** In what is taller, middles this near the first of them are one row. */
export const ROW_EXACT = 12;
/** Devices a layout put down are a row where their middles are this near:
 *  at one height. */
export const ROW_LAID = 0.5;
/** How many times what lies on something else is gone over. */
const CLEAR_PASSES = 24;
/** How many times a crowded drawing that is not rows is opened, by how
 *  much each time, and how often it is gone over after each. */
const OPENINGS = 14;
const OPEN = 1.04;
const OPEN_PASSES = 10;
/** How many times a group is gone through before it is left as it is. */
const ROUNDS = 8;
/** The clear space kept between one footprint and the next in a row. */
export const BESIDE = 16;
/** The clear space kept between a name and the symbol under it. */
export const UNDER = 12;
/** How far apart two devices that are in no row are set, once one lay on
 *  the other. */
export const APART = 4;
/** A move of less than this is no move. */
const LEAST = 0.5;
/** Two rounds left a device in the same place: nearer than this. */
const SAME = 0.01;

/** How far one device lies on another, as what it takes to part them:
 *  how far the first has to go left of the second, and how far up from
 *  it, before no part of one (a symbol, the name under it) is on a part of
 *  the other. Null where none is. The empty corner beside a symbol, over
 *  the ends of a long name, is nobody's: a neighbour's symbol may stand
 *  in it. */
function lying(
  first: { x: number; y: number; item: TidyItem },
  second: { x: number; y: number; item: TidyItem },
): { x: number; y: number } | null {
  const parts = (p: { x: number; y: number; item: TidyItem }) => {
    const symbol = { x: p.x, y: p.y, w: p.item.foot.width, h: p.item.foot.height };
    const name = labelBox(p, p.item.foot);
    return name ? [symbol, name] : [symbol];
  };
  let on = false;
  let left = 0;
  let up = 0;
  for (const mine of parts(first)) {
    for (const theirs of parts(second)) {
      const x = Math.min(mine.x + mine.w, theirs.x + theirs.w) - Math.max(mine.x, theirs.x);
      const y = Math.min(mine.y + mine.h, theirs.y + theirs.h) - Math.max(mine.y, theirs.y);
      if (x <= LEAST || y <= LEAST) continue;
      on = true;
      left = Math.max(left, mine.x + mine.w - theirs.x);
      up = Math.max(up, mine.y + mine.h - theirs.y);
    }
  }
  return on ? { x: left, y: up } : null;
}

/** How many times the sections are gone over to move them clear. */
const SECTION_PASSES = 8;

export interface TidyItem {
  id: string;
  x: number;
  y: number;
  foot: Footprint;
  /** It stays, and the others make room round it. */
  locked: boolean;
  /** The section it stands in, when it stands in one: the innermost. */
  section?: string;
  /** Whether it stands in more than one section, one inside another. */
  nested?: boolean;
  /** Whether it stands where a layout put it, and nobody has moved it
   *  since. */
  asLaid?: boolean;
  /** Whether what put it there was a mesh or a star, on a page that stands
   *  as that left it: it is in no row, whatever else is at its height. */
  free?: boolean;
}

export interface TidySection {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  locked: boolean;
}

export interface TidyResult {
  /** Where each device that moved now stands. */
  moved: Map<string, { x: number; y: number }>;
  rows: number;
  /** Most of the devices stand in no row with another: a mesh, a star, or
   *  devices put down anywhere. There is nothing here to make straight. */
  noRows: boolean;
}

interface Placed {
  item: TidyItem;
  x: number;
  y: number;
}

const middleY = (p: { y: number; item: TidyItem }) => p.y + p.item.foot.height / 2;
const middleX = (p: { x: number; item: TidyItem }) => p.x + p.item.foot.width / 2;
const wide = (it: TidyItem) => Math.max(it.foot.width, it.foot.labelW);

/** Values in order that never go down, as near as can be to the ones given:
 *  neighbours that would cross are pooled and share their mean. */
function neverDown(values: readonly number[]): number[] {
  const mean: number[] = [];
  const count: number[] = [];
  for (const v of values) {
    mean.push(v);
    count.push(1);
    while (mean.length > 1 && mean[mean.length - 2]! > mean[mean.length - 1]!) {
      const m = mean.pop()!;
      const c = count.pop()!;
      const at = mean.length - 1;
      mean[at] = (mean[at]! * count[at]! + m * c) / (count[at]! + c);
      count[at] = count[at]! + c;
    }
  }
  const out: number[] = [];
  mean.forEach((m, i) => {
    for (let k = 0; k < count[i]!; k += 1) out.push(m);
  });
  return out;
}

/** One group of devices, tidied among themselves. */
function tidyGroup(items: readonly TidyItem[]): { placed: Placed[]; rows: number; inRows: number } {
  const placed: Placed[] = items.map((item) => ({ item, x: item.x, y: item.y }));
  const order = [...placed].sort((a, b) => middleY(a) - middleY(b) || middleX(a) - middleX(b) || (a.item.id < b.item.id ? -1 : 1));
  // 1. Rows.
  const rows: Placed[][] = [];
  const exact = (band: readonly Placed[]) => {
    let row: Placed[] | undefined;
    let laid = false;
    for (const p of band) {
      const near = laid && p.item.asLaid ? ROW_LAID : ROW_EXACT;
      if (row && middleY(p) - middleY(row[0]!) <= near) row.push(p);
      else rows.push((row = [p]));
      laid = row.every((q) => q.item.asLaid);
    }
  };
  let band: Placed[] = [];
  const close = () => {
    if (band.length === 0) return;
    const tall = middleY(band[band.length - 1]!) - middleY(band[0]!);
    // Rows that stand near each other and are each level already are left
    // as the rows they are: every device at the height of another.
    let level = 0;
    let alone = 0;
    for (let i = 0; i < band.length; i += 1) {
      const m = middleY(band[i]!);
      const before = i > 0 && m - middleY(band[i - 1]!) <= ROW_LAID;
      const next = i + 1 < band.length && middleY(band[i + 1]!) - m <= ROW_LAID;
      if (!before) level += 1;
      if (!before && !next) alone += 1;
    }
    const made = level >= 2 && alone === 0;
    if (tall <= ROW_TALL && !made && !band.every((p) => p.item.asLaid)) rows.push(band);
    else exact(band);
    band = [];
  };
  for (const p of order) {
    if (p.item.free) {
      rows.push([p]);
      continue;
    }
    const last = band[band.length - 1];
    if (last && middleY(p) - middleY(last) > (last.item.asLaid && p.item.asLaid ? ROW_LAID : ROW_NEAR)) close();
    band.push(p);
  }
  close();
  if (order.some((p) => p.item.free)) rows.sort((a, b) => middleY(a[0]!) - middleY(b[0]!));
  let above = -Infinity;
  for (const row of rows) {
    const held = row.find((p) => p.item.locked);
    const laid = row.filter((p) => p.item.asLaid);
    const mids = (laid.length ? laid : row).map(middleY).sort((a, b) => a - b);
    // A row a layout made is level as it stands.
    if (laid.length === row.length) {
      above = mids[mids.length - 1]!;
      continue;
    }
    // The lower of the two middle ones where they are even in number. Not
    // so near the row above that the two would be one row the next time.
    const level = held ? middleY(held) : Math.max(mids[Math.floor((mids.length - 1) / 2)]!, above + ROW_EXACT + 0.5);
    for (const p of row) if (!p.item.locked) p.y = level - p.item.foot.height / 2;
    above = level;
  }
  // 2. Along each row.
  for (const row of rows) {
    row.sort((a, b) => middleX(a) - middleX(b) || (a.item.id < b.item.id ? -1 : 1));
    // How far along each stands when all are as near as they may be.
    const least: number[] = [0];
    for (let i = 1; i < row.length; i += 1) least.push(least[i - 1]! + (wide(row[i - 1]!.item) + wide(row[i]!.item)) / 2 + BESIDE);
    const want = row.map((p, i) => middleX(p) - least[i]!);
    // Between one locked device and the next, the others are free.
    let from = 0;
    for (let i = 0; i <= row.length; i += 1) {
      if (i < row.length && !row[i]!.item.locked) continue;
      const lo = from > 0 ? want[from - 1]! : -Infinity;
      const hi = i < row.length ? want[i]! : Infinity;
      const got = neverDown(want.slice(from, i));
      got.forEach((v, k) => {
        const p = row[from + k]!;
        const at = Math.min(Math.max(v, lo), Math.max(lo, hi));
        p.x = at + least[from + k]! - p.item.foot.width / 2;
      });
      from = i + 1;
    }
  }
  // 3. What still lies on something else, moved clear the least way.
  const rowOf = new Map<Placed, Placed[]>();
  for (const row of rows) for (const p of row) rowOf.set(p, row);
  // The rows stand top to bottom in this order, and moving them as below
  // keeps it so.
  const indexOf = new Map<Placed[], number>();
  rows.forEach((row, i) => indexOf.set(row, i));
  const lower = (row: readonly Placed[], by: number) => {
    for (const p of row) if (!p.item.locked) p.y += by;
  };
  const held = (row: readonly Placed[]) => row.some((p) => p.item.locked);
  const loose = (row: readonly Placed[]) => row.length === 1 && row[0]!.item.free === true;
  /** A row goes down, and every row under it by as much, so the gaps
   *  between them stay; down to a row that holds a locked device, which
   *  stays, and what is under it with it. Devices in no row of a mesh
   *  are not carried along: they give way only where they are in the way. */
  const lowerFrom = (row: Placed[], by: number) => {
    lower(row, by);
    for (let i = indexOf.get(row)! + 1; i < rows.length; i += 1) {
      const next = rows[i]!;
      if (held(next)) break;
      if (!loose(next)) lower(next, by);
    }
  };
  /** A row goes up, and every row over it by as much, where none of them
   *  holds a locked device; false where one does, and nothing moved. */
  const raiseFrom = (row: Placed[], by: number): boolean => {
    const from = indexOf.get(row)!;
    const going: Placed[][] = [];
    for (let i = from; i >= 0; i -= 1) {
      const next = rows[i]!;
      if (held(next)) return false;
      if (i === from || !loose(next)) going.push(next);
    }
    for (const r of going) lower(r, -by);
    return true;
  };
  /** Of two in each other's way, the free one moves along its row, away
   *  from the other. */
  const aside = (one: Placed, other: Placed, by: number) => {
    one.x += middleX(one) < middleX(other) ? -by : by;
  };
  /** Goes over what lies on something else, and says how many the last
   *  time over still found. */
  const clear = (passes: number): number => {
    let found = 0;
    for (let pass = 0; pass < passes; pass += 1) {
      found = clearOnce();
      if (found === 0) break;
    }
    return found;
  };
  const clearOnce = (): number => {
    const down = [...placed].sort((a, b) => a.y - b.y || a.x - b.x || (a.item.id < b.item.id ? -1 : 1));
    let any = 0;
    for (let i = 0; i < down.length; i += 1) {
      const a = down[i]!;
      for (let j = i + 1; j < down.length; j += 1) {
        const b = down[j]!;
        const mine = footprintBox(a, a.item.foot);
        if (b.y >= mine.y + mine.h + UNDER + ROW_TALL) break;
        const ra = rowOf.get(a)!;
        const rb = rowOf.get(b)!;
        if (ra === rb) continue;
        const theirs = footprintBox(b, b.item.foot);
        // Two that are in no row are in the way only where one lies on the
        // other, and are then set a little apart; in rows, the room a row
        // keeps is what is missing.
        const loose = a.item.free && b.item.free;
        const aAbove = middleY(a) < middleY(b) || (middleY(a) === middleY(b) && mine.y <= theirs.y);
        const [upper, low] = aAbove ? [a, b] : [b, a];
        const [left, right] = middleX(a) <= middleX(b) ? [a, b] : [b, a];
        const on = loose ? lying(left, right) : null;
        if (loose && !on) continue;
        const overX = on ? on.x : Math.min(mine.x + mine.w, theirs.x + theirs.w) - Math.max(mine.x, theirs.x);
        const overY = on ? lying(upper, low)!.y : Math.min(mine.y + mine.h, theirs.y + theirs.h) - Math.max(mine.y, theirs.y);
        const along = overX + (loose ? APART : BESIDE / 2);
        const high = overY + (loose ? APART : UNDER);
        if (along <= LEAST || high <= LEAST) continue;
        const aFree = !a.item.locked;
        const bFree = !b.item.locked;
        if (!aFree && !bFree) continue;
        if (ra.length > 1 && rb.length > 1) {
          // Two rows: the lower goes down, whole, with the rows under it.
          // A row that holds a locked device stays; the row above it goes
          // up instead, with the rows over it; where both hold one, the
          // free device of the two moves along its row.
          const rl = rowOf.get(low)!;
          const ru = rowOf.get(upper)!;
          if (!held(rl)) lowerFrom(rl, high);
          else if (!raiseFrom(ru, high)) {
            if (low.item.locked) aside(upper, low, along);
            else aside(low, upper, along);
          }
        } else if (ra.length > 1 || rb.length > 1) {
          // A row and a device in none: the device gives way. A locked one
          // does not, and the row does: down where it is the lower, else up.
          const one = ra.length > 1 ? b : a;
          const other = one === a ? b : a;
          const row = rowOf.get(other)!;
          if (one.item.locked) {
            if (other !== low) {
              if (!raiseFrom(row, high)) aside(other, one, along);
            } else if (held(row)) aside(other, one, along);
            else lowerFrom(row, high);
          } else if (along < high) aside(one, other, along);
          else one.y += one === upper ? -high : high;
        } else if (along < high) {
          const share = left.item.locked ? 0 : right.item.locked ? 1 : 0.5;
          left.x -= along * share;
          right.x += along * (1 - share);
        } else {
          const share = upper.item.locked ? 0 : low.item.locked ? 1 : 0.5;
          upper.y -= high * share;
          low.y += high * (1 - share);
        }
        any += 1;
      }
    }
    return any;
  };
  let left = clear(CLEAR_PASSES);
  // A drawing that is not rows and is too crowded to clear so is opened
  // evenly about its middle, a little at a time, which keeps its shape.
  const many = Math.max(2, placed.length / 50);
  if (left > many && rows.every((row) => row.length === 1)) {
    for (let open = 0; open < OPENINGS && left > many; open += 1) {
      let cx = 0;
      let cy = 0;
      for (const p of placed) {
        cx += middleX(p) / placed.length;
        cy += middleY(p) / placed.length;
      }
      for (const p of placed) {
        if (p.item.locked) continue;
        p.x += (middleX(p) - cx) * (OPEN - 1);
        p.y += (middleY(p) - cy) * (OPEN - 1);
      }
      left = clear(OPEN_PASSES);
    }
  }
  // Whatever that left, from the top: a row goes down as far as it is
  // itself in the way of one that stands above it, with every row under
  // it, and takes its turn again from where it then stands.
  const topOf = (row: readonly Placed[]) => {
    let top = Infinity;
    for (const p of row) top = Math.min(top, p.y);
    return top;
  };
  const waiting = rows.map((row) => ({ row, top: topOf(row) })).sort((a, b) => b.top - a.top);
  let settled: { row: Placed[]; foot: number }[] = [];
  for (let turns = rows.length * 6 + 16; waiting.length > 0 && turns > 0; turns -= 1) {
    const { row, top } = waiting.pop()!;
    settled = settled.filter((other) => other.foot + UNDER > top);
    let short = 0;
    for (const p of row) {
      if (p.item.locked) continue;
      const mine = footprintBox(p, p.item.foot);
      for (const other of settled) {
        for (const q of other.row) {
          const theirs = footprintBox(q, q.item.foot);
          if (p.item.free && q.item.free) {
            const on = lying(q, p);
            if (on) short = Math.max(short, on.y + APART);
            continue;
          }
          if (mine.x - BESIDE / 2 >= theirs.x + theirs.w || theirs.x >= mine.x + mine.w + BESIDE / 2) continue;
          if (theirs.y >= mine.y + mine.h + UNDER) continue;
          short = Math.max(short, theirs.y + theirs.h + UNDER - p.y);
        }
      }
    }
    if (short > LEAST / 4) {
      // The rows under it go down by as much, and wait their turn again
      // from where they then stand.
      lowerFrom(row, short);
      for (const w of waiting) w.top = topOf(w.row);
      waiting.sort((a, b) => b.top - a.top);
      const next = { row, top: topOf(row) };
      let at = waiting.length;
      while (at > 0 && waiting[at - 1]!.top < next.top) at -= 1;
      waiting.splice(at, 0, next);
      continue;
    }
    let foot = -Infinity;
    for (const p of row) foot = Math.max(foot, p.y + footprintBox(p, p.item.foot).h);
    settled.push({ row, foot });
  }
  return { placed, rows: rows.length, inRows: rows.reduce((n, row) => n + (row.length > 1 ? row.length : 0), 0) };
}

export function tidyLayout(items: readonly TidyItem[], sections: readonly TidySection[] = []): TidyResult {
  const groups = new Map<string, TidyItem[]>();
  for (const it of items) {
    const key = it.section ?? '';
    const list = groups.get(key);
    if (list) list.push(it);
    else groups.set(key, [it]);
  }
  const at = new Map<string, Placed>();
  let rows = 0;
  let inRows = 0;
  for (const list of groups.values()) {
    // Gone through again from where the last round left them, until a
    // round changes nothing. A device a round has moved by less than
    // counts as moved is put back where it was given before the next
    // round looks: what is reported is then the very arrangement the last
    // round went through and left alone, and pressing again finds the
    // same and moves nothing.
    const kept = (p: Placed, i: number): TidyItem => {
      const given = list[i]!;
      return Math.abs(p.x - given.x) >= LEAST || Math.abs(p.y - given.y) >= LEAST ? { ...given, x: p.x, y: p.y } : given;
    };
    let now: readonly TidyItem[] = list;
    let done = tidyGroup(now);
    for (let round = 1; round <= ROUNDS; round += 1) {
      const next = done.placed.map(kept);
      if (next.every((n, i) => Math.abs(n.x - now[i]!.x) < SAME && Math.abs(n.y - now[i]!.y) < SAME)) break;
      now = next;
      if (round < ROUNDS) done = tidyGroup(now);
    }
    rows += done.rows;
    inRows += done.inRows;
    now.forEach((n, i) => at.set(list[i]!.id, { item: list[i]!, x: n.x, y: n.y }));
  }

  // Sections lying on each other, or over a device not their own, are moved
  // clear: the one further right, or further down, gives way.
  // Not one that holds another section, or stands in one: those keep their
  // places, and are drawn round what they hold as ever.
  const plain = (id: string) => groups.has(id) && !groups.get(id)!.some((it) => it.nested);
  const frames = sections
    .filter((z) => plain(z.id))
    .map((z) => {
      const mine = groups.get(z.id)!.map((it) => at.get(it.id)!);
      let x1 = Infinity;
      let y1 = Infinity;
      let x2 = -Infinity;
      let y2 = -Infinity;
      let ox1 = Infinity;
      let oy1 = Infinity;
      let ox2 = -Infinity;
      let oy2 = -Infinity;
      for (const p of mine) {
        x1 = Math.min(x1, p.x);
        y1 = Math.min(y1, p.y);
        x2 = Math.max(x2, p.x + p.item.foot.width);
        y2 = Math.max(y2, p.y + p.item.foot.height);
        ox1 = Math.min(ox1, p.item.x);
        oy1 = Math.min(oy1, p.item.y);
        ox2 = Math.max(ox2, p.item.x + p.item.foot.width);
        oy2 = Math.max(oy2, p.item.y + p.item.foot.height);
      }
      // The room the frame kept round its devices, kept again.
      const room = (v: number) => Math.max(12, v);
      const left = room(ox1 - z.x);
      const top = room(oy1 - z.y);
      const right = room(z.x + z.w - ox2);
      const bottom = room(z.y + z.h - oy2);
      return {
        id: z.id,
        mine,
        stays: z.locked || mine.some((p) => p.item.locked),
        x: x1 - left,
        y: y1 - top,
        w: x2 - x1 + left + right,
        h: y2 - y1 + top + bottom,
      };
    })
    .sort((a, b) => a.x - b.x || a.y - b.y || (a.id < b.id ? -1 : 1));
  type Frame = (typeof frames)[number];
  type Box = { x: number; y: number; w: number; h: number };
  const shift = (f: Frame, dx: number, dy: number) => {
    f.x += dx;
    f.y += dy;
    for (const p of f.mine) {
      p.x += dx;
      p.y += dy;
    }
  };
  /** The frame with the names of its devices that reach out past it. */
  const reach = (f: Frame): Box => {
    let x1 = f.x;
    let y1 = f.y;
    let x2 = f.x + f.w;
    let y2 = f.y + f.h;
    for (const p of f.mine) {
      const b = footprintBox(p, p.item.foot);
      x1 = Math.min(x1, b.x);
      y1 = Math.min(y1, b.y);
      x2 = Math.max(x2, b.x + b.w);
      y2 = Math.max(y2, b.y + b.h);
    }
    return { x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
  };
  const meet = (a: Box, b: Box) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
  for (let pass = 0; pass < SECTION_PASSES; pass += 1) {
    let any = false;
    for (let i = 0; i < frames.length; i += 1) {
      const f = frames[i]!;
      if (f.stays) continue;
      // Off a section before it: to the right of it, or under it,
      // whichever is nearer.
      for (let j = 0; j < i; j += 1) {
        const mine = reach(f);
        const theirs = reach(frames[j]!);
        if (!meet(mine, theirs)) continue;
        const right = theirs.x + theirs.w - mine.x;
        const down = theirs.y + theirs.h - mine.y;
        if (right <= down) shift(f, right + BESIDE, 0);
        else shift(f, 0, down + BESIDE);
        any = true;
      }
      // Off a device that is not its own: the nearest way clear of it.
      for (const p of at.values()) {
        if (p.item.section === f.id || p.item.nested) continue;
        const mine = reach(f);
        const theirs = footprintBox(p, p.item.foot);
        if (!meet(mine, theirs)) continue;
        const ways: [number, number][] = [
          [theirs.x + theirs.w - mine.x + BESIDE, 0],
          [0, theirs.y + theirs.h - mine.y + BESIDE],
          [-(mine.x + mine.w - theirs.x + BESIDE), 0],
          [0, -(mine.y + mine.h - theirs.y + BESIDE)],
        ];
        const [dx, dy] = ways.reduce((best, w) => (Math.abs(w[0]) + Math.abs(w[1]) < Math.abs(best[0]) + Math.abs(best[1]) ? w : best));
        shift(f, dx, dy);
        any = true;
      }
    }
    if (!any) break;
  }

  const moved = new Map<string, { x: number; y: number }>();
  for (const p of at.values()) {
    if (p.item.locked) continue;
    if (Math.abs(p.x - p.item.x) >= LEAST || Math.abs(p.y - p.item.y) >= LEAST) moved.set(p.item.id, { x: p.x, y: p.y });
  }
  return { moved, rows, noRows: items.length > 2 && inRows * 2 < items.length };
}
