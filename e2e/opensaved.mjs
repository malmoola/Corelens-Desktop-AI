// Opening a project is looking at it. A project made every way there is
// (drawn by hand, from a template, from a discovery's review, from each
// sample, from an imported inventory, from an imported package, and one as
// an earlier release stored it) is saved, closed and opened again; then
// nothing is touched for longer than the autosave waits. What is held each
// time: no save is asked for, the top bar reads Saved, what is stored is
// what was stored, nothing is selected, every device is drawn the size and
// in the place it was saved at, and the first Undo after opening takes back
// the last thing the person did, not something the opening did.
// Stubbed backend. Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/opensaved.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
// Longer than the autosave's delay and its pause together.
const PAST_AUTOSAVE_MS = 4500;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const inventory = "Hostname,Mgmt IP,Model,Site\nCORE-SW1,192.0.2.10,Model 9300,Branch\nEDGE-FW1,192.0.2.1,Model 100F,Branch\nACC-SW7,192.0.2.17,Model 9200,Branch\n";

const neighbour = (name, ip, local, remote) => ({
  deviceId: name, shortName: name, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote,
  platform: "Model 9200", capabilities: ["Switch"], version: null, class: "switch", discoveredBy: "cdp", serial: null, chassisId: null, vendor: null,
});
const crawledDevice = (name, ip, hops, neighbors) => ({
  hostname: name, address: ip, addresses: [{ ip, interface: "Vlan1", isManagement: true }], probeTarget: ip,
  class: "switch", platform: "Model 9300", serial: `EXA0000${name.slice(-1)}`, version: null, hops, reachedBy: "ssh",
  neighbors, attached: [], portChannels: [], routes: [], spanningTree: [], vlans: [], portVlans: [], ports: [],
});
const crawled = {
  devices: [
    crawledDevice("LAB-CORE-1", "192.0.2.10", 0, [neighbour("LAB-ACC-2", "192.0.2.20", "Gi1/0/2", "Gi0/1"), neighbour("LAB-ACC-3", "192.0.2.30", "Gi1/0/3", "Gi0/1")]),
    crawledDevice("LAB-ACC-2", "192.0.2.20", 1, [neighbour("LAB-CORE-1", "192.0.2.10", "Gi0/1", "Gi1/0/2")]),
    crawledDevice("LAB-ACC-3", "192.0.2.30", 1, [neighbour("LAB-CORE-1", "192.0.2.10", "Gi0/1", "Gi1/0/3")]),
  ],
  notVisited: [], failures: [], cancelled: false,
};

