// Access points left with one default name, and a switch that advertises no
// management address, drawn from a crawl through the real app with the
// Tauri bridge stubbed.
//
// Each access point is its own device with one cable, to the switch port it
// is plugged into: a shared name joins nothing. The switch whose address an
// ARP table gave is drawn at that address, keeps the MAC's other address
// beside it, and its inspector says the address came from ARP.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/aplinks.mjs
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const ap = (port, mac, ip) => ({
  deviceId: "ap-01", shortName: "ap-01", serial: null,
  addresses: ip ? [{ ip, interface: null, isManagement: true }] : [],
  localInterface: port, remoteInterface: "eth1",
  platform: "Wireless access point", capabilities: ["W"], version: null,
  class: "access-point", discoveredBy: "lldp", chassisId: mac, vendor: null,
});
const uplink = (name, ip) => ({
  deviceId: name, shortName: name, serial: null,
  addresses: [{ ip, interface: null, isManagement: true }],
  localInterface: "Gi1/0/48", remoteInterface: "Gi1/0/48",
  platform: "cisco C9300-48P", capabilities: ["B", "R"], version: null,
  class: "switch", discoveredBy: "cdp", chassisId: null, vendor: null,
});
const ex = {
  deviceId: "ex-sw-01", shortName: "ex-sw-01", serial: null,
  addresses: [
    { ip: "192.0.2.32", interface: null, isManagement: true },
    { ip: "198.51.100.31", interface: null, isManagement: false },
  ],
  localInterface: "Te1/0/9", remoteInterface: "xe-0/1/0",
  platform: "Juniper Networks, Inc. ex2300-48t Ethernet Switch", capabilities: ["B", "R"], version: null,
  class: "switch", discoveredBy: "lldp", chassisId: "0200.5e00.532a", peerMac: "0200.5e00.53f7",
  addressSource: "arp", vendor: null,
};
const onA = [
  ap("Gi1/0/5", "0200.5e00.0a01", "192.0.2.101"),
  ap("Gi1/0/6", "0200.5e00.0a02", "192.0.2.102"),
  ap("Gi1/0/7", "0200.5e00.0a03", ""),
];
const onB = [
  ap("Gi1/0/5", "0200.5e00.0a04", "192.0.2.104"),
  ap("Gi1/0/6", "0200.5e00.0a05", ""),
];
const sw = (hostname, address, neighbors, hops) => ({
  hostname, serial: null, address,
  addresses: [{ ip: address, interface: null, isManagement: true }],
  probeTarget: address, class: "switch", platform: "C9300-48P", version: null,
  neighbors, hops, reachedBy: "ssh", attached: [], portChannels: [],
});
const crawlResult = {
  devices: [
    sw("sw-a", "192.0.2.11", [...onA, uplink("sw-b", "192.0.2.12"), ex], 0),
    sw("sw-b", "192.0.2.12", [...onB, uplink("sw-a", "192.0.2.11")], 1),
  ],
  // The crawl lists each access point it heard again as not visited.
  notVisited: [...onA, ...onB, ex].map((n) => ({ ...n, localInterface: null, remoteInterface: null })),
  failures: [],
  cancelled: false,
};

