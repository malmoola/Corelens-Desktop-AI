// A name or a value can be read where there is little room for it: the
// page tabs of a project with many pages, the address and check fields of
// the inspector, the rail's labels; and a field that cannot show all of
// what it holds says the rest when pointed at.
//
//     npm run dev            # in another terminal
//     node e2e/readable.mjs
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// Nineteen pages, named the way a set of drawings is: a number, then what
// the page is.
const TITLES = ["Index", "Physical topology", "Spine and leaf", "VXLAN overlay", "Border leaves", "Routing underlay", "Routing overlay", "Transit to the core",
  "VRF tenants", "VLAN to VNI map", "Firewalls", "Tenant gateways", "Internet edge", "Fabric management", "Failure domains", "Failover paths",
  "Data centre two", "External peers", "As built"];
const canvas = { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const pages = TITLES.map((title, i) => ({
  id: `p${i}`, name: `${String(i).padStart(2, "0")} · ${title}`, canvas,
  nodes: i === 0 ? [{ id: "n1", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
    data: { label: "CHASSIS-EXAMPLE", deviceType: "access-switch", tags: [], addresses: [{ id: "a1", label: "Discovered", address: "198.51.100.100", isPrimary: true }], locked: false, maintenance: false, showDetails: true } }] : [],
  edges: [],
}));
const project = {
  meta: { id: "readable", name: "Readable", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: { activePageId: "p1", probes: [], pages },
};

const browser = await chromium.launch();
// The size of the window this was reported at.
const page = await (await browser.newContext({ viewport: { width: 1560, height: 880 } })).newPage();
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      // The project's workspace, for the sign the top bar has of it.
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [], placement: {} });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "ai_settings") return Promise.resolve(null);
      // A copy on trial: the top bar says how many days are left, as it
      // does on a new install.
      if (cmd === "licence_status") return Promise.resolve({ readOnly: false, daysLeft: 14, trialEnds: "2026-12-31", state: "trial", customer: null, licenceId: null, expiry: null, seats: null, features: [], problem: null, problemKind: null, problemExpiry: null, requestCode: "EXAMPLE-REQUEST", machineProblem: null, clockBack: false });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "save_project") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);

// --------------------------------------------------------- the page tabs
// What each tab shows of its name, and what it says when pointed at.
const tabs = () => st(() => {
  const strip = document.querySelector(".cv-page-tabs-scroll").getBoundingClientRect();
  return [...document.querySelectorAll(".cv-page-tab")].map((tab) => {
    const label = tab.querySelector(".cv-page-tab-name");
    const r = tab.getBoundingClientRect();
    // How wide the first twelve characters of the name are, in the tab's own type.
    const cs = getComputedStyle(label);
    const ctx = document.createElement("canvas").getContext("2d");
    ctx.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    return {
      name: label.textContent, active: tab.classList.contains("is-active"),
      whole: label.scrollWidth <= label.clientWidth + 1,
      room: label.clientWidth, start: Math.ceil(ctx.measureText(label.textContent.slice(0, 12)).width),
      says: tab.getAttribute("title") ?? "",
      inView: r.left >= strip.left - 1 && r.right <= strip.right + 1,
    };
  });
});
{
  const all = await tabs();
  const on = all.find((t) => t.active);
  check("(the fixture: nineteen pages, more than the strip can show whole)", all.length === 19 && on?.name === "01 · Physical topology", JSON.stringify(on));
  check("the open page's tab shows its whole name", on.whole, JSON.stringify(on));
  const cut = all.filter((t) => !t.active && t.room < Math.min(t.start, 1e9) - 1 && !t.whole);
  check("every other tab keeps room for the start of its name", cut.length === 0, cut.map((t) => `${t.name}: ${t.room}px of ${t.start}px`).slice(0, 4).join("; "));
  const silent = all.filter((t) => t.says !== t.name);
  check("and says its whole name when pointed at", silent.length === 0, silent.map((t) => `${t.name} -> ${JSON.stringify(t.says)}`).slice(0, 3).join("; "));

  // Another page chosen: its tab is the one that opens out.
  await page.locator(".cv-page-tab").nth(3).click({ position: { x: 6, y: 6 } });
  await settle();
  const then = await tabs();
  const now = then.find((t) => t.active);
  check("a click on a tab opens it out to its whole name", now?.name === "03 · VXLAN overlay" && now.whole, JSON.stringify(now));

  // The last page, chosen from anywhere: its tab is brought into the strip.
  await st(() => window.__cvStore.getState().setActivePage("p18"));
  await settle();
  const last = (await tabs()).find((t) => t.active);
  check("a page chosen from elsewhere has its tab brought into view, whole", last?.name === "18 · As built" && last.inView && last.whole, JSON.stringify(last));

  // The wheel moves along the strip, which has no other way to be moved by a mouse.
  const before = await st(() => document.querySelector(".cv-page-tabs-scroll").scrollLeft);
  const box = await page.locator(".cv-page-tabs-scroll").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -400);
  await settle();
  const after = await st(() => document.querySelector(".cv-page-tabs-scroll").scrollLeft);
  check("the wheel over the strip moves along it", before > 0 && after < before, `${before} -> ${after}`);
}

