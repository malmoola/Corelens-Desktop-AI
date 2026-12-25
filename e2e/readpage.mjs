// Reading a page: what the filter fades and says, the colours of the kinds
// of device and their key, the dark panels beside a white page, the ground
// kept with the project, the fields of a section, a page of thirty devices
// fitted, Blueprint Classic's key and title block clear of the drawing, the
// racks' list, Undo after work on another screen, and the new-project
// dialog. Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/readpage.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, y, deviceType, over = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, rackUnits: 1, ...over },
});
const link = (id, source, target, s, t, label = "") => ({
  id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: {
    sourcePortLabel: s, targetPortLabel: t, label, pathType: "bezier", direction: "none",
    width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid",
    healthRule: { type: "manual", manualStatus: "unknown" },
  },
});
const nodesOf = (p) => {
  const zone = dev(`${p}zone`, "Users west", -20, 600, "zone", { boundaryKind: "vlan", boundaryId: "20", rackUnits: undefined });
  return [
    { ...zone, width: 1000, height: 180 },
    dev(`${p}r1`, "EDGE-R1", 1000, 0, "router"), dev(`${p}fw`, "FW-1", 1200, 0, "firewall"),
    dev(`${p}core`, "CORE-1", 1100, 200, "core-switch"),
    dev(`${p}d1`, "DIST-1", 460, 400, "distribution-switch"), dev(`${p}d2`, "DIST-2", 1660, 400, "distribution-switch"),
    ...Array.from({ length: 8 }, (_, i) => dev(`${p}a${i}`, `ACC-${i + 1}`, i * 125, 640, "access-switch")),
    ...Array.from({ length: 7 }, (_, i) => dev(`${p}b${i}`, `BCC-${i + 1}`, 1240 + i * 125, 640, i === 6 ? "vm-host" : "access-switch")),
    dev(`${p}ap`, "AP-1", 0, 860, "access-point", { rackUnits: undefined }), dev(`${p}cam`, "CAM-1", 200, 860, "camera", { rackUnits: undefined }),
    dev(`${p}wlc`, "WLC-1", 1400, 200, "wireless-controller"), dev(`${p}isp`, "ISP-A", 800, 0, "internet", { rackUnits: undefined }),
  ];
};
const edgesOf = (p) => [
  link(`${p}e1`, `${p}r1`, `${p}core`, "Gi0/0", "Te1/0/1", "10 Gb"), link(`${p}e2`, `${p}fw`, `${p}core`, "port1", "Te1/0/2"),
  link(`${p}e3`, `${p}core`, `${p}d1`, "Te1/0/3", "Te1/1/1"), link(`${p}e4`, `${p}core`, `${p}d2`, "Te1/0/4", "Te1/1/1"),
  ...Array.from({ length: 8 }, (_, i) => link(`${p}ea${i}`, `${p}d1`, `${p}a${i}`, `Gi1/0/${i + 1}`, "Gi1/0/49")),
  ...Array.from({ length: 7 }, (_, i) => link(`${p}eb${i}`, `${p}d2`, `${p}b${i}`, `Gi1/0/${i + 1}`, "Gi1/0/49")),
];
const project = {
  meta: { id: "rd", name: "Reading a page", customer: "Example Customer", site: "", ticket: "", engineer: "An Engineer", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    racks: [{ id: "rk", name: "R1", units: 42, items: [] }],
    pages: [
      { id: "p1", name: "Head office", canvas: { sheet: false }, nodes: nodesOf("m-"), edges: edgesOf("m-") },
      { id: "p2", name: "Head office copy", canvas: { sheet: false }, nodes: nodesOf("c-").slice(0, 8), edges: [] },
      { id: "p3", name: "One", canvas: {}, nodes: [], edges: [] },
    ],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
await page.addInitScript(({ p }) => {
  // What was saved last is what is read, over a reload as well.
  const kept = () => JSON.parse(sessionStorage.getItem("saved") ?? "null") ?? p;
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      (window.__calls ??= []).push(cmd);
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const m = kept().meta;
      const meta = { id: m.id, name: m.name, customer: m.customer, site: "", ticket: "", engineer: m.engineer, description: "", created_at: m.createdAt, updated_at: m.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: kept().document });
      if (cmd === "save_project") {
        const doc = args.document ?? args.package?.document ?? args.pkg?.document ?? args.input?.document;
        window.__savedArgs = Object.keys(args);
        if (doc) sessionStorage.setItem("saved", JSON.stringify({ meta: m, document: doc }));
        return Promise.resolve(meta);
      }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "false" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
const st = (fn, arg) => page.evaluate(fn, arg);
const open = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await st(() => window.__cvStore.getState().openProject("rd"));
  await page.waitForSelector(".react-flow__node");
  await settle(page);
};
const shot = async (name) => { if (process.env.SHOT_DIR) await page.screenshot({ path: `${process.env.SHOT_DIR}/readpage-${name}.png` }); };
const box = (sel) => page.locator(sel).first().boundingBox();
await open();

// ------------------------------------------------------------- the filter
{
  // Beside a dock down the right the strip runs on to further rows.
  await st(() => { const s = window.__cvStore.getState(); s.setPanelOpen(true); s.setDockTab("crawl"); });
  await settle(page);
  const side = page.locator('[data-region="dock-side"], .cv-dock-side').first();
  if (await side.count()) { await side.click(); await settle(page); }
  const filter = page.locator(".cv-filter-menu");
  for (const [w, h] of [[1280, 800], [1440, 900]]) {
    await page.setViewportSize({ width: w, height: h });
    await settle(page);
    const rows = Math.round((await box(".cv-canvas-tools")).height / 38);
    await filter.locator("summary").click();
    await settle(page);
    const m = await st(() => {
      const menu = document.querySelector(".cv-filter-menu .cv-dropdown-menu");
      const clear = [...menu.querySelectorAll("button")].pop();
      const top = menu.scrollTop;
      const seen = clear.getBoundingClientRect();
      menu.scrollTop = menu.scrollHeight;
      const end = clear.getBoundingClientRect();
      menu.scrollTop = top;
      return { bottom: menu.getBoundingClientRect().bottom, seen: seen.bottom, end: end.bottom, vh: innerHeight };
    });
    check(`at ${w}x${h}, the Filter panel under a strip of ${rows} row${rows === 1 ? "" : "s"} ends in the window`, m.bottom <= m.vh, JSON.stringify(m));
    check("…with Clear the filter in sight before and after it is scrolled", m.seen <= Math.min(m.vh, m.bottom) + 1 && m.end <= m.vh, JSON.stringify(m));
    await page.keyboard.press("Escape");
    await settle(page);
  }
  if (await side.count()) { await side.click(); await settle(page); }
  await st(() => window.__cvStore.getState().setPanelOpen(false));
  await settle(page);

  await st(() => window.__cvStore.getState().setCanvasFilter({ types: ["router"] }));
  await settle(page);
  const inks = await st(() => {
    const at = (sel) => [...document.querySelectorAll(sel)].map((e) => Number(getComputedStyle(e).opacity));
    return { chips: at(".cv-edge-port"), centre: at(".cv-edge-center"), lines: at(".react-flow__edge").length, dimmed: document.querySelectorAll(".react-flow__edge.is-dimmed").length };
  });
  check("(every link of the page is faded: one router matches)", inks.dimmed === inks.lines && inks.chips.length > 8 && inks.centre.length === 1, JSON.stringify(inks));
  check("what is written on a faded link fades with it", [...inks.chips, ...inks.centre].every((o) => o <= 0.3), JSON.stringify(inks));
  const types = page.locator(".cv-type-filter > summary");
  check("the rest being faint, Types says dimmed and not hidden", /dimmed/.test(await types.textContent()) && !/hidden/.test(await types.textContent()), await types.textContent());
  const facts = page.locator(".cv-diagram-facts");
  check("one type is one type", /1 type\b/.test(await facts.innerText()), (await facts.innerText()).replace(/\s+/g, " "));
  const words = () => page.locator(".cv-filter-menu .cv-dropdown-menu > .cv-help").first().textContent();
  check("the panel says what does not match is dimmed", /dimmed, not hidden/.test(await words()), await words());
  await st(() => window.__cvStore.getState().setCanvasFilter({ types: ["router"], hide: true }));
  await settle(page);
  check("and, with Hide ticked, that it is hidden", /hidden/.test(await words()) && !/not hidden/.test(await words()), await words());
  check("as Types does", /hidden/.test(await types.textContent()), await types.textContent());
  // A text drawn about the devices is not one of them, nor is the section.
  await st(() => window.__cvStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, i) => (i ? p : { ...p, nodes: [...p.nodes, { id: "m-text", type: "device", position: { x: 1700, y: 0 }, width: 160, height: 40, data: { label: "Cutover on Saturday", deviceType: "text", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } }] })) } })));
  await settle(page);
  const said = {
    types: await types.textContent(), filter: await page.locator(".cv-filter-menu > summary").textContent(),
    panel: await page.locator(".cv-filter-menu .cv-dropdown-menu > .cv-help").last().textContent(), pill: await page.locator(".cv-dim-chip").textContent(),
  };
  check("Types, Filter, its panel and the line on the canvas say one count, of devices, and shown where the rest is hidden",
    /^23 hidden$/.test(said.types) && /23 hidden$/.test(said.filter) && /^23 of 24 devices/.test(said.panel) && /Filtered · 1 of 24 devices shown/.test(said.pill), JSON.stringify(said));
  await st(() => window.__cvStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, i) => (i ? p : { ...p, nodes: p.nodes.filter((n) => n.id !== "m-text") })) } })));
  await st(() => window.__cvStore.getState().setCanvasFilter(null));
  await settle(page);
  check("the filter cleared, the labels are at full strength", (await st(() => [...document.querySelectorAll(".cv-edge-port")].every((e) => getComputedStyle(e).opacity === "1"))));
}