// A project as the release before this one stored it after a discovery was
// added to its page: every device at a card's footprint on a page drawn as
// symbols, and what was selected kept in the document with it.
const earlierDevice = (id, label, x, y, deviceType, address) => ({
  id, type: "device", position: { x, y }, width: 176, height: 96, selected: true,
  data: { label, deviceType, tags: ["discovered"], addresses: [{ id: `${id}-a`, label: "Management", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true, hostname: label, placedBy: "layout" },
});
const earlierLink = (id, source, target) => ({
  id, source, target, type: "live", selected: true,
  data: { sourcePortLabel: "Gi1/0/1", targetPortLabel: "Gi0/1", label: "", pathType: "straight", direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false, healthRule: { type: "both-endpoints" } },
});
const earlier = {
  meta: { id: "earlier", name: "Stored by the release before", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false },
  document_version: 1,
  document: {
    pages: [{
      id: "p1", name: "Page 1", canvas: { gridEnabled: true, snapEnabled: true, minimap: true },
      nodes: [
        earlierDevice("c1", "LAB-CORE-1", 400, 100, "core-switch", "192.0.2.10"),
        earlierDevice("a1", "LAB-ACC-1", 200, 340, "access-switch", "192.0.2.21"),
        earlierDevice("a2", "LAB-ACC-2", 600, 340, "access-switch", "192.0.2.22"),
      ],
      edges: [earlierLink("l1", "c1", "a1"), earlierLink("l2", "c1", "a2")],
    }],
    activePageId: "p1",
    probes: [],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ inventory, earlier }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  const saved = new Map([[earlier.meta.id, earlier]]);
  window.__saves = [];
  window.__stored = (id) => JSON.stringify(saved.get(id) ?? null);
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      if (cmd === "list_projects") return Promise.resolve([...saved.values()].map((p) => p.meta));
      if (cmd === "save_project") {
        window.__saves.push(args.package.meta.id);
        saved.set(args.package.meta.id, JSON.parse(JSON.stringify(args.package)));
        return Promise.resolve(null);
      }
      if (cmd === "load_project") return Promise.resolve(saved.get(args.id) ?? null);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "describe_subnet") return Promise.resolve({ network: "192.0.2.0", broadcast: "192.0.2.255", prefix: 24, hosts: 254 });
      if (cmd === "plugin:dialog|open") return Promise.resolve(window.__file ? "/home/user/sent.corelens" : "/home/user/inventory.csv");
      if (cmd === "read_import") return Promise.resolve(window.__file ?? inventory);
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [], placement: {} });
      if (cmd === "place_imported_project") return Promise.resolve({ workspaceId: args.workspaceId ?? "w-made", made: !args.workspaceId, madeLocalOnly: false, keptAssistantsOut: false });
      if (cmd === "start_crawl") return Promise.resolve(null);
      if (cmd === "save_crawl_run") return Promise.resolve("crawl-1");
      if (cmd === "list_sessions" || cmd === "list_crawl_runs") return Promise.resolve([]);
      return Promise.resolve([]);
    },
  };
}, { inventory, earlier });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const projectId = () => st(() => window.__cvStore.getState().meta?.id ?? null);
/** Where and how large every object of every page is, and what it is called. */
const drawing = () => st(() => window.__cvStore.getState().doc.pages.map((p) => ({
  page: p.name,
  nodes: p.nodes.map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, w: n.width ?? null, h: n.height ?? null, label: n.data?.label ?? null })),
  edges: p.edges.map((e) => e.id),
})));
const marks = () => st(() => {
  const s = window.__cvStore.getState();
  const nodes = s.doc.pages.flatMap((p) => p.nodes);
  const edges = s.doc.pages.flatMap((p) => p.edges);
  return {
    nodes: nodes.filter((n) => n.selected).length,
    edges: edges.filter((e) => e.selected).length,
    named: [s.selectedNodeId, s.selectedEdgeId].filter(Boolean).length,
    drawn: document.querySelectorAll(".react-flow__node.selected, .react-flow__edge.selected").length,
  };
});
const saveState = () => page.locator(".cv-save-state").innerText();
const close = async () => {
  await st(() => window.__cvStore.getState().closeProject());
  await settle(page);
};
/** Opens a project from the list, and gives back what the top bar said of
 *  its saved state the moment it was drawn. */
const openIt = async (id) => {
  await page.locator(`.cv-project-card[data-project="${id}"] .cv-project-open`).first().click();
  const said = await page.locator(".cv-save-state").first().innerText({ timeout: 30_000 });
  await settle(page);
  return said;
};
const createBlank = async (name, template) => {
  const first = page.locator('[data-region="start-blank"]');
  if (await first.count()) await first.click();
  else await page.locator(".cv-welcome-actions .cv-btn-start").first().click();
  await settle(page);
  const dialog = page.getByRole("dialog", { name: "Create project" });
  await dialog.locator("input").first().fill(name);
  if (template) await dialog.locator("select").first().selectOption({ label: template });
  await dialog.locator('[data-action="project-create"]').click();
  await settle(page);
};
const saveByHand = async () => {
  await st(() => document.activeElement?.blur());
  await page.keyboard.press("Control+s");
  await settle(page);
};
const dropFromPalette = async (label, x, y) => {
  const pane = await page.locator(".react-flow__pane").boundingBox();
  await page.locator(".cv-palette-item", { hasText: label }).first().hover();
  await page.mouse.down();
  await page.mouse.move(pane.x + x - 20, pane.y + y - 20, { steps: 12 });
  await page.mouse.move(pane.x + x, pane.y + y, { steps: 6 });
  await page.mouse.up();
  await settle(page);
};