// ---------------------------------------------------- the inspector's fields
await st(() => { const s = window.__cvStore.getState(); s.setActivePage("p0"); });
await settle();
await st(() => window.__cvStore.getState().select("n1", null));
await settle();
const insp = page.locator(".cv-inspector");
await insp.locator('.cv-inspector-tabs button[role="tab"]', { hasText: /^Checks$/ }).click();
await settle();
const field = (sel) => st((sel) => {
  const el = document.querySelector(sel);
  if (!el) return null;
  return { value: el.value, whole: el.scrollWidth <= el.clientWidth + 1, width: Math.round(el.getBoundingClientRect().width), says: el.getAttribute("title") ?? "" };
}, sel);
{
  const label = await field(".cv-inspector .cv-addr .cv-addr-label");
  const address = await field(".cv-inspector .cv-addr input.cv-mono");
  check("an address's label is shown whole", label?.value === "Discovered" && label.whole, JSON.stringify(label));
  check("and the address itself", address?.value === "198.51.100.100" && address.whole, JSON.stringify(address));

  await insp.locator("button", { hasText: /^Add probe$/ }).click();
  await settle();
  const name = page.locator(".cv-inspector .cv-probe-name").first();
  await name.fill("Discovery ping");
  await settle();
  const probe = await field(".cv-inspector .cv-probe-name");
  check("a check's name is shown whole beside its buttons", probe?.value === "Discovery ping" && probe.whole, JSON.stringify(probe));
  const buttons = await st(() => [...document.querySelectorAll(".cv-inspector .cv-probe-head .cv-btn, .cv-inspector .cv-addr .cv-btn")].every((b) => {
    const r = b.getBoundingClientRect(), p = document.querySelector(".cv-inspector").getBoundingClientRect();
    return r.width > 0 && r.left >= p.left - 1 && r.right <= p.right + 1 && b.scrollWidth <= b.clientWidth + 1;
  }));
  check("and their buttons are all still there, inside the panel", buttons);

  // One too long for any panel: pointed at, it says all of it; a short one
  // says nothing it does not need to.
  const long = "2001:db8:1234:5678:9abc:def0:1234:5678 via the out-of-band management network";
  const addr = page.locator(".cv-inspector .cv-addr input.cv-mono").first();
  await addr.fill(long);
  await page.mouse.move(5, 5);
  await addr.hover();
  await settle();
  const pointed = await field(".cv-inspector .cv-addr input.cv-mono");
  check("a field too short for its value says the value when pointed at", !pointed.whole && pointed.says === long, JSON.stringify(pointed));
  await addr.fill("198.51.100.100");
  await page.mouse.move(5, 5);
  await addr.hover();
  await settle();
  const short = await field(".cv-inspector .cv-addr input.cv-mono");
  check("and stops saying it once the value fits", short.whole && short.says === "", JSON.stringify(short));
}

