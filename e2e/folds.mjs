// What is done to a selection does not depend on what is folded: far out,
// where every fan is a chip, Select all, a box, a lasso and a Ctrl+click on
// a chip take what is behind the chips too, and Delete, Copy, a drag, the
// arrow keys and lining up act on all of it and say so. A device goes with
// its fan. The chips keep clear of each other, and the breadcrumb and the
// legend stand apart. Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/folds.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, deviceType, x, y, over = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...over },
});
const link = (source, target) => ({
  id: `${source}-${target}`, source, target, type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    enabled: true, maintenance: false, media: "sfp", drawnCheck: "met", healthRule: { type: "manual", manualStatus: "unknown" } },
});

// A core over six distribution switches close together, eight switches each:
// their chips are wider than the gaps between them far out.
const nodes = [device("core", "CORE-1", "core-switch", 1100, 0), device("edge", "EDGE-1", "router", 2600, 0)];
const edges = [link("edge", "core")];
for (let d = 1; d <= 6; d += 1) {
  nodes.push(device(`d${d}`, `DIST-${d}`, "distribution-switch", 300 + d * 180, 400));
  edges.push(link("core", `d${d}`));
  for (let i = 1; i <= 8; i += 1) {
    nodes.push(device(`a${d}${i}`, `ACC-${d}-${i}`, "access-switch", i * 140 + (d % 2) * 1300, 700 + d * 160, d > 4 ? { site: "Annex" } : {}));
    edges.push(link(`d${d}`, `a${d}${i}`));
  }
}
// A few by themselves at the edge: with them the page is past the size of one
// that is looked at whole, whose fans fold only further out than Fit goes.
for (let i = 1; i <= 6; i += 1) nodes.push(device(`w${i}`, `EDGE-SRV-${i}`, "server", 2600, 100 + i * 150));
// One with a name as long as they come.
const LONG = "XQ-HQ-BLDG04-FLOOR04-IDF1-EDGE-L2-SWITCH-004";
nodes.find((n) => n.id === "a11").data.label = LONG;
const ALL = nodes.length;
const AWAY = 48;

const project = {
  meta: { id: "folds", name: "Folds", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes, edges, probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.removeItem("corelens.view.foldFans");
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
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
const chips = () => page.locator('[data-region="cluster-chip"]');
const chip = (id) => page.locator(`[data-region="cluster-chip"][data-id="${id}"]`);
const message = () => st(() => window.__cvStore.getState().statusMessage ?? "");
const marked = () => st(() => window.__cvStore.getState().doc.pages.find((p) => p.id === window.__cvStore.getState().doc.activePageId).nodes.filter((n) => n.selected).length);
const markedIds = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.id).sort().join(","));
const markedLinks = () => st(() => window.__cvStore.getState().doc.pages[0].edges.filter((e) => e.selected).map((e) => e.id).sort().join(","));
const count = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.length);
const at = (...ids) => st((ids) => ids.map((id) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === id).position).map((p) => [Math.round(p.x), Math.round(p.y)]), ids);
const steps = () => st(() => window.__cvStore.getState().past.length);
const zoomTo = async (pc) => {
  await page.locator('[data-region="zoom-level"]').click();
  await settle(page);
  await page.locator(".cv-zoom-menu .cv-dropdown-menu button", { hasText: new RegExp(`^${pc} %`) }).click();
  await settle(page);
};
const undo = async () => { await st(() => window.__cvStore.getState().undo()); await settle(page); };
const none = async () => { await page.keyboard.press("Escape"); await settle(page); };
/** The page fitted, and from there far enough out that every fan is a chip:
 *  a page this small is fitted with its fans open. */
const far = async () => { await page.keyboard.press("f"); await settle(page); await zoomTo(25); };
const box = (id) => page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox();
const middle = async (id) => { const b = await box(id); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };
/** A click where nothing but the empty canvas is. */
const clickPane = async () => {
  const p = await st(() => {
    const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
    for (let y = r.bottom - 30; y > r.top; y -= 17) for (let x = r.left + 30; x < r.right; x += 23) {
      if ([[0, 0], [8, 0], [-8, 0], [0, 8], [0, -8]].every(([dx, dy]) => document.elementFromPoint(x + dx, y + dy)?.classList.contains("react-flow__pane"))) return { x, y };
    }
    return null;
  });
  await page.mouse.click(p.x, p.y);
};
const wait = (ms) => page.waitForTimeout(ms);