// ------------------------------------------------------------- the kinds of device
{
  await st(() => window.__cvStore.getState().setCanvas({ colourBy: "role" }));
  await settle(page);
  const key = await page.locator('[data-region="legend"] > .cv-legend-items .cv-legend-item').evaluateAll((els) => els.map((e) => ({
    name: e.querySelector(".cv-legend-key").textContent, colour: getComputedStyle(e.querySelector("i")).backgroundColor,
  })));
  check("each kind of device has its own colour in the key", key.length === 10 && new Set(key.map((k) => k.colour)).size === key.length, JSON.stringify(key));
  check("…named as in the shapes panel", key.some((k) => k.name === "Wireless AP") && key.some((k) => k.name === "VM host") && !key.some((k) => /-/.test(k.name)), key.map((k) => k.name).join(" | "));
  check("…and the section is not one of them", !key.some((k) => /section|zone/i.test(k.name)), key.map((k) => k.name).join(" | "));
  await shot("kinds");
  // On white the colours are the ones made for white, and the key is a dark
  // panel still: each swatch stands on a rim of the page.
  const ground = await st(() => window.__cvStore.getState().settings.ground);
  await st(() => window.__cvStore.getState().setGround("light"));
  await settle(page);
  const rims = await page.locator('[data-region="legend"] .cv-legend-item i').evaluateAll((els) => els.map((e) => {
    const lum = (c) => { const [r, g, b] = c.match(/[\d.]+/g).map((v) => { const x = Number(v) / 255; return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
    const cs = getComputedStyle(e);
    const rim = /rgb\([^)]*\)/.exec(cs.boxShadow)?.[0];
    if (!rim) return 0;
    const [a, b] = [lum(cs.backgroundColor), lum(rim)];
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  }));
  check("on white, each swatch of the key can be told from what it stands on", rims.length >= 10 && rims.every((c) => c >= 3), JSON.stringify(rims.map((c) => Math.round(c * 10) / 10)));
  await shot("kinds-white");
  await st((g) => window.__cvStore.getState().setGround(g), ground);
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "blueprint-classic" }));
  await settle(page);
  check("Blueprint Classic draws devices in its own colours, and lists no others", (await page.locator('[data-region="legend"] > .cv-legend-items').count()) === 0);
  check("and its menu says so", (await page.locator('.cv-colour-menu [data-region="colour-role"]').isDisabled()) && /own colours/.test(await page.locator(".cv-colour-menu .cv-dropdown-menu").textContent()));
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "standard" }));
  await settle(page);
  check("back in the standard look the key is there again", (await page.locator('[data-region="legend"] > .cv-legend-items .cv-legend-item').count()) === 10);
  await st(() => window.__cvStore.getState().setCanvas({ colourBy: "health" }));
  await settle(page);
}

