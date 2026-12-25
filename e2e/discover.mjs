// Drives the ping sweep panel through the real path.
//
// A sweep needs ICMP, which a browser cannot send, so the Tauri bridge is
// stubbed and the sweep events are fed in exactly as the backend emits them.
// Everything above the stub is the real application.
//
// The rows are not invented. They are what
// `cargo run -p corelens-probe --example sweep_subnet -- 192.168.77.0/24`
// actually printed against a real network on 2026-09-12, which is
// the whole point: the panel is checked against the data it will really get,
// including the awkward cases — a host with no name, a host with no MAC
// because it is this machine, and a host with five open ports.
//
//     npm run dev            # in another terminal
//     node e2e/discover.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

const port = (p, service) => ({ port: p, service });

// Straight off the live run.
const hits = [
  {
    ip: "192.168.77.1", rttMs: 0.5, hostname: "_gateway", nameSource: "dns",
    mac: "ac:71:2e:00:00:04", vendor: "Fortinet",
    ports: [port(22, "SSH"), port(53, "DNS")],
  },
  {
    ip: "192.168.77.7", rttMs: 3.0, hostname: null, nameSource: null,
    mac: "cc:7f:75:00:00:03", vendor: "Cisco Systems",
    ports: [port(22, "SSH"), port(23, "Telnet"), port(80, "HTTP"), port(443, "HTTPS")],
    // What this switch's plain-HTTP page really sends.
    webServer: "cisco-IOS", webTitle: null,
  },
  {
    ip: "192.168.77.23", rttMs: 3.0, hostname: "LAB-OFFICE-AP-0001.local", nameSource: "mdns",
    mac: "00:0c:e6:00:00:a0", vendor: "Fortinet", ports: [],
  },
  {
    ip: "192.168.77.129", rttMs: 0.5, hostname: "LabDesktop01", nameSource: "llmnr",
    mac: "74:56:3c:00:00:01", vendor: "GIGA-BYTE TECHNOLOGY CO.,LTD.",
    ports: [port(22, "SSH"), port(80, "HTTP"), port(135, "MSRPC"), port(139, "NetBIOS"), port(445, "SMB")],
  },
  // This machine: it answers, but a host has no ARP entry for itself.
  {
    ip: "192.168.77.213", rttMs: 0.5, hostname: "fabricforge", nameSource: "dns",
    mac: null, vendor: null,
    ports: [port(22, "SSH"), port(80, "HTTP"), port(443, "HTTPS")],
  },
  {
    ip: "192.168.77.221", rttMs: 0.5, hostname: "NAS000001", nameSource: "netBios",
    mac: "24:5e:be:00:00:9e", vendor: "QNAP Systems",
    ports: [port(22, "SSH"), port(443, "HTTPS"), port(445, "SMB")],
  },
  // Two hosts nothing but their certificates could identify, in the
  // shapes the lab's Cisco and Fortinet switches present — with invented
  // names and serials, not the lab's real ones.
  {
    ip: "192.168.77.250", rttMs: 1.0, hostname: "LAB-EDGE-SW.example.test", nameSource: "certificate",
    mac: null, vendor: null, ports: [port(443, "HTTPS")],
    serial: "FOC0000TEST", product: null,
  },
  {
    ip: "192.168.77.251", rttMs: 1.0, hostname: null, nameSource: null,
    mac: null, vendor: null, ports: [port(443, "HTTPS")],
    serial: "S000TESTSERIAL00", product: "Fortinet FortiSwitch",
  },
];

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "sweep", name: "Sweep", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    // What an earlier crawl drew. The switch at .7 is one the sweep
    // cannot name at all; the desktop is matched to LabDesktop01 by its MAC,
    // under a different label, which is the case address alone would miss.
    // Names and serial are invented for the test.
    nodes: [
      {
        id: "crawled-switch", type: "device", position: { x: 100, y: 100 },
        data: {
          label: "LAB-CORE-SW", hostname: "LAB-CORE-SW", deviceType: "switch", tags: [],
          model: "WS-C2960CX-8PC-L", serial: "FOC0000TEST", osVersion: "15.2(7)E",
          discoveredVia: "SSH login",
          addresses: [{ id: "a1", label: "Mgmt", address: "192.168.77.7", isPrimary: true }],
          locked: false, maintenance: false, showDetails: true,
        },
      },
      {
        id: "crawled-desk", type: "device", position: { x: 400, y: 100 },
        data: {
          label: "DESK-PC-1", deviceType: "generic", tags: [],
          mac: "74:56:3c:00:00:01", switchPort: "LAB-CORE-SW Gi1/0/11",
          discoveredVia: "Seen on a switch port",
          addresses: [], locked: false, maintenance: false, showDetails: true,
        },
      },
    ],
    edges: [], probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });

