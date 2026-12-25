// "Where is this?": one search over everything a crawl found.
//
// The point of the feature is the things that are *not* on the diagram — a
// printer nobody drew is still a MAC on a port. So the fixture deliberately
// draws one device and has the crawl know about several more, and the checks
// are that the undrawn ones are findable.
//
// A wireless client is the other half: a FortiGate reports its clients with
// the SSID where a switch reports a port, so asking where a handset is must
// answer with its SSID and the controller that saw it.
//
// Where the project has a collection run, the question goes to the newest
// one instead (query_run locate): the run and its age are shown, each answer
// with the command and time behind it and the likeliest port marked, and a
// device whose table held nothing says why. A crawl can still be chosen.
//
// Beside it, over the project's kept collection runs: a MAC's history run
// by run under its answer, every MAC with what is new, moved or gone and a
// page at a time, the access ports unused in run after run, and the
// project's list of known devices, saved as the project's setting and
// used to say what is not on it.
//
// Each answer can be shown on the diagram (the device that holds it, and
// the link on its port, selected and zoomed to, on whatever page it is
// drawn) and a session opened to that device; where it is not drawn, Show
// says so and SSH hands its address to the terminal's Connect form. The
// answers save as CSV, a cell a device chose never starting a formula.
//
//     npm run dev            # in another terminal
//     node e2e/whereis.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "whereis", name: "Where is", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Core",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      // The access switch's Gi0/7 is drawn, to a desk switch the crawl never met.
      edges: [{ id: "ab", source: "a", target: "b", sourceHandle: "r", targetHandle: "l", type: "live",
        data: { sourcePortLabel: "GigabitEthernet0/7", targetPortLabel: "Gi0/1", label: "", pathType: "straight", direction: "none", width: 2,
          color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } }],
      nodes: [
        { id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
          data: { label: "LAB-ACCESS-SW1", hostname: "LAB-ACCESS-SW1", deviceType: "access-switch", tags: [], sshCredentialId: "cred-1",
            addresses: [{ id: "x", label: "Mgmt", address: "192.0.2.11", isPrimary: true }] } },
        { id: "b", type: "device", position: { x: 600, y: 300 }, width: 76, height: 76,
          data: { label: "LAB-DESK-SW2", deviceType: "access-switch", tags: [] } },
      ] },
    // The firewall is drawn on a page of its own.
    { id: "p2", name: "Edge",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" }, edges: [],
      nodes: [{ id: "fw", type: "device", position: { x: 200, y: 100 }, width: 76, height: 76,
        data: { label: "LAB-FW1", hostname: "LAB-FW1", deviceType: "firewall", tags: [] } }] }],
  },
};

const attached = (a) => ({
  mac: "00:00:5e:00:53:99", port: "Gi0/9", address: null, vendor: null,
  hostname: null, class: null, vlan: null, portPopulation: 1, ...a,
});

const crawl = {
  devices: [
    {
      hostname: "LAB-ACCESS-SW1", address: "192.0.2.11",
      addresses: [{ ip: "192.0.2.11", interface: "Vlan1", isManagement: false }],
      probeTarget: "192.0.2.11", class: "switch", platform: "WS-C2960CX-8PC-L",
      serial: "FOC0000TEST", version: null, neighbors: [], hops: 0, reachedBy: "ssh",
      attached: [
        attached({ mac: "00:0c:e6:00:00:a0", port: "Gi0/7", vlan: "14",
          hostname: "PRINTER-2F", vendor: "Hewlett Packard", address: "192.0.2.60" }),
        attached({ mac: "74:56:3c:00:00:01", port: "Gi0/1", vlan: "1", portPopulation: 9 }),
      ],
    },
    {
      hostname: "LAB-FW1", address: "192.0.2.1",
      addresses: [{ ip: "192.0.2.1", interface: "wan1", isManagement: false }],
      probeTarget: "192.0.2.1", class: "firewall", platform: "FortiGate-60F",
      serial: "FGT0000TEST", version: null, neighbors: [], hops: 1, reachedBy: "ssh",
      attached: [
        attached({ mac: "aa:bb:cc:00:00:01", port: "CORP-WIFI", hostname: "handset-7",
          vendor: "Apple", address: "192.0.2.90" }),
      ],
    },
    // A switch the crawl reached and nobody drew.
    {
      hostname: "LAB-CORE", address: "192.0.2.2",
      addresses: [{ ip: "192.0.2.2", interface: "Vlan1", isManagement: true }],
      probeTarget: "192.0.2.2", class: "switch", platform: "C9300-24T",
      serial: "FOC0000CORE", version: null, neighbors: [], hops: 1, reachedBy: "ssh",
      attached: [
        attached({ mac: "00:00:5e:00:53:77", port: "Gi1/0/3", vlan: "20", hostname: "CAMERA-1", address: "192.0.2.77" }),
        // A name a device reported that a spreadsheet would run as a formula.
        attached({ mac: "00:00:5e:00:53:78", port: "Gi1/0/4", vlan: "20", hostname: "=cmd|' /C calc'!A0", vendor: "+Example" }),
      ],
    },
  ],
  failures: [],
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p, c }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: true });
      if (cmd === "list_credentials") return Promise.resolve([{ id: "cred-1", label: "Lab", kind: "ssh", username: "ops", detail: "", hasSecondSecret: false }]);
      if (cmd === "ssh_open") return Promise.resolve("ssh-1");
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve();
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "list_crawl_runs") return Promise.resolve([{ id: "run-1", takenAt: 1756000000000, seed: "192.0.2.11", devices: 2 }]);
      if (cmd === "crawl_run_result") return Promise.resolve(c);
      return Promise.resolve([]);
    },
  };
}, { p: project, c: crawl });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page);
}

