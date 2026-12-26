// The diagram the canvas bench and profilers open, invented end to end:
// devices named BENCH-00001… on a grid, linked in fixed passes until the
// count asked for. Nothing about a real network: the port names are generic,
// the probe targets are documentation addresses (RFC 5737, RFC 3849) and the
// artwork is drawn here from a seeded generator.
//
// Imported for its fixture only; running it does nothing. The `bench-` prefix
// keeps it out of scripts/run-harnesses.sh.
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
export function benchArt(seed = 20261203) {
  const r = seeded(seed);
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

/**
 * A site as a discovery draws it, invented end to end: 150 devices on one
 * page, 190 links, a star with a few devices in the middle that most of the
 * page hangs off, so the links are long, curved and cross one another.
 *
 * - Names of 30 to 45 characters under each device and a documentation
 *   address under the name.
 * - A drawing of the size a vendor icon has on six devices in seven, in six
 *   different drawings (`benchArt` from six seeds).
 * - A port name at both ends of every link, a port-channel name on the
 *   bundles, and what the ports are made of, which is what the page's
 *   "Links" legend lists.
 * - 336 monitored objects, none of them running.
 *
 * The two in the middle carry about seventy links each. `SITE.core` and
 * `SITE.leaf` name a device of each kind for the gestures.
 */
export const SITE = { devices: 150, links: 190, core: "s-core-a", cols: 15, dx: 210, dy: 200 };

/** A device with one link, the nearest such to the middle of the page. */
export function siteLeaf(p) {
  const links = new Map();
  for (const e of p.document.edges) for (const end of [e.source, e.target]) links.set(end, (links.get(end) ?? 0) + 1);
  const mid = { x: 5 * SITE.dx, y: 3 * SITE.dy };
  return p.document.nodes.filter((n) => links.get(n.id) === 1)
    .sort((a, b) => Math.hypot(a.position.x - mid.x, a.position.y - mid.y) - Math.hypot(b.position.x - mid.x, b.position.y - mid.y))[0].id;
}

export function siteProject({ art = true, labels = true, legend = true, pathType = "bezier", lineJumps = true } = {}) {
  const id = "bench-site";
  const arts = art
    ? [11, 23, 37, 41, 59, 67].map((seed) => `data:image/svg+xml;base64,${Buffer.from(benchArt(20261203 + seed), "utf8").toString("base64")}`)
    : [];
  const { cols, dx, dy } = SITE;
  const rows = 10;
  // The middle of the page is kept for what everything hangs off.
  const slot = (c, r) => ({ x: c * dx, y: r * dy });
  const taken = new Set();
  const take = (c, r) => { taken.add(`${c},${r}`); return slot(c, r); };
  const nodes = [];
  const probes = [];
  const dev = (nid, label, deviceType, pos) => {
    const k = nodes.length;
    const data = {
      label, deviceType, tags: [], locked: false, maintenance: false, showDetails: true,
      addresses: [{ id: `a-${nid}`, label: "Management", address: docAddress(k), isPrimary: true }],
      vendor: "Fabrikam", model: `FX-${1000 + (k % 9) * 100}`, role: deviceType,
    };
    if (arts.length && k % 7 !== 3) Object.assign(data, { imageDataUrl: arts[k % arts.length], iconRef: `bench-art-${k % arts.length}`, ownArtwork: true });
    nodes.push({ id: nid, type: "device", position: pos, width: 76, height: 76, data });
    probes.push({ id: `p-${nid}`, projectId: id, objectKind: "node", objectId: nid, name: "ICMP", kind: "icmp",
      target: docAddress(k), intervalSeconds: 30, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2,
      enabled: true, maintenance: false, isPrimary: true });
  };
  dev("s-core-a", "XQ-HQ-DATAHALL-ROW04-CORE-SWITCH-A-PRIMARY", "core-switch", take(6, 4));
  dev("s-core-b", "XQ-HQ-DATAHALL-ROW04-CORE-SWITCH-B-SECONDARY", "core-switch", take(8, 4));
  dev("s-fw-a", "XQ-HQ-DATAHALL-ROW02-PERIMETER-FIREWALL-A", "firewall", take(6, 5));
  dev("s-fw-b", "XQ-HQ-DATAHALL-ROW02-PERIMETER-FIREWALL-B", "firewall", take(8, 5));
  dev("s-rtr-a", "XQ-HQ-DATAHALL-ROW01-WAN-EDGE-ROUTER-A", "router", take(7, 5));
  dev("s-rtr-b", "XQ-HQ-DATAHALL-ROW01-WAN-EDGE-ROUTER-B", "router", take(7, 4));
  const dists = [[2, 2], [12, 2], [2, 7], [12, 7]];
  dists.forEach(([c, r], i) => dev(`s-dist-${i}`, `XQ-HQ-BLDG0${i + 2}-MDF-DISTRIBUTION-STACK-0${i + 1}`, "distribution-switch", take(c, r)));
  const free = [];
  for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) if (!taken.has(`${c},${r}`)) free.push([c, r]);
  const kinds = ["access-switch", "access-switch", "access-switch", "l2-switch", "access-point", "wireless-controller"];
  const tails = ["ACCESS-STACK", "ACCESS-SW", "IDF-ACCESS-SWITCH", "EDGE-L2-SWITCH", "WIFI-AP", "WLC"];
  for (let i = 0; i < 140; i++) {
    const [c, r] = free[i];
    const b = String((i % 12) + 1).padStart(2, "0");
    const label = `XQ-HQ-BLDG${b}-FLOOR${String((i % 5) + 1).padStart(2, "0")}-IDF${(i % 3) + 1}-${tails[i % 6]}-${String(i + 1).padStart(3, "0")}`;
    dev(`s-acc-${String(i).padStart(3, "0")}`, label, kinds[i % 6], slot(c, r));
  }

  const at = new Map(nodes.map((n) => [n.id, n.position]));
  const edges = [];
  const nextPort = new Map();
  const port = (nid, stem) => {
    const k = (nextPort.get(nid) ?? 0) + 1;
    nextPort.set(nid, k);
    return `${stem}${Math.floor((k - 1) / 48) + 1}/0/${((k - 1) % 48) + 1}`;
  };
  const link = (a, b, { bundle = null, media = "sfp" } = {}) => {
    const k = edges.length;
    edges.push({
      id: `sl${k}`, source: a, target: b, sourceHandle: "b", targetHandle: "t", type: "live",
      data: {
        sourcePortLabel: labels ? (bundle ? `Po${bundle}` : port(a, "Te")) : "", targetPortLabel: labels ? (bundle ? `Po${bundle}` : port(b, "Gi")) : "",
        label: labels && bundle ? `Po${bundle} 2x10G` : "", pathType, direction: "none", width: 2, color: "#2fbf6b",
        enabled: true, maintenance: false, healthRule: { type: "both-endpoints" },
        drawnCheck: "met", media, ...(bundle ? { linkKind: "bundle" } : {}),
      },
    });
  };
  link("s-core-a", "s-core-b", { bundle: 1, media: "qsfp" });
  link("s-core-a", "s-core-b", { bundle: 2, media: "qsfp" });
  for (const fw of ["s-fw-a", "s-fw-b"]) for (const core of ["s-core-a", "s-core-b"]) link(core, fw);
  for (const rtr of ["s-rtr-a", "s-rtr-b"]) for (const fw of ["s-fw-a", "s-fw-b"]) link(fw, rtr, { media: "ethernet" });
  for (let i = 0; i < 4; i++) for (const core of ["s-core-a", "s-core-b"]) link(core, `s-dist-${i}`, { bundle: 10 + i, media: "qsfp" });
  // Twelve by each distribution stack: the twelve nearest it. The rest hang
  // off the middle, turn about; thirty-two have a second way in.
  const acc = nodes.filter((n) => n.id.startsWith("s-acc-")).map((n) => n.id);
  const under = new Map();
  for (let d = 0; d < 4; d++) {
    const p = at.get(`s-dist-${d}`);
    const near = acc.filter((a) => !under.has(a))
      .sort((x, y) => Math.hypot(at.get(x).x - p.x, at.get(x).y - p.y) - Math.hypot(at.get(y).x - p.x, at.get(y).y - p.y)).slice(0, 12);
    for (const a of near) under.set(a, `s-dist-${d}`);
  }
  let turn = 0;
  for (const a of acc) {
    const up = under.get(a) ?? (turn++ % 2 === 0 ? "s-core-a" : "s-core-b");
    link(up, a, { media: a.endsWith("4") || a.endsWith("9") ? "ethernet" : "sfp" });
  }
  let second = 0;
  for (let i = 0; i < acc.length && second < 32; i += 3) {
    if (under.has(acc[i])) continue;
    link(i % 2 === 0 ? "s-core-b" : "s-core-a", acc[i]);
    second++;
  }
  for (let i = 1; edges.length < SITE.links; i += 5) link("s-core-a", acc[i % acc.length]);

  // A second check on every device and one on every link but four: 336.
  for (const n of nodes) {
    probes.push({ id: `p2-${n.id}`, projectId: id, objectKind: "node", objectId: n.id, name: "SSH", kind: "tcp",
      target: `${n.data.addresses[0].address}:22`, intervalSeconds: 60, timeoutMs: 2000, failureThreshold: 3, recoveryThreshold: 2,
      enabled: true, maintenance: false, isPrimary: false });
  }
  for (const n of nodes.slice(0, 36)) {
    probes.push({ id: `p3-${n.id}`, projectId: id, objectKind: "node", objectId: n.id, name: "HTTPS", kind: "tcp",
      target: `${n.data.addresses[0].address}:443`, intervalSeconds: 60, timeoutMs: 2000, failureThreshold: 3, recoveryThreshold: 2,
      enabled: true, maintenance: false, isPrimary: false });
  }
  return {
    meta: { id, name: "Bench site", customer: "", site: "", ticket: "", engineer: "", description: "",
      createdAt: NOW, updatedAt: NOW, archived: false },
    documentVersion: 1,
    document: { nodes, edges, probes, canvas: { ...(lineJumps ? {} : { lineJumps: false }), ...(legend ? {} : { legendHidden: true }) } },
  };
}

