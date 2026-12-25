// Discover and Terminal open in a right dock, beside the inspector, never
// replacing it: Discover devices at a narrow column, the terminal at half the
// window, the wide tables still along the bottom. The side is remembered per
// tab. Discover's run bar is a sticky footer; the terminal has its own.
// Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/rightdock.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "rd", name: "Right dock", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [{ id: "n1", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
      data: { label: "CORE-1", deviceType: "core-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } }],
    edges: [], probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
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

const box = (sel) => page.locator(sel).first().boundingBox();
const tab = (name) => page.locator('.cv-panel button[role="tab"]', { hasText: name }).first();
const openTab = async (name) => { await tab(name).click(); await settle(page); };
const st = (fn, arg) => page.evaluate(fn, arg);
const body = () => page.locator(".cv-body");
const hasClass = async (sel, cls) => (await page.locator(sel).first().getAttribute("class"))?.split(/\s+/).includes(cls);

// --- the wide tables stay along the bottom -----------------------------
{
  await openTab("Monitored objects");
  const b = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas") };
  check("Monitored objects is along the bottom", !(await hasClass(".cv-body", "is-dock-right")) && b.panel.y >= b.canvas.y + b.canvas.height - 1, JSON.stringify(b));
}

// --- Discover devices opens on the right, narrow, beside the inspector --
{
  await openTab("Discover devices");
  check("Discover devices moves the dock to the right", await hasClass(".cv-body", "is-dock-right"));
  check("at a narrow width, not half the window", await hasClass(".cv-body", "is-dock-narrow"));
  const r = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas"), inspector: await box(".cv-inspector") };
  check("down the right of the window", r.panel.x >= r.canvas.x + r.canvas.width && r.panel.x + r.panel.width >= 1498, JSON.stringify(r));
  check("the inspector is still there, to the left of the dock", r.inspector && r.inspector.width > 1 && r.inspector.x + r.inspector.width <= r.panel.x + 1, JSON.stringify(r));
  check("about a third of the window wide", r.panel.width > 340 && r.panel.width < 560, String(r.panel.width));
  check("its run bar is a sticky footer with a one-line summary", (await page.locator(".cv-discover-run .cv-discover-run-summary").isVisible()), "");
  // A step's heading stays at the very top of the form as it scrolls: a
  // strip of what had gone by showed above it.
  const above = await page.evaluate(async () => {
    const form = document.querySelector(".cv-discover-scroll");
    const head = document.getElementById("cv-step-logins");
    form.scrollTop += head.getBoundingClientRect().top - form.getBoundingClientRect().top + 120;
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const f = form.getBoundingClientRect();
    const top = head.getBoundingClientRect().top;
    const at = document.elementFromPoint(f.left + f.width / 2, f.top + 2);
    form.scrollTop = 0;
    return { gap: top - f.top, covered: head.contains(at) };
  });
  check("a step's heading leaves nothing of the form above it as it scrolls", above.gap <= 0.5 && above.covered, JSON.stringify(above));
  check("and the Discover button is on it", (await page.locator('.cv-discover-run [data-region="crawl-start"]').count()) === 1);
}

// --- the terminal opens on the right at half the window ----------------
{
  await openTab("SSH");
  check("SSH is on the right too", await hasClass(".cv-body", "is-dock-right"));
  check("narrow while it has no session", await hasClass(".cv-body", "is-dock-narrow"));
  await page.evaluate(() => window.__cvStore.getState().openSshTab({ id: "t-dock", address: "192.0.2.1", label: "SW1", status: "closed" }));
  await settle(page);
  check("but wider with one — half the window", await hasClass(".cv-body", "is-dock-wide"));
  const r = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas") };
  check("noticeably wider than Discover", r.panel.width > 560, String(r.panel.width));
  check("it has its own footer", (await page.locator('[data-region="ssh-foot"]').count()) === 1);
}

// --- back to a wide table, back to the bottom --------------------------
{
  await openTab("Path check");
  check("switching to Path check brings the dock back to the bottom", !(await hasClass(".cv-body", "is-dock-right")));
}

// --- the side is remembered per tab ------------------------------------
{
  await openTab("Discover devices");
  const side = page.locator('[data-action="dock-side"]');
  check("on Discover the button offers to dock below", (await side.innerText()) === "Dock below");
  await side.click();
  await settle(page);
  check("docking it below moves it to the bottom", !(await hasClass(".cv-body", "is-dock-right")));
  check("and it is remembered for that tab", (await st(() => JSON.parse(localStorage.getItem("corelens.view.dockPlacements") ?? "{}"))).crawl === "bottom");
  // SSH is untouched by Discover's override.
  await openTab("SSH");
  check("the terminal still opens on the right", await hasClass(".cv-body", "is-dock-right"));

  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  if (await page.locator(".cv-recovery").count()) {
    await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
    await settle(page);
  }
  await openTab("Discover devices");
  check("after a reopen Discover is still along the bottom where it was left", !(await hasClass(".cv-body", "is-dock-right")));
}

// Docked on the right, where it is narrow: nothing in Discover's form runs
// off the panel's edge, and no dropdown is narrower than what it says.
{
  await st(() => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "right"); s.requestPanelTab("crawl"); });
  await settle(page);
  const over = await page.evaluate(() => {
    const panel = document.querySelector(".cv-panel").getBoundingClientRect();
    return [...document.querySelectorAll(".cv-panel .cv-check, .cv-panel .cv-field, .cv-panel .cv-btn")].filter((e) => { const r = e.getBoundingClientRect(); return r.width && r.right > panel.right + 1; }).map((e) => (e.innerText || "").slice(0, 30));
  });
  check("Discover on the right keeps every control inside the panel", over.length === 0, over.join(" | "));
  const clipped = await page.locator(".cv-panel").evaluate((root) => [...(root ?? document).querySelectorAll("select")].flatMap((el) => {
    const r = el.getBoundingClientRect();
    if (!r.width) return [];
    const cs = getComputedStyle(el);
    const c = document.createElement("canvas").getContext("2d");
    c.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    const text = el.selectedOptions[0]?.text ?? "";
    const need = c.measureText(text).width + parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight);
    return need > r.width + 1 ? [`"${text}" needs ${Math.round(need)} has ${Math.round(r.width)}`] : [];
  }));
  check("and no dropdown there is narrower than what it says", clipped.length === 0, clipped.join(" | "));
}

