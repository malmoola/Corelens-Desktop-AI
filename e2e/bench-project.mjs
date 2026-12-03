// The diagram the canvas bench and profilers open, invented end to end:
// devices named BENCH-00001… on a grid, linked in fixed passes until the
// count asked for. Nothing about a real network: the port names are generic,
// the probe targets are documentation addresses (RFC 5737, RFC 3849) and the
// artwork is drawn here from a seeded generator.
//
// Imported for its fixture only; running it does nothing. The `bench-` prefix
// keeps it out of scripts/run-harnesses.sh.
/* eslint-env node */
import { createHash } from "node:crypto";

export const NOW = 1756000000000;

/** Columns of the grid: as close to square as whole devices allow. */
export const columns = (n) => Math.ceil(Math.sqrt(n));

/**
 * The passes links are made in, each `[step, sourceHandle, targetHandle]`:
 * device i is linked to device i + step, for every i, before the next pass
 * starts, and the passes stop as soon as the count is reached. Right-hand
 * neighbours, the device below, the two diagonals, then longer links.
 *
 * Only the first pass skips the end of a row. The `cols - 1` pass joins the
 * first device of each row to the last one of the same row, and the
 * `cols + 1` pass joins the last device of a row to the first of the row two
 * below: about 44 long links across the page at 500 devices. That is
 * deliberate. These passes are the ones the 2,000-link measurements before
 * this file were taken with, and they are kept exactly so the numbers stay
 * comparable; `KNOWN_LINK_SUMS` holds the generated lists to them.
 */
export const passes = (cols) => [
  [1, "r", "l"],
  [cols, "b", "t"],
  [cols + 1, "r", "t"],
  [cols - 1, "l", "t"],
  [2, "b", "b"],
  [2 * cols, "r", "r"],
  [3, "t", "t"],
];

/**
 * Checksums of the link lists of the rows that are measured, as those
 * earlier measurements generated them. At 500 devices and 2,000 links the
 * passes give 478 + 477 + 476 + 478 + 91 links.
 */
export const KNOWN_LINK_SUMS = {
  "500x2000": "93d093d628733d7e",
  "480x2000": "757050ac59791a20",
  "500x500": "8701b9075f5df504",
  "1000x1000": "60fbb9f9c2ffa615",
};

/** A short checksum of what a link list joins, in order: ends and sides. */
export function linkSum(edges) {
  const list = edges.map((e) => [e.source, e.target, e.sourceHandle, e.targetHandle]);
  return createHash("sha256").update(JSON.stringify(list)).digest("hex").slice(0, 16);
}

/** A documentation address for probe number i: 192.0.2.0/24, 198.51.100.0/24,
 *  203.0.113.0/24, then 2001:db8::/32. */
function docAddress(i) {
  const v4 = ["192.0.2", "198.51.100", "203.0.113"];
  if (i < 254 * v4.length) return `${v4[Math.floor(i / 254)]}.${(i % 254) + 1}`;
  return `2001:db8::${(i + 1).toString(16)}`;
}