await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  // What the panel asked the backend to do, so the options it sends can be
  // checked rather than assumed.
  window.__cvSweepCalls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      window.__cvCalls = [...(window.__cvCalls ?? []), cmd];
      // This machine's own networks, as the system would report them.
      if (cmd === "local_networks") return Promise.resolve({
        interfaces: [
          { name: "eth0", address: "192.0.2.10", prefix: 24, subnet: "192.0.2.0/24", hosts: 254, defaultRoute: true },
          { name: "wlan0", address: "198.51.100.20", prefix: 24, subnet: "198.51.100.0/24", hosts: 254, defaultRoute: false },
          // A container bridge: with the others, more than one sweep takes.
          { name: "docker0", address: "172.17.0.1", prefix: 16, subnet: "172.17.0.0/16", hosts: 65534, defaultRoute: false },
        ],
        gateway: "192.0.2.1",
      });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt,
        updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // The panel shows the size of each subnet as it is typed, and a row
      // whose info is the wrong shape takes the whole panel down — so this
      // answers with the shape the backend really sends.
      if (cmd === "describe_subnet") {
        return Promise.resolve({ network: "192.168.77.0", broadcast: "192.168.77.255", prefix: 24, hosts: 254 });
      }
      if (cmd === "start_sweep") { window.__cvSweepCalls.push(args); return Promise.resolve(254); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      // What the form writes, kept for the checks.
      if (cmd === "set_setting") { window.__cvSettingWrites = [...(window.__cvSettingWrites ?? []), args]; return Promise.resolve(); }
      // An unlocked vault with one saved SNMP credential, and a
      // gateway whose ARP table holds a routed host the sweep had no MAC
      // for, plus one it already had. Invented MACs.
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "list_credentials") return Promise.resolve([
        { id: "snmp-lab", label: "Lab SNMP", kind: "snmp", username: "", detail: "", hasSecondSecret: false },
        { id: "ssh-lab", label: "Lab SSH", kind: "ssh", username: "e2e", detail: "", hasSecondSecret: false },
      ]);
      if (cmd === "job_cancel") {
        window.__cvJobCancels = [...(window.__cvJobCancels ?? []), args.id];
        window.__cvStore.getState().setJobs([]);
        window.__cvSnmpHold = false;
        window.__cvSnmpRelease?.();
        return Promise.resolve(true);
      }
      if (cmd === "read_gateway_arp") {
        window.__cvGatewayCalls = [...(window.__cvGatewayCalls ?? []), args];
        return Promise.resolve([
          { ip: "192.168.77.250", mac: "00:0c:29:aa:bb:cc", vendor: "VMware, Inc." },
          { ip: "192.168.77.129", mac: "02:00:5e:00:00:99", vendor: null },
        ]);
      }
      // The SNMP step after a sweep: two hosts say what they are, one
      // refuses the credential, the rest are silent. Invented names,
      // models and serials, in the shapes the system group gives them.
      if (cmd === "identify_sweep_hosts") {
        window.__cvSnmpCalls = [...(window.__cvSnmpCalls ?? []), args];
        // Held: the backend runs it as a job, which is in the job list
        // until Stop lets it go with what it had.
        if (window.__cvSnmpHold) {
          window.__cvStore.getState().setJobs([{ id: 77, kind: "sweep-identify", state: "running", phase: "Asking over SNMP",
            done: 2, total: args.hosts.length, startedMs: Date.now() }]);
          return new Promise((resolve) => {
            window.__cvSnmpRelease = () => resolve({ identified: [], refused: 0, silent: 2, stopped: true });
          });
        }
        return Promise.resolve({
          identified: [
            { ip: "192.168.77.23", name: "LAB-OFFICE-AP-0001", description: "FortiAP-231F v7.0", objectId: "1.3.6.1.4.1.12356.120.10.231",
              vendor: "Fortinet", model: "FAP-231F", serial: "FP231FTF00000000", class: "access-point" },
            { ip: "192.168.77.251", name: "LAB-FSW-01", description: "FortiSwitch-108E v7.2", objectId: "1.3.6.1.4.1.12356.106.1.1081",
              vendor: "Fortinet", model: "FS-108E", serial: "S000TESTSERIAL00", class: "switch" },
          ],
          refused: 1,
          silent: args.hosts.length - 3,
        });
      }
      return Promise.resolve([]);
    },
  };
}, { p: project });

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

// Open the sweep panel.
await page.locator("button", { hasText: "Ping sweep" }).first().click();
await settle(page);
// Nothing kept for this project: the list starts from this machine's own
// subnet, the default route's, not from a guess.
check("with nothing kept, the subnets start from this machine's own",
  JSON.stringify((await page.locator(".cv-subnet-row input").evaluateAll((els) => els.map((e) => e.value))).filter(Boolean)) === JSON.stringify(["192.0.2.0/24"]),
  JSON.stringify(await page.locator(".cv-subnet-row input").evaluateAll((els) => els.map((e) => e.value))));
check("and nothing is swept for it", (await page.evaluate(() => window.__cvSweepCalls.length)) === 0);
check("nor is the subnet found by itself kept as if it had been chosen",
  !(await page.evaluate(() => (window.__cvSettingWrites ?? []).some((w) => w.key === "sweepSubnets" && w.value))),
  JSON.stringify(await page.evaluate(() => (window.__cvSettingWrites ?? []).filter((w) => w.key === "sweepSubnets"))));
await page.locator(".cv-subnet-row input").first().fill("192.168.77.0/24");
await settle(page);
const lastWrite = async (key) => page.evaluate((k) => (window.__cvSettingWrites ?? []).filter((w) => w.key === k).pop()?.value, key);
check("the subnets typed are kept with the project", (await lastWrite("sweepSubnets")) === "192.168.77.0/24", String(await lastWrite("sweepSubnets")));

check("the sweep panel opens on the desktop path",
  (await page.locator("button", { hasText: /^Sweep$/ }).count()) >= 1);

// Both switches are on before anything is touched: a sweep that says only
// "it answered" is what this check is about.
const identifyOn = await page.locator(".cv-check", { hasText: "Identify" }).locator("input").isChecked();
const portsOn = await page.locator(".cv-check", { hasText: "Ports" }).locator("input").isChecked();
check("identification is on by default", identifyOn);
check("the port scan is on by default", portsOn);

await page.locator("button", { hasText: /^Sweep$/ }).first().click();
await settle(page);

const sent = await page.evaluate(() => window.__cvSweepCalls[0]);
check("the panel asks the backend to identify and to scan ports",
  sent?.options?.identify === true && sent?.options?.scanPorts === true,
  JSON.stringify(sent?.options));