const tab = page.getByRole("tab", { name: "Where is", exact: true });
check("the panel offers a Where is tab", (await tab.count()) === 1);
await tab.click();
await settle(page);

const box = page.locator(".cv-whereis input.cv-mono").first();
check("it offers something to type into", (await box.count()) === 1);

const rows = () => page.locator(".cv-whereis table tbody tr");
const rowText = async () => (await rows().allTextContents()).join(" | ");

check("nothing is listed before a question is asked", (await rows().count()) === 0);

// A MAC, written the way a Cisco writes it rather than the way the fixture does.
await box.fill("000c.e600.00a0");
await settle(page);
check("a MAC finds the thing however it is punctuated", (await rows().count()) === 1, await rowText());
check("and says which switch and port it is on", /LAB-ACCESS-SW1/.test(await rowText()) && /Gi0\/7/.test(await rowText()), await rowText());
// Read the VLAN cell itself: joined row text runs "Gi0/7" and "14" together.
const cell = (n) => rows().first().locator("td").nth(n).innerText();
check("and the VLAN it was learned on", (await cell(5)).trim() === "14", await cell(5));

// The printer is not on the diagram at all; that is the point of the feature.
check("a thing that was never drawn is still found", /PRINTER-2F/.test(await rowText()), await rowText());

await box.fill("handset-7");
await settle(page);
check("a wireless client answers with its SSID", /CORP-WIFI/.test(await rowText()), await rowText());
check("and the controller that saw it", /LAB-FW1/.test(await rowText()), await rowText());

await box.fill("hewlett");
await settle(page);
check("a maker's name finds what it made", /PRINTER-2F/.test(await rowText()), await rowText());

await box.fill("74:56:3c:00:00:01");
await settle(page);
check("a port leading to another switch is marked shared", /shared/i.test(await rowText()), await rowText());

await box.fill("LAB-FW1");
await settle(page);
check("a crawled device is findable in its own right", /crawled/i.test(await rowText()), await rowText());

await box.fill("nothing-like-this-at-all");
await settle(page);
check("a miss says so rather than listing everything", (await rows().count()) === 0);
check("and says which query missed", /nothing-like-this-at-all/.test(await page.locator(".cv-whereis").innerText()));

// ---- Show on diagram, SSH, CSV. ----

const calls1 = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const store = (fn) => page.evaluate(fn);
const showBtn = () => rows().first().locator('[data-action="whereis-show"]');
const sshBtn = () => rows().first().locator('[data-action="whereis-ssh"]');

await box.fill("000c.e600.00a0");
await settle(page);
check("a result whose switch is drawn can be shown", !(await showBtn().isDisabled()));
await showBtn().click();
await settle(page);
const shown = await store(() => { const s = window.__cvStore.getState(); return { node: s.selectedNodeId, edge: s.selectedEdgeId, page: s.doc.activePageId, reveal: s.revealRequest }; });
check("Show selects the switch and the link drawn on its port, however the port is written",
  shown.node === "a" && shown.edge === "ab" && shown.page === "p1" && shown.reveal?.nodeId === "a", JSON.stringify(shown));
const zoom = async () => page.locator(".react-flow__viewport").evaluate((el) => new DOMMatrixReadOnly(getComputedStyle(el).transform).a);
await page.waitForFunction(() => new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a >= 1.49, null, { timeout: 5000 }).catch(() => undefined);
check("and zooms to it", (await zoom()) >= 1.49, String(await zoom()));
check("and the canvas marks them", (await page.locator('.react-flow__node[data-id="a"].selected').count()) === 1 && (await page.locator('.react-flow__edge[data-id="ab"].selected').count()) === 1);

await sshBtn().click();
await settle(page);
const sshOpened = (await calls1("ssh_open")).at(-1);
check("SSH opens a session to the switch that holds it, with its own login",
  sshOpened?.address === "192.0.2.11" && sshOpened?.credentialId === "cred-1" && sshOpened?.deviceId === "a", JSON.stringify(sshOpened));
await page.getByRole("tab", { name: "Where is", exact: true }).click();
await settle(page);

await box.fill("handset-7");
await settle(page);
await showBtn().click();
await settle(page);
const onEdge = await store(() => { const s = window.__cvStore.getState(); return { node: s.selectedNodeId, edge: s.selectedEdgeId, page: s.doc.activePageId }; });
check("a device drawn on another page is shown there", onEdge.page === "p2" && onEdge.node === "fw" && onEdge.edge === null, JSON.stringify(onEdge));
check("and where its port is not drawn, it says the device alone is shown",
  /no link on CORP-WIFI is drawn/.test(await page.locator(".cv-panel-message").textContent().catch(() => "")));
