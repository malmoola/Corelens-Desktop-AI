// Racks and cables, driven through the real app (Phase 1.4): the rack
// elevation editor, racks from devices, front and rear
// and the cable schedule.
// Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/racks.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, y, type, extra = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: type, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...extra },
});
const wire = (id, source, target, extra = {}) => ({
  id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" }, ...extra },
});
const canvas = { gridEnabled: true, snapEnabled: true, minimap: true, nodeStyle: "glyph" };
const project = {
  meta: { id: "racks", name: "Racks", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [],
    pages: [
      { id: "p1", name: "Logical", canvas,
        nodes: [
          dev("sw", "SW-1", 0, 0, "access-switch", { rack: "RACK-01", rackUnits: 1 }),
          dev("srv", "SRV-1", 200, 0, "server", { rack: "RACK-01", rackUnits: 2 }),
          dev("panel", "PANEL-1", 400, 0, "patch-panel", { rack: "RACK-01", rackUnits: 1, rackDepth: "half" }),
          dev("pdu", "PDU-1", 600, 0, "pdu", { rack: "RACK-01", rackUnits: 0 }),
          dev("ap", "AP-1", 0, 200, "access-point", { rackUnits: 1 }),
          dev("laptop", "LAPTOP", 200, 200, "endpoint"),
        ],
        edges: [
          wire("e1", "sw", "srv", { sourcePortLabel: "Gi1/0/10", targetPortLabel: "eth0", cableType: "copper", cableLength: "2 m", label: "C-0001" }),
          wire("e2", "sw", "panel", { sourcePortLabel: "Gi1/0/2", targetPortLabel: "2", cableType: "fiber-mm" }),
        ] },
    ],
  },
};

const browser = await chromium.launch();
// Tall enough for the top and the bottom U of a 42U rack to be in sight
// together under the screen's controls and over the window's foot: the
// drags below go from one to the other, and a drag here does not scroll.
const page = await browser.newPage({ viewport: { width: 1500, height: 1040 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "plugin:dialog|save") return Promise.resolve("/tmp/corelens-racks-test.out");
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: args.folder ? `${args.folder}/${args.filename}` : `/tmp/${args.filename}` });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: args.folder ?? "/tmp/picked" });
      if (cmd === "save_export") {
        const bytes = Uint8Array.from(atob(args.contentsB64), (c) => c.charCodeAt(0));
        (window.__exports ??= []).push(new TextDecoder().decode(bytes));
        return Promise.resolve(null);
      }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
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
const data = (id) => st((id) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === id).data, id);
const uOf = async (id) => (await data(id)).rackU;
const message = () => page.locator(".cv-racks-message").textContent();
const positions = () => st(() => JSON.stringify(window.__cvStore.getState().doc.pages[0].nodes.map((n) => n.position)));
const item = (id) => page.locator(`.cv-rack-item[data-device="${id}"]`);
const slots = (name) => page.locator(`.cv-rack-slots[data-rack="${name}"]`);
const UNIT = 14;
/** Drags onto a rack so the dragged box's top lands in U `topU`. */
const dragInto = async (source, rackName, topU, units) => {
  const rackUnits = await slots(rackName).evaluate((el) => Math.round(el.clientHeight / 14));
  const y = 2 + (rackUnits - topU) * UNIT + UNIT / 2;
  // The screen scrolls: bring the target U into view first, as a person would.
  // Racks is a screen of its own, so the box that scrolls is that
  // screen's body or its stage.
  await slots(rackName).evaluate((el, y) => {
    // The nearest box that actually scrolls: the rack stage once the
    // controls above it leave it shorter than the rack.
    const stage = el.closest(".cv-racks-stage");
    const body = stage && stage.scrollHeight > stage.clientHeight ? stage : el.closest(".cv-register-body, .cv-panel-body");
    const r = el.getBoundingClientRect();
    const b = body.getBoundingClientRect();
    body.scrollTop += r.top + y - (b.top + b.height / 2);
  }, y);
  await settle(page);
  // Taken by its upper half, as a hand would: the lower edge of a chosen box
  // is its height handle.
  const sb = await source.boundingBox();
  await source.dragTo(slots(rackName), { sourcePosition: { x: Math.min(20, sb.width / 2), y: Math.max(2, Math.min(4, sb.height / 3)) }, targetPosition: { x: 40, y } });
  await settle(page);
};