/** A deterministic sequence in [0, 1), so the artwork is the same every run. */
function seeded(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * An invented device drawing of the size and make-up a vendor icon has: about
 * 20 KB, a dozen gradients and a few hundred curved paths. It is noise in the
 * shape of a box, not a picture of anything.
 */
export function benchArt() {
  const r = seeded(20261203);
  const n = (lo, hi) => (lo + r() * (hi - lo)).toFixed(1);
  const colour = () => `#${Math.floor(r() * 0xffffff).toString(16).padStart(6, "0")}`;
  const defs = [];
  for (let g = 0; g < 8; g++) {
    defs.push(`<linearGradient id="g${g}" x1="0" y1="0" x2="${n(0, 1)}" y2="1"><stop offset="0" stop-color="${colour()}"/><stop offset="0.5" stop-color="${colour()}" stop-opacity="0.8"/><stop offset="1" stop-color="${colour()}"/></linearGradient>`);
  }
  for (let g = 0; g < 4; g++) {
    defs.push(`<radialGradient id="r${g}" cx="${n(0.2, 0.8)}" cy="${n(0.2, 0.8)}" r="0.6"><stop offset="0" stop-color="${colour()}"/><stop offset="1" stop-color="${colour()}" stop-opacity="0"/></radialGradient>`);
  }
  const shapes = [`<rect x="4" y="14" width="92" height="72" rx="6" fill="url(#g0)" stroke="#203040" stroke-width="1.5"/>`];
  let size = shapes[0].length + defs.join("").length;
  for (let i = 0; size < 19_500; i++) {
    const fill = i % 3 === 0 ? `url(#r${i % 4})` : `url(#g${i % 8})`;
    const d = `M${n(6, 94)} ${n(16, 84)}C${n(6, 94)} ${n(16, 84)} ${n(6, 94)} ${n(16, 84)} ${n(6, 94)} ${n(16, 84)}S${n(6, 94)} ${n(16, 84)} ${n(6, 94)} ${n(16, 84)}Z`;
    const path = `<path d="${d}" fill="${fill}" fill-opacity="${n(0.2, 0.9)}" stroke="#1a2633" stroke-width="0.4"/>`;
    shapes.push(path);
    size += path.length;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100"><defs>${defs.join("")}</defs>${shapes.join("")}</svg>`;
}

/**
 * The bench project at n devices.
 *
 * - `links`: how many links, made by `passes` until the count is reached.
 *   Unset gives each device a link to its right-hand neighbour and no
 *   more, which is the page the bench drew before link counts were asked for.
 * - `pathType`: `smoothstep` (the measured continuity row), `bezier` (what a
 *   new link is) or `auto`.
 * - `labels`: a port name at both ends of every link, and a centre label on
 *   one link in five.
 * - `art`: `benchArt()` on every device, inlined the way an imported icon is.
 * - `monitoring`: an ICMP probe on every device, and every link lit by both
 *   of its ends, so results arriving relight the page.
 */
export function project(n, { links, pathType = "smoothstep", labels = false, art = false, monitoring = false } = {}) {
  const cols = columns(n);
  const id = `bench-${n}`;
  const imageDataUrl = art ? `data:image/svg+xml;base64,${Buffer.from(benchArt(), "utf8").toString("base64")}` : null;
  const nodes = [];
  for (let i = 0; i < n; i++) {
    const data = {
      label: `BENCH-${String(i + 1).padStart(5, "0")}`, deviceType: "access-switch", tags: [], addresses: [],
      locked: false, maintenance: false, showDetails: true,
    };
    if (imageDataUrl) Object.assign(data, { imageDataUrl, iconRef: "bench-art", ownArtwork: true });
    nodes.push({ id: `b${i}`, type: "device", position: { x: (i % cols) * 180, y: Math.floor(i / cols) * 160 }, width: 76, height: 76, data });
  }

  const pairs = [];
  const want = links ?? Infinity;
  for (const [step, sh, th] of links === undefined ? passes(cols).slice(0, 1) : passes(cols)) {
    for (let i = 0; i < n && pairs.length < want; i++) {
      const j = i + step;
      if (j >= n) continue;
      if (step === 1 && (i + 1) % cols === 0) continue;
      pairs.push([i, j, sh, th]);
    }
    if (pairs.length >= want) break;
  }

  // Port numbers count up per device, in the order its links were made.
  const nextPort = new Array(n).fill(0);
  const port = (i) => `Gi1/0/${(nextPort[i]++ % 48) + 1}`;
  const edges = pairs.map(([a, b, sh, th], k) => {
    const sp = labels ? port(a) : "";
    const tp = labels ? port(b) : "";
    return {
      id: `l${k}`, source: `b${a}`, target: `b${b}`, sourceHandle: sh, targetHandle: th, type: "live",
      data: {
        sourcePortLabel: sp, targetPortLabel: tp, label: labels && k % 5 === 0 ? `L${String(k + 1).padStart(4, "0")} 10G` : "",
        pathType, direction: "none", width: 2, color: "#2fbf6b", enabled: true, maintenance: false,
        healthRule: monitoring ? { type: "both-endpoints" } : { type: "manual", manualStatus: "unknown" },
      },
    };
  });

  const probes = monitoring
    ? nodes.map((node, i) => ({
      id: `p-${node.id}`, projectId: id, objectKind: "node", objectId: node.id, name: "ICMP", kind: "icmp",
      target: docAddress(i), intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2,
      enabled: true, maintenance: false, isPrimary: true,
    }))
    : [];

  return {
    meta: { id, name: `Bench ${n}`, customer: "", site: "", ticket: "", engineer: "", description: "",
      createdAt: NOW, updatedAt: NOW, archived: false },
    documentVersion: 1,
    document: { nodes, edges, probes, canvas: {} },
  };
}
