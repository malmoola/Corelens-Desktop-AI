// A device's LLDP and CDP neighbours, ticked and added to the diagram:
// the list from the newest collection run, Read now over the saved login,
// where the project already has each neighbour, the devices placed round
// the one asked with a port at each end of every link, one undo step, a
// device on another page drawn as itself, and view only refused. Stubbed
// backend: every name and address here is invented.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, address, extra = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: address ? [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }] : [], locked: false, maintenance: false, showDetails: true, ...extra },
});
const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" };

const project = {
  meta: { id: "neigh", name: "Neighbours", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [
      { id: "p1", name: "Core", canvas,
        nodes: [
          device("core", "CORE-A", 400, 300, "192.0.2.1", { deviceType: "core-switch", sshCredentialId: "cred-1" }),
          device("acc1", "ACC-1", 400, 560, "192.0.2.11"),
          device("nologin", "NO-LOGIN", 900, 300, "192.0.2.50"),
          device("refused", "REFUSES", 900, 560, "192.0.2.60", { sshCredentialId: "cred-refused" }),
          device("busy", "BUSY", 1150, 300, "192.0.2.70", { sshCredentialId: "cred-busy" }),
        ],
        edges: [{ id: "e1", source: "core", target: "acc1", type: "live", data: { sourcePortLabel: "Gi1/0/1", targetPortLabel: "Gi0/48", label: "", enabled: true, maintenance: false, healthRule: { type: "both-endpoints" } } }] },
      { id: "p2", name: "Edge", canvas, edges: [],
        nodes: [device("fw", "EDGE-FW", 0, 0, "192.0.2.254", { deviceType: "firewall", vendor: "Contoso", groupId: "g1" })] },
    ],
  },
};