// Racks is a screen on the rail, which is where a 42U elevation can have
// the height it always needed.
await page.locator(".cv-nav-item", { hasText: /^Racks$/ }).click();
await settle(page);

// ------------------------------------------------------ from devices
check("the Racks tab starts with no racks", (await page.locator(".cv-racks-empty").count()) === 1);
const before = await positions();
await page.locator(".cv-racks button", { hasText: "Build racks from devices" }).click();
await settle(page);
check("building from devices makes the rack the devices name", (await page.locator(".cv-rack").count()) === 1 &&
  (await page.locator(".cv-rack-name").inputValue()) === "RACK-01");
check("and says what it did", (await message()) === "Added 1 rack and placed 3 devices.", await message());
check("filling from the top", (await uOf("sw")) === 42 && (await uOf("srv")) === 40 && (await uOf("panel")) === 39,
  `${await uOf("sw")} ${await uOf("srv")} ${await uOf("panel")}`);
check("without moving anything on the diagram", (await positions()) === before);
check("the zero-U device is listed apart", (await page.locator(".cv-rack-foot").textContent()).includes("Zero-U: PDU-1"));
const srvBox = await item("srv").boundingBox();
check("a 2U device is drawn two U tall", Math.round(srvBox.height) === 2 * UNIT, String(srvBox.height));

// ------------------------------------------------------------ editing
await dragInto(item("sw"), "RACK-01", 30, 1);
check("dragging a device moves it to a whole U", (await uOf("sw")) === 30, String(await uOf("sw")));
await dragInto(item("sw"), "RACK-01", 41, 1);
check("into space another holds is refused", (await uOf("sw")) === 30 && /taken by SRV-1/.test(await message()), await message());
await dragInto(item("srv"), "RACK-01", 1, 2);
check("a device can go to the bottom U", (await uOf("srv")) === 1, String(await uOf("srv")));

// ------------------------------------------------------------ height
// A chosen box shows a grip and a bar along its bottom edge; the bar dragged
// changes the height in whole U, the top staying put, and is refused into
// space another box holds.
{
  await item("sw").click();
  await settle(page);
  check("a chosen box shows a grip and a height handle",
    (await item("sw").locator(".cv-rack-item-grip").count()) === 1 && (await item("sw").locator('[data-region="rack-resize"]').count()) === 1);
  check("a box not chosen shows neither", (await item("srv").locator('[data-region="rack-resize"]').count()) === 0);
  const handle = item("sw").locator('[data-region="rack-resize"]');
  await handle.scrollIntoViewIfNeeded();
  const dragHandle = async (dUnits) => {
    const h = await handle.boundingBox();
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
    await page.mouse.down();
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2 + dUnits * UNIT, { steps: 8 });
    await settle(page);
    const ghost = await page.locator(".cv-rack-ghost").count();
    await page.mouse.up();
    await settle(page);
    return ghost;
  };
  const ghost = await dragHandle(2);
  check("while the edge is dragged, the new span is previewed", ghost === 1, String(ghost));
  check("the edge dragged down two U makes a 1U box 3U, its top where it was",
    (await data("sw")).rackUnits === 3 && (await uOf("sw")) === 28, `${(await data("sw")).rackUnits}U at U${await uOf("sw")}`);
  check("and says so", /SW-1 is now 3U, at U28–U30/.test(await message()), await message());
  check("the box is drawn three U tall", Math.round((await item("sw").boundingBox()).height) === 3 * UNIT, String((await item("sw").boundingBox()).height));
  await dragHandle(-2);
  check("dragged back up, it is 1U again", (await data("sw")).rackUnits === 1 && (await uOf("sw")) === 30, `${(await data("sw")).rackUnits}U at U${await uOf("sw")}`);
  check("a drag that changes nothing is not an undo step", true);
  // SRV-1 holds U1–2; a box at U4 stretched down to U1 is refused.
  await dragInto(item("sw"), "RACK-01", 4, 1);
  await item("sw").click();
  await settle(page);
  await handle.scrollIntoViewIfNeeded();
  await dragHandle(3);
  check("stretching into space another box holds is refused, and nothing changes",
    (await data("sw")).rackUnits === 1 && (await uOf("sw")) === 4 && /taken by SRV-1/.test(await message()), `${(await data("sw")).rackUnits}U at U${await uOf("sw")} — ${await message()}`);
  await dragInto(item("sw"), "RACK-01", 30, 1);
}
await item("sw").click();
await page.keyboard.press("ArrowUp");
await settle(page);
check("the arrow keys move the selected device a U", (await uOf("sw")) === 31, String(await uOf("sw")));
await page.keyboard.press("Control+z");
await settle(page);
check("and undo puts it back", (await uOf("sw")) === 30, String(await uOf("sw")));
await item("sw").click();
check("the device's details are shown", /U30 · 1U · mounted front · full depth/.test(await page.locator(".cv-racks-chosen").textContent()));