/**
 * A project is saved, closed, opened again and then only looked at. With
 * `stored`, it is the project the backend already holds under that id,
 * opened as it is. `lastEdit` is a device's name before the person's last
 * change to it, where the history of the save is kept. `symbols` says the
 * devices are stored at a card's footprint on a page drawn as symbols, as
 * the release before this one stored a discovery's devices: those are read
 * as their symbols, and any other project is drawn exactly as it was
 * saved.
 */
async function looksOnly(how, { stored = null, lastEdit = null, symbols = false } = {}) {
  const id = stored ?? await projectId();
  if (!stored) {
    await saveByHand();
    await close();
  }
  const before = await st((id) => window.__stored(id), id);
  const wasStored = JSON.parse(before);
  const savesBefore = await st(() => window.__saves.length);
  const atOpen = await openIt(id);
  const marked = await marks();
  // Looked at: the pointer moved over it, zoomed, panned, a device selected
  // and let go again.
  const pane = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.move(pane.x + 300, pane.y + 300);
  await page.mouse.wheel(0, -200);
  await settle(page);
  await page.keyboard.down("Space");
  await page.mouse.move(pane.x + 420, pane.y + 420);
  await page.mouse.down();
  await page.mouse.move(pane.x + 460, pane.y + 440, { steps: 4 });
  await page.mouse.up();
  await page.keyboard.up("Space");
  await settle(page);
  // Whatever is drawn there: a device, or what lies over it.
  const box = await page.locator(".react-flow__node").first().boundingBox().catch(() => null);
  if (box) {
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await settle(page);
    await page.keyboard.press("Escape");
    await settle(page);
  }
  await page.waitForTimeout(PAST_AUTOSAVE_MS);
  await settle(page);
  const asked = (await st(() => window.__saves.length)) - savesBefore;
  const after = await st((id) => window.__stored(id), id);
  const s = await st(() => { const s = window.__cvStore.getState(); return { dirty: s.dirty, past: s.past.length, future: s.future.length }; });
  check(`${how}: opened, it reads Saved`, /^Saved/.test(atOpen), atOpen);
  check(`${how}: it opens with nothing selected`, marked.nodes === 0 && marked.edges === 0 && marked.named === 0 && marked.drawn === 0, JSON.stringify(marked));
  check(`${how}: looking at it asks for no save`, asked === 0, `${asked} save(s)`);
  check(`${how}: and it still reads Saved past the autosave's delay`, /^Saved/.test(await saveState()) && s.dirty === false, `${await saveState()} ${JSON.stringify(s)}`);
  check(`${how}: what is stored is what was stored`, after === before);
  const shown = await drawing();
  const kept = wasStored.document.pages.map((p) => ({
    page: p.name,
    nodes: p.nodes.map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, w: n.width ?? null, h: n.height ?? null, label: n.data?.label ?? null })),
    edges: p.edges.map((e) => e.id),
  }));
  if (symbols) {
    // Stored at a card's footprint on a page of symbols: each is drawn as
    // its symbol, a square, about the middle it was stored around.
    const was = new Map(kept.flatMap((p) => p.nodes).map((n) => [n.id, n]));
    const drawn = shown.flatMap((p) => p.nodes);
    const odd = drawn.find((n) => n.w !== n.h || n.x + n.w / 2 !== was.get(n.id).x + was.get(n.id).w / 2 || n.y + n.h / 2 !== was.get(n.id).y + was.get(n.id).h / 2);
    check(`${how}: every device is drawn as its symbol, about the middle it was stored around`, drawn.length === was.size && !odd, JSON.stringify(odd ?? drawn.length));
  } else {
    check(`${how}: every object is where and as large as it was saved`, JSON.stringify(shown) === JSON.stringify(kept), firstDifference(shown, kept));
  }
  if (!stored) {
    // What is stored carries nothing of the view it was saved from.
    const view = wasStored.document.pages.flatMap((p) => [...p.nodes, ...p.edges]).filter((o) => "selected" in o || "measured" in o || "dragging" in o || "resizing" in o);
    check(`${how}: what is stored carries no selection and no measured size`, view.length === 0, `${view.length} object(s), the first ${JSON.stringify(view[0] ?? null).slice(0, 200)}`);
  }
  if (lastEdit) {
    await page.keyboard.press("Control+z");
    await settle(page);
    const back = await drawing();
    const label = back.flatMap((p) => p.nodes).find((n) => n.id === lastEdit.id)?.label;
    check(`${how}: the first Undo after opening takes back the last change made`, label === lastEdit.was, JSON.stringify({ label, ...s }));
    check(`${how}: and moves or resizes nothing`, geometryOnly(back) === geometryOnly(shown), firstDifference(back, shown));
    await page.keyboard.press("Control+y");
    await settle(page);
    check(`${how}: Redo puts it back`, JSON.stringify(await drawing()) === JSON.stringify(shown));
    // Left saved, so closing it below writes nothing either.
    await saveByHand();
  } else {
    check(`${how}: with no step of the person's to take back, Undo has none`, s.past === 0, JSON.stringify(s));
    await page.keyboard.press("Control+z");
    await settle(page);
    check(`${how}: and pressing it changes nothing`, JSON.stringify(await drawing()) === JSON.stringify(shown) && (await st(() => window.__cvStore.getState().dirty)) === false);
  }
  await close();
  return { shown, wasStored };
}
const geometryOnly = (pages) => JSON.stringify(pages.map((p) => p.nodes.map((n) => [n.id, n.x, n.y, n.w, n.h])));
function firstDifference(a, b) {
  const flat = (pages) => pages.flatMap((p) => p.nodes);
  const other = new Map(flat(b).map((n) => [n.id, n]));
  const odd = flat(a).find((n) => JSON.stringify(n) !== JSON.stringify(other.get(n.id)));
  return odd ? `${JSON.stringify(odd)} against ${JSON.stringify(other.get(odd.id) ?? null)}` : `${flat(a).length} against ${flat(b).length} object(s)`;
}
/** Renames the page's first device as the inspector does, and says what it was called. */
const rename = (label) => st((label) => {
  const s = window.__cvStore.getState();
  const node = s.doc.pages.find((p) => p.id === s.doc.activePageId).nodes.find((n) => n.type === "device");
  const was = node.data.label;
  s.editNodeData(node.id, { label });
  return { id: node.id, was };
}, label);