/**
 * An estate of sites, each drawn as the site row is: for the rows that
 * measure scale (1,000 and 5,000 devices). Invented end to end.
 *
 * Every site is a star of 150 devices on its own block of the page (the
 * last one holds what is left of the count): two cores with about seventy
 * links each, two firewalls, two routers, four distribution stacks and the
 * access devices, 190 links with a port name at both ends, bundles between
 * the cores and the stacks. Names of 33 to 44 characters, an address under
 * each, a drawing on six devices in seven, from twelve drawings. The first
 * core of every site is joined to both cores of the first site, and to the
 * first core of the next site: links that cross the whole page.
 *
 * `SCALE.core(p)` and `scaleLeaf(p, near)` name a device with many links
 * and one with a single link for the gestures.
 */
export const SCALE = { perSite: 150, cols: 15, rows: 10, dx: 210, dy: 200, gapX: 4, gapY: 3 };

/** How many sites across the page: blocks laid out as near a 16:10 page as
 *  whole sites allow. */
export const siteColumns = (sites) => Math.max(1, Math.round(Math.sqrt((sites * SCALE.rows * SCALE.dy * 1.6) / (SCALE.cols * SCALE.dx))));

export function scaleProject(n, { art = true, labels = true, pathType = "bezier", lineJumps = true } = {}) {
  const id = `bench-scale-${n}`;
  const arts = art
    ? [11, 23, 37, 41, 59, 67, 71, 83, 97, 101, 113, 127].map((seed) => `data:image/svg+xml;base64,${Buffer.from(benchArt(20261203 + seed), "utf8").toString("base64")}`)
    : [];
  const { perSite, cols, rows, dx, dy, gapX, gapY } = SCALE;
  const sites = Math.ceil(n / perSite);
  const across = siteColumns(sites);
  const nodes = [];
  const edges = [];
  const nextPort = new Map();
  const port = (nid, stem) => {
    const k = (nextPort.get(nid) ?? 0) + 1;
    nextPort.set(nid, k);
    return `${stem}${Math.floor((k - 1) / 48) + 1}/0/${((k - 1) % 48) + 1}`;
  };
  const link = (a, b, { bundle = null, media = "sfp" } = {}) => {
    const k = edges.length;
    edges.push({
      id: `xl${k}`, source: a, target: b, sourceHandle: "b", targetHandle: "t", type: "live",
      data: {
        sourcePortLabel: labels ? (bundle ? `Po${bundle}` : port(a, "Te")) : "", targetPortLabel: labels ? (bundle ? `Po${bundle}` : port(b, "Gi")) : "",
        label: labels && bundle ? `Po${bundle} 2x10G` : "", pathType, direction: "none", width: 2, color: "#2fbf6b",
        enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" },
        drawnCheck: "met", media, ...(bundle ? { linkKind: "bundle" } : {}),
      },
    });
  };
  const kinds = ["access-switch", "access-switch", "access-switch", "l2-switch", "access-point", "wireless-controller"];
  const tails = ["ACCESS-STACK", "ACCESS-SW", "IDF-ACCESS-SWITCH", "EDGE-L2-SWITCH", "WIFI-AP", "WLC"];
  const cores = [];
  for (let s = 0; s < sites; s++) {
    const count = Math.min(perSite, n - s * perSite);
    const ox = (s % across) * (cols + gapX) * dx;
    const oy = Math.floor(s / across) * (rows + gapY) * dy;
    const code = `XQ-S${String(s + 1).padStart(2, "0")}`;
    const pre = `x${s}-`;
    const at = new Map();
    const taken = new Set();
    const dev = (nid, label, deviceType, c, r) => {
      const k = nodes.length;
      taken.add(`${c},${r}`);
      const position = { x: ox + c * dx, y: oy + r * dy };
      at.set(nid, position);
      const data = {
        label, deviceType, tags: [], locked: false, maintenance: false, showDetails: true,
        addresses: [{ id: `a-${nid}`, label: "Management", address: docAddress(k), isPrimary: true }],
        vendor: "Fabrikam", model: `FX-${1000 + (k % 9) * 100}`, role: deviceType,
      };
      if (arts.length && k % 7 !== 3) Object.assign(data, { imageDataUrl: arts[k % arts.length], iconRef: `bench-art-${k % arts.length}`, ownArtwork: true });
      nodes.push({ id: nid, type: "device", position, width: 76, height: 76, data });
    };
    // The middle of the block is kept for what everything hangs off; a
    // site cut short keeps its middle and loses access devices.
    const middle = [
      ["core-a", `${code}-DATAHALL-ROW04-CORE-SWITCH-A-PRIMARY`, "core-switch", 6, 4],
      ["core-b", `${code}-DATAHALL-ROW04-CORE-SWITCH-B-SECONDARY`, "core-switch", 8, 4],
      ["fw-a", `${code}-DATAHALL-ROW02-PERIMETER-FIREWALL-A`, "firewall", 6, 5],
      ["fw-b", `${code}-DATAHALL-ROW02-PERIMETER-FIREWALL-B`, "firewall", 8, 5],
      ["rtr-a", `${code}-DATAHALL-ROW01-WAN-EDGE-ROUTER-A`, "router", 7, 5],
      ["rtr-b", `${code}-DATAHALL-ROW01-WAN-EDGE-ROUTER-B`, "router", 7, 4],
      ["dist-0", `${code}-BLDG02-MDF-DISTRIBUTION-STACK-01`, "distribution-switch", 2, 2],
      ["dist-1", `${code}-BLDG03-MDF-DISTRIBUTION-STACK-02`, "distribution-switch", 12, 2],
      ["dist-2", `${code}-BLDG04-MDF-DISTRIBUTION-STACK-03`, "distribution-switch", 2, 7],
      ["dist-3", `${code}-BLDG05-MDF-DISTRIBUTION-STACK-04`, "distribution-switch", 12, 7],
    ].slice(0, Math.max(2, Math.min(10, count)));
    for (const [nid, label, type, c, r] of middle) dev(pre + nid, label, type, c, r);
    const has = (nid) => at.has(pre + nid);
    const free = [];
    for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) if (!taken.has(`${c},${r}`)) free.push([c, r]);
    const acc = [];
    for (let i = 0; i < count - middle.length; i++) {
      const [c, r] = free[i];
      const b = String((i % 12) + 1).padStart(2, "0");
      const nid = `${pre}acc-${String(i).padStart(3, "0")}`;
      dev(nid, `${code}-BLDG${b}-FLOOR${String((i % 5) + 1).padStart(2, "0")}-IDF${(i % 3) + 1}-${tails[i % 6]}-${String(i + 1).padStart(3, "0")}`, kinds[i % 6], c, r);
      acc.push(nid);
    }
    const core = [`${pre}core-a`, `${pre}core-b`];
    cores.push(core);
    link(core[0], core[1], { bundle: 1, media: "qsfp" });
    link(core[0], core[1], { bundle: 2, media: "qsfp" });
    for (const fw of ["fw-a", "fw-b"]) if (has(fw)) for (const c of core) link(c, pre + fw);
    for (const rtr of ["rtr-a", "rtr-b"]) if (has(rtr)) for (const fw of ["fw-a", "fw-b"]) if (has(fw)) link(pre + fw, pre + rtr, { media: "ethernet" });
    const dists = [0, 1, 2, 3].filter((i) => has(`dist-${i}`));
    for (const i of dists) for (const c of core) link(c, `${pre}dist-${i}`, { bundle: 10 + i, media: "qsfp" });
    // Twelve by each distribution stack: the twelve nearest it. The rest
    // hang off the middle, turn about; about a quarter have a second way in.
    const under = new Map();
    for (const d of dists) {
      const p = at.get(`${pre}dist-${d}`);
      const near = acc.filter((a) => !under.has(a))
        .sort((x, y) => Math.hypot(at.get(x).x - p.x, at.get(x).y - p.y) - Math.hypot(at.get(y).x - p.x, at.get(y).y - p.y)).slice(0, 12);
      for (const a of near) under.set(a, `${pre}dist-${d}`);
    }
    let turn = 0;
    for (const a of acc) link(under.get(a) ?? core[turn++ % 2], a, { media: a.endsWith("4") || a.endsWith("9") ? "ethernet" : "sfp" });
    let second = 0;
    for (let i = 0; i < acc.length && second < 32; i += 3) {
      if (under.has(acc[i])) continue;
      link(core[(i + 1) % 2], acc[i]);
      second++;
    }
    for (let i = 1, extra = 0; acc.length > 0 && extra < 6; i += 5, extra++) link(core[0], acc[i % acc.length]);
  }
  // Between sites: each to the first, and to the next one.
  for (let s = 1; s < sites; s++) {
    link(cores[0][0], cores[s][0], { media: "qsfp" });
    link(cores[0][1], cores[s][0], { media: "qsfp" });
    if (s + 1 < sites) link(cores[s][0], cores[s + 1][0], { media: "qsfp" });
  }
  return {
    meta: { id, name: `Bench estate ${n}`, customer: "", site: "", ticket: "", engineer: "", description: "",
      createdAt: NOW, updatedAt: NOW, archived: false },
    documentVersion: 1,
    document: { nodes, edges, probes: [], canvas: { ...(lineJumps ? {} : { lineJumps: false }) } },
  };
}

