/**
 * What a traced path lights on the diagram: the links a packet crosses, each
 * with the way it goes along it, and the devices at their ends.
 *
 * A path is a list of steps from one device to the next, by name and with
 * the port it leaves by and arrives on. Of several paths each is followed on
 * its own: put one after the other in a single list, the last device of one
 * and the first of the next looked like a step, and the link between two
 * switches the packet never crosses was given an arrow.
 */
import { samePort } from './onDiagram';
import { kindOf } from './linkStyle';
import type { PathOutcome, PathHop, PathTrace } from './ipc';
import type { TraceResult } from './pathTrace';
import type { LinkData } from '../types/domain';

/** One step of a path: out of one device by a port, into the next. */
export interface PathLeg {
  from: string;
  to: string;
  out: string | null;
  in: string | null;
}

/** 1 where the packet crosses the link from its source to its target, -1
 *  the other way. */
export type LinkWays = ReadonlyMap<string, 1 | -1>;

interface Stop {
  device: string;
  in: string | null;
  out: string | null;
}

const legsBetween = (stops: readonly Stop[]): PathLeg[] =>
  stops.slice(1).flatMap((s, i) => (s.device === stops[i]!.device ? [] : [{ from: stops[i]!.device, to: s.device, out: stops[i]!.out, in: s.in }]));

/** A hop and the switches between it and the next. */
function stopsOf(h: PathHop): Stop[] {
  if (h.l2.length === 0) return [{ device: h.device, in: h.inInterface, out: h.outInterface }];
  const switches = h.l2.map((s) => ({ device: s.device, in: s.inPort, out: s.outPort }));
  return switches[0]!.device === h.device ? switches : [{ device: h.device, in: h.inInterface, out: h.outInterface }, ...switches];
}

/** The steps of the way there over a collection run: from the switch its
 *  source is on, across the switches between the routers, to the last
 *  device, and on to a next hop the run did not reach. */
export function collectedLegs(outcome: Pick<PathOutcome, 'forward'>): PathLeg[] {
  const trace: PathTrace = outcome.forward;
  // The switches to the source are listed from its gateway outwards; the
  // packet comes the other way.
  const up = (trace.source?.leg ?? []).map((s) => ({ device: s.device, in: s.outPort, out: s.inPort })).reverse();
  return trace.paths.flatMap((p) => {
    const stops = p.hops.flatMap(stopsOf);
    if (p.ending.kind === 'unmanaged') stops.push({ device: p.ending.name ?? p.ending.nextHop, in: null, out: null });
    const first = p.hops[0]?.device;
    const lead = up.length > 0 && up[up.length - 1]!.device === first ? up : [];
    return [...legsBetween(lead), ...legsBetween(stops)];
  });
}

/** The steps of a path the page's own engine calculated. */
export function tracedLegs(result: Pick<TraceResult, 'paths'>): PathLeg[] {
  return result.paths.flatMap((path) => legsBetween(path.map((h) => ({ device: h.device, in: null, out: h.outInterface }))));
}

type Edge = { id: string; source: string; target: string; data?: unknown };

/**
 * The page's links a path's steps are drawn by, and every device on the
 * way. Where several links join two devices it is the one on the port the
 * step names, and a cable before the layer-3 hop or the tunnel drawn beside
 * it. Two devices nothing joins directly may have a switch nobody could
 * read between them: the link on the step's port is then followed across it.
 */
export function litBy(legs: readonly PathLeg[], idOf: (device: string) => string | undefined, edges: readonly Edge[]): { nodes: Set<string>; links: Map<string, 1 | -1> } {
  const nodes = new Set<string>();
  const links = new Map<string, 1 | -1>();
  const at = new Map<string, Edge[]>();
  for (const e of edges) {
    if ((e.data as Partial<LinkData> | undefined)?.kind === 'leader') continue;
    for (const end of new Set([e.source, e.target])) at.set(end, [...(at.get(end) ?? []), e]);
  }
  const data = (e: Edge) => (e.data ?? {}) as Partial<LinkData>;
  const isCable = (e: Edge) => kindOf(data(e)) !== 'logical' && kindOf(data(e)) !== 'tunnel';
  /** Whether a link's end at a device is on this port. */
  const onPort = (e: Edge, id: string, port: string | null) => {
    if (!port) return false;
    const d = data(e);
    const here = e.source === id ? 'source' : 'target';
    return samePort(here === 'source' ? d.sourcePortLabel : d.targetPortLabel, port) || (d.bundle?.[here] ?? []).some((m) => samePort(m, port));
  };
  const cross = (e: Edge, from: string) => { if (!links.has(e.id)) links.set(e.id, e.source === from ? 1 : -1); };
  for (const leg of legs) {
    const from = idOf(leg.from);
    const to = idOf(leg.to);
    if (from) nodes.add(from);
    if (to) nodes.add(to);
    if (!from || !to || from === to) continue;
    const other = (e: Edge, id: string) => (e.source === id ? e.target : e.source);
    const between = (at.get(from) ?? []).filter((e) => other(e, from) === to);
    if (between.length > 0) {
      const named = between.filter((e) => onPort(e, from, leg.out) || onPort(e, to, leg.in));
      const among = named.length > 0 ? named : between;
      const cable = among.find(isCable) ?? between.find(isCable);
      cross(cable ?? among[0]!, from);
      continue;
    }
    const out = (at.get(from) ?? []).find((e) => onPort(e, from, leg.out) && (at.get(other(e, from)) ?? []).some((x) => other(x, other(e, from)) === to));
    if (!out) continue;
    const via = other(out, from);
    nodes.add(via);
    cross(out, from);
    cross((at.get(via) ?? []).find((x) => other(x, via) === to)!, via);
  }
  return { nodes, links };
}