const before = await store(() => JSON.stringify(window.__cvStore.getState().doc.pages));

await box.fill("CAMERA-1");
await settle(page);
check("a result whose switch nobody drew cannot be shown, and says why",
  (await showBtn().isDisabled()) && /LAB-CORE is not on the diagram/.test(await showBtn().getAttribute("title")), await showBtn().getAttribute("title"));
check("its SSH says it will hand the address to the Connect form", /Connect form with 192\.0\.2\.2/.test(await sshBtn().getAttribute("title")), await sshBtn().getAttribute("title"));
const opensBefore = (await calls1("ssh_open")).length;
await sshBtn().click();
await settle(page);
const connect = page.locator('[data-region="ssh-connect"]');
check("SSH to an undrawn switch opens the terminal's Connect form with its address",
  (await connect.count()) === 1 && (await connect.locator('[data-field="connect-address"]').inputValue()) === "192.0.2.2",
  await connect.locator('[data-field="connect-address"]').inputValue().catch(() => "(no form)"));
check("and sends nothing until a login is chosen there", (await calls1("ssh_open")).length === opensBefore);
check("Show and SSH change nothing drawn", (await store(() => JSON.stringify(window.__cvStore.getState().doc.pages))) === before);
await page.getByRole("tab", { name: "Where is", exact: true }).click();
await settle(page);

const decode = (b64) => Buffer.from(b64, "base64").toString("utf8");
await box.fill("Gi1/0/");
await settle(page);
await page.locator('.cv-whereis [data-action="whereis-csv"]').click();
await settle(page);
const target1 = (await calls1("pick_export_target")).at(-1);
const written1 = (await calls1("save_export")).at(-1);
const csv1 = written1 ? decode(written1.contentsB64) : "";
check("the hits save as CSV through the save dialog, named for the project and the question",
  target1?.filename === "where-is-whereis-gi1-0.csv" && written1?.token === "t1", JSON.stringify(target1));
check("with a header and every hit shown", csv1.startsWith("What,Address,MAC,Seen by,Port,Shared port,VLAN,Maker,Crawled device,Matched on\r\n") && csv1.split("\r\n").length === 1 + (await rows().count()), csv1);
check("a name that would be a formula is written as text", csv1.includes("\"'=cmd|' /C calc'!A0\"") || csv1.includes("'=cmd|' /C calc'!A0"), csv1);
check("and so is a maker that starts with a plus", csv1.includes(",'+Example,"), csv1);
check("it says where it was saved", /Saved to \/nowhere\/where-is-whereis-gi1-0\.csv/.test(await page.locator(".cv-whereis").innerText()));
// Beside the path, the way to its folder.
{
  const show = page.locator('.cv-whereis [data-action="show-in-folder"]');
  check("with Show in folder beside the path", (await show.count()) === 1, String(await show.count()));
  await show.first().click();
  await settle(page);
  const opened = (await calls1("open_attachment")).at(-1);
  check("which opens the folder the file is in, not the file", opened?.path === "/nowhere/where-is-whereis-gi1-0.csv" && opened.reveal === true, JSON.stringify(opened));
}

// ---- A project with a collection run: the question goes to the run. ----

const HOUR = 3_600_000;
const STARTED = Date.now() - 3 * HOUR;
const RUN = "col-1764800000000";
/** How the backend writes a time in a sentence. */
const utc = (ms) => `${new Date(ms).toISOString().slice(0, 19).replace("T", " ")} UTC`;
const cite = (device, table, command, seq) => ({
  run: RUN, runSource: "live", device, table, command, seq, at: STARTED + 4000, atKind: "reply",
  handle: `ev:${RUN}/${device}/${seq}/${table}/0123456789ab`,
});
const located = {
  query: "locate", run: RUN, runSource: "live", runStarted: "", runStartedMs: STARTED,
  times: "Corelens's clock when each reply arrived",
  facts: [
    { device: "ACC-1", likeliest: true,
      says: `0210.0101.0001 was seen on ACC-1 Gi1/0/1 in VLAN 10 in the run of ${utc(STARTED)}, read at ${utc(STARTED + 4000)}; no LLDP or CDP neighbour on that port and it is not a trunk`,
      fields: { mac: "0210.0101.0001", port: "Gi1/0/1", vlan: "10" },
      cites: [cite("dev-acc-1", "mac_table", "show mac address-table", 21)] },
    { device: "DIST-1",
      says: `0210.0101.0001 was seen on DIST-1 Po11 in VLAN 10 in the run of ${utc(STARTED)}, read at ${utc(STARTED + 4000)}; that port leads on: a bundle to ACC-1`,
      fields: { mac: "0210.0101.0001", port: "Po11", vlan: "10", leads: "a bundle to ACC-1" },
      cites: [cite("dev-dist-1", "mac_table", "show mac address-table", 21)] },
  ],
  coverage: [{ device: "CORE-1", table: "mac_table", says: "",
    coverage: { state: "ranEmpty", command: "show mac address-table", at: STARTED + 1000, atKind: "reply" } }],
  notes: ["ACC-1 Gi1/0/1 is the likeliest port: no LLDP or CDP neighbour on it and it is not a trunk."],
  shown: 2, total: 2,
};
const nothing = { ...located, facts: [], coverage: [], notes: [`No MAC table of the run of ${utc(STARTED)} holds 0000.0000.0bad.`], shown: 0, total: 0 };