const project = {
  meta: { id: "aplinks", name: "AP links", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__cvEmit = (event, payload) => {
    for (const id of listeners[event] ?? []) if (callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt,
        updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);
await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), crawlResult);
await settle(page);

// What the neighbours reported is a claim, unticked; this run draws it all.
const selectAll = page.locator("button").filter({ hasText: /^Select all/ }).first();
if (await selectAll.count()) { await selectAll.click(); await settle(page); }
await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
await settle(page);
const apply = page.locator(".cv-reconcile button", { hasText: /^Apply \d+ changes?$/ });
if (await apply.count()) { await apply.click(); await settle(page); }

// The page was empty: everything Apply added is selected, and the page is
// fitted so that all of it is seen.
{
  const shown = await until(() => page.evaluate(() => {
    const pg = window.__cvStore.getState().doc.pages[0];
    const pane = document.querySelector(".react-flow").getBoundingClientRect();
    const boxes = pg.nodes.map((n) => document.querySelector(`.react-flow__node[data-id="${n.id}"]`)?.getBoundingClientRect() ?? null);
    return {
      nodes: pg.nodes.length,
      selected: pg.nodes.filter((n) => n.selected).length,
      inside: boxes.filter((b) => b && b.left >= pane.left && b.right <= pane.right && b.top >= pane.top && b.bottom <= pane.bottom).length,
    };
  }), (s) => s.nodes > 0 && s.selected === s.nodes && s.inside === s.nodes, { timeout: 10_000 });
  check("on a page that was empty, everything Apply added is selected", shown.nodes > 1 && shown.selected === shown.nodes, JSON.stringify(shown));
  check("and the page is fitted, so that all of it is in view", shown.inside === shown.nodes, JSON.stringify(shown));
}

const drawn = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  const pages = d.pages ? Object.values(d.pages) : [{ nodes: d.nodes, edges: d.edges }];
  return {
    nodes: pages.flatMap((pg) => pg.nodes ?? []).map((n) => ({
      id: n.id, label: n.data?.label, mac: n.data?.mac,
      addresses: (n.data?.addresses ?? []).map((a) => [a.address, a.isPrimary]),
      evidence: n.data?.evidence,
    })),
    edges: pages.flatMap((pg) => pg.edges ?? []).map((e) => ({
      source: e.source, target: e.target,
      sourcePort: e.data?.sourcePortLabel, targetPort: e.data?.targetPortLabel,
    })),
  };
});

const aps = drawn.nodes.filter((n) => n.label === "ap-01");
check("five access points of one name are five devices", aps.length === 5,
  JSON.stringify(drawn.nodes.map((n) => n.label)));
const label = (id) => drawn.nodes.find((n) => n.id === id)?.label;
const cables = aps.map((n) => drawn.edges.filter((e) => e.source === n.id || e.target === n.id));
check("each with exactly one cable", cables.every((c) => c.length === 1),
  JSON.stringify(cables.map((c) => c.length)));
const where = cables.map(([e]) => {
  if (!e) return "";
  const apEnd = aps.some((n) => n.id === e.source);
  return `${label(apEnd ? e.target : e.source)}/${apEnd ? e.targetPort : e.sourcePort}/${apEnd ? e.sourcePort : e.targetPort}`;
}).sort();
check("to the port each is on, from its eth1",
  JSON.stringify(where) === JSON.stringify(["sw-a/Gi1/0/5/eth1", "sw-a/Gi1/0/6/eth1", "sw-a/Gi1/0/7/eth1", "sw-b/Gi1/0/5/eth1", "sw-b/Gi1/0/6/eth1"]),
  JSON.stringify(where));
check("an access point with no address keeps the MAC that tells it apart",
  aps.some((n) => n.mac === "0200.5e00.0a03"), JSON.stringify(aps.map((n) => n.mac)));

const exNode = drawn.nodes.find((n) => n.label === "ex-sw-01");
check("the switch that advertised no address is drawn at the one ARP gave",
  JSON.stringify(exNode?.addresses) === JSON.stringify([["192.0.2.32", true], ["198.51.100.31", false]]),
  JSON.stringify(exNode?.addresses));
check("and its address says it came from ARP", exNode?.evidence?.addresses?.source === "arp",
  JSON.stringify(exNode?.evidence?.addresses));

// The device's drawer says so in words, on its addresses.
if (exNode) {
  // As a click does: this device and no other. Apply left everything it added selected.
  await page.evaluate((id) => window.__cvStore.getState().selectOnly(id, null), exNode.id);
  await settle(page);
  await page.locator(".cv-inspector button", { hasText: "Open as drawer" }).first().click();
  await settle(page);
  const titles = await page.locator(".cv-drawer .cv-drawer-fact").evaluateAll((els) => els.map((e) => e.getAttribute("title") ?? ""));
  check("the drawer says the address was read from an ARP table, and by whom",
    titles.some((t) => t.includes("an ARP table, for its MAC") && t.includes("sw-a")), JSON.stringify(titles));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
