// The device inspector in tabs — Status first, read rather than
// edited; Identity, the form as it was; Ports; Checks; Notes — and the action
// row above them: SSH, Backup, Where is, Ask AI, Diagnose, Advisories, Neighbours, Open as drawer. Stubbed backend; the
// tabs are window state, the actions hand over to the dock.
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
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Discovered", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...extra },
});

const project = {
  meta: { id: "inspector", name: "Inspector", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      device("n1", "CORE-SW1", 0, 0, "192.0.2.10", { vendor: "Contoso", model: "CS-9000", osVersion: "4.1", serial: "FAKE0000001", discoveredVia: "crawl", notes: "spare PSU in the cupboard" }),
      device("n2", "ACCESS-SW7", 0, 300, "192.0.2.11"),
    ],
    edges: [{ id: "e1", source: "n1", target: "n2", type: "live", data: { sourcePortLabel: "Gi1/0/48", targetPortLabel: "Gi1/0/1", enabled: true } }],
    probes: [],
    canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.panelOpen", "1");
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // A backup folder, so the Backups tab shows its device list rather than
      // asking for one first. Nothing is written: no backup runs.
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", backupFolder: "/tmp/corelens-e2e-not-a-real-folder" });
      if (cmd === "list_crawl_runs") return Promise.resolve([]);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const insp = page.locator(".cv-inspector");
const tabs = insp.locator('[role="tablist"].cv-inspector-tabs button[role="tab"]');
const tabNamed = (name) => insp.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${name}$`) });
const kv = async () => {
  const out = {};
  for (const row of await insp.locator(".cv-kv-row").all()) out[await row.locator("dt").innerText()] = await row.locator("dd").innerText();
  return out;
};

await st(() => window.__cvStore.getState().select("n1", null));
await settle(page);

// ------------------------------------------------------------- the tabs

check("a device's inspector has five tabs", (await tabs.count()) === 5, `${await tabs.count()}`);
check("named Status, Identity, Ports, Checks, Notes",
  JSON.stringify(await tabs.allInnerTexts()) === JSON.stringify(["Status", "Identity", "Ports", "Checks", "Notes"]), (await tabs.allInnerTexts()).join(" | "));
check("and starts on Status", (await tabNamed("Status").getAttribute("aria-selected")) === "true");
check("the tabs fit on one row", (await tabNamed("Status").boundingBox()).y === (await tabNamed("Notes").boundingBox()).y);

// ------------------------------------------------------------- Status

const status = await kv();
check("Status reads the address", status.Address === "192.0.2.10", JSON.stringify(status));
check("what it is plugged into, with the far port", status["Plugged into"] === "ACCESS-SW7 Gi1/0/1", status["Plugged into"]);
check("who found it", status["Seen by"] === "crawl", status["Seen by"]);
check("the platform from vendor, model and software", status.Platform === "Contoso · CS-9000 · 4.1", status.Platform);
check("and the serial", status.Serial === "FAKE0000001", status.Serial);
check("a device with no check says so", status["Last check"] === "No check on this device", status["Last check"]);
check("the recent-status strip is on Status", (await insp.locator(".cv-history").count()) === 1);
check("and the form is not", (await insp.locator(".cv-field", { hasText: /^Display name/ }).count()) === 0);

// No label of the list runs into its value, at any width the inspector is
// given: each is read whole, in its own column or on a second line.
for (const width of [1500, 1280, 1100]) {
  await page.setViewportSize({ width, height: 900 });
  await settle(page);
  const over = await insp.locator(".cv-kv-row").evaluateAll((rows) => rows.flatMap((row) => {
    const dt = row.querySelector("dt");
    const dd = row.querySelector("dd");
    const range = document.createRange();
    range.selectNodeContents(dt);
    const text = range.getBoundingClientRect();
    return text.right > dd.getBoundingClientRect().left + 0.5 || dt.scrollWidth > dt.clientWidth + 1
      ? [`${dt.innerText}: ${Math.round(text.width)} px in ${Math.round(dt.clientWidth)}`] : [];
  }));
  check(`at ${width} px no label of the Status list runs into its value`, (await insp.locator(".cv-kv-row").count()) > 5 && over.length === 0, over.join(" | "));
}
await page.setViewportSize({ width: 1500, height: 950 });
await settle(page);

// Values on Status come from the form, so a change there shows here.
await tabNamed("Identity").click();
await settle(page);
check("Identity holds the form", (await insp.locator(".cv-field", { hasText: /^Display name/ }).locator("input").inputValue()) === "CORE-SW1");
// How a Windows server is reached is a server's choice: a switch has none.
{
  const transport = insp.locator('[data-region="windows-transport"]');
  check("a switch is not offered how a Windows server is reached", (await transport.count()) === 0 && !/Windows server/.test(await insp.innerText()));
  await st(() => window.__cvStore.getState().updateNodeData("n1", { deviceType: "server" }));
  await settle(page);
  check("a device drawn as a server is, with unencrypted HTTP off", (await transport.count()) === 1 && /Windows server: how Corelens connects/i.test(await transport.locator("summary").innerText())
    && !(await transport.locator('[data-field="windows-http"]').isChecked()),
    `${await transport.count()} shown: ${await transport.locator("summary").innerText().catch(() => "")}`);
  // The commands that open the server for the work and close it again:
  // written once this computer's address is known, for it alone.
  await transport.locator("summary").click();
  await settle(page);
  const access = transport.locator('[data-region="windows-access"]');
  check("the commands to open and close it wait for this computer's address", (await access.count()) === 1 && (await access.locator('[data-field="windows-access-on"]').count()) === 0
    && (await access.locator('[data-hint="windows-access-missing"]').count()) === 1, await access.innerText().catch(() => ""));
  await access.locator('[data-field="windows-access-from"]').fill("192.0.2.99");
  await settle(page);
  const on = await access.locator('[data-field="windows-access-on"]').innerText().catch(() => "");
  const off = await access.locator('[data-field="windows-access-off"]').innerText().catch(() => "");
  check("to turn it on: a listener for HTTPS and a rule for this computer alone", /New-WSManInstance/.test(on) && /-LocalPort 5986 -RemoteAddress 192\.0\.2\.99 /.test(on) && /-Name 'Corelens-WinRM-HTTPS-In'/.test(on), on);
  check("to turn it off: the same listener and the same rule", /Remove-WSManInstance/.test(off) && /Remove-NetFirewallRule -Name 'Corelens-WinRM-HTTPS-In'/.test(off), off);
  check("and it says who runs them", /run on the server/.test(await access.innerText()) && /Corelens runs none of them/.test(await access.innerText()));
  await st(() => window.__cvStore.getState().updateNodeData("n1", { deviceType: "access-switch" }));
  await settle(page);
  check("and it goes again when the device is a switch again", (await transport.count()) === 0);
}
await insp.locator(".cv-field", { hasText: /^Vendor/ }).locator("input").fill("Fabrikam");
await settle(page);
await tabNamed("Status").click();
await settle(page);
check("and Status follows an edit made there", (await kv()).Platform === "Fabrikam · CS-9000 · 4.1", (await kv()).Platform);

// Arrows walk the tabs, and the one chosen is kept across a selection.
await tabNamed("Status").focus();
await page.keyboard.press("ArrowRight");
await settle(page);
check("the right arrow moves to Identity", (await st(() => window.__cvStore.getState().inspectorTab)) === "identity");
await page.keyboard.press("End");
await settle(page);
check("End reaches Notes", (await st(() => window.__cvStore.getState().inspectorTab)) === "notes");
check("Notes holds the notes", (await insp.locator(".cv-field", { hasText: /^Notes/ }).locator("textarea").inputValue()) === "spare PSU in the cupboard");
check("the comments", (await insp.locator("section[aria-label=Comments]").count()) === 1);
check("and the attachments", (await insp.locator("section[aria-label=Attachments]").count()) === 1);
await st(() => window.__cvStore.getState().select("n2", null));
await settle(page);
check("selecting another device keeps the tab", (await st(() => window.__cvStore.getState().inspectorTab)) === "notes" && (await tabNamed("Notes").getAttribute("aria-selected")) === "true");

// ------------------------------------------------------------- Ports and Checks

await tabNamed("Ports").click();
await settle(page);
check("Ports holds the count, the naming and what it connects to",
  (await insp.locator(".cv-field", { hasText: /^Ports/ }).count()) === 1 && (await insp.locator(".cv-field", { hasText: /^Port naming/ }).count()) === 1 && (await insp.locator(".cv-field", { hasText: /^Connects to/ }).count()) === 1);
const neighbours = insp.locator("section[aria-label=Neighbours] tbody tr");
check("and the neighbours, with the port at each end", (await neighbours.count()) === 1 && /Gi1\/0\/1.*CORE-SW1.*Gi1\/0\/48/s.test(await neighbours.first().innerText()), await neighbours.first().innerText());

await tabNamed("Checks").click();
await settle(page);
check("Checks holds the addresses and the probes", (await insp.locator("button", { hasText: /^Add address$/ }).count()) === 1 && (await insp.locator("button", { hasText: /^Add probe$/ }).count()) === 1);
await insp.locator("button", { hasText: /^Add probe$/ }).click();
await settle(page);
check("and a probe added there is on the device", (await st(() => window.__cvStore.getState().doc.probes.filter((p) => p.objectId === "n2").length)) === 1);
await tabNamed("Status").click();
await settle(page);
check("after which Status says it has not been checked yet", (await kv())["Last check"] === "Not checked yet", (await kv())["Last check"]);

// ------------------------------------------------------------- the action row

const actions = insp.locator(".cv-inspector-actions button");
check("the action row is SSH, Backup, Where is, Ask AI, Diagnose, Check known advisories, Neighbours, Open as drawer",
  JSON.stringify(await actions.allInnerTexts()) === JSON.stringify(["SSH", "Backup", "Where is", "Ask AI", "Diagnose", "Advisories", "Neighbours", "Open as drawer"]), (await actions.allInnerTexts()).join(" | "));
check("above the tabs", (await actions.first().boundingBox()).y < (await tabNamed("Status").boundingBox()).y);

await actions.filter({ hasText: /^Backup$/ }).click();
await settle(page);
check("Backup opens the Backups tab", (await st(() => window.__cvStore.getState().dockTab)) === "backup");
const ticked = page.locator('.cv-panel-body input[type=checkbox][aria-label^="Back up "]:checked');
check("with this device ticked and no other", (await ticked.count()) === 1 && (await ticked.first().getAttribute("aria-label")) === "Back up ACCESS-SW7",
  `${await ticked.count()} ${await ticked.first().getAttribute("aria-label").catch(() => "")}`);

await actions.filter({ hasText: /^Where is$/ }).click();
await settle(page);
check("Where is opens that tab", (await st(() => window.__cvStore.getState().dockTab)) === "whereis");
check("with the device's address as the question", (await page.locator(".cv-whereis input.cv-mono").inputValue()) === "192.0.2.11");

await actions.filter({ hasText: /^Open as drawer$/ }).click();
await settle(page);
check("Open as drawer still opens the drawer", (await page.locator(".cv-drawer").count()) === 1);
await page.keyboard.press("Escape");
await settle(page);
// Escape closes the drawer and, on the canvas, the selection with it.
await st(() => window.__cvStore.getState().select("n2", null));
await settle(page);

// SSH without a credential of its own and without the project's: refused with a
// reason, before anything is sent.
await actions.filter({ hasText: /^SSH$/ }).click();
await settle(page);
const message = await page.locator(".cv-panel-message").innerText().catch(() => "");
check("SSH with no login says why it did not open", /credential|log ?in|password/i.test(message), message);

// The same with the dock folded, which is what Diagram on the rail does.
// The line was drawn only inside the open dock: folded, the button looked
// enabled and did nothing, and so did everything else that reports there.
{
  await st(() => { const s = window.__cvStore.getState(); s.setStatusMessage(null); s.setPanelOpen(false); });
  await settle(page);
  await actions.filter({ hasText: /^SSH$/ }).click();
  await settle(page);
  const said = page.locator(".cv-panel-message");
  check("with the dock folded the reason is still on screen", (await said.count()) === 1 && /credential|log ?in|password/i.test(await said.innerText().catch(() => "")),
    `${await said.count()} line(s)`);
  // And with a full screen in front, where the dock is not drawn at all.
  await st(() => { const s = window.__cvStore.getState(); s.setRegisterOpen(true); s.setStatusMessage("The export could not be written."); });
  await settle(page);
  check("with the register in front what is reported is still on screen", (await said.count()) === 1 && /could not be written/.test(await said.innerText().catch(() => "")),
    `${await said.count()} line(s)`);
  await said.getByRole("button").click().catch(() => undefined);
  await settle(page);
  check("and it can be put away", (await said.count()) === 0);
  await st(() => { const s = window.__cvStore.getState(); s.setRegisterOpen(false); s.setPanelOpen(true); });
  await settle(page);
}

// ------------------------------------------------------------- a section and a boundary are not devices
{
  // What is counted, and listed as watched, before anything is drawn about the devices.
  const counted = async () => {
    await st(() => { const s = window.__cvStore.getState(); s.select(null, null); s.setPanelOpen(true); s.setDockTab("objects"); });
    await settle(page);
    const flat = (texts) => texts.map((s) => s.replace(/\s+/g, " ").trim()).join(" | ");
    return {
      top: flat(await page.locator(".cv-topbar .cv-counts .cv-count").allInnerTexts()),
      drawn: (await insp.locator(".cv-diagram-facts").innerText()).replace(/\s+/g, " "),
      cells: flat(await insp.locator(".cv-diagram-cell").allInnerTexts()),
      rows: await page.locator(".cv-targets tbody tr").count(),
      watched: flat(await page.locator(".cv-targets tbody tr td:first-child").allInnerTexts()),
    };
  };
  const before = await counted();
  check("two devices are counted to begin with", /2 devices/.test(before.drawn), JSON.stringify(before));

  const shape = (id, label, x, y, extra) => ({
    id, type: "device", position: { x, y }, width: 420, height: 300,
    data: { label, deviceType: "zone", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...extra },
  });
  await st(({ a, b, c }) => {
    const s = window.__cvStore.getState();
    s.addNode(a); s.addNode(b); s.addNode(c);
  }, {
    a: shape("sec", "Server room", 300, -40, {}),
    b: shape("vlan", "VLAN 20", 300, 320, { boundaryKind: "vlan", boundaryId: "20" }),
    c: { ...shape("box", "Spare", 800, 0, { deviceType: "rectangle" }), width: 160, height: 90 },
  });
  await settle(page);
  const after = await counted();
  check("a section, a VLAN boundary and a box drawn about them are counted nowhere in the top bar", after.top === before.top, `${before.top} then ${after.top}`);
  check("nor as devices, or as not checked, in the diagram's summary", after.drawn === before.drawn && after.cells === before.cells, `${before.drawn} / ${before.cells} then ${after.drawn} / ${after.cells}`);
  check("nor listed among what is watched", after.rows === before.rows && before.rows > 0 && after.watched === before.watched, `${before.rows} then ${after.rows}: ${after.watched}`);

  for (const [id, what, name] of [["sec", "a section", "Server room"], ["vlan", "a VLAN boundary", "VLAN 20"]]) {
    await st(() => window.__cvStore.getState().setInspectorTab("status"));
    await st((id) => window.__cvStore.getState().select(id, null), id);
    await settle(page);
    const offered = await actions.allInnerTexts();
    check(`${what} is offered no SSH, Backup, Where is, Diagnose, Advisories or Neighbours`, JSON.stringify(offered) === JSON.stringify(["Ask AI", "Open as drawer"]), offered.join(" | "));
    check("it is not said to be not checked", (await insp.locator(".cv-inspector-title .cv-status-word").count()) === 0 && !/Not checked/.test(await insp.innerText()), (await insp.locator(".cv-inspector-title").innerText()).replace(/\s+/g, " "));
    check("its tabs are Identity and Notes", JSON.stringify(await tabs.allInnerTexts()) === JSON.stringify(["Identity", "Notes"]), (await tabs.allInnerTexts()).join(" | "));
    check("and it opens on what it is called", (await tabNamed("Identity").getAttribute("aria-selected")) === "true" && (await insp.locator(".cv-field", { hasText: /^Display name/ }).locator("input").inputValue()) === name);
    check("with the tab chosen for devices left as it was", (await st(() => window.__cvStore.getState().inspectorTab)) === "status");
  }
  check("the boundary still says which kind it is", (await insp.locator(".cv-field", { hasText: /^Boundary/ }).locator("select").inputValue()) === "vlan");

  // A plain shape keeps its tabs, since a check may have been put on one,
  // and is no more a device than a section is.
  await st(() => window.__cvStore.getState().select("box", null));
  await settle(page);
  check("a box drawn by hand is offered no device action either", JSON.stringify(await actions.allInnerTexts()) === JSON.stringify(["Ask AI", "Open as drawer"]), (await actions.allInnerTexts()).join(" | "));
  check("and is not said to be not checked in its title", (await insp.locator(".cv-inspector-title .cv-status-word").count()) === 0);

  // The canvas's own menu on a section.
  // A spot of it that is in sight and its own: a corner or an edge nothing lies over.
  const spot = await st(() => {
    const r = document.querySelector('.react-flow__node[data-id="sec"]').getBoundingClientRect();
    const xs = [r.left + 14, r.left + r.width / 2, r.right - 14];
    const ys = [r.top + 14, r.top + r.height / 2, r.bottom - 14];
    for (const y of ys) for (const x of xs) {
      if (document.elementFromPoint(x, y)?.closest(".react-flow__node")?.getAttribute("data-id") === "sec") return { x, y };
    }
    return null;
  });
  check("the section is in sight to be pointed at", spot !== null);
  await page.mouse.click(spot.x, spot.y, { button: "right" });
  await settle(page);
  const items = (await page.locator(".cv-menu button").allInnerTexts()).map((s) => s.replace(/\s+/g, " ").trim());
  check("the canvas's menu on a section has its own entries", items.includes("Edit properties") && items.includes("Duplicate"), items.join(" | "));
  check("and none to connect to it, read it, diagnose it or ask its neighbours",
    !items.some((s) => /^Connect|SSH|Telnet|Console|Get device info|Neighbours|Diagnose|advisories/i.test(s)), items.join(" | "));
  await page.keyboard.press("Escape");
  await settle(page);

  // Asked about one, the assistant is told what it is; the drawer does not
  // ask who its neighbours are; and pointed at, it is only named.
  await st(() => window.__cvStore.getState().select("sec", null));
  await settle(page);
  await insp.locator('[data-action="ask-ai-device"]').click();
  await settle(page);
  check("Ask AI names it as a section, not as a device", (await st(() => window.__cvStore.getState().aiChatContext)) === "section Server room", String(await st(() => window.__cvStore.getState().aiChatContext)));
  await st(() => window.__cvStore.getState().setAiChatOpen(false));
  await st(() => window.__cvStore.getState().openDrawer({ kind: "device", nodeId: "sec" }));
  await settle(page);
  check("its drawer has no neighbours to show", (await page.locator(".cv-drawer-device").count()) === 1 && (await page.locator(".cv-drawer-device section[aria-label=Neighbours]").count()) === 0);
  await st(() => window.__cvStore.getState().closeDrawer());
  await settle(page);
  const titles = await st(() => ["sec", "box", "n1"].map((id) => document.querySelector(`.react-flow__node[data-id="${id}"] [title]`)?.getAttribute("title") ?? ""));
  check("pointed at, a section and a box give their name and no status, a device both", titles[0] === "Server room" && titles[1] === "Spare" && / — /.test(titles[2]), JSON.stringify(titles));
  // And on a device, everything as before.
  const sw = await page.locator('.react-flow__node[data-id="n1"]').boundingBox();
  await page.mouse.click(sw.x + sw.width / 2, sw.y + sw.height / 2, { button: "right" });
  await settle(page);
  const forDevice = (await page.locator(".cv-menu button").allInnerTexts()).map((s) => s.replace(/\s+/g, " ").trim());
  check("a device's menu still has Connect and the rest", forDevice.some((s) => /^Connect/.test(s)) && forDevice.some((s) => /Ask AI and diagnose/.test(s)), forDevice.join(" | "));
  await page.keyboard.press("Escape");
  await st(() => window.__cvStore.getState().select("n2", null));
  await settle(page);
  check("and a device's inspector its five tabs and its whole action row", (await tabs.count()) === 5 && (await actions.count()) === 8 && (await insp.locator(".cv-inspector-title .cv-status-word").count()) === 1, `${await tabs.count()} tabs, ${await actions.count()} actions`);

  // A check put on a shape makes it something watched: counted by that check.
  await st(() => {
    const s = window.__cvStore.getState();
    s.upsertProbe({ id: "pr-box", projectId: s.meta.id, objectKind: "node", objectId: "box", name: "Management", kind: "icmp", target: "192.0.2.77", tcpPort: null, intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, warningLatencyMs: 150, enabled: true, maintenance: false, isPrimary: true });
  });
  await settle(page);
  await st(() => window.__cvStore.getState().select("box", null));
  await settle(page);
  check("a box a check was put on says how that check stands", (await insp.locator(".cv-inspector-title .cv-status-word").count()) === 1);
  const withCheck = await counted();
  check("and is counted by it in the top bar, and still not as a device", withCheck.top !== before.top && withCheck.drawn === before.drawn, `${withCheck.top} / ${withCheck.drawn}`);
  check("and is listed among what is watched", withCheck.rows === before.rows + 1 && withCheck.watched !== before.watched, `${before.rows} then ${withCheck.rows}: ${withCheck.watched}`);

  // The container the canvas's own menu adds is a section too, as one
  // dragged from the palette is: it holds devices and is none.
  const bare = await st(() => {
    const pane = document.querySelector(".react-flow__pane");
    const r = pane.getBoundingClientRect();
    for (let y = r.bottom - 30; y > r.top + 30; y -= 40) for (let x = r.left + 30; x < r.right - 30; x += 40) {
      if (document.elementFromPoint(x, y) === pane) return { x, y };
    }
    return null;
  });
  check("some of the canvas is bare, to open its menu on", bare !== null);
  const idsBefore = await st(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => n.id));
  await page.mouse.click(bare.x, bare.y, { button: "right" });
  await settle(page);
  await page.locator(".cv-menu button", { hasText: /^Add container$/ }).click();
  await settle(page);
  const added = await st((had) => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => !had.includes(n.id)).map((n) => ({ id: n.id, cls: n.data.deviceType, w: n.width, h: n.height })), idsBefore);
  check("Add container on the canvas's menu adds a section", added.length === 1 && added[0].cls === "zone" && added[0].w > 200 && added[0].h > 200, JSON.stringify(added));
  const withContainer = await counted();
  check("which is counted nowhere, as a device or as not checked", withContainer.top === withCheck.top && withContainer.drawn === withCheck.drawn && withContainer.cells === withCheck.cells, `${withCheck.top} / ${withCheck.drawn} then ${withContainer.top} / ${withContainer.drawn}`);
  await st(() => window.__cvStore.getState().setInspectorTab("status"));
  await st((id) => window.__cvStore.getState().select(id, null), added[0]?.id ?? null);
  await settle(page);
  check("and is offered no device action", JSON.stringify(await actions.allInnerTexts()) === JSON.stringify(["Ask AI", "Open as drawer"]), (await actions.allInnerTexts()).join(" | "));
  check("with Identity and Notes for its tabs, and no word on a check", JSON.stringify(await tabs.allInnerTexts()) === JSON.stringify(["Identity", "Notes"]) && (await insp.locator(".cv-inspector-title .cv-status-word").count()) === 0, (await tabs.allInnerTexts()).join(" | "));
  // Taken off again: the rest of this looks at the page as it was.
  await st(() => { const s = window.__cvStore.getState(); s.select(null, null); s.undo(); });
  await settle(page);
  check("and one Undo takes it off the page", (await st(() => window.__cvStore.getState().doc.pages[0].nodes.length)) === idsBefore.length);
}

// ------------------------------------------------------------- notes and links are untouched

await st(() => window.__cvStore.getState().select(null, "e1"));
await settle(page);
check("a link's inspector has no tabs", (await tabs.count()) === 0);
check("and still takes a cable length", (await insp.locator(".cv-field", { hasText: "Cable length" }).locator("input").count()) === 1);
{
  const ratio = await insp.locator(".cv-inspector-title .cv-status-chip").evaluate((el) => {
    const rgb = (c) => { const p = c.match(/rgba?\(([^)]+)\)/)[1].split(/[ ,/]+/).map(Number); return { r: p[0], g: p[1], b: p[2], a: p[3] ?? 1 }; };
    const lum = ({ r, g, b }) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    let p = el, bg = null;
    while (p && p.nodeType === 1) { const b = rgb(getComputedStyle(p).backgroundColor); if (b.a > 0.6) { bg = b; break; } p = p.parentElement; }
    const a = lum(rgb(getComputedStyle(el).color)), b = lum(bg ?? { r: 0, g: 0, b: 0 });
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  });
  check("the link's status chip can be read", ratio >= 4.5, ratio.toFixed(1));
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall inspector checks passed");