// Three kept runs, newest first, and what the history makes of them.
const DAY = 86_400_000;
const KEPT = [{ id: RUN, startedMs: STARTED }, { id: "col-2", startedMs: STARTED - DAY }, { id: "col-1", startedMs: STARTED - 2 * DAY }];
const sight = (r, device, port, seen = "edge", ip = "") => ({ run: KEPT[r].id, startedMs: KEPT[r].startedMs, device, port, vlan: "10", ip, seen, wireless: false });
const track = (mac, status, sightings, over = {}) => ({
  mac, key: mac.replace(/[^0-9a-f]/gi, "").toLowerCase(), randomized: false, status,
  runsSeen: new Set(sightings.map((x) => x.run)).size,
  firstSeenMs: Math.min(...sightings.map((x) => x.startedMs)), lastSeenMs: Math.max(...sightings.map((x) => x.startedMs)),
  moves: 0, ips: [...new Set(sightings.map((x) => x.ip).filter(Boolean))], sightings, ...over,
});
const tracks = [
  track("0000.5e00.5302", "new", [sight(0, "ACC-2", "Gi1/0/5")]),
  track("0210.0101.0001", "moved", [sight(0, "ACC-1", "Gi1/0/1", "edge", "192.0.2.50"), sight(0, "DIST-1", "Po11", "onward"), sight(2, "ACC-2", "Gi1/0/9")], { moves: 1 }),
  track("0000.5e00.5303", "gone", [sight(1, "ACC-2", "Gi1/0/2"), sight(2, "ACC-2", "Gi1/0/2")]),
  // On a switch the newest run read for the first time: not called new.
  track("0000.5e00.5304", "firstRead", [sight(0, "ACC-9", "Gi1/0/4")]),
  track("0000.5e00.5301", "steady", [sight(0, "ACC-1", "Gi1/0/7"), sight(1, "ACC-1", "Gi1/0/7"), sight(2, "ACC-1", "Gi1/0/7")]),
  // Enough MACs that the list comes in pages.
  ...Array.from({ length: 60 }, (_, i) => track(`0000.5e00.54${String(i).padStart(2, "0")}`, "steady", [sight(0, "ACC-3", `Gi1/0/${i + 1}`), sight(1, "ACC-3", `Gi1/0/${i + 1}`)])),
];
const portUse = [
  { device: "ACC-1", port: "GigabitEthernet1/0/20", status: "down", description: "spare", unusedRuns: 3, unusedSinceMs: KEPT[2].startedMs, lastUsedMs: null },
  { device: "ACC-2", port: "GigabitEthernet1/0/11", status: "admin-down", description: "", unusedRuns: 3, unusedSinceMs: KEPT[2].startedMs, lastUsedMs: null },
  { device: "ACC-2", port: "GigabitEthernet1/0/2", status: "down", description: "", unusedRuns: 2, unusedSinceMs: KEPT[1].startedMs, lastUsedMs: KEPT[2].startedMs },
];