// Fed in the reverse of address order, as dozens asked at once answer.
await page.evaluate((rows) => {
  window.__cvEmit("corelens://sweep", { kind: "started", total: 254 });
  for (const r of [...rows].reverse()) window.__cvEmit("corelens://sweep", { kind: "alive", ...r });
  window.__cvEmit("corelens://sweep", { kind: "finished", alive: rows.length, scanned: 254, cancelled: false });
}, hits);
await settle(page);
const shownOrder = () => page.locator(".cv-discover-table tbody tr td:nth-child(2)").allInnerTexts();
check("when the sweep ends its hosts are in address order",
  JSON.stringify(await shownOrder()) === JSON.stringify(hits.map((h) => h.ip)), JSON.stringify(await shownOrder()));

// Sortable headings, as on the Inventory screen, and the filter box.
{
  const heading = (key) => page.locator(`.cv-discover-table thead button[data-column="${key}"]`);
  await heading("rtt").click();
  await heading("rtt").click();
  await settle(page);
  const slowest = (await shownOrder())[0];
  check("a heading pressed twice sorts by it the other way", ["192.168.77.7", "192.168.77.23"].includes(slowest), JSON.stringify(await shownOrder()));
  check("and says so on the heading", (await page.locator('.cv-discover-table thead th[aria-sort="descending"]').count()) === 1);
  await heading("address").click();
  await settle(page);
  check("sorted by address again, the order is the sweep's", JSON.stringify(await shownOrder()) === JSON.stringify(hits.map((h) => h.ip)));
  const filter = page.locator(".cv-sweep-filter");
  await filter.fill("port:445");
  await settle(page);
  check("the filter narrows the table to the hosts with that port open",
    JSON.stringify(await shownOrder()) === JSON.stringify(["192.168.77.129", "192.168.77.221"]), JSON.stringify(await shownOrder()));
  check("and says how many it shows", /2 of 8 hosts shown/.test(await page.locator('[data-region="sweep-count"]').innerText()), await page.locator('[data-region="sweep-count"]').innerText());
  const addLabel = async () => (await page.locator("button", { hasText: /^Add \d+ to diagram$/ }).first().innerText()).trim();
  check("with a filter on, Add counts only the ticked rows it shows", (await addLabel()) === "Add 2 to diagram", await addLabel());
  await page.locator("button", { hasText: "Select none" }).first().click();
  await settle(page);
  check("and Select none unticks those rows and no others", (await addLabel()) === "Add 0 to diagram", await addLabel());
  await filter.fill("");
  await settle(page);
  check("cleared, every host is back", (await shownOrder()).length === hits.length);
  check("with the hosts the filter hid still ticked", (await addLabel()) === `Add ${hits.length - 2} to diagram`, await addLabel());
  await page.locator("button", { hasText: "Select all" }).first().click();
  await settle(page);
  check("Select all with no filter ticks every host", (await addLabel()) === `Add ${hits.length} to diagram`, await addLabel());
}

const headers = await page.locator(".cv-discover-table thead th").allTextContents();
check("the table has a column for every thing the sweep learns",
  ["Address", "Name", "MAC address", "Manufacturer", "Open ports", "Round trip"]
    .every((h) => headers.includes(h)),
  headers.join(" | "));

const rowFor = (ip) => page.locator(".cv-discover-table tbody tr", { hasText: ip }).first();

// The case seen in the field: a host with no PTR record. It had a dash in
// the NAME column and now carries the name the host answered with itself.
const ap = await rowFor("192.168.77.23").locator("td").allTextContents();
check("a host with no PTR record is named from mDNS",
  ap[2] === "LAB-OFFICE-AP-0001.local", ap.join(" | "));
check("and its manufacturer is named from the MAC",
  ap[3] === "00:0c:e6:00:00:a0" && ap[4] === "Fortinet", ap.join(" | "));

{
  // Docked down the right the table is wider than the dock: it scrolls in a
  // frame of its own, and no name is broken at its hyphens.
  await page.evaluate(() => window.__cvStore.getState().setDockPlacement("discover", "right"));
  await settle(page);
  const shape = await page.locator(".cv-discover-table").first().evaluate((t) => {
    const body = document.querySelector(".cv-panel-body");
    const cell = [...t.querySelectorAll("td")].find((c) => /LAB-OFFICE-AP-0001/.test(c.textContent));
    const range = document.createRange();
    range.selectNodeContents(cell);
    return { lines: new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size, body: body.scrollWidth, shown: body.clientWidth, table: t.scrollWidth };
  });
  check("in the right dock a host's name stays on one line, and the table scrolls in its own frame", shape.lines === 1 && shape.body <= shape.shown + 1 && shape.table > shape.shown, JSON.stringify(shape));
  await page.evaluate(() => window.__cvStore.getState().setDockPlacement("discover", "bottom"));
  await settle(page);
}
const nas = await rowFor("192.168.77.221").locator("td").allTextContents();
check("a Samba host is named from NetBIOS", nas[2] === "NAS000001", nas.join(" | "));

// LLMNR over the multicast group is the only thing that gets a Windows host's
// real name; NetBIOS would say LABDESKTOP01, which is not what it is called.
const win = await rowFor("192.168.77.129").locator("td").allTextContents();
// The name itself, exactly. A host that is also drawn under
// another label carries " · on diagram as …" after it, which is checked on
// its own further down.
check("a Windows host is named from LLMNR, capitals intact",
  win[2].split(" · on diagram as ")[0] === "LabDesktop01", win.join(" | "));
const winTitle = await rowFor("192.168.77.129").locator("td").nth(2).getAttribute("title");
check("and says LLMNR gave it", /LLMNR/.test(winTitle ?? ""), winTitle ?? "");