// ------------------------------------------------------------- a section's fields
{
  await st(() => window.__cvStore.getState().selectOnly("m-zone", null));
  await settle(page);
  const insp = page.locator(".cv-inspector");
  const fields = async () => (await insp.locator(".cv-field > span:first-child, .cv-field-label").allInnerTexts()).map((s) => s.trim());
  const zone = await fields();
  const device = /Vendor|Model|Rack|Hostname|Serial|Asset|MAC|Software|Log in|SNMP|Show commands|Role|Glyph|Open ports|Found by/;
  check("a VLAN boundary has no field of a device", !zone.some((f) => device.test(f)) && (await insp.locator(".cv-cred-overrides").count()) === 0, zone.join(" | "));
  check("…and the ones an area has", ["Display name", "Boundary", "Identifier", "Kind", "Background", "Border"].every((f) => zone.some((z) => z.startsWith(f))), zone.join(" | "));
  await shot("section");
  await st(() => window.__cvStore.getState().selectOnly("m-r1", null));
  await st(() => window.__cvStore.getState().setInspectorTab("identity"));
  await settle(page);
  const router = await fields();
  await st(() => window.__cvStore.getState().setInspectorTab("notes"));
  await settle(page);
  const fits = await insp.locator(".cv-attachment-new input").evaluateAll((els) => els.map((e) => {
    const cs = getComputedStyle(e);
    const c = document.createElement("canvas").getContext("2d");
    c.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    return { text: e.placeholder, room: Math.round(e.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight) - c.measureText(e.placeholder).width) };
  }));
  check("an attachment's two fields show the whole of what they ask for", fits.length === 2 && fits.every((f) => f.room >= 0), JSON.stringify(fits));
  await st(() => window.__cvStore.getState().setInspectorTab("identity"));
  await settle(page);
  check("a device keeps all of its own", ["Vendor", "Model", "Hostname", "Serial number", "Show commands"].every((f) => router.some((z) => z.startsWith(f))), router.join(" | "));
  // A shape that was told one thing about a device: cleared, the field stays
  // under the cursor for what is typed next, and goes with the selection.
  await st(() => window.__cvStore.getState().editNodeData("m-zone", { vendor: "Example Networks" }));
  await st(() => window.__cvStore.getState().selectOnly("m-zone", null));
  await settle(page);
  const vendor = insp.locator(".cv-field", { hasText: /^Vendor/ }).locator("input").first();
  await vendor.click();
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Delete");
  await settle(page);
  await page.keyboard.type("Other");
  await settle(page);
  const typed = await st(() => window.__cvStore.getState().doc.pages.flatMap((p) => p.nodes).find((n) => n.id === "m-zone").data.vendor);
  check("the last device field of a shape is cleared and typed again without going away", typed === "Other", String(typed));
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Delete");
  await st(() => window.__cvStore.getState().selectOnly("m-r1", null));
  await settle(page);
  await st(() => window.__cvStore.getState().selectOnly("m-zone", null));
  await settle(page);
  check("…and left empty it is gone the next time the shape is selected", !(await fields()).some((f) => /^Vendor/.test(f)));
  await st(() => window.__cvStore.getState().selectNone());
  await settle(page);
}