// -------------------------------------------------------- the rail's labels
{
  const cut = await st(() => [...document.querySelectorAll(".cv-nav-item span")].filter((s) => s.textContent.trim() && s.scrollWidth > s.clientWidth + 1).map((s) => `${s.textContent}: ${s.clientWidth} of ${s.scrollWidth}`));
  check("every label on the rail is shown whole", cut.length === 0, cut.join("; "));
}

// ------------------------------------------------------------- the top bar
// The bar as a new install has it: the workspace's sign beside the name,
// the trial's days on the right. The save state is read in full at every
// size, and the name has the room the bar has: whole where it fits, a good
// start of it where it cannot, and all of it when pointed at.
{
  const bar = () => st(() => {
    const cut = (el) => (el ? el.scrollWidth > el.clientWidth + 1 : false);
    const q = (sel) => document.querySelector(`.cv-topbar ${sel}`);
    const name = q(".cv-project-name");
    const left = q(".cv-topbar-left");
    const edge = left.getBoundingClientRect().right;
    // What of the left group lies past the group's own edge is cut off there.
    const clipped = [...left.children].filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.right > edge + 0.5; }).map((el) => String(el.className).split(" ")[0]);
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    return {
      name: name.textContent.trim(), nameCut: cut(name), nameRem: Math.round((name.getBoundingClientRect().width / rem) * 10) / 10, says: name.getAttribute("title") ?? "",
      save: q(".cv-save-text").textContent, saveCut: cut(q(".cv-save-state")) || cut(q(".cv-save-text")),
      clipped, sign: q(".cv-privacy-sign")?.textContent ?? "", trial: q(".cv-licence-notice")?.textContent ?? "",
    };
  });
  let edits = 0;
  for (const [name, customer, site] of [["Evidence", "", ""], ["Harbour Office", "Example Shipping", "Example site"]]) {
    for (const [w, h] of [[1600, 1000], [1440, 900], [1280, 800]]) {
      await page.setViewportSize({ width: w, height: h });
      // An edit, looked at before the autosave has written it; then after.
      await st((m) => window.__cvStore.getState().updateMeta(m), { name, customer, site, description: `The office by the harbour, edit ${++edits}.` });
      await page.waitForTimeout(200);
      const unsaved = await bar();
      await settle();
      const saved = await bar();
      if (edits === 1) check("(the bar is as full as a new install has it: the workspace's sign and the trial's days)", unsaved.sign !== "" && /Trial/.test(unsaved.trial), JSON.stringify(unsaved));
      check(`${w} px, ${name}: Unsaved changes is read in full`, unsaved.save === "Unsaved changes" && !unsaved.saveCut && unsaved.clipped.length === 0, JSON.stringify(unsaved));
      check(`${w} px, ${name}: and so is Saved with its time`, /^Saved \S/.test(saved.save) && !saved.saveCut && saved.clipped.length === 0, JSON.stringify(saved));
      if (name.length <= 8 || w >= 1600) check(`${w} px, ${name}: the name is whole`, !unsaved.nameCut && !saved.nameCut, JSON.stringify({ unsaved, saved }));
      else check(`${w} px, ${name}: the name is whole, or shows a good start of itself`, (!unsaved.nameCut || unsaved.nameRem >= 6) && (!saved.nameCut || saved.nameRem >= 6), JSON.stringify({ unsaved, saved }));
      check(`${w} px, ${name}: pointed at, the name says all of itself`, saved.says.split("\n")[0] === name, JSON.stringify(saved.says));
    }
  }
  // A run going while a screen covers the dock: its line is not what the
  // bar gives the name's and the save state's room to.
  {
    await page.setViewportSize({ width: 1440, height: 900 });
    await st(() => window.__cvStore.getState().setJobs([{ id: 7, kind: "backup", state: "running", phase: "saving", done: 2, total: 5, startedMs: Date.now() - 5000 }]));
    await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
    await settle();
    const got = await bar();
    const job = await st(() => {
      const line = document.querySelector(".cv-job");
      const cancel = line?.querySelector("button");
      if (!line || !cancel) return null;
      const r = cancel.getBoundingClientRect();
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return { text: line.textContent, cancel: !!top && cancel.contains(top) };
    });
    check("with a run going and a screen over the dock, the save state is still read in full", !got.saveCut && got.clipped.length === 0 && /^(Saved \S|Unsaved changes)/.test(got.save), JSON.stringify(got));
    check("and the name is whole", !got.nameCut, JSON.stringify(got));
    check("the run's line is in sight, with a Cancel that can be pressed", job !== null && /Backup/.test(job.text) && job.cancel, JSON.stringify(job));
    await st(() => window.__cvStore.getState().setJobs([]));
    await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
    await settle();
  }

  // A window narrower than the bar was made for: the name and the save
  // state give way then, and Save, Undo and Redo are still on the bar.
  for (const w of [1100, 1000, 900]) {
    await page.setViewportSize({ width: w, height: 700 });
    await settle();
    const got = await bar();
    const verbs = await st(() => [...document.querySelectorAll(".cv-topbar .cv-doc-verbs button")].filter((b) => {
      const r = b.getBoundingClientRect();
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return !top || !b.contains(top);
    }).map((b) => b.getAttribute("aria-label")));
    check(`${w} px: nothing of the bar's left group is cut off at its edge`, got.clipped.length === 0, JSON.stringify(got));
    check(`${w} px: Save, Undo and Redo can be pressed`, verbs.length === 0, JSON.stringify(verbs));
  }
  await page.setViewportSize({ width: 1560, height: 880 });
  await settle();
}