const page2 = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page2.addInitScript(({ p, c, run, located, nothing, tracks, kept, portUse }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__calls = [];
  window.__settings = {};
  // The history as the backend pages it: the known list from the project's
  // setting, matched by MAC or maker prefix; filtered, narrowed and sliced.
  const history = (a) => {
    let known = [];
    try { known = JSON.parse(window.__settings.knownEndpoints ?? "[]").map((k) => k.value); } catch { known = []; }
    const text = (a.text ?? "").toLowerCase();
    // Part of a MAC typed with separators is matched by its digits.
    const fragment = /^[0-9a-f]{1,2}([:-][0-9a-f]{1,2})+$/.test(text) ? text.replace(/[:-]/g, "") : null;
    const rows = tracks
      .map((t) => ({ ...t, known: known.find((k) => (k.length === 12 ? t.key === k : t.key.startsWith(k))) ?? null }))
      .filter((t) => !text || (/^[0-9a-f]{12}$/.test(text) ? t.key === text
        : JSON.stringify(t).toLowerCase().includes(text) || (fragment !== null && t.key.includes(fragment))));
    const unknown = (t) => known.length > 0 && t.known === null;
    const counts = { all: rows.length, unknown: rows.filter(unknown).length, new: 0, moved: 0, gone: 0, notRecollected: 0, firstRead: 0, steady: 0 };
    for (const t of rows) counts[t.status] += 1;
    const f = a.filter ?? "all";
    const chosen = rows.filter((t) => f === "all" || (f === "unknown" ? unknown(t) : t.status === f));
    const offset = a.offset ?? 0;
    return { runs: kept.slice(0, a.runs ?? 10), passedOver: 2, counts, knownList: known.length, total: chosen.length, offset, endpoints: chosen.slice(offset, offset + (a.limit ?? 100)) };
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      if (cmd === "set_setting") {
        if (args.value === null) delete window.__settings[args.key];
        else window.__settings[args.key] = args.value;
        return Promise.resolve(null);
      }
      if (cmd === "endpoint_history") return Promise.resolve(history(args));
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t2", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve();
      if (cmd === "unused_ports") {
        const atLeast = args.atLeast ?? 3;
        const ports = kept.length >= atLeast ? portUse.filter((x) => x.unusedRuns >= atLeast) : [];
        return Promise.resolve({ runs: kept, passedOver: 1, atLeast, portsRead: 40, total: ports.length, offset: 0, ports });
      }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__settings });
      if (cmd === "list_crawl_runs") return Promise.resolve([{ id: "run-1", takenAt: 1756000000000, seed: "192.0.2.11", devices: 2 }]);
      if (cmd === "crawl_run_result") return Promise.resolve(c);
      if (cmd === "list_collection_runs") return Promise.resolve([
        { id: "col-plan", projectId: p.meta.id, seed: "192.0.2.1", startedMs: run.startedMs + 60000, finishedMs: null, status: "finished", planOnly: true, diagnosticDir: null, source: "live", devices: 0 },
        { id: run.id, projectId: p.meta.id, seed: "192.0.2.1", startedMs: run.startedMs, finishedMs: run.startedMs + 9000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 7 },
        // An earlier run that read more of the network.
        { id: "col-full", projectId: p.meta.id, seed: "192.0.2.0/28", startedMs: run.startedMs - 86400000, finishedMs: run.startedMs - 86390000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 12 },
      ]);
      if (cmd === "query_run") {
        const what = args?.args?.what ?? "";
        if (what === "boom") return Promise.reject(new Error("There is no query called boom."));
        // Held until the harness lets it go, where it asks for that.
        if (window.__holdAnswer) return new Promise((done) => { window.__letAnswerGo = () => done(what.startsWith("0210") ? located : nothing); });
        return Promise.resolve(what.startsWith("0210") ? located : nothing);
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, c: crawl, run: { id: RUN, startedMs: STARTED }, located, nothing, tracks, kept: KEPT, portUse });

page2.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page2.goto(URL, { waitUntil: "networkidle" });
await settle(page2);
await page2.locator(".cv-project-open").first().click();
await settle(page2);
if (await page2.locator(".cv-recovery").count()) {
  await page2.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page2);
}
await page2.getByRole("tab", { name: "Where is", exact: true }).click();
await settle(page2);

const panel = page2.locator(".cv-whereis");
const select = panel.locator("select").first();
check("the newest collection run is the source, not the one that only planned",
  (await select.inputValue()) === `collected:${RUN}`, await select.inputValue());
check("the source names the run and its age",
  /3 hours ago/.test(await select.locator("option:checked").innerText()), await select.locator("option:checked").innerText());
check("the panel says the run is asked, how old it is and that nothing is sent",
  /Asking the run collected 3 hours ago/.test(await panel.innerText()) && !/col-1764800000000/.test(await panel.innerText()) && /Nothing is sent/.test(await panel.innerText()),
  await panel.innerText());

const box2 = panel.locator("input.cv-mono").first();
await box2.fill("0210.0101.0001");
await settle(page2);
const asks = await page2.evaluate(() => window.__calls.filter((c) => c.cmd === "query_run").map((c) => c.args));
const last = asks[asks.length - 1];
check("the run is asked to locate what was typed",
  last && last.projectId === "whereis" && last.runId === RUN && last.query === "locate" && last.args.what === "0210.0101.0001",
  JSON.stringify(asks));
check("typing is not a question per key", asks.length <= 2, String(asks.length));

const factRows = panel.locator("table.cv-whereis-facts tbody tr");
check("each fact the run gave is a row", (await factRows.count()) === 2, String(await factRows.count()));
const firstRow = await factRows.first().innerText();
check("the likeliest port comes first and is marked", /ACC-1/.test(firstRow) && /Gi1\/0\/1/.test(firstRow) && /likeliest port/.test(firstRow), firstRow);
check("it says where the run saw it, never where it is", /was seen on ACC-1 Gi1\/0\/1/.test(firstRow) && !/ is at /.test(firstRow), firstRow);
check("each fact names its command, its device as the fact names it, and the time", /show mac address-table on ACC-1, reply at /.test(firstRow) && !/dev-acc-1/.test(firstRow), firstRow);
check("and its evidence, the table and the device by the names a person reads", (await factRows.first().locator(".cv-cite-chip").count()) === 1 && /MAC table · ACC-1/.test(firstRow) && !/mac_table/.test(firstRow), firstRow);
check("the handle itself stays behind the chip, for whoever wants it", ((await factRows.first().locator(".cv-cite-chip").getAttribute("title")) ?? "").includes(`ev:${RUN}/dev-acc-1/21/mac_table/0123456789ab`) && /show mac address-table on ACC-1/.test((await factRows.first().locator(".cv-cite-chip").getAttribute("title")) ?? ""));
check("the mark is a word of its own beside the name", /^ACC-1 likeliest port$/.test((await factRows.first().locator("td").first().textContent()).trim()), await factRows.first().locator("td").first().textContent());
check("what the run says names no run by its id: the run asked is named above the rows", !new RegExp(RUN).test(await panel.innerText()) && /VLAN 10; no LLDP or CDP neighbour/.test(firstRow), firstRow);
check("the port it leads on from is not marked", !/likeliest port/.test(await factRows.nth(1).innerText()), await factRows.nth(1).innerText());
const factShow = factRows.first().locator('[data-action="whereis-show"]');
const factSsh = factRows.first().locator('[data-action="whereis-ssh"]');
check("a fact about a device nobody drew cannot be shown, and says why",
  (await factShow.isDisabled()) && /ACC-1 is not on the diagram/.test(await factShow.getAttribute("title")), await factShow.getAttribute("title"));