// Where the name came from is in the title, because a `.local` from mDNS and
// a PTR record from the network's own DNS are not the same claim.
const apTitle = await rowFor("192.168.77.23").locator("td").nth(2).getAttribute("title");
const nasTitle = await rowFor("192.168.77.221").locator("td").nth(2).getAttribute("title");
const gwTitle = await rowFor("192.168.77.1").locator("td").nth(2).getAttribute("title");
check("the name column says where the name came from",
  /mDNS/.test(apTitle ?? "") && /NetBIOS/.test(nasTitle ?? "") && /DNS \(PTR\)/.test(gwTitle ?? ""),
  [apTitle, nasTitle, gwTitle].join(" | "));

// Ports are chips, one per open port, so a host with five does not push the
// round trip off the edge of the panel.
const chips = await rowFor("192.168.77.129").locator(".cv-port-chip").allTextContents();
check("open ports are listed per host",
  chips.join(",") === "22,80,135,139,445", chips.join(","));

// A switch is recognisable from its ports alone, which is the point.
const cisco = await rowFor("192.168.77.7").locator(".cv-port-chip").allTextContents();
check("a managed switch shows its management ports",
  cisco.join(",") === "22,23,80,443", cisco.join(","));

// This machine answers its own sweep and has no ARP entry for itself. A dash
// is correct; the address repeated back, or a wrong MAC, is not.
const self = await rowFor("192.168.77.213").locator("td").allTextContents();
check("a host with no ARP entry shows a dash rather than a guess",
  self[3] === "—" && self[4] === "—", self.join(" | "));
const selfTitle = await rowFor("192.168.77.213").locator("td").nth(3).getAttribute("title");
check("and says why", /segment/.test(selfTitle ?? ""), selfTitle ?? "");

// A host with nothing listening shows a dash, not an empty cell.
const apPorts = await rowFor("192.168.77.23").locator("td").nth(5).innerText();
check("a host with no open ports shows a dash", apPorts.trim() === "—", apPorts);

// Turning identification off has to reach the backend, for the network where
// a port scan would be noticed.
await page.locator(".cv-check", { hasText: "Identify" }).locator("input").uncheck();
await settle(page);
const portsDisabled = await page.locator(".cv-check", { hasText: "Ports" }).locator("input").isDisabled();
check("turning identification off disables the port scan with it", portsDisabled);
// What the tick covers is said on it, reverse DNS included: unticked, the
// sweep only pings.
const identifyHint = (await page.locator(".cv-check", { hasText: "Identify" }).getAttribute("title")) ?? "";
check("the tick says which lookups it covers, and that without it the sweep only pings",
  /reverse DNS/.test(identifyHint) && /LLMNR, NetBIOS and mDNS/.test(identifyHint) && /MAC address/.test(identifyHint) && /only pings/.test(identifyHint), identifyHint);
const pingOnly = page.locator('[data-region="sweep-ping-only"]');
check("and the form says so in the open while it is unticked",
  (await pingOnly.count()) === 1 && /the sweep only pings\. No name or MAC address is looked up and no port is tried\./.test(await pingOnly.innerText()));
await page.locator(".cv-check", { hasText: "Identify" }).locator("input").check();
await settle(page);
check("which goes when it is ticked again", (await pingOnly.count()) === 0);
await page.locator(".cv-check", { hasText: "Identify" }).locator("input").uncheck();
await settle(page);
{
  const kept = await lastWrite("sweepOptions");
  const o = (() => { try { return JSON.parse(kept ?? "null"); } catch { return null; } })();
  check("the options are kept with the project", o?.identify === false, String(kept));
  check("as the five options and nothing else",
    !!o && Object.keys(o).sort().join(",") === "concurrency,identify,ports,scanPorts,timeoutMs", String(kept));
}

// What lands on the canvas carries the manufacturer, so a discovered device
// does not have to be told who made it.
await page.locator("button", { hasText: "Select none" }).first().click();
await rowFor("192.168.77.221").locator("input[type=checkbox]").check();
await page.locator("button", { hasText: /Add 1 to diagram/ }).first().click();
await settle(page);
const added = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  // Every page, because which one is active is not what is being tested here.
  const nodes = d.pages ? Object.values(d.pages).flatMap((pg) => pg.nodes ?? []) : d.nodes ?? [];
  const n = nodes.find((x) => x.data?.label === "NAS000001");
  return n ? { label: n.data.label, vendor: n.data.vendor, hostname: n.data.hostname } : null;
});
check("a discovered device arrives named, with its manufacturer",
  added?.label === "NAS000001" && added?.vendor === "QNAP Systems",
  JSON.stringify(added));

// ------------------------------------ what the crawl already knows

// Raw text, not rendered: the header row is uppercased by CSS.
const crawlHeaders = await page.locator(".cv-discover-table thead th").allTextContents();
const col = (name) => crawlHeaders.findIndex((h) => h.trim() === name);
const cell = async (ip, name) =>
  (await rowFor(ip).locator("td").nth(col(name)).innerText()).trim();
check("the table has columns for what the crawl learned", col("Model") > 0 && col("Switch port") > 0,
  JSON.stringify(crawlHeaders));
check("a host the sweep cannot name shows the crawl's name for it",
  (await cell("192.168.77.7", "Name")).includes("LAB-CORE-SW"), await cell("192.168.77.7", "Name").catch(() => ""));
const knownTitle = await rowFor("192.168.77.7").locator("td").nth(col("Name")).getAttribute("title");
check("and says the name came from the diagram, and how the crawl found it",
  /diagram/i.test(knownTitle ?? "") && /SSH login/.test(knownTitle ?? ""), knownTitle ?? "");