// ------------------------------------------------------------- the white ground
{
  const icons = () => page.locator(".cv-palette .cv-palette-icon").evaluateAll((els) => els.map((e) => getComputedStyle(e).color).join(" "));
  const racked = async () => {
    await st(() => window.__cvStore.getState().setToolsOpen(true, "racks"));
    await settle(page);
    const c = await page.locator(".cv-racks-device-glyph").evaluateAll((els) => els.map((e) => getComputedStyle(e).color).join(" "));
    await st(() => window.__cvStore.getState().setToolsOpen(false));
    await settle(page);
    return c;
  };
  // With no rack there is nothing to name, and it is not a dash.
  const kept = await st(() => window.__cvStore.getState().doc.racks);
  await st(() => { window.__cvStore.setState((s) => ({ doc: { ...s.doc, racks: [] } })); window.__cvStore.getState().setToolsOpen(true, "racks"); });
  await settle(page);
  const hint = await page.locator(".cv-racks-side-head + .cv-help").first().textContent();
  check("with no rack yet, the parts say to add one first", /^Add a rack first/.test(hint) && !/add to —/.test(hint), hint);
  await st((racks) => { window.__cvStore.setState((s) => ({ doc: { ...s.doc, racks } })); window.__cvStore.getState().setToolsOpen(false); }, kept);
  await settle(page);
  const dark = [await icons(), await racked()];
  await page.locator('[data-region="ground-toggle"]').click();
  await settle(page);
  check("(the page is white)", await st(() => document.querySelector(".cv-app").classList.contains("is-light")));
  const light = [await icons(), await racked()];
  check("beside a white page the shapes panel keeps the colours of a dark panel", dark[0].length > 100 && light[0] === dark[0], light[0].slice(0, 120));
  check("and so does the racks' list", dark[1].length > 100 && light[1] === dark[1], light[1].slice(0, 120));
  await shot("white");
  await st(() => window.__cvStore.getState().saveProject());
  await settle(page);
  await open();
  check("the white ground is there when the project is opened again", await st(() => document.querySelector(".cv-app").classList.contains("is-light")), JSON.stringify(await st(() => ({ saved: JSON.parse(sessionStorage.getItem("saved") ?? "{}")?.document?.ground, args: window.__savedArgs }))));
  await page.locator('[data-region="ground-toggle"]').click();
  await settle(page);
}