const heard = (name, local, remote, address, over = {}) => ({
  deviceId: name, shortName: name, addresses: address ? [{ ip: address, interface: null, isManagement: true }] : [],
  localInterface: local, remoteInterface: remote, platform: "EX-2400", serial: null, capabilities: ["Switch"], version: null,
  class: "switch", discoveredBy: "cdp", chassisId: null, vendor: null, ...over,
});
const FROM_RUN = [
  heard("ACC-1", "GigabitEthernet1/0/1", "GigabitEthernet0/48", "192.0.2.11"),
  heard("ACC-1", "GigabitEthernet1/0/2", "GigabitEthernet0/47", "192.0.2.11", { discoveredBy: "lldp" }),
  heard("ACC-2", "GigabitEthernet1/0/10", "GigabitEthernet0/48", "192.0.2.12"),
  heard("edge-fw.example.test", "TenGigabitEthernet1/1/1", "port1", "192.0.2.254", { class: "firewall", platform: "FW-60" }),
];
const reading = (state, neighbors = [], over = {}) => ({ state, runId: state === "run" ? "run-1" : null, readMs: NOW, hostname: "CORE-A", os: "cisco_ios", neighbors, portChannels: [], commands: [], failure: null, ...over });

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p, fromRun, blank, extra }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.panelOpen", "1");
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      // What the newest finished run holds: the core's neighbours, and
      // nothing for a device it did not collect.
      if (cmd === "device_neighbours") {
        if (args.address === "192.0.2.1") return Promise.resolve({ ...blank, state: "run", runId: "run-1", neighbors: fromRun });
        if (args.address === "192.0.2.50") return Promise.resolve({ ...blank, state: "noRun", hostname: null, os: null });
        return Promise.resolve({ ...blank, state: "notInRun", hostname: null, os: null });
      }
      // The device asked now: one more neighbour than the run had.
      if (cmd === "device_neighbours_live") {
        const input = args.input ?? {};
        if (input.credentialId === "cred-refused") return Promise.resolve({ ...blank, state: "failed", hostname: null, os: null, failure: "auth" });
        if (input.credentialId === "cred-busy") return Promise.reject("Another collection is running. Wait for it to finish.");
        return Promise.resolve({
          ...blank, state: "live", neighbors: [...fromRun, extra],
          commands: [{ command: "show cdp neighbors detail", status: "ok" }, { command: "show lldp neighbors detail", status: "ok" }],
        });
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, fromRun: FROM_RUN, blank: reading("noRun"), extra: heard("ACC-3", "GigabitEthernet1/0/11", "GigabitEthernet0/48", "192.0.2.13") });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const calls = (cmd) => st((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const pageOf = (id) => st((pid) => {
  const pg = window.__cvStore.getState().doc.pages.find((p) => p.id === pid);
  return { nodes: pg.nodes.map((n) => ({ id: n.id, label: n.data.label, type: n.data.deviceType, x: n.position.x, y: n.position.y, w: n.width ?? 76, h: n.height ?? 76, groupId: n.data.groupId ?? null, vendor: n.data.vendor ?? null, address: n.data.addresses?.[0]?.address ?? "" })),
    edges: pg.edges.map((e) => ({ id: e.id, source: e.source, target: e.target, a: e.data?.sourcePortLabel ?? "", b: e.data?.targetPortLabel ?? "" })) };
}, id);
const select = async (id) => { await st((n) => window.__cvStore.getState().select(n, null), id); await settle(page); };
const dialog = page.locator('[data-region="neighbours"]');
const rows = dialog.locator("tbody tr");
const row = (text) => rows.filter({ hasText: text });
const cells = async () => Promise.all((await rows.all()).map(async (r) => (await r.locator("td").allInnerTexts()).slice(1).map((s) => s.trim())));
const openFromInspector = async (id) => {
  await select(id);
  await page.locator('.cv-inspector [data-action="neighbours-device"]').click();
  await settle(page);
};
const close = async () => { await dialog.locator('[data-action="neighbours-close"]').click(); await settle(page); };
// The ports of a link as seen from one of its ends.
const portsFrom = (e, id) => (e.source === id ? [e.a, e.b] : [e.b, e.a]);
const between = (pg, a, b) => pg.edges.filter((e) => (e.source === a && e.target === b) || (e.source === b && e.target === a));

// ------------------------------------------------------------- from the newest run

await select("core");
const button = page.locator('.cv-inspector [data-action="neighbours-device"]');
check("the inspector's action row has Neighbours", (await button.count()) === 1 && (await button.innerText()) === "Neighbours");
await button.click();
await settle(page);
check("it opens the device's neighbours", (await dialog.count()) === 1 && (await dialog.locator("h2").innerText()) === "Neighbours of CORE-A", await dialog.locator("h2").innerText().catch(() => ""));
{
  const asked = await calls("device_neighbours");
  // The development server mounts a component twice, so the question may be put twice: always the same one.
  const want = JSON.stringify({ projectId: "neigh", address: "192.0.2.1", name: "CORE-A" });
  check("the newest run is asked for this device, by address and name", asked.length >= 1 && asked.length <= 2 && asked.every((a) => JSON.stringify(a) === want), JSON.stringify(asked));
  check("and no device is contacted to list them", (await calls("device_neighbours_live")).length === 0);
}
check("it says the list is the collection run's", /^From the collection run that finished /.test(await dialog.locator('[data-field="neighbours-source"]').innerText()), await dialog.locator('[data-field="neighbours-source"]').innerText());
check("the columns are the port, the neighbour, its port, address, platform, protocol and place",
  JSON.stringify((await dialog.locator("thead th").allInnerTexts()).slice(1).map((s) => s.trim().toLowerCase())) === JSON.stringify(["local port", "neighbour", "its port", "address", "platform", "heard by", "in the project"]),
  (await dialog.locator("thead th").allInnerTexts()).join(" | "));
{
  const got = await cells();
  const want = [
    ["GigabitEthernet1/0/1", "ACC-1", "GigabitEthernet0/48", "192.0.2.11", "EX-2400", "CDP", "On this page, already linked"],
    ["GigabitEthernet1/0/2", "ACC-1", "GigabitEthernet0/47", "192.0.2.11", "EX-2400", "LLDP", "On this page"],
    ["GigabitEthernet1/0/10", "ACC-2", "GigabitEthernet0/48", "192.0.2.12", "EX-2400", "CDP", "Not in the project"],
    ["TenGigabitEthernet1/1/1", "edge-fw.example.test", "port1", "192.0.2.254", "FW-60", "CDP", "On the page Edge as EDGE-FW"],
  ];
  check("one row a cable, each with where the project has its far end", JSON.stringify(got) === JSON.stringify(want), JSON.stringify(got));
  // Where the far end is drawn, the place is the way to it; a neighbour
  // nobody drew has nowhere to go and stays plain text.
  check("a drawn neighbour's place is a link, on this page or another, and one not drawn has none",
    (await row("edge-fw.example.test").locator('[data-field="neighbour-place"] [data-action="show-on-diagram"]').count()) === 1
      && (await row("already linked").locator('[data-field="neighbour-place"] [data-action="show-on-diagram"]').count()) === 1
      && (await row("ACC-2").locator('[data-action="show-on-diagram"]').count()) === 0);
}
check("a cable already drawn cannot be ticked", await row("already linked").locator('input[type="checkbox"]').isDisabled());
check("nothing is ticked to begin with", (await dialog.locator('tbody input[type="checkbox"]:checked').count()) === 0 && (await dialog.locator('[data-field="neighbours-ticked"]').innerText()) === "0 ticked");
check("and Add to diagram waits for a tick", await dialog.locator('[data-action="neighbours-add"]').isDisabled());

// ------------------------------------------------------------- some ticked and added

const before = await pageOf("p1");
const edgeBefore = await pageOf("p2");
await row("ACC-2").locator('input[type="checkbox"]').check();
await row("edge-fw.example.test").locator('input[type="checkbox"]').check();
await settle(page);
check("two ticked", (await dialog.locator('[data-field="neighbours-ticked"]').innerText()) === "2 ticked");
await dialog.locator('[data-action="neighbours-add"]').click();
await settle(page);
{
  const after = await pageOf("p1");
  const added = after.nodes.filter((n) => !before.nodes.some((b) => b.id === n.id));
  check("the two devices are on the page", added.length === 2 && JSON.stringify(added.map((n) => n.label).sort()) === JSON.stringify(["ACC-2", "EDGE-FW"]), JSON.stringify(added.map((n) => n.label)));
  check("it says what it added", (await dialog.locator('[data-field="neighbours-note"]').innerText()) === "Added 2 devices and 2 links round CORE-A.", await dialog.locator('[data-field="neighbours-note"]').innerText().catch(() => ""));
  const acc2 = added.find((n) => n.label === "ACC-2");
  const fw = added.find((n) => n.label === "EDGE-FW");
  const toAcc2 = acc2 ? between(after, "core", acc2.id) : [];
  const toFw = fw ? between(after, "core", fw.id) : [];
  check("each linked to the device asked, with the port at each end",
    after.edges.length === before.edges.length + 2 && toAcc2.length === 1 && toFw.length === 1
      && JSON.stringify(portsFrom(toAcc2[0], "core")) === JSON.stringify(["Gi1/0/10", "Gi0/48"])
      && JSON.stringify(portsFrom(toFw[0], "core")) === JSON.stringify(["Te1/1/1", "port1"]),
    JSON.stringify(after.edges));
  check("the new device carries the address it gave", acc2?.address === "192.0.2.12", acc2?.address);
  check("the one on another page is drawn as that device, not as the report of it",
    fw?.type === "firewall" && fw?.vendor === "Contoso" && fw?.address === "192.0.2.254" && fw?.id !== "fw" && fw?.groupId === null, JSON.stringify(fw));
  check("and the other page is as it was", JSON.stringify(await pageOf("p2")) === JSON.stringify(edgeBefore));
  check("what was drawn has not moved", before.nodes.every((b) => { const n = after.nodes.find((x) => x.id === b.id); return n && n.x === b.x && n.y === b.y; }));
  const core = after.nodes.find((n) => n.id === "core");
  const apart = (a, b) => a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
  check("they are placed round the device", added.every((n) => Math.hypot(n.x - core.x, n.y - core.y) < 800), JSON.stringify(added.map((n) => [n.x, n.y])));
  check("clear of everything on the page", added.every((n) => after.nodes.every((o) => o.id === n.id || apart(n, o))), JSON.stringify(after.nodes.map((n) => [n.label, n.x, n.y])));
  check("the devices are drawn", (await page.locator(".react-flow__node", { hasText: "ACC-2" }).count()) === 1 && (await page.locator(".react-flow__node", { hasText: "EDGE-FW" }).count()) === 1);
  const got = (await cells()).map((r) => [r[1], r[6]]);
  check("the list follows: both are on this page and linked",
    JSON.stringify(got) === JSON.stringify([["ACC-1", "On this page, already linked"], ["ACC-1", "On this page"], ["ACC-2", "On this page, already linked"], ["edge-fw.example.test", "On this page as EDGE-FW, already linked"]]), JSON.stringify(got));
  check("and the ticks are gone", (await dialog.locator('[data-field="neighbours-ticked"]').innerText()) === "0 ticked");
  check("it was one undo step", (await st(() => window.__cvStore.getState().past.length)) === 1);
}
await st(() => window.__cvStore.getState().undo());
await settle(page);
{
  const undone = await pageOf("p1");
  check("one undo takes every device and link back", JSON.stringify(undone) === JSON.stringify(before), JSON.stringify(undone.nodes.map((n) => n.label)));
  check("and the list says so again", (await cells())[2][6] === "Not in the project", JSON.stringify((await cells())[2]));
}

// ------------------------------------------------------------- another page brought in front meanwhile

// Something else can bring another page in front while the list is open (an
// assistant's edit is carried out whatever is open). What is ticked still
// goes to the page the list was opened on.
await row("ACC-2").locator('input[type="checkbox"]').check();
await settle(page);
await st(() => window.__cvStore.getState().setActivePage("p2"));
await settle(page);
await dialog.locator('[data-action="neighbours-add"]').click();
await settle(page);
{
  const after = await pageOf("p1");
  const acc2 = after.nodes.find((n) => n.label === "ACC-2");
  check("with another page in front, the device is added to the page the list was opened on, with its link",
    after.nodes.length === before.nodes.length + 1 && acc2 !== undefined && between(after, "core", acc2.id).length === 1, JSON.stringify({ nodes: after.nodes.map((n) => n.label), edges: after.edges.length }));
  check("the page that was in front is as it was", JSON.stringify(await pageOf("p2")) === JSON.stringify(edgeBefore));
  check("it says what was written", (await dialog.locator('[data-field="neighbours-note"]').innerText().catch(() => "")) === "Added 1 device and 1 link round CORE-A.", await dialog.locator('[data-field="neighbours-note"]').innerText().catch(() => ""));
  check("and the page it was written to is in front again", (await st(() => window.__cvStore.getState().doc.activePageId)) === "p1");
}
await st(() => window.__cvStore.getState().undo());
await settle(page);
check("one undo takes it back, with that page still in front", JSON.stringify(await pageOf("p1")) === JSON.stringify(before) && (await st(() => window.__cvStore.getState().doc.activePageId)) === "p1");

// ------------------------------------------------------------- read now

await dialog.locator('[data-action="neighbours-read-now"]').click();
await settle(page);
{
  const sent = await calls("device_neighbours_live");
  check("Read now asks the device over its saved login, by id", sent.length === 1 && JSON.stringify(sent[0]) === JSON.stringify({ input: { projectId: "neigh", address: "192.0.2.1", credentialId: "cred-1" } }), JSON.stringify(sent));
  const said = await dialog.locator('[data-field="neighbours-source"]').innerText();
  check("it says the list is the device's own, and what it was sent", /^Read from the device at .+\. It was sent: show cdp neighbors detail, show lldp neighbors detail\.$/.test(said), said);
  check("the neighbour the run did not have is listed", (await rows.count()) === 5 && (await row("ACC-3").count()) === 1, String(await rows.count()));
}
await dialog.locator('[data-action="neighbours-pick-all"]').check();
await settle(page);
check("ticking all ticks every cable that is not yet a link", (await dialog.locator('[data-field="neighbours-ticked"]').innerText()) === "4 ticked", await dialog.locator('[data-field="neighbours-ticked"]').innerText());
await dialog.locator('[data-action="neighbours-add"]').click();
await settle(page);
{
  const after = await pageOf("p1");
  check("all of them are added", (await dialog.locator('[data-field="neighbours-note"]').innerText()) === "Added 3 devices and 4 links round CORE-A.", await dialog.locator('[data-field="neighbours-note"]').innerText().catch(() => ""));
  check("a neighbour already on the page is not drawn a second time", after.nodes.filter((n) => n.label === "ACC-1").length === 1 && after.nodes.length === before.nodes.length + 3, JSON.stringify(after.nodes.map((n) => n.label)));
  const both = between(after, "core", "acc1").map((e) => portsFrom(e, "core").join(" "));
  check("its second cable is a second link to the same device", JSON.stringify(both.sort()) === JSON.stringify(["Gi1/0/1 Gi0/48", "Gi1/0/2 Gi0/47"]), JSON.stringify(both));
  check("nothing is left to tick", await dialog.locator('[data-action="neighbours-pick-all"]').isDisabled() && (await dialog.locator('tbody input[type="checkbox"]:not([disabled])').count()) === 0);
  check("the status line says it too", await st(() => window.__cvStore.getState().statusMessage) === "Added 3 devices and 4 links round CORE-A.");
}
await close();
check("Close closes it", (await dialog.count()) === 0);

// ------------------------------------------------------------- the device's menu

await page.locator(".react-flow__node", { hasText: "CORE-A" }).first().click({ button: "right" });
await settle(page);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Connect" }).hover();
await settle(page);
{
  const entry = page.locator(".cv-submenu button", { hasText: "Neighbours…" });
  check("the device's menu has Neighbours…", (await entry.count()) === 1);
  await entry.click();
  await settle(page);
  check("and it opens the same list", (await dialog.count()) === 1 && (await dialog.locator("h2").innerText()) === "Neighbours of CORE-A");
  await page.keyboard.press("Escape");
  await settle(page);
  check("Escape closes it", (await dialog.count()) === 0);
}

// ------------------------------------------------------------- from a row to the device

await page.locator(".react-flow__node", { hasText: "CORE-A" }).first().click({ button: "right" });
await settle(page);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Connect" }).hover();
await settle(page);
await page.locator(".cv-submenu button", { hasText: "Neighbours…" }).click();
await settle(page);
{
  const link = row("ACC-2").locator('[data-field="neighbour-place"] [data-action="show-on-diagram"]');
  check("a neighbour added to the page has its place as a link", (await link.count()) === 1, String(await link.count()));
  await link.click();
  await settle(page);
  const went = await st(() => {
    const s = window.__cvStore.getState();
    const node = s.doc.pages.find((p) => p.id === s.doc.activePageId)?.nodes.find((n) => n.id === s.selectedNodeId);
    return { label: node?.data.label ?? null, page: s.doc.activePageId };
  });
  check("following it closes the list and selects that device on its page", (await dialog.count()) === 0 && went.label === "ACC-2" && went.page === "p1", JSON.stringify(went));
}

// ------------------------------------------------------------- no login, a refused login, a busy backend

await openFromInspector("nologin");
check("a project with no finished run says so", /no finished collection run yet/.test(await dialog.locator('[data-field="neighbours-source"]').innerText()), await dialog.locator('[data-field="neighbours-source"]').innerText());
check("a device with no login says so", /^No login for this device/.test(await dialog.locator('[data-field="neighbours-no-login"]').innerText().catch(() => "")), await dialog.locator('[data-field="neighbours-no-login"]').innerText().catch(() => ""));
check("and Read now cannot be pressed", await dialog.locator('[data-action="neighbours-read-now"]').isDisabled());
await close();

await openFromInspector("refused");
check("a device the newest run did not collect says so", /did not collect this device/.test(await dialog.locator('[data-field="neighbours-source"]').innerText()), await dialog.locator('[data-field="neighbours-source"]').innerText());
{
  const sentBefore = (await calls("device_neighbours_live")).length;
  await dialog.locator('[data-action="neighbours-read-now"]').click();
  await settle(page);
  check("the device is asked", (await calls("device_neighbours_live")).length === sentBefore + 1);
  check("a refused login is said in words", (await dialog.locator('[data-field="neighbours-problem"]').innerText()) === "Could not read REFUSES: the login was refused.", await dialog.locator('[data-field="neighbours-problem"]').innerText().catch(() => ""));
  check("and lists nothing", (await rows.count()) === 0);
}
await close();

await openFromInspector("busy");
await dialog.locator('[data-action="neighbours-read-now"]').click();
await settle(page);
check("what the backend refuses with is shown", (await dialog.locator('[data-field="neighbours-problem"]').innerText()) === "Could not read BUSY: Another collection is running. Wait for it to finish.", await dialog.locator('[data-field="neighbours-problem"]').innerText().catch(() => ""));
check("and Read now can be pressed again", await dialog.locator('[data-action="neighbours-read-now"]').isEnabled());
await close();

// ------------------------------------------------------------- view only

await st(() => window.__cvStore.getState().undo());
await settle(page);
check("the second add was one undo step too", JSON.stringify(await pageOf("p1")) === JSON.stringify(before));
await st(() => window.__cvStore.getState().setViewOnly(true));
await settle(page);
await openFromInspector("core");
{
  const sentBefore = (await calls("device_neighbours_live")).length;
  check("in view only the list can still be read", (await rows.count()) === 4);
  await row("ACC-2").locator('input[type="checkbox"]').check();
  await dialog.locator('[data-action="neighbours-add"]').click();
  await settle(page);
  check("Add to diagram is refused, and says why", /^View only: /.test(await dialog.locator('[data-field="neighbours-problem"]').innerText().catch(() => "")), await dialog.locator('[data-field="neighbours-problem"]').innerText().catch(() => ""));
  check("and nothing is added", JSON.stringify(await pageOf("p1")) === JSON.stringify(before));
  await dialog.locator('[data-action="neighbours-read-now"]').click();
  await settle(page);
  check("Read now is refused without contacting the device", (await calls("device_neighbours_live")).length === sentBefore && /^View only: /.test(await dialog.locator('[data-field="neighbours-problem"]').innerText().catch(() => "")));
}
await close();

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall neighbours checks passed");
