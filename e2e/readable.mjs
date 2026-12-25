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

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