// --- as the release before stored it ---------------------------------------
{
  await st(() => window.__cvStore.getState().refreshProjects());
  await settle(page);
  const { shown } = await looksOnly("stored by the release before", { stored: "earlier", symbols: true });
  check("stored by the release before: its three devices are drawn", shown[0].nodes.length === 3 && shown[0].nodes.every((n) => n.w === 76 && n.h === 76), JSON.stringify(shown[0].nodes));
}

// --- drawn by hand ----------------------------------------------------------
{
  await createBlank("Drawn by hand");
  await dropFromPalette("Firewall", 500, 200);
  await dropFromPalette("Core switch", 500, 420);
  await dropFromPalette("Access switch", 760, 420);
  const drawn = await drawing();
  check("drawn by hand: three shapes dropped from the palette", drawn[0].nodes.length === 3, JSON.stringify(drawn[0].nodes.map((n) => n.label)));
  const lastEdit = await rename("EDGE-FW-RENAMED");
  await looksOnly("drawn by hand", { lastEdit });
}

// --- from a template --------------------------------------------------------
for (const template of ["Branch office", "Campus three-tier", "Wireless survey", "Rack elevation"]) {
  await createBlank(`From ${template}`, template);
  const lastEdit = await rename("RENAMED-1");
  await looksOnly(`from the template ${template}`, { lastEdit });
}