check("the crawl's model is shown", (await cell("192.168.77.7", "Model").catch(() => "")) === "WS-C2960CX-8PC-L");
check("a host matched by MAC under another label shows where it is plugged in",
  (await cell("192.168.77.129", "Switch port").catch(() => "")) === "LAB-CORE-SW Gi1/0/11");
check("and its own sweep name is kept, with the diagram's label beside it",
  (await cell("192.168.77.129", "Name").catch(() => "")).includes("LabDesktop01") &&
    (await cell("192.168.77.129", "Name").catch(() => "")).includes("DESK-PC-1"),
  await cell("192.168.77.129", "Name").catch(() => ""));
check("a host the crawl never saw shows dashes, not guesses",
  (await cell("192.168.77.221", "Model").catch(() => "")) === "—" &&
    (await cell("192.168.77.221", "Switch port").catch(() => "")) === "—");

// Adding a host the crawl drew must not erase what the crawl recorded.
const countNodes = () => page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  return (d.pages ? Object.values(d.pages).flatMap((pg) => pg.nodes ?? []) : d.nodes ?? []).length;
});
const beforeAdd = await countNodes();
await page.locator("button", { hasText: "Select none" }).first().click();
await rowFor("192.168.77.7").locator("input[type=checkbox]").check();
await rowFor("192.168.77.129").locator("input[type=checkbox]").check();
const stepsTaken = () => page.evaluate(() => window.__cvStore.getState().past.length);
const stepsBefore = await stepsTaken();
await page.locator("button", { hasText: /Add 2 to diagram/ }).first().click();
await settle(page);
const afterAdd = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  const nodes = d.pages ? Object.values(d.pages).flatMap((pg) => pg.nodes ?? []) : d.nodes ?? [];
  const pick = (id) => {
    const n = nodes.find((x) => x.id === id);
    return n && { label: n.data.label, hostname: n.data.hostname, via: n.data.discoveredVia,
      model: n.data.model, ports: n.data.openPorts, switchPort: n.data.switchPort, vendor: n.data.vendor };
  };
  return { sw: pick("crawled-switch"), desk: pick("crawled-desk") };
});
{
  // What was filled in on them is a step to undo like any other.
  const ports = () => page.evaluate(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.nodes).find((n) => n.id === "crawled-switch")?.data.openPorts ?? "");
  const now = await ports();
  const took = (await stepsTaken()) - stepsBefore;
  await page.evaluate(() => window.__cvStore.getState().undo());
  const undone = await ports();
  await page.evaluate(() => window.__cvStore.getState().redo());
  await settle(page);
  check("what a sweep fills in on devices already drawn is a step of its own, taken back by one Undo", took === 1 && /22\/SSH/.test(now) && !/22\/SSH/.test(undone) && (await ports()) === now, JSON.stringify([took, now, undone]));
}
check("adding hosts the crawl drew draws nothing new", (await countNodes()) === beforeAdd, `${beforeAdd} -> ${await countNodes()}`);
check("the crawl's record of how a switch was found survives the sweep",
  afterAdd.sw?.via === "SSH login", JSON.stringify(afterAdd.sw));
check("and so do its label, model and hostname",
  afterAdd.sw?.label === "LAB-CORE-SW" && afterAdd.sw?.model === "WS-C2960CX-8PC-L" && afterAdd.sw?.hostname === "LAB-CORE-SW",
  JSON.stringify(afterAdd.sw));
check("while what the sweep newly proved is still added",
  /22\/SSH/.test(afterAdd.sw?.ports ?? "") && afterAdd.desk?.vendor === "GIGA-BYTE TECHNOLOGY CO.,LTD." &&
    afterAdd.desk?.via === "Seen on a switch port" && afterAdd.desk?.switchPort === "LAB-CORE-SW Gi1/0/11",
  JSON.stringify(afterAdd));

// ------------------------------------------ what a certificate said

const certTitle = await rowFor("192.168.77.250").locator("td").nth(col("Name")).getAttribute("title");
check("a host named by its certificate says so",
  (await cell("192.168.77.250", "Name").catch(() => "")) === "LAB-EDGE-SW.example.test" && /certificate/i.test(certTitle ?? ""),
  certTitle ?? "");
check("a certificate that names a product fills the Model column",
  (await cell("192.168.77.251", "Model").catch(() => "")) === "Fortinet FortiSwitch");
const productTitle = await rowFor("192.168.77.251").locator("td").nth(col("Model")).getAttribute("title");
check("and its tooltip gives the serial, from the certificate",
  /certificate/i.test(productTitle ?? "") && /S000TESTSERIAL00/.test(productTitle ?? ""), productTitle ?? "");

await page.locator("button", { hasText: "Select none" }).first().click();
await rowFor("192.168.77.250").locator("input[type=checkbox]").check();
await rowFor("192.168.77.251").locator("input[type=checkbox]").check();
await page.locator("button", { hasText: /Add 2 to diagram/ }).first().click();
await settle(page);
const certNodes = await page.evaluate(() => {
  const d = window.__cvStore.getState().doc;
  const nodes = d.pages ? Object.values(d.pages).flatMap((pg) => pg.nodes ?? []) : d.nodes ?? [];
  const at = (ip) => nodes.find((n) => (n.data?.addresses ?? []).some((a) => a.address === ip));
  const pick = (n) => n && { label: n.data.label, serial: n.data.serial };
  return { cisco: pick(at("192.168.77.250")), forti: pick(at("192.168.77.251")) };
});
check("a device added from the sweep carries the serial its certificate gave",
  certNodes.cisco?.serial === "FOC0000TEST" && certNodes.forti?.serial === "S000TESTSERIAL00" &&
    certNodes.cisco?.label === "LAB-EDGE-SW.example.test",
  JSON.stringify(certNodes));