await far();
await clickPane();
await settle(page);
check("far out every fan is a chip", (await chips().count()) === 6, String(await chips().count()));

// ------------------------------------------------------- the chips' places
const overlapping = () => st(() => {
  const r = [...document.querySelectorAll('[data-region="cluster-chip"]')].map((e) => ({ id: e.dataset.id, r: e.getBoundingClientRect() }));
  const out = [];
  r.forEach((a, i) => r.slice(i + 1).forEach((b) => {
    if (Math.min(a.r.right, b.r.right) - Math.max(a.r.left, b.r.left) > 0.5 && Math.min(a.r.bottom, b.r.bottom) - Math.max(a.r.top, b.r.top) > 0.5) out.push(`${a.id}/${b.id}`);
  }));
  return out;
});
await wait(200);
check("no two chips lie over each other", (await overlapping()).length === 0, (await overlapping()).join(" "));
await page.keyboard.press("Control+-");
await settle(page);
await wait(300);
check("nor further out, where they are closer together", (await overlapping()).length === 0, (await overlapping()).join(" "));
if (process.env.CV_SHOT) await page.screenshot({ path: `${process.env.CV_SHOT}-chips.png` });

// ------------------------------------------- the breadcrumb and the legend
const clear = async (what) => {
  const c = await page.locator('[data-region="canvas-crumbs"]').boundingBox();
  const l = await page.locator('[data-region="legend"]').boundingBox();
  check(`${what}: the legend stands under the breadcrumb`, c && l && l.y >= c.y + c.height, JSON.stringify({ c, l }));
};
await clear("fans folded");
await far();
await chip("d3").click();
await settle(page);
await wait(400);
await clear("a fan opened");
await page.locator('[data-region="canvas-crumbs"] button', { hasText: /^Diagram$/ }).click({ timeout: 4000 }).catch((e) => check("Diagram can be pressed", false, String(e).split("\n")[0]));
await settle(page);
check("Diagram folds the fan again", (await st(() => window.__cvStore.getState().drill.length)) === 0);
await page.locator('[data-region="canvas-crumbs"] [data-region="expand-all"]').click({ trial: true, timeout: 4000 }).then(() => check("Expand all can be pressed", true), (e) => check("Expand all can be pressed", false, String(e).split("\n")[0]));
await st(() => window.__cvStore.getState().expandAll());
await zoomTo(100);
await far();

// ------------------------------------------------------------- Select all
await page.keyboard.press("Control+a");
await settle(page);
check("Select all takes what is behind the chips", (await marked()) === ALL, `${await marked()} of ${ALL}`);
check("and says how much of it that is", (await message()) === `Selected ${ALL} devices, ${AWAY} of them folded away.`, await message());
check("the chips show it", (await page.locator('[data-region="cluster-chip"].is-chosen').count()) === 6);
check("and so does the inspector", /48 folded away/.test(await page.locator(".cv-inspector-title").innerText()), await page.locator(".cv-inspector-title").innerText().catch(() => ""));
await page.keyboard.press("Control+c");
await settle(page);
check("Copy takes all of it", (await message()) === `Copied ${ALL} devices, ${AWAY} of them folded away.`, await message());
await zoomTo(100);
check("the same is selected at 100 %", (await marked()) === ALL, String(await marked()));
await far();
check("and back out again", (await marked()) === ALL, String(await marked()));
await page.keyboard.press("Delete");
await settle(page);
check("Delete leaves nothing behind", (await count()) === 0, `${await count()} left`);
check("and says so", (await message()) === `Deleted ${ALL} devices, ${AWAY} of them folded away. Undo puts it back.`, await message());
await undo();
check("one undo brings all of it back", (await count()) === ALL, String(await count()));