// ------------------------------------------------------------- fitted
{
  await page.setViewportSize({ width: 1180, height: 760 });
  await settle(page);
  await page.locator('[data-region="fit-view"]').click();
  await settle(page);
  await page.waitForTimeout(300);
  const zoom = () => st(() => new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a);
  const chips = () => page.locator('[data-region="cluster-chip"]').count();
  check("(fitted, the page of twenty-four is under 40 %)", (await zoom()) < 0.4, String(await zoom()));
  check("fitted, an ordinary page is drawn whole, no fan folded", (await chips()) === 0, `${await chips()} chips`);
  // The names are what matters most, and were the smaller of the two.
  const type = () => st(() => {
    const px = (sel) => [...document.querySelectorAll(sel)].map((e) => parseFloat(getComputedStyle(e).fontSize));
    const names = [...document.querySelectorAll(".cv-glyph-label")].map((e) => e.getBoundingClientRect());
    let over = 0;
    names.forEach((a, i) => names.slice(i + 1).forEach((b) => { if (a.right > b.left + 0.5 && b.right > a.left + 0.5 && a.bottom > b.top + 0.5 && b.bottom > a.top + 0.5) over += 1; }));
    return { name: Math.min(...px(".cv-glyph-label")), port: Math.max(...px(".cv-edge-port")), over };
  });
  const fittedType = await type();
  check("a device's name is written as large as the ports beside it, and on no other name", fittedType.name >= fittedType.port && fittedType.name > 12 && fittedType.over === 0, JSON.stringify(fittedType));
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "blueprint-classic" }));
  await settle(page);
  const art = await st(() => [...document.querySelectorAll("[data-bp-kind] g, [data-bp-kind]")].map((e) => getComputedStyle(e).shapeRendering));
  check("Blueprint Classic smooths its art below its own size, where a hard line drops out", art.length > 20 && !art.some((r) => /crisp/i.test(r)), JSON.stringify([...new Set(art)]));
  const captions = await st(() => [...document.querySelectorAll(".cv-zone .cv-node-label")].map((c) => {
    const a = c.getBoundingClientRect();
    return { text: c.textContent, over: [...document.querySelectorAll(".cv-glyph-label, .cv-glyph-art")].filter((e) => { const b = e.getBoundingClientRect(); return a.right > b.left && b.right > a.left && a.bottom > b.top && b.bottom > a.top; }).length };
  }));
  check("an area's caption is written over no device and no name", captions.length === 1 && captions[0].over === 0, JSON.stringify(captions));
  // With the title block on, Fit goes further out to leave it the foot of the
  // canvas, on a low window past where a page like this one folds.
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "blueprint-classic" }));
  await settle(page);
  // Wide enough for the height to be what fits.
  const low = [];
  for (const height of [600, 580, 560, 540]) {
    await page.setViewportSize({ width: 1500, height });
    await settle(page);
    await page.locator('[data-region="fit-view"]').click();
    await settle(page);
    await page.waitForTimeout(300);
    low.push({ height, zoom: Math.round((await zoom()) * 1000) / 1000, chips: await chips() });
  }
  const between = low.filter((l) => l.zoom >= 0.262 && l.zoom < 0.3);
  check("with the title block on, a low window's Fit folds no fan either", between.length > 0 && between.every((l) => l.chips === 0), JSON.stringify(low));
  await page.setViewportSize({ width: 1180, height: 760 });
  await settle(page);
  await page.locator('[data-region="fit-view"]').click();
  await settle(page);
  // Further out than that, on purpose, they fold; and the key stands under
  // the line that says so.
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "blueprint-classic" }));
  await settle(page);
  for (let i = 0; i < 6 && (await chips()) === 0; i += 1) { await page.keyboard.press("Control+-"); await settle(page); await page.waitForTimeout(200); }
  check("zoomed out past it, the fans fold", (await chips()) === 2, `${await chips()} at ${await zoom()}`);
  const a = await box('[data-region="canvas-crumbs"]');
  const b = await box('[data-region="legend"]');
  check("Blueprint Classic's key does not lie over the breadcrumb", a && b && (b.y >= a.y + a.height || b.x >= a.x + a.width), JSON.stringify([a, b]));
  await shot("folded");
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "standard" }));
  await settle(page);
}