// A run's result in the right dock at its default width: the table fits, or
// scrolls sideways inside a frame of its own; no column is one word wide;
// the way out says so in two words, with the sentence behind them. What
// follows the sticky run bar is never painted under it.
{
  const dev = (hostname, address, platform) => ({ hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address, class: "switch", platform, serial: null, version: null, neighbors: [], managed: [], hops: 1, reachedBy: "ssh", attached: [], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} });
  const wayOut = (ip) => ({ deviceId: ip, shortName: ip, addresses: [{ ip, interface: null, isManagement: true }], localInterface: null, remoteInterface: null, platform: null, capabilities: [], version: null, class: "router", discoveredBy: "defaultRoute", serial: null, chassisId: null, vendor: null });
  await st(() => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "right"); s.requestPanelTab("crawl"); });
  await settle(page);
  await st(({ devices, notVisited }) => window.__cvStore.getState().setPendingCrawlResult({ devices, notVisited, label: "A run of the example estate." }),
    { devices: [dev("EXAMPLE-ACC-1", "192.0.2.21", "C9200-48P"), dev("EXAMPLE-CORE-1", "192.0.2.1", "C9500-24Y4C")], notVisited: [wayOut("203.0.113.1"), wayOut("203.0.113.5")] });
  await settle(page);
  const table = page.locator('.cv-panel [data-region="discover-results"]');
  await table.waitFor();
  const shape = await table.evaluate((t) => {
    const panel = t.closest(".cv-panel").getBoundingClientRect();
    const frame = t.parentElement;
    const scrolls = ["auto", "scroll"].includes(getComputedStyle(frame).overflowX);
    const r = t.getBoundingClientRect();
    const lineHeight = parseFloat(getComputedStyle(t).fontSize) * 1.6;
    const tall = [...t.querySelectorAll("tbody td")].filter((c) => c.getBoundingClientRect().height > lineHeight * 2.6).map((c) => `${c.textContent.slice(0, 30)} ${Math.round(c.getBoundingClientRect().height)}px`);
    return { fits: r.right <= panel.right + 1, scrolls, frameRight: frame.getBoundingClientRect().right, panelRight: panel.right, tall };
  });
  check("the results table fits the right dock or scrolls sideways inside its own frame", shape.fits || (shape.scrolls && shape.frameRight <= shape.panelRight + 1), JSON.stringify(shape));
  check("and no cell of it is a column of single words", shape.tall.length === 0, shape.tall.join(" | "));
  const out = table.locator("tbody tr", { hasText: "203.0.113.1" }).locator('[data-cell="how"]');
  check("the way out says so in two words, with the sentence behind them", ((await out.innerText()) ?? "").trim() === "Way out" && /named by a default route, not logged in to/.test((await out.getAttribute("title")) ?? ""), `${await out.innerText()} | ${await out.getAttribute("title")}`);
  // The run bar is under what scrolls: scrolled to the end, the last of the
  // result stands above it, and scrolled to the top it is where it was.
  const barAt = (top) => page.evaluate((toEnd) => {
    const bar = document.querySelector(".cv-panel .cv-discover-run").getBoundingClientRect();
    const scroller = document.querySelector(".cv-panel .cv-discover-scroll");
    scroller.scrollTop = toEnd ? scroller.scrollHeight : 0;
    const last = [...scroller.children].filter((e) => e.getBoundingClientRect().height > 0).at(-1).getBoundingClientRect();
    return { barTop: bar.top, barBottom: bar.bottom, lastBottom: last.bottom, foot: document.querySelector(".cv-panel .cv-panel-body").getBoundingClientRect().bottom };
  }, !top);
  const after = await barAt(false);
  // A step's heading that stays as the form scrolls is against the tabs.
  const heading = await page.evaluate(() => {
    const scroller = document.querySelector(".cv-panel .cv-discover-scroll");
    const step = document.querySelector('.cv-step[data-step="advanced"]');
    const was = step.open;
    step.open = true;
    const head = step.querySelector(".cv-step-head");
    scroller.scrollTop = 0;
    const top = scroller.getBoundingClientRect().top;
    scroller.scrollTop = step.getBoundingClientRect().top - top + 120;
    const gap = head.getBoundingClientRect().top - top;
    const over = document.elementFromPoint(head.getBoundingClientRect().left + 40, top + 3);
    const got = { gap, over: head.contains(over), stuck: step.getBoundingClientRect().top < top - 40 };
    step.open = was;
    scroller.scrollTop = scroller.scrollHeight;
    return got;
  });
  check("a step's heading stays against the tabs, with nothing of the form over it", heading.stuck && Math.abs(heading.gap) <= 1 && heading.over, JSON.stringify(heading));
  check("scrolled to the end, nothing of the result is painted under the run bar", after.lastBottom <= after.barTop + 0.5, JSON.stringify(after));
  const stuck = await barAt(true);
  check("and scrolled to the top, the run bar still sits on the dock's foot", Math.abs(stuck.barBottom - stuck.foot) <= 1.5 && stuck.barTop === after.barTop, JSON.stringify(stuck));

  // What says whether a device was logged in to is in sight without a
  // sideways scroll, a device's system is read in full, and so is the line
  // a run ended with, at the two window sizes the dock is used in most.
  await st((rows) => window.__cvStore.getState().setDiscoverDevices({ runId: "run-1", sweeps: [], ended: true, rows: new Map(rows.map((r, i) => [r.id, { planned: 43, done: 43, failed: 0, order: i, state: "collected", ...r }])) }), [
    { id: "d1", address: "192.0.2.21", name: "EXAMPLE-ACC-1", system: "cisco_ios" },
    { id: "d2", address: "192.0.2.1", name: "EXAMPLE-CORE-1", system: "aoss" },
    { id: "d3", address: "192.0.2.2", name: "EXAMPLE-CORE-2", system: "cisco_ios", state: "collecting", done: 12, cmd: "show interfaces trunk" },
  ]);
  await st(({ devices }) => window.__cvStore.getState().setPendingCrawlResult({ devices, notVisited: [], label: "Collected 2 devices, 0 failed — the run of 251128:58Z DEC 26. What each device answered is under Advanced." }), { devices: [dev("EXAMPLE-ACC-1", "192.0.2.21", "C9200-48P"), dev("EXAMPLE-CORE-1", "192.0.2.1", "C9500-24Y4C")] });
  for (const [width, height] of [[1600, 1000], [1440, 900]]) {
    await page.setViewportSize({ width, height });
    await settle(page);
    const cut = await page.evaluate(() => {
      const panel = document.querySelector(".cv-panel");
      const whole = (e) => e.scrollWidth <= e.clientWidth + 1;
      const systems = [...panel.querySelectorAll('.cv-device-row:not(.is-head) [data-cell="system"]')];
      const frame = panel.querySelector(".cv-results-scroll").getBoundingClientRect();
      const how = [...panel.querySelectorAll('.cv-discover-table [data-cell="how"]')].map((e) => { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect().right; });
      const line = panel.querySelector(".cv-discover-run-summary");
      return { systems: systems.map((e) => `${e.textContent} ${whole(e)}`), how: how.length > 0 && how.every((r) => r <= frame.right + 0.5), line: whole(line), said: line.textContent };
    });
    check(`${width} by ${height}: a device's system is read in full, collecting or done`, cut.systems.length === 3 && cut.systems.every((x) => x.endsWith(" true")), JSON.stringify(cut.systems));
    check(`${width} by ${height}: How is in sight without scrolling sideways`, cut.how, JSON.stringify(cut));
    check(`${width} by ${height}: the run bar has the run's own sentence whole`, cut.line && /under Advanced\.$/.test(cut.said), JSON.stringify(cut));
  }
  await page.setViewportSize({ width: 1600, height: 1000 });
  if (process.env.SHOTS) { await page.locator(".cv-panel .cv-device-list").scrollIntoViewIfNeeded(); await page.locator(".cv-panel .cv-discover-table").scrollIntoViewIfNeeded(); await page.screenshot({ path: `${process.env.SHOTS}/rightdock-results.png` }); }
  await st(() => window.__cvStore.getState().setDiscoverDevices(null));

  // A long result: the table's frame scrolls its rows as well as sideways,
  // at a height the dock shows whole, so the headings stay above the rows
  // being read and the sideways scroll bar is not below the last row. And
  // what a device read in part was cut by is a note of several lines under
  // its name, not one line that makes the Name column the width of a page.
  const many = Array.from({ length: 80 }, (_, i) => dev(`EXAMPLE-ACC-${i + 1}`, `192.0.2.${i + 1}`, "C9200-48P"));
  many[0] = { ...many[0], incomplete: { reason: "stopped", notRead: ["routes", "spanning tree", "VLANs", "ports", "port VLANs", "counters", "ARP", "the MAC table", "neighbours", "modules", "licences", "the running configuration"] } };
  await st(({ devices }) => window.__cvStore.getState().setPendingCrawlResult({ devices, notVisited: [], label: "A long run of the example estate.", cancelled: true }), { devices: many });
  await settle(page);
  await page.waitForFunction(() => document.querySelectorAll('.cv-panel [data-region="discover-results"] tbody tr').length >= 80);
  const long = await table.evaluate((t) => {
    const frame = t.parentElement;
    const scroller = (() => { for (let e = frame.parentElement; e; e = e.parentElement) { const o = getComputedStyle(e).overflowY; if (o === "auto" || o === "scroll") return e; } return null; })();
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    const note = t.querySelector('[data-hint="read-in-part"]');
    const noteBox = note?.getBoundingClientRect();
    const noteLines = note ? Math.round(noteBox.height / (parseFloat(getComputedStyle(note).fontSize) * 1.4)) : 0;
    frame.scrollTop = 600;
    const th = t.querySelector("th").getBoundingClientRect();
    const f = frame.getBoundingClientRect();
    const row = t.querySelector("tbody tr").getBoundingClientRect();
    const out = {
      overflows: frame.scrollHeight > frame.clientHeight + 1, moved: frame.scrollTop, thTop: Math.round(th.top), frameTop: Math.round(f.top),
      frameHeight: Math.round(f.height), dockHeight: scroller ? scroller.clientHeight : 0,
      noteWidth: note ? Math.round(noteBox.width) : -1, noteLimit: Math.round(f.width), noteRight: note ? Math.round(noteBox.right) : -1, frameRight: Math.round(f.right), rowHeight: Math.round(row.height), rem, noteLines, tableWidth: Math.round(t.getBoundingClientRect().width),
    };
    frame.scrollTop = 0;
    return out;
  });
  check("a long result scrolls its rows inside its frame, the headings staying at the frame's top", long.overflows && long.moved > 0 && Math.abs(long.thTop - long.frameTop) <= 1, JSON.stringify(long));
  check("in a frame no taller than the dock shows", long.frameHeight <= long.dockHeight, JSON.stringify(long));
  check("what a device read in part was cut by wraps under its name, all of it in sight without scrolling sideways",
    long.noteWidth > 0 && long.noteWidth <= long.noteLimit + 1 && long.noteRight <= long.frameRight + 1 && long.noteLines >= 2 && long.tableWidth < 1400, JSON.stringify(long));
  check("and the device's own row stays a row, not as tall as the note", long.rowHeight < 3 * long.rem, JSON.stringify(long));
}