/**
 * A sheet of devices and a sheet of links as the import puts them down, and
 * nobody has arranged them: every device in one grid in the sheet's order
 * (lib/importLayout.ts: 230 by 140, as many columns as bring it to a page's
 * shape), the distribution switches first because the sheet lists them
 * first, and every access switch linked to one of them, so most links run
 * the height of the page and cross whatever the window shows.
 */
export const IMPORTED = { dx: 230, dy: 140, dists: 16 };
export const importedColumns = (n) => Math.max(6, Math.ceil(Math.sqrt((n * IMPORTED.dy * 1.5) / IMPORTED.dx)));

export function importedProject(n = 640, { links = n + 14, labels = true, lineJumps = true } = {}) {
  const id = `bench-imported-${n}`;
  const { dx, dy, dists } = IMPORTED;
  const cols = importedColumns(n);
  const nodes = [];
  for (let i = 0; i < n; i++) {
    const dist = i < dists;
    const data = {
      label: dist ? `IM-BLDG${String(i + 1).padStart(2, "0")}-MDF-DIST-${String(i + 1).padStart(2, "0")}` : `IM-BLDG${String((i % dists) + 1).padStart(2, "0")}-IDF-ACCESS-${String(i - dists + 1).padStart(3, "0")}`,
      deviceType: dist ? "distribution-switch" : "access-switch", tags: [], locked: false, maintenance: false, showDetails: true,
      addresses: [{ id: `a-m${i}`, label: "Imported", address: docAddress(i), isPrimary: true }],
      vendor: "Fabrikam", model: dist ? "FX-9000" : "FX-2000", role: dist ? "distribution" : "access",
    };
    nodes.push({ id: `m${i}`, type: "device", position: { x: 80 + (i % cols) * dx, y: 80 + Math.floor(i / cols) * dy }, width: 76, height: 76, data });
  }
  // The side a link leaves by, as the import chooses it (lib/routeLinks.ts).
  const sides = (a, b) => {
    const ddx = b.position.x - a.position.x;
    const ddy = b.position.y - a.position.y;
    const from = Math.abs(ddx) > Math.abs(ddy) * 1.2 ? (ddx > 0 ? "r" : "l") : ddy > 0 ? "b" : "t";
    return { sourceHandle: from, targetHandle: { r: "l", l: "r", b: "t", t: "b" }[from] };
  };
  const edges = [];
  const used = new Map();
  const link = (a, d) => {
    const k = (used.get(d) ?? 0) + 1;
    used.set(d, k);
    const source = nodes[a];
    const target = nodes[d];
    edges.push({
      id: `ml${edges.length}`, source: source.id, target: target.id, ...sides(source, target), type: "live",
      data: {
        sourcePortLabel: labels ? "Te1/1/1" : "", targetPortLabel: labels ? `Gi${Math.floor((k - 1) / 48) + 1}/0/${((k - 1) % 48) + 1}` : "", label: "",
        enabled: true, maintenance: false, healthRule: { type: "manual" },
      },
    });
  };
  for (let i = dists; i < n; i++) link(i, i % dists);
  // The rest have a second way in, to the next distribution switch.
  for (let i = dists; edges.length < links && i < n; i += 20) link(i, (i + 1) % dists);
  return {
    meta: { id, name: `Bench imported ${n}`, customer: "", site: "", ticket: "", engineer: "", description: "",
      createdAt: NOW, updatedAt: NOW, archived: false },
    documentVersion: 1,
    document: { nodes, edges, probes: [], canvas: { ...(lineJumps ? {} : { lineJumps: false }) } },
  };
}