// A web banner is shown on the web port's chip, and nowhere it could
// pass for a name.
const chipTitle = async (ip, n) =>
  (await rowFor(ip).locator(".cv-port-chip", { hasText: new RegExp(`^${n}$`) }).first().getAttribute("title")) ?? "";
check("a web port's chip says which software answered",
  /Server: cisco-IOS/.test(await chipTitle("192.168.77.7", 80)), await chipTitle("192.168.77.7", 80));
check("and other ports' chips do not",
  !/Server:/.test(await chipTitle("192.168.77.7", 22)), await chipTitle("192.168.77.7", 22));
check("and the banner is not passed off as the host's name",
  !(await cell("192.168.77.7", "Name").catch(() => "")).includes("cisco-IOS"));

// --------------------------- MACs from the gateway's ARP table

const arp = page.locator(".cv-gateway-arp");
const arpCred = arp.locator(".cv-field", { has: page.locator('span:text-is("SNMP credential")') }).locator("select");
const arpGateway = arp.locator(".cv-field", { has: page.locator('span:text-is("Gateway")') }).locator("input");
const arpButton = arp.locator("button", { hasText: /ARP table|Reading/ });
check("the optional gateway read is offered with only SNMP credentials",
  (await arpCred.locator("option").allTextContents()).join("|") === "Choose one|Lab SNMP",
  (await arpCred.locator("option").allTextContents()).join("|"));
check("the gateway starts as the subnet's first address", (await arpGateway.inputValue()) === "192.168.77.1",
  await arpGateway.inputValue());
check("nothing is read until a credential is chosen", await arpButton.isDisabled());
const macBefore129 = await cell("192.168.77.129", "MAC address");
await arpCred.selectOption("snmp-lab");
await arpButton.click();
await settle(page);
const gwCalls = await page.evaluate(() => window.__cvGatewayCalls ?? []);
check("the gateway and the chosen credential are what is sent",
  gwCalls.length === 1 && gwCalls[0].gateway === "192.168.77.1" && gwCalls[0].credentialId === "snmp-lab",
  JSON.stringify(gwCalls));
check("a routed host the sweep had no MAC for gains one, with its manufacturer",
  (await cell("192.168.77.250", "MAC address")) === "00:0c:29:aa:bb:cc" &&
    (await cell("192.168.77.250", "Manufacturer")) === "VMware, Inc.",
  `${await cell("192.168.77.250", "MAC address")} / ${await cell("192.168.77.250", "Manufacturer")}`);
const arpMacTitle = await rowFor("192.168.77.250").locator("td").nth(col("MAC address")).getAttribute("title");
check("and says it came from the gateway", /192\.168\.77\.1.s ARP table/.test(arpMacTitle ?? ""), arpMacTitle ?? "");
check("a MAC the sweep already had is never replaced",
  (await cell("192.168.77.129", "MAC address")) === macBefore129, await cell("192.168.77.129", "MAC address"));
check("the result is summarised",
  (await arp.innerText()).includes("filled 1 MAC address"), await arp.innerText());