// The run bar, and the line that says what Discover waits for, in every
// place the panel can be: along the bottom, maximised there, down the right,
// and in a window of its own; at the smallest window the app is used in.
{
  await page.setViewportSize({ width: 1280, height: 800 });
  const inSight = (p) => p.evaluate(() => {
    const seen = (el) => {
      if (!el) return false;
      const r = el.getBoundingClientRect();
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return r.width > 0 && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight && !!top && (el === top || el.contains(top) || top.contains(el));
    };
    return {
      button: seen(document.querySelector('.cv-discover-run [data-region="crawl-start"]')),
      line: seen(document.querySelector(".cv-discover-run-summary")),
      said: document.querySelector(".cv-discover-run-summary")?.textContent ?? "",
      needs: seen(document.querySelector('[data-hint="run-needs"]')),
      wants: document.querySelector('[data-hint="run-needs"]')?.textContent ?? "",
    };
  });
  const ok = (r) => r.button && r.line && r.needs && /Type a seed and a login|choose a login/.test(r.wants) && /A run of the example estate/.test(r.said);
  await st(() => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "bottom"); s.setDockMax(false); s.requestPanelTab("crawl"); });
  await settle(page);
  await st(() => window.__cvStore.getState().setPendingCrawlResult({ devices: [], notVisited: [], label: "A run of the example estate." }));
  await settle(page);
  const below = await inSight(page);
  check("docked below, Discover's run bar is in sight, with how the last run ended and what the button waits for", ok(below), JSON.stringify(below));
  await st(() => window.__cvStore.getState().setDockMax(true));
  await settle(page);
  const max = await inSight(page);
  check("and maximised", ok(max), JSON.stringify(max));
  await st(() => { const s = window.__cvStore.getState(); s.setDockMax(false); s.setDockPlacement("crawl", "right"); });
  await settle(page);
  const right = await inSight(page);
  check("and down the right", ok(right), JSON.stringify(right));
  const [own] = await Promise.all([page.context().waitForEvent("page"), page.locator('[data-action="dock-window"]').click()]);
  await own.waitForSelector(".cv-panel.is-detached .cv-discover-run");
  await settle(page);
  const popped = await inSight(own);
  check("and in a window of its own", ok(popped), JSON.stringify(popped));
  await own.locator('[data-action="dock-window"]').click();
  await settle(page);

  // Nothing of the form touches what is beside or under it.
  await st(() => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "bottom"); s.requestPanelTab("crawl"); });
  await settle(page);
  for (const side of ["bottom", "right"]) {
    await st((where) => window.__cvStore.getState().setDockPlacement("crawl", where), side);
    await settle(page);
    const gap = await page.evaluate(() => {
      const box = (q) => document.querySelector(`.cv-discover ${q}`).getBoundingClientRect();
      const row = Math.max(box("label.cv-seed-csv").bottom, box(".cv-fill-from-project").bottom);
      const tag = document.querySelector('.cv-crawl-details > .cv-engine-tag');
      const range = document.createRange();
      range.selectNodeContents(tag);
      const words = range.getBoundingClientRect(), pill = tag.getBoundingClientRect();
      return { rows: Math.round(document.querySelector('[data-field="discover-max-devices"]').closest("label").getBoundingClientRect().top - row), above: words.top - pill.top, under: pill.bottom - words.bottom };
    });
    check(`docked ${side}, the buttons beside the seeds stand clear of the row under them`, gap.rows >= 6, JSON.stringify(gap));
    check("and an engine's name stands in the middle of its pill", Math.abs(gap.above - gap.under) <= 2, JSON.stringify(gap));
  }
}