// ------------------------------------ a new selection replaces the old one
await page.keyboard.press("Control+a");
await settle(page);
await none();
await page.keyboard.press("Control+a");
await settle(page);
// Out of the selection first: a click on one of several keeps them.
await clickPane();
await settle(page);
check("a click on empty canvas lets go of all of it", (await marked()) === 0, String(await marked()));
await chip("d2").click({ modifiers: ["Control"] });
await settle(page);
check("Ctrl+click on a chip selects what is behind it", (await markedIds()) === [1, 2, 3, 4, 5, 6, 7, 8].map((i) => `a2${i}`).join(","), await markedIds());
check("saying so", (await message()) === "Selected 8 devices, 8 of them folded away.", await message());
await clickPane();
await settle(page);
check("a click on empty canvas lets go of them and of their links", (await markedIds()) === "" && (await markedLinks()) === "", `${await markedIds()} ${await markedLinks()}`);
await chip("d2").click({ modifiers: ["Control"] });
await settle(page);
await page.locator('.react-flow__node[data-id="core"]').click();
await settle(page);
check("a click on a device selects it and nothing unseen", (await markedIds()) === "core", await markedIds());
await chip("d2").click({ modifiers: ["Control"] });
await settle(page);
await chip("d2").click({ modifiers: ["Control"] });
await settle(page);
check("a second Ctrl+click on the chip takes it out again", (await markedIds()) === "core", await markedIds());
check("with its links", (await markedLinks()) === "", await markedLinks());
await none();
await page.locator('.react-flow__node[data-id="d1"]').click();
await page.keyboard.press("Alt+ArrowDown");
await settle(page);
check("Alt and an arrow go to nothing behind a chip", (await markedIds()) === "d1", `${await markedIds()} ${await message()}`);
await page.keyboard.press("Alt+ArrowRight");
await settle(page);
check("and to the next device drawn", (await markedIds()) === "d2", await markedIds());
await none();

// ---------------------------------------------------------- a box, a lasso
{
  const a = await box("d1");
  const b = await box("d2");
  const from = { x: a.x - 12, y: a.y - 12 };
  const to = { x: b.x + b.width / 2, y: b.y + b.height + 2 };
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 10 });
  await page.mouse.up();
  await settle(page);
  check("a box round two devices takes their fans", (await marked()) === 18, await markedIds());
  check("and counts them", /^Selected 18 devices, 16 of them folded away\.$/.test(await message()), await message());
  await none();
  check("with nothing selected any more, the line does not say that they are", (await message()) === "", await message());
  await page.keyboard.down("Alt");
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x + 6, from.y, { steps: 6 });
  await page.mouse.move(to.x + 6, to.y, { steps: 6 });
  await page.mouse.move(from.x, to.y, { steps: 6 });
  await page.mouse.up();
  await page.keyboard.up("Alt");
  await settle(page);
  check("so does a lasso", (await marked()) === 18, await markedIds());
  check("and it counts them", /^Lasso caught 18 objects, 16 of them folded away/.test(await message()), await message());
  await none();
}

// --------------------------------------------- a device goes with its fan
{
  const drag = async (id, dx, dy) => {
    const m = await middle(id);
    await page.mouse.move(m.x, m.y);
    await page.mouse.down();
    await page.mouse.move(m.x + dx / 2, m.y + dy / 2, { steps: 5 });
    await page.mouse.move(m.x + dx, m.y + dy, { steps: 5 });
    await page.mouse.up();
    await settle(page);
    await wait(50);
  };
  const was = await at("d1", "a11", "a18", "d2", "a21");
  const before = await steps();
  await drag("d1", -40, 60);
  const now = await at("d1", "a11", "a18", "d2", "a21");
  const by = (i) => `${now[i][0] - was[i][0]},${now[i][1] - was[i][1]}`;
  check("a dragged device takes its folded fan along", by(0) !== "0,0" && by(1) === by(0) && by(2) === by(0), `${by(0)} ${by(1)} ${by(2)}`);
  check("and nobody else's", by(3) === "0,0" && by(4) === "0,0", `${by(3)} ${by(4)}`);
  check("saying what moved", (await message()) === "Moved 9 devices, 8 of them folded away.", await message());
  check("one step", (await steps()) === before + 1, `${(await steps()) - before}`);
  await wait(300);
  check("and still saying it once the drag is over", (await message()) === "Moved 9 devices, 8 of them folded away.", await message());
  await undo();
  check("undone, it is not said any more", !/^Moved/.test(await message()), await message());
  check("which one undo puts back whole", JSON.stringify(await at("d1", "a11", "a18")) === JSON.stringify(was.slice(0, 3)), JSON.stringify(await at("d1", "a11", "a18")));

  await none();
  await page.locator('.react-flow__node[data-id="d1"]').click();
  const s0 = await steps();
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press("Shift+ArrowRight");
  await settle(page);
  check("the arrow keys carry it too", JSON.stringify(await at("d1", "a11")) === JSON.stringify([[was[0][0] + 120, was[0][1]], [was[1][0] + 120, was[1][1]]]), JSON.stringify(await at("d1", "a11")));
  check("as one step to undo", (await steps()) === s0 + 1, String((await steps()) - s0));
  await undo();
  check("which puts all of it back", JSON.stringify(await at("d1", "a11")) === JSON.stringify(was.slice(0, 2)), JSON.stringify(await at("d1", "a11")));

  await none();
  await page.locator('.react-flow__node[data-id="d1"]').click();
  await page.locator('.react-flow__node[data-id="core"]').click({ modifiers: ["Control"] });
  await page.keyboard.press("Control+Alt+t");
  await settle(page);
  check("lining up brings the fan", JSON.stringify(await at("d1", "a11")) === JSON.stringify([[was[0][0], 0], [was[1][0], was[1][1] - was[0][1]]]), JSON.stringify(await at("d1", "a11")));
  check("counted", (await message()) === "Moved 9 objects, 8 of them folded away.", await message());
  await undo();
  await none();
}