// ------------------------------------- what hosts say over SNMP
// The other optional step: off until a saved SNMP credential is chosen,
// and then only to the ticked rows.
{
  const snmpButton = arp.locator(".cv-sweep-snmp-identify");
  const snmpCalls = () => page.evaluate(() => window.__cvSnmpCalls ?? []);
  check("the SNMP step is offered beside the gateway read", (await snmpButton.count()) === 1);
  await arpCred.selectOption("");
  await page.locator("button", { hasText: "Select all" }).first().click();
  await settle(page);
  check("with no credential chosen nothing can be asked", await snmpButton.isDisabled());
  await arpCred.selectOption("snmp-lab");
  await page.locator("button", { hasText: "Select none" }).first().click();
  await settle(page);
  check("with nothing ticked nothing can be asked", await snmpButton.isDisabled());
  check("and nothing has been sent", (await snmpCalls()).length === 0, JSON.stringify(await snmpCalls()));
  await page.locator("button", { hasText: "Select all" }).first().click();
  await rowFor("192.168.77.213").locator("input[type=checkbox]").uncheck();
  await settle(page);
  const ticked = hits.map((h) => h.ip).filter((ip) => ip !== "192.168.77.213");
  check("the button counts the ticked hosts", (await snmpButton.innerText()) === `Identify the ${ticked.length} ticked over SNMP`,
    await snmpButton.innerText());
  await snmpButton.click();
  await settle(page);
  const calls = await snmpCalls();
  check("the ticked hosts and the chosen credential are what is sent",
    calls.length === 1 && JSON.stringify(calls[0].hosts) === JSON.stringify(ticked) && calls[0].credentialId === "snmp-lab",
    JSON.stringify(calls));
  const nameTitle = await rowFor("192.168.77.251").locator("td").nth(col("Name")).getAttribute("title");
  check("a host nothing else could name is named by what it said over SNMP, and says so",
    (await cell("192.168.77.251", "Name")).split(" · on diagram as ")[0] === "LAB-FSW-01" && /SNMP/.test(nameTitle ?? ""),
    `${await cell("192.168.77.251", "Name")} / ${nameTitle}`);
  check("a name the network gave is kept over the one SNMP gives",
    (await cell("192.168.77.23", "Name")) === "LAB-OFFICE-AP-0001.local", await cell("192.168.77.23", "Name"));
  const modelTitle = await rowFor("192.168.77.251").locator("td").nth(col("Model")).getAttribute("title");
  check("the model the host reports over SNMP fills the Model column, with its serial in the tooltip",
    (await cell("192.168.77.251", "Model")) === "FS-108E" && /SNMP/.test(modelTitle ?? "") && /S000TESTSERIAL00/.test(modelTitle ?? ""),
    `${await cell("192.168.77.251", "Model")} / ${modelTitle}`);
  check("a model a crawl recorded is still the one shown", (await cell("192.168.77.7", "Model")) === "WS-C2960CX-8PC-L");
  const makerTitle = await rowFor("192.168.77.251").locator("td").nth(col("Manufacturer")).getAttribute("title");
  check("a host with no MAC gets its maker from SNMP, and says where from",
    (await cell("192.168.77.251", "Manufacturer")) === "Fortinet" && /sysObjectID/.test(makerTitle ?? ""),
    `${await cell("192.168.77.251", "Manufacturer")} / ${makerTitle}`);
  check("the result is summarised",
    /Asked 7 hosts over SNMP: 2 said what they are, 1 refused the credential, 4 gave no answer/.test(await arp.innerText()),
    await arp.innerText());
  // A long one shows how far it has got, and can be stopped from here.
  await page.evaluate(() => { window.__cvSnmpHold = true; });
  await snmpButton.click();
  await settle(page);
  const stopButton = arp.locator(".cv-sweep-snmp-stop");
  check("while it runs, the button counts the hosts done and cannot be pressed again",
    (await snmpButton.innerText()) === `Asking… 2 of ${ticked.length}` && await snmpButton.isDisabled(), await snmpButton.innerText());
  check("and Stop is beside it", (await stopButton.count()) === 1 && !(await stopButton.isDisabled()));
  await stopButton.click();
  await settle(page);
  check("Stop asks the backend to stop that job",
    JSON.stringify(await page.evaluate(() => window.__cvJobCancels ?? [])) === "[77]");
  check("a stopped identification says it was stopped, and what it had heard",
    new RegExp(`Stopped\\. Of ${ticked.length} hosts ticked, 0 said what they are, 0 refused the credential and 2 gave no answer before Stop`)
      .test(await arp.innerText()),
    await arp.innerText());
  check("what the first identification learned is kept", (await cell("192.168.77.251", "Model")) === "FS-108E");
  check("once stopped, Stop goes and the button is back",
    (await stopButton.count()) === 0 && !(await snmpButton.isDisabled()), await snmpButton.innerText());
  // A host with no SSH or Telnet open that answered SNMP can now be crawled.
  const hand = page.locator(".cv-sweep-to-discover");
  const reachable = ticked.filter((ip) => hits.find((h) => h.ip === ip).ports.some((p) => p.port === 22 || p.port === 23) || ip === "192.168.77.23" || ip === "192.168.77.251");
  check("the hand-over to Discover devices counts the hosts that answered SNMP too",
    (await hand.innerText()) === `Discover the ${reachable.length} reachable by SSH, Telnet or SNMP`, await hand.innerText());
  // Adding a host SNMP identified carries what it said; adding one already
  // drawn fills only its gaps.
  await page.locator("button", { hasText: "Select none" }).first().click();
  await rowFor("192.168.77.23").locator("input[type=checkbox]").check();
  await rowFor("192.168.77.251").locator("input[type=checkbox]").check();
  await page.locator("button", { hasText: /Add 2 to diagram/ }).first().click();
  await settle(page);
  const snmpNodes = await page.evaluate(() => {
    const d = window.__cvStore.getState().doc;
    const nodes = d.pages ? Object.values(d.pages).flatMap((pg) => pg.nodes ?? []) : d.nodes ?? [];
    const at = (ip) => nodes.filter((n) => (n.data?.addresses ?? []).some((a) => a.address === ip));
    const pick = (n) => n && { label: n.data.label, hostname: n.data.hostname, model: n.data.model, serial: n.data.serial, vendor: n.data.vendor, type: n.data.deviceType };
    return { ap: at("192.168.77.23").map(pick), fsw: at("192.168.77.251").map(pick) };
  });
  check("a new device carries the model and serial SNMP gave, drawn as what it is",
    snmpNodes.ap.length === 1 && snmpNodes.ap[0].model === "FAP-231F" && snmpNodes.ap[0].serial === "FP231FTF00000000" &&
      snmpNodes.ap[0].label === "LAB-OFFICE-AP-0001.local" && snmpNodes.ap[0].type === "access-point",
    JSON.stringify(snmpNodes.ap));
  check("a device already drawn gains the name and model and keeps its serial",
    snmpNodes.fsw.length === 1 && snmpNodes.fsw[0].hostname === "LAB-FSW-01" && snmpNodes.fsw[0].model === "FS-108E" &&
      snmpNodes.fsw[0].serial === "S000TESTSERIAL00",
    JSON.stringify(snmpNodes.fsw));
}

if (process.env.CV_SHOT) {
  await page.locator(".cv-discover-table").first().screenshot({ path: process.env.CV_SHOT });
}

// ------------------------------------------------ a sweep goes on with the panel off the screen
// Another tab while a sweep runs used to bring the panel back empty and
// idle: its rows were heard only while it was on the screen.
{
  const tab = (name) => page.locator(".cv-panel .cv-tabs button", { hasText: name }).first();
  await tab("Ping sweep").click();
  await settle(page);
  await page.locator("button", { hasText: /^Sweep$/ }).first().click();
  await settle(page);
  await page.evaluate((rows) => {
    window.__cvEmit("corelens://sweep", { kind: "started", total: 254 });
    window.__cvEmit("corelens://sweep", { kind: "alive", ...rows[0] });
  }, hits);
  await settle(page);
  const table = () => page.locator(".cv-discover-table tbody tr");
  check("(a sweep is running, one address in so far)", (await table().count()) === 1 && (await page.locator("button", { hasText: /^Stop$/ }).count()) >= 1);
  await tab("Monitored objects").click();
  await settle(page);
  // More answer while the panel is away, and the sweep ends.
  await page.evaluate((rows) => {
    for (const r of rows.slice(1)) window.__cvEmit("corelens://sweep", { kind: "alive", ...r });
    window.__cvEmit("corelens://sweep", { kind: "finished", alive: rows.length, scanned: 254, cancelled: false });
  }, hits);
  await settle(page);
  await tab("Ping sweep").click();
  await settle(page);
  check("what answered while the tab was away is in the table", (await table().count()) === hits.length, `${await table().count()} of ${hits.length}`);
  check("and the sweep that ended meanwhile is not still running", (await page.locator(".cv-panel button", { hasText: /^Stop$/ }).count()) === 0 && new RegExp(`${hits.length} of 254 addresses answered`).test(await page.locator(".cv-panel").textContent()));
}