// ------------------------------------------------------------- the title block
{
  await page.setViewportSize({ width: 1440, height: 900 });
  await st(() => window.__cvStore.getState().setActivePage("p3"));
  await st(() => {
    // Seven devices in three tiers, filling a window at more than their size.
    const s = window.__cvStore.getState();
    const at = [[200, 0], [380, 0], [200, 240], [380, 240], [110, 480], [290, 480], [470, 480]];
    s.setCanvas({ sheet: false });
    at.forEach(([x, y], i) => s.addNode({ id: `t${i}`, type: "device", position: { x, y }, width: 76, height: 76, data: { label: `TIER-${i}`, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } }));
    s.requestFit();
  });
  await settle(page);
  await page.locator('[data-region="fit-view"]').click();
  await settle(page);
  const clear = async () => st(() => {
    const block = document.querySelector('[data-region="bp-title-block"]').getBoundingClientRect();
    const over = [...document.querySelectorAll(".react-flow__node .cv-glyph-label, .react-flow__node .cv-glyph-node, .react-flow__node [data-bp-kind]")].filter((e) => {
      const r = e.getBoundingClientRect();
      return r.width > 0 && r.left < block.right && r.right > block.left && r.top < block.bottom && r.bottom > block.top;
    });
    return { over: over.length, block: [block.left, block.top, block.right, block.bottom].map(Math.round), all: [...document.querySelectorAll(".react-flow__node")].filter((n) => { const r = n.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; }).length };
  });
  await page.locator('[data-region="theme-toggle"]').click();
  await settle(page);
  await page.waitForTimeout(400);
  const pressed = await clear();
  await shot("titled");
  check("pressing Blueprint Classic leaves the title block clear of the drawing", pressed.over === 0 && pressed.all === 7, JSON.stringify(pressed));
  await page.locator('[data-region="fit-view"]').click();
  await settle(page);
  const fitted = await clear();
  check("and so does Fit view with it on", fitted.over === 0 && fitted.all === 7, JSON.stringify(fitted));
  await st(() => window.__cvStore.getState().setSettings({ canvasTheme: "standard" }));
  await settle(page);
}