check("nor opened over SSH with no address known for it, and says so",
  (await factSsh.isDisabled()) && /no address is known/.test(await factSsh.getAttribute("title")), await factSsh.getAttribute("title"));
await panel.locator('[data-action="whereis-csv"]').click();
await settle(page2);
const factCsvCall = await page2.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args);
const factCsv = factCsvCall ? Buffer.from(factCsvCall.contentsB64, "base64").toString("utf8") : "";
check("the run's answer saves as CSV, each fact with its command and handle",
  factCsv.startsWith("Device,Port,VLAN,Likeliest,Says,Evidence,Handles,Run\r\nACC-1,Gi1/0/1,10,yes,") && factCsv.includes(`ev:${RUN}/dev-acc-1/21/mac_table/0123456789ab`) && /show mac address-table on ACC-1, reply at /.test(factCsv) && /show mac address-table on DIST-1, reply at /.test(factCsv),
  factCsv);
check("nor is the run called by its id in any sentence, on screen or in the file", !/run col-/.test(await panel.innerText()) && !/run col-/.test(factCsv) && /in the run of \d{4}-/.test(factCsv), firstRow);
check("the run's notes are shown", /is the likeliest port/.test(await panel.innerText()));

const gaps = panel.locator("details.cv-whereis-gaps");
check("a device whose table held nothing is counted", /1 device holds nothing to search here/.test(await gaps.innerText()), await gaps.innerText());
await gaps.locator("summary").click();
check("and says why: asked, and none found, the table by its name", /CORE-1 — MAC table: None found by show mac address-table at /.test(await gaps.innerText()) && !/mac_table/.test(await gaps.innerText()), await gaps.innerText());

// While the next question is asked, the last answer is not under it.
await page2.evaluate(() => { window.__holdAnswer = true; });
await box2.fill("0000.0000.0bad");
await settle(page2);
await page2.waitForFunction(() => Boolean(window.__letAnswerGo));
check("while a question is asked the last answer's rows are gone, and it says it is asking",
  (await factRows.count()) === 0 && /Asking/.test(await panel.innerText()) && !/Nothing in the run/.test(await panel.innerText()), await panel.innerText());
await page2.evaluate(() => { window.__holdAnswer = false; window.__letAnswerGo(); });
await settle(page2);
check("a miss in the run says so", /Nothing in the run of .+ matches "0000.0000.0bad"/.test(await panel.innerText()), await panel.innerText());
check("and lists nothing", (await factRows.count()) === 0);
check("the run's own note names the run by when it was run", /No MAC table of the run of .+ holds 0000\.0000\.0bad/.test(await panel.innerText()) && !new RegExp(RUN).test(await panel.innerText()), await panel.innerText());
check("and names the earlier run that read more devices, to be chosen above",
  /The run of .+ read 12 devices, more than this one: choose it under Found by to ask it\./.test(await panel.innerText()) && !/col-full/.test(await panel.innerText()), await panel.innerText());
check("every run that can be asked is offered, each with what it read",
  (await select.locator('option[value="collected:col-full"]').count()) === 1 && /12 devices/.test(await select.locator('option[value="collected:col-full"]').innerText()) && (await select.locator('option[value="collected:col-plan"]').count()) === 0,
  (await select.locator("option").allInnerTexts()).join(" | "));
await select.selectOption("collected:col-full");
await settle(page2);
{
  const asked = await page2.evaluate(() => window.__calls.filter((c) => c.cmd === "query_run").map((c) => c.args));
  check("the run chosen is the one asked, and named beside the answer",
    asked.at(-1)?.runId === "col-full" && asked.at(-1)?.args?.what === "0000.0000.0bad" && /Asking the run collected 27 hours ago/.test(await panel.innerText()),
    JSON.stringify(asked.at(-1)));
  check("an older run that read more says nothing of another run", !/more than this one/.test(await panel.innerText()));
}
await select.selectOption(`collected:${RUN}`);
await settle(page2);

await box2.fill("boom");
await settle(page2);
check("a refusal is shown as it came", /There is no query called boom/.test(await panel.locator(".cv-problem").innerText().catch(() => "")));