// ------------------------------------------------- a folded site's one box
{
  await st(() => window.__cvStore.getState().setFoldedGroups(["site:Annex"]));
  await settle(page);
  const id = "collapsed:site:Annex";
  const was = await at("a51", "a68", "d5");
  const m = await middle(id);
  await page.mouse.click(m.x, m.y);
  await settle(page);
  check("a click on a folded site selects what is in it", (await marked()) === 16, await markedIds());
  await page.mouse.move(m.x, m.y);
  await page.mouse.down();
  await page.mouse.move(m.x - 30, m.y + 30, { steps: 6 });
  await page.mouse.up();
  await settle(page);
  await wait(50);
  const now = await at("a51", "a68", "d5");
  const by = (i) => `${now[i][0] - was[i][0]},${now[i][1] - was[i][1]}`;
  check("and a drag of it moves the site, as it stands", by(0) !== "0,0" && by(0) === by(1) && by(2) === "0,0", `${by(0)} ${by(1)} ${by(2)}`);
  if (process.env.CV_SHOT) await page.screenshot({ path: `${process.env.CV_SHOT}-site.png` });
  await undo();
  await none();
  const INSIDE = [5, 6].flatMap((d) => [1, 2, 3, 4, 5, 6, 7, 8].map((i) => `a${d}${i}`)).join(",");

  await chip(id).click({ modifiers: ["Control"] });
  await settle(page);
  check("Ctrl+click on its chip selects what is in it", (await markedIds()) === INSIDE, await markedIds());
  await page.locator('.react-flow__node[data-id="core"]').click();
  await settle(page);
  check("and a click on another device lets go of it, with its links", (await markedIds()) === "core" && (await markedLinks()) === "", `${await markedIds()} ${await markedLinks()}`);
  await chip(id).click({ modifiers: ["Control"] });
  await settle(page);
  const c = await middle(id);
  await page.keyboard.down("Control");
  await page.mouse.click(c.x, c.y);
  await page.keyboard.up("Control");
  await settle(page);
  check("so does a Ctrl+click on its box", (await markedIds()) === "core" && (await markedLinks()) === "", `${await markedIds()} ${await markedLinks()}`);
  await none();

  await page.keyboard.press("Control+a");
  await settle(page);
  await page.mouse.click(c.x, c.y, { button: "right" });
  await settle(page);
  check("a right-click on its box keeps a selection it is part of", (await marked()) === ALL, String(await marked()));
  await page.keyboard.press("Escape");
  await none();
  await page.locator('.react-flow__node[data-id="core"]').click();
  await page.mouse.click(c.x, c.y, { button: "right" });
  await settle(page);
  check("and one that it is not part of becomes what is in it", (await markedIds()) === INSIDE, await markedIds());
  check("with no object named that is not there", (await st(() => window.__cvStore.getState().selectedNodeId)) === null);
  await page.keyboard.press("Escape");
  await none();

  await page.locator('.react-flow__node[data-id="d5"]').click();
  await page.keyboard.press("Alt+ArrowDown");
  await settle(page);
  check("Alt and an arrow go to the box as to a device", (await markedIds()) === INSIDE && (await message()) === "Annex selected", `${await markedIds()} ${await message()}`);
  await none();

  await st(() => window.__cvStore.getState().setCanvasFilter({ text: "ACC-6-8", hide: true }));
  await settle(page);
  await page.keyboard.press("Control+a");
  await settle(page);
  check("of a site a filter hides most of, Select all takes what matches", (await markedIds()) === "a68", await markedIds());
  await none();
  const f = await middle(id);
  await page.mouse.click(f.x, f.y);
  await settle(page);
  check("and so does a click on its box", (await markedIds()) === "a68", await markedIds());
  await none();
  await st(() => window.__cvStore.getState().setCanvasFilter(null));
  await settle(page);
  await st(() => window.__cvStore.getState().setFoldedGroups([]));
  await settle(page);
}