// --- from each sample -------------------------------------------------------
{
  const names = await page.locator(".cv-proj-samples .cv-sample.is-chip").allInnerTexts();
  check("the samples are on offer", names.length === 4, JSON.stringify(names));
  for (const name of names) {
    await page.locator(".cv-proj-samples .cv-sample.is-chip", { hasText: name }).first().click();
    await settle(page);
    // The guided sample's tour ticks its first step, and keeps the tick
    // with the project, when a device is first picked: that is the person
    // following the tour. Picked here, so that looking again adds nothing.
    const first = await page.locator(".react-flow__node").first().boundingBox();
    await page.mouse.click(first.x + first.width / 2, first.y + first.height / 2);
    await settle(page);
    await page.keyboard.press("Escape");
    await settle(page);
    const lastEdit = await rename("RENAMED-1");
    await looksOnly(`the sample ${name.trim()}`, { lastEdit });
  }
}

// --- from an imported inventory, then a discovery's review ---------------
{
  await createBlank("Imported and discovered");
  await page.locator('[data-region="import"]').first().click();
  await settle(page);
  const dialog = page.locator('[data-region="import-dialog"]');
  await dialog.locator('[data-source="csv"]').click();
  await settle(page);
  const body = page.locator(".cv-import-body").first();
  await body.locator("button", { hasText: "Choose a file" }).click();
  await settle(page);
  await body.locator("button", { hasText: /^Add 3 to diagram/ }).click();
  await settle(page);
  if (await dialog.count()) { await dialog.locator(".cv-import-close").click(); await settle(page); }
  const imported = await drawing();
  check("imported: the inventory's three devices are on the page", imported[0].nodes.length === 3, JSON.stringify(imported[0].nodes.map((n) => n.label)));
  const lastEdit = await rename("RENAMED-1");
  await looksOnly("from an imported inventory", { lastEdit });
}
{
  await createBlank("Discovered");
  await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
  await settle(page);
  const form = page.locator(".cv-discover");
  await form.getByPlaceholder("10.1.1.1, core-sw1, 10.1.2.0/24").fill("192.0.2.10");
  await form.locator("label", { hasText: /^Username/ }).locator("input").first().fill("reader");
  await form.locator("label", { hasText: /^Password/ }).locator("input").first().fill("not-a-real-password");
  const advanced = page.locator("details.cv-discover-advanced");
  if (!(await advanced.evaluate((el) => el.open))) { await advanced.locator("summary").click(); await settle(page); }
  await page.locator('[data-field="discover-engine"]').selectOption("classic");
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  await st((r) => window.__cvEmit("corelens://crawl-result", r), crawled);
  await settle(page);
  await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
  await settle(page);
  await page.locator(".cv-reconcile button", { hasText: /^Apply/ }).click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
  await settle(page);
  const found = await drawing();
  check("discovered: the review's three devices are on the page", found[0].nodes.length === 3, JSON.stringify(found[0].nodes));
  const added = await marks();
  check("discovered: what was added is selected, as it is after Apply", added.nodes === 3, JSON.stringify(added));
  const lastEdit = await rename("RENAMED-1");
  // Stored at the size the page draws it: read again exactly as it was.
  await looksOnly("from a discovery's review", { lastEdit });
}

// --- from an imported package ----------------------------------------------
{
  // The package a colleague exported from the release before.
  const file = { meta: { ...earlier.meta, id: "sent", name: "Sent by a colleague", createdAt: NOW, updatedAt: NOW }, documentVersion: 1, document: earlier.document };
  await st((text) => { window.__file = text; }, JSON.stringify(file));
  await page.locator("button", { hasText: /^Import projects$/ }).click();
  await settle(page);
  await page.locator('[data-action="import-workspace-confirm"]').click();
  await settle(page);
  check("an imported package opens", /Sent by a colleague/.test(await st(() => window.__cvStore.getState().meta?.name ?? "")));
  const lastEdit = await rename("RENAMED-1");
  await looksOnly("from an imported package", { lastEdit });
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