// ------------------------------------- a device's name, fitted to the window
// Thirty-one devices arranged by layer and fitted to a window of 1600 by
// 1000: the port labels are kept large enough to read there, and a name is
// written at least as large as they are, on each ground and in the drawing
// theme, without lying on another name or another device. A name with no
// room for all of itself is cut, and says the whole of it when pointed at.
{
  const dev = (id, label, deviceType, i) => ({ id, type: "device", position: { x: (i % 8) * 160, y: Math.floor(i / 8) * 150 }, width: 76, height: 76,
    data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
  const nodes = [];
  const edges = [];
  const cable = (a, b, sp, tp) => edges.push({ id: `e${edges.length}`, source: a, target: b, sourceHandle: "b", targetHandle: "t", type: "live",
    data: { sourcePortLabel: sp, targetPortLabel: tp, label: "", enabled: true, maintenance: false, healthRule: { type: "manual" } } });
  nodes.push(dev("rtr", "HQ-WAN-EDGE-ROUTER-01", "router", 0));
  for (let i = 0; i < 2; i++) nodes.push(dev(`fw${i}`, `HQ-PERIMETER-FIREWALL-0${i + 1}`, "firewall", nodes.length));
  for (let i = 0; i < 2; i++) nodes.push(dev(`core${i}`, `HQ-DATAHALL-CORE-SWITCH-0${i + 1}`, "core-switch", nodes.length));
  for (let i = 0; i < 4; i++) nodes.push(dev(`dist${i}`, `HQ-BLDG-${"ABCD"[i]}-DISTRIBUTION-0${i + 1}`, "distribution-switch", nodes.length));
  for (let i = 0; i < 11; i++) nodes.push(dev(`acc${i}`, `HQ-BLDG-${"ABCD"[i % 4]}-FLOOR${(i % 5) + 1}-ACCESS-${String(i + 1).padStart(2, "0")}`, "access-switch", nodes.length));
  for (let i = 0; i < 11; i++) nodes.push(dev(`ap${i}`, `HQ-BLDG-${"ABCD"[i % 4]}-FLOOR${(i % 5) + 1}-WIFI-AP-${String(i + 1).padStart(2, "0")}`, "access-point", nodes.length));
  for (let i = 0; i < 2; i++) cable("rtr", `fw${i}`, `GigabitEthernet0/0/${i}`, "Ethernet1/1");
  for (let i = 0; i < 2; i++) for (let c = 0; c < 2; c++) cable(`fw${i}`, `core${c}`, `Ethernet1/${c + 2}`, `TenGigabitEthernet1/0/${i + 1}`);
  cable("core0", "core1", "HundredGigE1/0/1", "HundredGigE1/0/1");
  for (let i = 0; i < 4; i++) for (let c = 0; c < 2; c++) cable(`core${c}`, `dist${i}`, `FortyGigabitEthernet1/0/${i + 1}`, `FortyGigabitEthernet1/1/${c + 1}`);
  for (let i = 0; i < 11; i++) cable(`dist${i % 4}`, `acc${i}`, `TenGigabitEthernet1/0/${i + 1}`, "TenGigabitEthernet1/1/1");
  for (let i = 0; i < 11; i++) cable(`acc${i}`, `ap${i}`, "GigabitEthernet1/0/1", "GigabitEthernet0");
  const p = { meta: { id: "names", name: "Names", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
    document: { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Site", canvas: { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" }, nodes, edges }] } };
  // Pictures, when asked for, at twice the size: the text is small.
  const view = await (await browser.newContext({ viewport: { width: 1600, height: 1000 }, deviceScaleFactor: process.env.SHOTS ? 2 : 1 })).newPage();
  await view.addInitScript(({ p }) => {
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [], placement: {} });
        if (cmd === "get_workspace_settings") return Promise.resolve({});
        if (cmd === "ai_settings") return Promise.resolve(null);
        if (cmd === "save_project") return Promise.resolve(null);
        return Promise.resolve([]);
      },
    };
  }, { p });
  view.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
  await view.goto(URL, { waitUntil: "networkidle" });
  await idle(view);
  await view.locator(".cv-project-open").first().click();
  await view.waitForSelector(".react-flow__node");
  await idle(view);
  await view.evaluate(() => { const s = window.__cvStore.getState(); s.flowLayout(); s.requestFit(); });
  await idle(view);
  await view.waitForTimeout(600);
  await idle(view);
  /** What is written on the page and how large, in screen pixels. */
  const read = () => view.evaluate(() => {
    const zoom = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a;
    const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; };
    const shown = (e) => { const s = getComputedStyle(e); return s.display !== "none" && s.visibility !== "hidden" && Number(s.opacity) > 0.05; };
    const ports = [...document.querySelectorAll(".cv-edge-port")].filter(shown).map((e) => parseFloat(getComputedStyle(e).fontSize) * zoom);
    const names = [...document.querySelectorAll(".react-flow__node")].map((n) => {
      const e = n.querySelector(".cv-glyph-label");
      return { id: n.getAttribute("data-id"), device: box(n), name: box(e), px: parseFloat(getComputedStyle(e).fontSize) * zoom, text: e.textContent,
        clipped: e.scrollWidth > e.clientWidth + 1, title: e.getAttribute("title") ?? "" };
    });
    return { zoom, ports, names };
  });
  const meet = (a, b) => a.l < b.r - 1 && b.l < a.r - 1 && a.t < b.b - 1 && b.t < a.b - 1;
  const judge = async (as) => {
    const got = await read();
    const port = Math.min(...got.ports);
    check(`${as}: fitted, the page is well out and its port labels are drawn`, got.zoom > 0.25 && got.zoom < 0.7 && got.ports.length >= 40 && got.names.length === 31, JSON.stringify({ zoom: +got.zoom.toFixed(3), ports: got.ports.length, names: got.names.length }));
    const small = got.names.filter((n) => n.px < port - 0.05);
    check(`${as}: every name is written at least as large as the port labels`, small.length === 0,
      JSON.stringify({ portPx: +port.toFixed(2), smaller: small.length, of: got.names.length, first: small.slice(0, 3).map((n) => `${n.text} ${n.px.toFixed(2)}`) }));
    const onName = [];
    const onDevice = [];
    for (const a of got.names) for (const b of got.names) {
      if (a.id < b.id && meet(a.name, b.name)) onName.push(`${a.text} / ${b.text}`);
      if (a.id !== b.id && meet(a.name, b.device)) onDevice.push(`${a.text} on ${b.id}`);
    }
    check(`${as}: no name lies on another name`, onName.length === 0, JSON.stringify(onName.slice(0, 4)));
    check(`${as}: no name lies on another device`, onDevice.length === 0, JSON.stringify(onDevice.slice(0, 4)));
    // Written whole, or its start and its end round a mark, and then the
    // whole of it is what pointing at it says.
    const full = new Map(nodes.map((n) => [n.id, n.data.label]));
    const cut = got.names.filter((n) => n.text !== full.get(n.id));
    const [head, tail] = [(n) => n.text.split("\u2026")[0], (n) => n.text.split("\u2026")[1] ?? ""];
    const wrong = cut.filter((n) => !n.text.includes("\u2026") || head(n).length < 3 || tail(n).length < 2 || !full.get(n.id).startsWith(head(n)) || !full.get(n.id).endsWith(tail(n)));
    check(`${as}: a name with no room for all of itself keeps its start and its end`, wrong.length === 0, JSON.stringify({ cut: cut.length, wrong: wrong.slice(0, 3).map((n) => n.text) }));
    const mute = cut.filter((n) => !n.title.includes(full.get(n.id)));
    check(`${as}: and says all of itself when pointed at`, mute.length === 0, JSON.stringify(mute.slice(0, 3).map((n) => [n.text, n.title])));
    const clipped = got.names.filter((n) => n.clipped);
    check(`${as}: no name runs out of the line it is given`, clipped.length === 0, JSON.stringify(clipped.slice(0, 3).map((n) => n.text)));
    const tails = new Set(got.names.map((n) => n.text));
    check(`${as}: every device can still be told from the others by its name`, tails.size === got.names.length, JSON.stringify({ different: tails.size, of: got.names.length }));
    if (process.env.SHOTS) {
      const pane = await view.locator(".react-flow__pane").boundingBox();
      await view.screenshot({ path: `${process.env.SHOTS}/names-${as.replace(/\W+/g, "-")}.png`, clip: { x: pane.x, y: pane.y + pane.height * 0.45, width: pane.width * 0.62, height: pane.height * 0.5 } });
    }
    return got;
  };
  await judge("on the dark ground");
  await view.evaluate(() => window.__cvStore.getState().setGround("light"));
  await idle(view);
  await judge("on the light ground");
  await view.evaluate(() => window.__cvStore.getState().setSettings({ canvasTheme: "blueprint-classic" }));
  await idle(view);
  await view.evaluate(() => window.__cvStore.getState().requestFit());
  await idle(view);
  await view.waitForTimeout(400);
  await judge("in the drawing theme");
  await view.evaluate(() => window.__cvStore.getState().setSettings({ canvasTheme: "standard" }));
  await idle(view);
  // Close enough to read at its own size, a name is written as it always was.
  await view.evaluate(() => window.__cvStore.getState().setGround("dark"));
  await view.mouse.move(800, 500);
  for (let i = 0; i < 12; i++) { await view.mouse.wheel(0, -240); await idle(view); }
  const near = await read();
  check("zoomed in, a name is at its own size and whole", near.zoom >= 1 && near.names.every((n) => Math.abs(n.px / near.zoom - 12) < 0.01 && n.text === nodes.find((d) => d.id === n.id).data.label), JSON.stringify({ zoom: near.zoom, px: near.names.slice(0, 2).map((n) => n.px / near.zoom) }));
  await view.close();
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