// -------------------------- the same devices in the Monitored objects table
{
  await st(() => window.__cvStore.getState().select("a11", null));
  await settle(page);
  const row = page.locator('.cv-targets tr[data-id="a11"]');
  const name = row.locator("td.cv-name");
  const line = async () => (await name.boundingBox()).height;
  check("a long name is on one line where the table has the room", (await line()) < 36, String(await line()));
  await st(() => window.__cvStore.getState().setDockPlacement("objects", "right"));
  await settle(page);
  await row.scrollIntoViewIfNeeded();
  check("and on two in the dock on the right", (await line()) < 52, String(await line()));
  const seen = await page.evaluate(() => {
    const body = document.querySelector(".cv-panel-body");
    let el = document.querySelector(".cv-targets");
    while (el && el.scrollWidth <= el.clientWidth) el = el.parentElement;
    if (!el) return null;
    el.scrollLeft = 9999;
    const r = document.querySelector('.cv-targets tr[data-id="a11"] td.cv-name').getBoundingClientRect();
    const b = body.getBoundingClientRect();
    return { scrolled: el.scrollLeft, left: r.left - b.left, right: r.right, end: b.right, on: document.elementFromPoint(r.left + 20, r.top + r.height / 2)?.closest("td")?.className };
  });
  check("scrolled sideways to the results, the name stays in sight", seen === null || (seen.scrolled > 0 && seen.left >= -1 && seen.left < 4 && seen.on === "cv-name"), JSON.stringify(seen));
  // With something to read in the columns past the name.
  await st(() => {
    const s = window.__cvStore.getState();
    const probe = { id: "p-a11", objectId: "a11", kind: "tcp", port: 2778, target: "192.0.2.211", isPrimary: true, enabled: true, intervalMs: 5000 };
    const runtime = new Map(s.runtime);
    runtime.set("p-a11", { probeId: "p-a11", status: "down", lastRttMs: null, lastSuccessMs: null, lastFailureMs: Date.now(), lastSummary: "Connection refused on port 2778", consecutiveFailures: 3, failureThreshold: 3 });
    window.__cvStore.setState({ doc: { ...s.doc, probes: [probe] }, runtime });
  });
  for (const width of [1280, 1150, 1000]) {
    await page.setViewportSize({ width, height: 950 });
    await settle(page);
    await wait(200);
    const cells = await page.evaluate(() => {
      const body = document.querySelector(".cv-panel-body");
      body.scrollLeft = 0;
      const row = document.querySelector('.cv-targets tr[data-id="a11"]');
      const [name, target, last] = [2, 4, 7].map((i) => row.children[i]);
      const out = { dock: Math.round(body.clientWidth), name: Math.round(name.getBoundingClientRect().width), tall: Math.round(name.getBoundingClientRect().height) };
      // Each scrolled until it starts where the name ends.
      // The name moves too until it is at the edge, so more than once.
      for (const [key, cell] of [["target", target], ["last", last]]) {
        for (let i = 0; i < 4; i += 1) body.scrollLeft += cell.getBoundingClientRect().left - name.getBoundingClientRect().right;
        const r = cell.getBoundingClientRect();
        const from = Math.max(r.left, name.getBoundingClientRect().right);
        out[key] = Math.round(Math.min(r.right, body.getBoundingClientRect().left + body.clientWidth) - from);
        out[`${key}Whole`] = Math.round(r.width);
        out[`${key}Says`] = cell.textContent;
      }
      return out;
    });
    if (process.env.CV_SHOT) await page.screenshot({ path: `${process.env.CV_SHOT}-dock-${width}.png` });
    // Half of the dock, less its scroll bar, is there for them: a target
    // whole, a result whole or as much of it as that half holds.
    const room = cells.dock * 0.45;
    check(`at ${width} px the target and the result can be read past the name`, /192\.0\.2\.211/.test(cells.targetSays) && /refused/.test(cells.lastSays) && cells.target >= Math.min(cells.targetWhole - 1, room) && cells.last >= Math.min(cells.lastWhole - 1, room), JSON.stringify(cells));
  }
  await page.setViewportSize({ width: 1500, height: 950 });
  await settle(page);
  await far();
  await wait(200);
  const room = await st(() => {
    const c = document.querySelector('[data-region="canvas-crumbs"]').getBoundingClientRect();
    const all = document.querySelector('[data-region="expand-all"]').getBoundingClientRect();
    const canvas = document.querySelector(".cv-canvas").getBoundingClientRect();
    const mid = document.elementFromPoint(all.left + all.width / 2, all.top + all.height / 2);
    return { inside: c.right <= canvas.right && all.right <= c.right && all.bottom <= c.bottom + 1, on: mid?.dataset?.region };
  });
  check("beside it, the breadcrumb is whole and Expand all can be pressed", room.inside && room.on === "expand-all", JSON.stringify(room));
  await clear("in a narrow canvas");
  if (process.env.CV_SHOT) await page.screenshot({ path: `${process.env.CV_SHOT}-right.png` });
}