// The dock's tabs that do not fit its row are behind a button that says how
// many they are, and the one that is open is always in the row.
{
  await page.setViewportSize({ width: 1280, height: 800 });
  await st(() => { const s = window.__cvStore.getState(); s.setDockPlacement("objects", "right"); s.setDockPlacement("compare", "right"); s.requestPanelTab("objects"); });
  await settle(page);
  const inRow = (id) => page.evaluate((t) => {
    const row = document.querySelector(".cv-panel-tabs > .cv-tabs").getBoundingClientRect();
    const b = document.querySelector(`.cv-panel button[role="tab"][data-tab="${t}"]`).getBoundingClientRect();
    return b.right <= row.right + 1 && b.left >= row.left - 1 && b.top < row.bottom && b.bottom > row.top;
  }, id);
  const more = page.locator('[data-action="dock-tabs-more"]');
  check("in a narrow dock the tabs that do not fit are behind a button that counts them", (await more.count()) === 1 && /\d+ more tabs?/.test((await more.textContent()) ?? ""), String(await more.count()));
  const compareFits = await inRow("compare");
  await more.click();
  const items = await page.locator(".cv-menu button").allInnerTexts();
  check("its menu names them, Compare runs too where it is not in the row", compareFits || items.includes("Compare runs"), JSON.stringify({ compareFits, items }));
  await page.locator(".cv-menu button", { hasText: "Where is" }).click();
  await settle(page);
  check("and opens the one chosen", (await st(() => window.__cvStore.getState().dockTab)) === "whereis");
  await st(() => window.__cvStore.getState().requestPanelTab("compare"));
  await settle(page);
  check("a tab that is open is in the row, wherever the row had to be moved to", await inRow("compare"));
  await st(() => { const s = window.__cvStore.getState(); s.setDockPlacement("objects", "bottom"); s.setDockPlacement("compare", "bottom"); s.requestPanelTab("objects"); });
  await page.setViewportSize({ width: 1600, height: 1000 });
  await settle(page);
  check("where every tab fits there is no such button", (await more.count()) === 0);

  // Every tab of the dock has the same margin at its left.
  const margins = {};
  for (const [id, region] of [["whereis", ".cv-whereis"], ["tracert", ".cv-tracert"], ["trace", ".cv-pathtrace"]]) {
    await st((t) => window.__cvStore.getState().requestPanelTab(t), id);
    await settle(page);
    margins[id] = await page.evaluate((q) => { const el = document.querySelector(`.cv-panel ${q}`); return Math.round(el.firstElementChild.getBoundingClientRect().left - document.querySelector(".cv-panel-body").getBoundingClientRect().left); }, region);
  }
  check("Where is has the margin the other tabs have", margins.whereis >= 8 && margins.whereis === margins.trace && margins.whereis === margins.tracert, JSON.stringify(margins));
}