// ------------------------------------------------ rows as hosts answer
// Rows and the count arrive while the sweep is still running, not all at
// the end.
{
  const tab = (name) => page.locator(".cv-panel .cv-tabs button", { hasText: name }).first();
  await tab("Ping sweep").click();
  await settle(page);
  await page.locator("button", { hasText: /^Sweep$/ }).first().click();
  await settle(page);
  await page.evaluate((rows) => {
    window.__cvEmit("corelens://sweep", { kind: "started", total: 254 });
    for (const r of rows.slice(0, 3)) window.__cvEmit("corelens://sweep", { kind: "alive", ...r });
    window.__cvEmit("corelens://sweep", { kind: "progress", done: 40, total: 254 });
  }, hits);
  await settle(page);
  const status = await page.locator(".cv-discover-status").innerText();
  check("rows are in the table while the sweep is still running",
    (await page.locator(".cv-discover-table tbody tr").count()) === 3 && (await page.locator("button", { hasText: /^Stop$/ }).count()) >= 1,
    String(await page.locator(".cv-discover-table tbody tr").count()));
  check("and the count moves with them", /Scanning 40 of 254/.test(status) && /3 found/.test(status), status);
  await page.evaluate((rows) => {
    for (const r of rows.slice(3)) window.__cvEmit("corelens://sweep", { kind: "alive", ...r });
    window.__cvEmit("corelens://sweep", { kind: "finished", alive: rows.length, scanned: 254, cancelled: false });
  }, hits);
  await settle(page);
  check("and the rest are there when it ends", (await page.locator(".cv-discover-table tbody tr").count()) === hits.length);
}

// ------------------------------------------------ to Discover devices
// The ticked hosts with SSH or Telnet open become Discover devices' seeds,
// and nothing is started.
{
  const loginable = hits.filter((h) => h.ports.some((p) => p.port === 22 || p.port === 23)).map((h) => h.ip);
  const hand = page.locator(".cv-sweep-to-discover");
  check("the hand-over counts the ticked hosts with SSH or Telnet",
    (await hand.innerText()) === `Log in to the ${loginable.length} with SSH or Telnet`, await hand.innerText());
  await page.locator("button", { hasText: "Select none" }).first().click();
  check("with nothing ticked there is nothing to hand over", await hand.isDisabled());
  await page.locator("button", { hasText: "Select all" }).first().click();
  await rowFor("192.168.77.213").locator("input[type=checkbox]").uncheck();
  const expected = loginable.filter((ip) => ip !== "192.168.77.213");
  await page.evaluate(() => { window.__cvCalls = []; });
  await hand.click();
  await settle(page);
  const seedBox = page.locator(".cv-field", { hasText: "Seed devices" }).locator("input");
  check("Discover devices opens", (await seedBox.count()) === 1);
  const seeded = await seedBox.inputValue().catch(() => "");
  check("with exactly the ticked hosts that can be logged in to as its seeds", seeded === expected.join(", "), seeded);
  const sentAfter = await page.evaluate(() => window.__cvCalls ?? []);
  check("and nothing is dialled until Discover is pressed",
    !sentAfter.some((c) => /^(start_crawl|start_collection|start_backup|ssh_|read_gateway_arp)/.test(c)), sentAfter.join(","));
  // The hand-over names the button that is there: it said to press Collect.
  const handedSaid = (await page.evaluate(() => window.__cvStore.getState().statusMessage)) ?? "";
  check("the hand-over says to choose the login and press Discover", /handed to Discover devices\. Choose the login and press Discover\./.test(handedSaid), handedSaid);
  check("and the button it names is the one on the form", (await page.locator(".cv-discover-run button", { hasText: /^Discover$/ }).count()) === 1);
}

// ------------------------------------------------ this machine's subnets
{
  const tab = (name) => page.locator(".cv-panel .cv-tabs button", { hasText: name }).first();
  await tab("Ping sweep").click();
  await settle(page);
  const own = page.locator(".cv-sweep-own-subnets");
  check("this machine's subnets are offered", (await own.count()) === 1);
  const title = (await own.getAttribute("title")) ?? "";
  check("and the offer says which, and which the default route uses",
    /192\.0\.2\.0\/24 on eth0, the default route/.test(title) && /198\.51\.100\.0\/24 on wlan0/.test(title), title);
  check("but not a subnet that would take the list past what one sweep takes", !/172\.17\./.test(title), title);
  const sweepsBefore = await page.evaluate(() => window.__cvSweepCalls.length);
  await own.click();
  await settle(page);
  const rows = await page.locator(".cv-subnet-row input").evaluateAll((els) => els.map((e) => e.value));
  check("pressing it fills the list with them, the default route's first",
    JSON.stringify(rows.filter(Boolean)) === JSON.stringify(["192.0.2.0/24", "198.51.100.0/24"]), JSON.stringify(rows));
  check("and sweeps nothing", (await page.evaluate(() => window.__cvSweepCalls.length)) === sweepsBefore);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