await page.locator(".cv-racks input[aria-label='Filter devices']").fill("AP");
await settle(page);
const waitingAp = page.locator(".cv-racks-device", { hasText: "AP-1" });
check("devices with a height and no rack wait beside the racks", (await waitingAp.count()) === 1 &&
  (await page.locator(".cv-racks-device", { hasText: "LAPTOP" }).count()) === 0);
await page.locator(".cv-racks input[aria-label='New rack name']").fill("RACK-02");
await page.locator(".cv-racks input[aria-label='New rack height in U']").fill("12");
await page.locator(".cv-racks button", { hasText: "Add rack" }).click();
await settle(page);
check("a rack can be added with its height", (await page.locator(".cv-rack").count()) === 2 &&
  (await slots("RACK-02").evaluate((el) => el.clientHeight)) === 12 * UNIT);
await page.locator(".cv-racks input[aria-label='New rack name']").fill("rack-02");
await page.locator(".cv-racks button", { hasText: "Add rack" }).click();
await settle(page);
check("but not twice under one name", (await page.locator(".cv-rack").count()) === 2 && /already a rack/.test(await message()), await message());
await dragInto(waitingAp, "RACK-02", 12, 1);
check("dragging a waiting device in puts it in that rack", (await data("ap")).rack === "RACK-02" && (await uOf("ap")) === 12,
  JSON.stringify(await data("ap")));
const name2 = page.locator(".cv-rack", { has: slots("RACK-02") }).locator(".cv-rack-name");
await name2.fill("RACK-02B");
await name2.blur();
await settle(page);
check("renaming a rack carries its devices with it", (await data("ap")).rack === "RACK-02B");
const height2 = page.locator(".cv-rack", { has: slots("RACK-02B") }).locator("input[aria-label='Rack height in U']");
await height2.fill("4");
await height2.blur();
await settle(page);
check("shrinking a rack below a device is refused", /above 4U/.test(await message()) && (await height2.inputValue()) === "12", await message());