// ---- Across the kept runs. ----

const calls = (cmd) => page2.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const lastCall = async (cmd) => (await calls(cmd)).at(-1);

// A MAC asked of the newest run brings its history run by run.
await box2.fill("02:10:01:01:00:01");
await settle(page2);
const macHistory = panel.locator('[data-region="whereis-mac-history"]');
check("a MAC asked shows where each kept run saw it", (await macHistory.count()) === 1);
const askedHistory = await lastCall("endpoint_history");
check("the history is asked for that one MAC, however it was typed",
  askedHistory?.projectId === "whereis" && askedHistory?.text === "021001010001", JSON.stringify(askedHistory));
const historyText = await macHistory.innerText().catch(() => "");
check("it says how many runs it read and what changed", /History across the newest 3 kept runs/.test(historyText) && /moved/.test(historyText) && /Seen in 2 of 3 runs/.test(historyText), historyText);
const historyRows = macHistory.locator("tbody tr");
check("each run is a row, with a run that did not see it said so", (await historyRows.count()) === 4 && /Not seen in this run/.test(await historyRows.nth(2).innerText()), await historyRows.allInnerTexts().then((x) => x.join(" | ")));
check("and each sighting says whether it was an access port or a port leading on",
  /ACC-1\s+Gi1\/0\/1\s+10\s+192\.0\.2\.50\s+access port/.test(await historyRows.nth(0).innerText()) && /port leading on/.test(await historyRows.nth(1).innerText()),
  await historyRows.allInnerTexts().then((x) => x.join(" | ")));
await box2.fill("192.0.2.50");
await settle(page2);
check("an address asked brings no MAC history", (await macHistory.count()) === 0);

const views = panel.locator('[data-region="whereis-views"]');
check("the panel offers the views across runs", (await views.locator("button").allInnerTexts()).join("|") === "Find|Across runs|Unused ports|Known devices",
  (await views.locator("button").allInnerTexts()).join("|"));

await views.locator('[data-view="history"]').click();
await settle(page2);
const endpoints = panel.locator('[data-region="whereis-endpoints"]');
const endpointRows = endpoints.locator("table tbody tr");
check("every MAC the kept runs saw is listed, a page at a time", (await endpointRows.count()) === 50, String(await endpointRows.count()));
check("the page says which runs it read and that nothing is sent", /Read from 3 kept collection runs, .* to .*\. Nothing is sent\./.test(await endpoints.innerText()), await endpoints.innerText());
check("without a known list it says nothing is flagged unknown", /No known-device list is kept/.test(await endpoints.innerText()));
check("and how many stopped runs were passed over, which say nothing of what is gone",
  /^2 runs that were stopped or did not finish are passed over: what they did not read is neither gone nor unused\.$/.test(await endpoints.locator('[data-region="whereis-passed-over"]').innerText().catch(() => "")), await endpoints.innerText());
const filter = endpoints.locator('[data-field="endpoint-filter"]');
const options = (await filter.locator("option").allTextContents()).join(" | ");
check("the filter counts what each holds", /New since the run before \(1\)/.test(options) && /Moved \(1\)/.test(options) && /All \(65\)/.test(options), options);
check("a MAC on a switch first read in the newest run is its own filter, not counted as new",
  /On a device first read in the newest run \(1\)/.test(options), options);
check("and cannot show what is unknown without a list", await filter.locator('option[value="unknown"]').evaluate((o) => o.disabled));
const first = await endpointRows.first().innerText();
check("the new ones come first, marked", /0000\.5e00\.5302/.test(first) && /new/.test(first), first);
const moved = await endpoints.locator('tr[data-mac="021001010001"]').innerText();
check("a moved MAC shows the access ports it has been on, newest first", /ACC-1 Gi1\/0\/1 ← ACC-2 Gi1\/0\/9/.test(moved) && /2 of 3/.test(moved), moved);

const pager = endpoints.locator('[data-region="whereis-pager"]');
const firstLook = await endpoints.locator('tr[data-mac="00005e005304"]').innerText().catch(() => "");
check("and is marked as a first look, not as new", /first look here/.test(firstLook) && !/\bnew\b/.test(firstLook), firstLook);
check("the pager says where in the list this is", /1 to 50 of 65/.test(await pager.innerText()), await pager.innerText());
await pager.getByRole("button", { name: "Next" }).click();
await settle(page2);
check("the next page is asked from where the last ended", (await lastCall("endpoint_history"))?.offset === 50 && (await endpointRows.count()) === 15,
  JSON.stringify(await lastCall("endpoint_history")));

await filter.selectOption("moved");
await settle(page2);
const movedAsk = await lastCall("endpoint_history");
check("choosing a filter asks for it from the start", movedAsk?.filter === "moved" && movedAsk?.offset === 0 && movedAsk?.runs === 10, JSON.stringify(movedAsk));
check("and lists what it holds", (await endpointRows.count()) === 1 && /0210\.0101\.0001/.test(await endpointRows.first().innerText()));
await endpoints.locator('[data-field="endpoint-runs"]').selectOption("20");
await settle(page2);
check("the number of runs read can be chosen", (await lastCall("endpoint_history"))?.runs === 20);
await filter.selectOption("all");
await endpoints.locator('[data-field="endpoint-text"]').fill("ACC-2");
await settle(page2);
check("typing narrows the list by device, port or address", (await lastCall("endpoint_history"))?.text === "ACC-2" && (await endpointRows.count()) === 3,
  `${JSON.stringify(await lastCall("endpoint_history"))} ${await endpointRows.count()}`);