/** The device with one link nearest a point of the page, and the first
 *  core of the site that point is in. */
export function scaleLeaf(p, near) {
  const links = new Map();
  for (const e of p.document.edges) for (const end of [e.source, e.target]) links.set(end, (links.get(end) ?? 0) + 1);
  return p.document.nodes.filter((n) => links.get(n.id) === 1)
    .sort((a, b) => Math.hypot(a.position.x - near.x, a.position.y - near.y) - Math.hypot(b.position.x - near.x, b.position.y - near.y))[0].id;
}
export function scaleCore(p, near) {
  return p.document.nodes.filter((n) => n.id.endsWith("-core-a"))
    .sort((a, b) => Math.hypot(a.position.x - near.x, a.position.y - near.y) - Math.hypot(b.position.x - near.x, b.position.y - near.y))[0].id;
}

/**
 * A finished collection run of the size such a site gives, as the backend
 * answers for it: 400 devices, each with the plan it was collected by, the
 * command log, and the tables the run filled. Invented; answers by command
 * name, for the bench's stubbed backend.
 */
export function siteCollection(projectId = "bench-site") {
  const run = { id: "col-site", projectId, seed: "192.0.2.1", startedMs: NOW, finishedMs: NOW + 1_800_000, status: "finished",
    planOnly: false, diagnosticDir: null, source: "live", devices: 400,
    scope: { targets: "192.0.2.1", port: 22, lightOnly: false, credentialId: "cred-ssh", loginClasses: [], hopThrough: false,
      follow: { maxHops: 6, maxDevices: 500, subnetLimit: "192.0.2.0/24" }, fallbackCredentialIds: [], scanSubnets: [], legacySshHosts: [], bindings: [] } };
  const cmds = ["show version", "show inventory", "show interfaces", "show interfaces status", "show ip interface brief", "show cdp neighbors detail",
    "show lldp neighbors detail", "show mac address-table", "show ip arp", "show ip route", "show vlan", "show etherchannel summary",
    "show spanning-tree", "show ip ospf neighbor", "show running-config"];
  const steps = cmds.map((cmd) => ({ id: cmd.replace(/[^a-z]+/g, "_"), cmd, gate: "always", because: [], parser: `textfsm:${cmd.replace(/[^a-z]+/g, "_")}`,
    feeds: ["device"], weight: "light", timeout: 30, verified: "lab", context: null, scope: null }));
  const devices = [];
  const log = [];
  for (let i = 0; i < 400; i++) {
    const deviceId = `dev-${String(i).padStart(3, "0")}`;
    devices.push({ deviceId, host: docAddress(i), os: "cisco_ios", role: "switch", caps: ["switching", "cdp", "lldp"], versionText: "Invented OS 1.0",
      prompt: `XQ-DEVICE-${i}#`, contextKind: null, contexts: [], failure: null, log: [], plan: { steps, skipped: [] }, collectedAt: NOW });
    steps.forEach((s, k) => log.push({ deviceId, seq: k + 1, stepId: s.id, cmd: s.cmd, kind: "command", contextKind: null, contextName: null, gate: "always",
      parser: s.parser, feeds: s.feeds, status: "ok", durationMs: 40 + k, rows: 10 + k, rawRef: null, error: null, verified: "lab" }));
  }
  const tables = [["device", 400], ["interface", 15000], ["mac", 6000], ["arp", 3000], ["neighbor", 1900], ["route", 8200], ["vlan", 2400],
    ["port_channel", 310], ["stp", 5200], ["routing_neighbor", 64], ["inventory", 2100]];
  return {
    list_collection_runs: [run],
    collection_run: { run, devices, log, tables },
    app_info: { version: "0.0.0", dataDir: "/nowhere", documentVersion: 1 },
    vault_status: { exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12, keptInKeychain: false },
    // The run on the timeline, where it is chosen.
    run_timeline: { runs: [{ id: run.id, startedMs: run.startedMs, finishedMs: run.finishedMs, status: run.status, source: run.source, planOnly: run.planOnly, devices: run.devices, mark: null, changes: null }], pinned: 0, maxPinned: 10, keptRuns: 0 },
  };
}