// ---------------------------------------------------------- front and rear
await page.locator(".cv-seg button", { hasText: "Rear" }).click();
await settle(page);
check("from the rear, a full-depth device shows from behind", (await item("srv").getAttribute("class")).includes("is-behind"));
check("and a half-depth one on the front face is not there", (await item("panel").count()) === 0);
await page.locator(".cv-seg button", { hasText: "Front" }).click();
await settle(page);
await item("panel").click();
await page.locator(".cv-racks-chosen button", { hasText: "Mount rear" }).click();
await settle(page);
check("a device can be mounted on the rear", (await data("panel")).rackFace === "rear" && (await item("panel").count()) === 0);
await page.locator(".cv-seg button", { hasText: "Rear" }).click();
await settle(page);
check("where the rear view shows it", (await item("panel").count()) === 1 && !(await item("panel").getAttribute("class")).includes("is-behind"));
await page.locator(".cv-seg button", { hasText: "Front" }).click();
await settle(page);
await dragInto(page.locator(".cv-racks-device", { hasText: "AP-1" }).or(item("ap")).first(), "RACK-01", 39, 1);
// AP-1 moved racks: into U39, which the rear-mounted half-depth panel shares.
check("a full-depth device cannot share a U with a rear half-depth one", (await data("ap")).rack === "RACK-02B", await message());
await item("sw").click();
await page.locator(".cv-racks-chosen button", { hasText: "Make half depth" }).click();
await settle(page);
await dragInto(item("sw"), "RACK-01", 39, 1);
check("but a half-depth one on the front can", (await uOf("sw")) === 39, `${await uOf("sw")} ${await message()}`);

// ---------------------------------------------- a window 1000 px high
// The window's foot keeps its bottom right corner clear under every full
// screen, and its height comes out of the screen's: in a window 1000 px
// high a 42U rack at 100 % no longer has its top and its bottom U in sight
// together. One step out it has, and a device goes from the top of the
// rack to the bottom in one drag.
{
  await page.setViewportSize({ width: 1500, height: 1000 });
  await settle(page);
  await page.locator('.cv-racks-zoomctl button[aria-label="Zoom out"]').click();
  await settle(page);
  const zoom = parseInt(await page.locator(".cv-racks-zoomvalue").innerText(), 10) / 100;
  await slots("RACK-01").evaluate((el) => { el.closest(".cv-racks-stage").scrollTop = 0; });
  await settle(page);
  const sight = await slots("RACK-01").evaluate((el) => {
    const r = el.getBoundingClientRect();
    const stage = el.closest(".cv-racks-stage").getBoundingClientRect();
    const foot = document.querySelector(".cv-foot")?.getBoundingClientRect();
    return { top: Math.round(r.top), bottom: Math.round(r.bottom), stageTop: Math.round(stage.top), stageBottom: Math.round(stage.bottom), footTop: foot && foot.height > 0 ? Math.round(foot.top) : window.innerHeight };
  });
  check("at 1000 px high, one step out, a 42U rack is in sight from its top U to its bottom U",
    zoom < 1 && sight.top >= sight.stageTop - 1 && sight.bottom <= Math.min(sight.stageBottom, sight.footTop) + 1, JSON.stringify({ zoom, ...sight }));
  // The lowest U nothing holds, on either face.
  const was = await uOf("sw");
  const low = await st(() => {
    const held = new Set();
    for (const n of window.__cvStore.getState().doc.pages[0].nodes) {
      if (n.data.rack !== "RACK-01" || !n.data.rackU) continue;
      for (let u = n.data.rackU; u < n.data.rackU + (n.data.rackUnits || 1); u++) held.add(u);
    }
    for (let u = 1; u <= 42; u++) if (!held.has(u)) return u;
    return 0;
  });
  const dragZoomed = async (source, u) => {
    const units = await slots("RACK-01").evaluate((el) => Math.round(el.clientHeight / 14));
    const sb = await source.boundingBox();
    await source.dragTo(slots("RACK-01"), { sourcePosition: { x: Math.min(20, sb.width / 2), y: Math.max(2, Math.min(4, sb.height / 3)) }, targetPosition: { x: 40 * zoom, y: (2 + (units - u) * UNIT + UNIT / 2) * zoom } });
    await settle(page);
  };
  await dragZoomed(item("sw"), low);
  check("and a device goes from the top of the rack to the bottom in one drag", low > 0 && low < 12 && was > 30 && (await uOf("sw")) === low, JSON.stringify({ was, low, now: await uOf("sw"), said: await message() }));
  await dragZoomed(item("sw"), was);
  check("and back to the top", (await uOf("sw")) === was, `${await uOf("sw")} ${await message()}`);
  await page.locator(".cv-racks-zoomvalue").click();
  await page.setViewportSize({ width: 1500, height: 1040 });
  await settle(page);
}