await endpoints.locator('[data-field="endpoint-text"]').fill("00:53:0");
await settle(page2);
check("part of a MAC typed with colons finds the MACs the switch wrote with dots", (await endpointRows.count()) === 4,
  `${JSON.stringify(await lastCall("endpoint_history"))} ${await endpointRows.count()}`);

await views.locator('[data-view="ports"]').click();
await settle(page2);
const unused = panel.locator('[data-region="whereis-unused-ports"]');
const unusedRows = unused.locator("table tbody tr");
check("access ports unused in the newest three runs are listed", (await unusedRows.count()) === 2 && (await lastCall("unused_ports"))?.atLeast === 3,
  JSON.stringify(await lastCall("unused_ports")));
check("with how many runs and how many ports were read", /2 of 40 access ports were unused in each of the newest 3 runs/.test(await unused.innerText()), await unused.innerText());
check("and that a stopped run took no part in the count", /1 run that was stopped or did not finish is passed over/.test(await unused.innerText()), await unused.innerText());
check("each says its state and that it was not used in the runs read", /GigabitEthernet1\/0\/20\s+down\s+spare\s+3 runs/.test(await unusedRows.first().innerText()) && /Not in the runs read/.test(await unusedRows.first().innerText()),
  await unusedRows.first().innerText());
await unused.locator('[data-field="unused-at-least"]').selectOption("2");
await settle(page2);
check("a shorter count lists more, with when each was last used", (await unusedRows.count()) === 3 && !/Not in the runs read/.test(await unusedRows.nth(2).innerText()), await unusedRows.allInnerTexts().then((x) => x.join(" | ")));
await unused.locator('[data-field="unused-at-least"]').selectOption("5");
await settle(page2);
check("a count longer than the runs kept says so rather than listing nothing silently",
  /Only 3 runs are kept, so no port can show unused in 5 runs in a row/.test(await unused.innerText()) && (await unusedRows.count()) === 0, await unused.innerText());

await views.locator('[data-view="known"]').click();
await settle(page2);
const known = panel.locator('[data-region="whereis-known"]');
await known.locator('[data-field="known-list"]').fill("00:00:5E:00:53:01 Printer 2F\n0210.0101.0001\nprinter-3f\n");
await known.getByRole("button", { name: "Save the list" }).click();
await settle(page2);
const stored = await page2.evaluate(() => JSON.parse(window.__settings.knownEndpoints ?? "null"));
check("the known list is kept as the project's setting, each entry as its hex digits",
  JSON.stringify(stored) === JSON.stringify([{ value: "00005e005301", note: "Printer 2F" }, { value: "021001010001", note: "" }]), JSON.stringify(stored));
check("it says what was kept", /2 entries kept/.test(await known.innerText()), await known.innerText());
check("and shows the line that is neither a MAC nor a prefix", /printer-3f/.test(await known.locator('[data-region="whereis-known-bad"]').innerText().catch(() => "")));
await views.locator('[data-view="find"]').click();
await settle(page2);
await views.locator('[data-view="known"]').click();
await settle(page2);
const reopened = await known.locator('[data-field="known-list"]').inputValue().catch(() => "");
check("opened again, the box shows the list as it was kept", reopened === "00:00:5e:00:53:01 Printer 2F\n02:10:01:01:00:01", JSON.stringify(reopened));

await views.locator('[data-view="history"]').click();
await settle(page2);
await endpoints.locator('[data-field="endpoint-text"]').fill("");
await filter.selectOption("unknown");
await settle(page2);
check("with a list kept, what is not on it can be shown", (await lastCall("endpoint_history"))?.filter === "unknown" && (await endpointRows.count()) === 50 && /not on the known list/.test(await endpointRows.first().innerText()),
  `${JSON.stringify(await lastCall("endpoint_history"))} ${await endpointRows.count()}`);
check("and what is on it is not in that list", (await endpoints.locator('tr[data-mac="00005e005301"]').count()) === 0);

await views.locator('[data-view="find"]').click();
await settle(page2);

// The crawl can still be chosen.
await select.selectOption("run-1");
await settle(page2);
await box2.fill("hewlett");
await settle(page2);
check("a crawl chosen instead is searched as before", /PRINTER-2F/.test(await panel.locator("table tbody").innerText().catch(() => "")));
const commands = await page2.evaluate(() => [...new Set(window.__calls.map((c) => c.cmd))]);
check("nothing but reads of what was collected is asked",
  commands.every((c) => !/^(ssh_open|ssh_send|telnet_open|start_|collection_live|traceroute_now|test_probe_now|ping_from_device)/.test(c)), commands.join(", "));

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