// ------------------------------------------------------------- the racks, and undoing work there
{
  await st(() => window.__cvStore.getState().setActivePage("p1"));
  await st(() => window.__cvStore.getState().setToolsOpen(true, "racks"));
  await settle(page);
  const rows = await page.locator(".cv-racks-device-name").allInnerTexts();
  const named = (n) => rows.filter((r) => r.split(/\n/)[0].trim() === n).map((r) => r.replace(/\s*\n\s*/g, " / "));
  check("a device whose name is on two pages is listed with each one's page", named("EDGE-R1").length === 2 && named("EDGE-R1").some((r) => /Head office$/.test(r)) && named("EDGE-R1").some((r) => /Head office copy$/.test(r)), JSON.stringify(named("EDGE-R1")));
  check("and one on a single page as it was", named("BCC-1").join() === "BCC-1", JSON.stringify(named("BCC-1")));
  const lines = await st(() => {
    const s = getComputedStyle(document.querySelector(".cv-rack-slots"));
    return { image: s.backgroundImage, size: s.backgroundSize, repeat: s.backgroundRepeat };
  });
  check("the lines between units are one unit repeated, so each is drawn alike", /^100% 14px/.test(lines.size) && !/repeating/.test(lines.image), JSON.stringify(lines));
  await shot("racks");
  await st(() => { window.__cvStore.getState().placeInRack("m-core", "rk", 40); });
  await st(() => window.__cvStore.getState().setToolsOpen(false));
  await settle(page);
  await st(() => window.__cvStore.getState().setStatusMessage(null));
  await page.locator('[data-region="undo"]').click();
  await settle(page);
  const said = await st(() => window.__cvStore.getState().statusMessage);
  check("Undo on the diagram says what it took back in the racks", /Racks/.test(said ?? "") && /CORE-1/.test(said ?? ""), String(said));
}

// ------------------------------------------------------------- small things
{
  await st(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await page.locator('[data-action="new-project"], button:has-text("New project"), button:has-text("Create project")').first().click();
  await settle(page);
  const dialog = page.locator('.cv-modal[role="dialog"]');
  await dialog.locator("input").first().fill("By the keyboard");
  await page.keyboard.press("Enter");
  await settle(page);
  check("Enter in the project's name creates it", (await dialog.count()) === 0 && (await st(() => window.__cvStore.getState().meta?.name)) === "By the keyboard", String(await st(() => window.__cvStore.getState().meta?.name)));
  if ((await dialog.count()) > 0) { await dialog.locator('[data-action="project-create"]').click(); await settle(page); }
  await st(() => window.__cvStore.getState().addNode({ id: "only", type: "device", position: { x: 100, y: 100 }, width: 76, height: 76, data: { label: "ONLY-1", deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } }));
  await st(() => window.__cvStore.getState().selectNone());
  await settle(page);
  const drawn = (await page.locator(".cv-diagram-facts").innerText()).replace(/\s+/g, " ");
  check("one device is one device", /1 device ·/.test(drawn) && /0 links/.test(drawn), drawn);
}

await browser.close();
if (failures) { console.log(`\n${failures} failed`); process.exit(1); }
console.log("\nall ok");