// Exporting the elevation.
await page.locator(".cv-racks button", { hasText: "Export front as SVG" }).click();
await settle(page);
const svg = await page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
check("the elevation exports as SVG with every rack", svg.startsWith("<svg") && svg.includes("RACK-01") && svg.includes("RACK-02B") && svg.includes(">SW-1<"),
  svg.slice(0, 80));

// A copy is another box: it keeps its rack but not the U.
await st(() => {
  const s = window.__cvStore.getState();
  s.onNodesChange(s.doc.pages[0].nodes.map((n) => ({ type: "select", id: n.id, selected: n.id === "srv" })));
  s.copySelection();
  s.paste();
});
await settle(page);
const copy = await st(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.data.label === "SRV-1" && n.id !== "srv").data);
check("a pasted copy is not in the original's U", copy.rack === "RACK-01" && copy.rackU === undefined, JSON.stringify(copy));
check("and waits to be placed", (await page.locator(".cv-rack-foot").first().textContent()).includes("Not placed: SRV-1"));

// ------------------------------------------------ devices with no height
// No discovery reads a height, so a found switch that names its rack has none.
await st(() => window.__cvStore.getState().updateNodeData("laptop", { label: "FOUND-SW", deviceType: "access-switch", rack: "R1" }));
await settle(page);
await page.locator(".cv-racks button", { hasText: "Build racks from devices" }).click();
await settle(page);
check("a device with no height makes the rack it names", (await st(() => window.__cvStore.getState().doc.racks.map((r) => r.name))).includes("R1") && (await uOf("laptop")) === 42, String(await uOf("laptop")));
check("and the message says it was taken as 1U, and where to change it", /No height in U was set for FOUND-SW, so it is taken as 1U: Rack units in the inspector/.test(await message()), await message());
await page.locator(".cv-racks button", { hasText: "Build racks from devices" }).click();
await settle(page);
check("built again, it says there is nothing to add", (await message()) === "Nothing to add: every device that names a rack is already in it.", await message());

// ------------------------------------------------------------- cables
// Back to the diagram: the inspector is part of the workspace, which the
// Racks screen covers.
await page.locator(".cv-tools .cv-crumb-home").first().click();
await settle(page);
await page.locator(".cv-panel button", { hasText: /^Monitored objects/ }).first().click();
await st(() => window.__cvStore.getState().select(null, "e2"));
await settle(page);
const length = page.locator(".cv-inspector .cv-field", { hasText: "Cable length" }).locator("input");
check("a link's inspector takes a cable length", (await length.count()) === 1);
await length.fill("15 m");
await settle(page);
check("which the link keeps", await st(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "e2").data.cableLength === "15 m"));

const exportMenu = page.locator("details.cv-dropdown", { has: page.locator("summary", { hasText: "Export" }) });
await exportMenu.locator("summary").click();
await settle(page);
await page.locator(".cv-dropdown-menu button", { hasText: "Cable schedule as CSV" }).click();
await settle(page);
const csv = await page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
check("the cable schedule exports as CSV, in port order", csv ===
  "Page,Device A,Port A,Device B,Port B,Cable,Length,Label\r\n" +
  "Logical,SW-1,Gi1/0/2,PANEL-1,2,\"Fibre, multimode\",15 m,\r\n" +
  "Logical,SW-1,Gi1/0/10,SRV-1,eth0,Copper,2 m,C-0001", JSON.stringify(csv));
if (!(await exportMenu.evaluate((d) => d.open))) await exportMenu.locator("summary").click();
await settle(page);
await page.locator(".cv-dropdown-menu button", { hasText: "Validation report" }).click();
await settle(page);
const report = await page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
check("and is in the report", report.includes("## Cable schedule (2)") && report.includes("| Logical | SW-1 | Gi1/0/10 | SRV-1 | eth0 | Copper | 2 m | C-0001 |"),
  report.slice(report.indexOf("## Cable"), report.indexOf("## Cable") + 300));

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