// --------------------- chosen in a list while it is behind a chip
{
  await st(() => { const s = window.__cvStore.getState(); s.setFoldedGroups([]); s.setDrill([]); s.selectNone(); });
  await far();
  // As a row of Monitored objects chooses it.
  await st(() => window.__cvStore.getState().select("a11", null));
  await settle(page);
  const lit = () => page.locator('[data-region="cluster-chip"].is-chosen').evaluateAll((els) => els.map((e) => e.dataset.id).join(","));
  check("a folded device chosen in a list is shown on the chip that holds it", (await lit()) === "d1" && /1 selected/.test(await chip("d1").innerText()), `${await lit()} ${await chip("d1").innerText()}`);
  await st(() => window.__cvStore.getState().select(null, "d2-a21"));
  await settle(page);
  check("so is a link whose end is behind one", (await lit()) === "d2", await lit());
  await st(() => window.__cvStore.getState().selectNone());
  await settle(page);
  check("and nothing chosen, no chip stands out", (await lit()) === "", await lit());
}

// --------------------- opened, zoomed in and fitted again without a pause
// Everything expanded stays open until the view goes in and out again. Gone
// back out before the wheel had come to rest, it counted for nothing, and
// the fans stayed open under a tick that says they fold.
{
  await st(() => { const s = window.__cvStore.getState(); s.setFoldedGroups([]); s.setDrill([]); });
  // More than a window shows whole: fitted, its fans fold.
  await st(() => {
    const s = window.__cvStore.getState();
    const like = s.doc.pages[0].nodes.find((n) => n.id === "a21");
    const more = Array.from({ length: 90 }, (_, i) => ({ ...like, id: `more${i}`, selected: false, position: { x: (i % 30) * 160, y: 2600 + Math.floor(i / 30) * 200 }, data: { ...like.data, label: `MORE-${i}`, deviceType: "server", site: "" } }));
    window.__cvStore.setState({ doc: { ...s.doc, pages: s.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [...p.nodes, ...more] } : p)) } });
  });
  await none();
  await page.keyboard.press("f");
  await settle(page);
  const folded = () => st(() => window.__cvStore.getState().autoCollapsed.length);
  await page.waitForFunction(() => window.__cvStore.getState().autoCollapsed.length > 0, null, { timeout: 5000 }).catch(() => undefined);
  const all = await folded();
  await st(() => window.__cvStore.getState().expandAll());
  await settle(page);
  check("everything expanded, the fans stay open where the view is", all > 0 && (await folded()) === 0, `${all} ${await folded()}`);
  const pane = await page.locator(".cv-canvas").boundingBox();
  await page.mouse.move(pane.x + pane.width / 2, pane.y + pane.height / 2);
  await page.keyboard.down("Control");
  // Until the wheel has been taken in past the line; its gesture has not
  // ended yet.
  const zoom = () => st(() => Number(document.querySelector(".react-flow__viewport").style.transform.match(/scale\(([\d.]+)\)/)?.[1]));
  let past = false;
  for (let i = 0; i < 60 && !past; i += 1) {
    await page.mouse.wheel(0, -120);
    past = (await zoom()) > 0.45;
  }
  await page.keyboard.up("Control");
  check("the wheel brings the view in past the line", past, String(await zoom()));
  await page.keyboard.press("f");
  await page.waitForFunction((n) => window.__cvStore.getState().autoCollapsed.length === n, all, { timeout: 5000 }).catch(() => undefined);
  check("zoomed in and at once out again, they fold", (await folded()) === all && (await zoom()) < 0.4, `${await folded()} of ${all} at ${await zoom()}`);
}

await browser.close();
console.log(failures === 0 ? "\nall folds checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