// --- folded, a dock that opens on the right takes a strip, not a column ---
// And the canvas strip's controls can all be reached at whatever width the
// canvas is left: none past its edge, none under something else.
const stripUnreachable = () => page.evaluate(() => {
  const bar = document.querySelector(".cv-canvas-tools");
  if (!bar) return ["no canvas strip"];
  const b = bar.getBoundingClientRect();
  const out = [];
  for (const el of bar.querySelectorAll("button, summary")) {
    const d = el.closest("details");
    if (d && !d.open && el.tagName !== "SUMMARY") continue;
    const r = el.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) continue;
    const name = (el.getAttribute("aria-label") ?? el.getAttribute("title") ?? el.textContent ?? "").trim().slice(0, 30);
    const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    if (r.right > b.right + 0.5 || r.left < b.left - 0.5 || !top || !el.contains(top)) out.push(`${name} @${Math.round(r.left)}-${Math.round(r.right)}/${Math.round(b.right)}`);
  }
  return out;
});
for (const [w, h] of [[1600, 1000], [1440, 900], [1280, 800]]) {
  await page.setViewportSize({ width: w, height: h });
  await st(() => {
    const s = window.__cvStore.getState();
    s.setPaletteOpen(true);
    s.setInspectorOpen(true);
    s.select(null, null);
    s.setDockPlacement("crawl", "right");
    s.requestPanelTab("crawl");
  });
  await settle(page);
  check(`at ${w} px Discover is open down the right`, await hasClass(".cv-body", "is-dock-right"));
  const beside = await stripUnreachable();
  check(`at ${w} px every canvas strip control can be reached beside the open dock`, beside.length === 0, JSON.stringify({ canvas: Math.round((await box(".cv-canvas")).width), beside }));
  await st(() => window.__cvStore.getState().select("n1", null));
  await settle(page);
  const selected = await stripUnreachable();
  check(`and with a device selected`, selected.length === 0, JSON.stringify({ canvas: Math.round((await box(".cv-canvas")).width), selected }));
  await st(() => window.__cvStore.getState().select(null, null));
  const open = await box(".cv-canvas");
  await page.locator('.cv-panel [data-region="dock-hide"]').click();
  await settle(page);
  const folded = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas"), main: await box(".cv-main") };
  // A strip: no thicker than a row of the window one way, whichever way it runs.
  const thin = Math.min(folded.panel.width, folded.panel.height);
  check(`at ${w} px the folded dock is a strip`, thin <= 64, JSON.stringify(folded.panel));
  check("which takes no column from the diagram", folded.main.width >= w - 80 - 64 && folded.canvas.width > open.width + 200, JSON.stringify({ open: Math.round(open.width), folded: Math.round(folded.canvas.width), main: Math.round(folded.main.width) }));
  const after = await stripUnreachable();
  check("and every canvas strip control can be reached", after.length === 0, JSON.stringify(after));
  await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
  await settle(page);
  check("shown again, it is back down the right", await hasClass(".cv-body", "is-dock-right"));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
