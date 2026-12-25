// The dock — the same tabs grouped by what they answer, the job
// strip along its bottom with the clock, and Pop out, which sends it down the
// right of the window and is remembered. Stubbed backend; the dock is window
// state and touches nothing behind the bridge.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Discovered", address: "192.0.2.10", isPrimary: true }], locked: false, maintenance: false, showDetails: true },
});

const project = {
  meta: { id: "dock", name: "Dock", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [device("n1", "CORE-SW1", 0, 0), device("n2", "ACCESS-SW7", 0, 300)],
    edges: [],
    probes: [],
    canvas: {},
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
    invoke(cmd, args = {}) {
      // The window's own full screen, which a presentation is shown on.
      if (cmd === "window_full_screen") return Promise.resolve(window.__full === true);
      if (cmd === "plugin:window|set_fullscreen") { window.__full = args.value; return Promise.resolve(null); }
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // The project keeps a subnet for the ping sweep, so the sweep's tab
      // asks about it as soon as it is drawn (see below).
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", sweepSubnets: "192.0.2.0/24" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
const pageErrors = [];
page.on("pageerror", (e) => { pageErrors.push(String(e).slice(0, 300)); console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const box = (sel) => page.locator(sel).first().boundingBox();

// With no monitored link there are no dots, and their canvas is not kept as
// a layer of its own for nothing.
check("with no dots to draw, the dots canvas is not a layer of its own",
  (await page.evaluate(() => getComputedStyle(document.querySelector("canvas.cv-link-dots")).willChange)) === "auto",
  await page.evaluate(() => getComputedStyle(document.querySelector("canvas.cv-link-dots")).willChange));

// ------------------------------------------------------------- the groups

const groups = page.locator(".cv-panel .cv-tabs .cv-tab-group");
check("the tabs sit in four groups", (await groups.count()) === 4, `${await groups.count()}`);
const names = await page.locator(".cv-tab-group-name").allTextContents();
check("named Monitor, Discover, Paths and Ops, in that order",
  JSON.stringify(names) === JSON.stringify(["Monitor", "Discover", "Paths", "Ops"]), names.join(" | "));

const under = async (group) => page.locator(`.cv-tab-group[data-group="${group}"] button[role="tab"]`).allInnerTexts();
check("Monitor holds the objects, the timeline and Compare runs, with their counts",
  JSON.stringify(await under("monitor")) === JSON.stringify(["Monitored objects (2)", "Event timeline (0)", "Compare runs"]), (await under("monitor")).join(" | "));
// Collect is under Discover devices ▸ Advanced now.
check("Discover holds the crawler and the ping sweep",
  JSON.stringify(await under("discover")) === JSON.stringify(["Discover devices", "Ping sweep"]), (await under("discover")).join(" | "));
check("Paths holds the four answers to where it goes",
  JSON.stringify(await under("paths")) === JSON.stringify(["Path-Trace", "Path check", "Tracert", "Where is"]), (await under("paths")).join(" | "));
check("Ops holds Backups, SSH and the Console",
  JSON.stringify(await under("ops")) === JSON.stringify(["Backups", "SSH", "Console"]), (await under("ops")).join(" | "));
check("every tab is there exactly once", (await page.locator('.cv-panel button[role="tab"]').count()) === 12);

// the arrows still walk the tabs, past the group headings.
await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).focus();
await page.keyboard.press("ArrowRight");
await settle(page);
check("the right arrow moves to the timeline", (await st(() => window.__cvStore.getState().dockTab)) === "events");
await page.keyboard.press("ArrowRight");
await settle(page);
check("then to Compare runs", (await st(() => window.__cvStore.getState().dockTab)) === "compare");
await page.keyboard.press("ArrowRight");
await settle(page);
check("and on into the next group", (await st(() => window.__cvStore.getState().dockTab)) === "crawl");
check("which the rail marks as Discover", (await page.locator(".cv-nav-item.is-current").innerText()) === "Discover");
await page.keyboard.press("End");
await settle(page);
check("End reaches the Console, the last tab", (await st(() => window.__cvStore.getState().dockTab)) === "console");
await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).click();
await settle(page);

// ------------------------------------------------------------- the strip

check("the strip runs along the dock's bottom",
  (await box(".cv-panel .cv-dock-strip")).y > (await box(".cv-panel-body")).y);
// The clock lives in the top bar now, in sight on every screen; the strip is the jobs' line.
const clock = page.locator(".cv-topbar .cv-clock");
const dtg = await clock.innerText();
check("with the clock in the DTG the setting starts on", /^\d{6}Z [A-Z]{3} \d{2}$/.test(dtg), dtg);
await st(() => window.__cvStore.getState().setSettings({ timeFormat: "local-24" }));
await settle(page);
const local = await clock.innerText();
check("and the clock follows Settings ▸ Times", local !== dtg && /\d{2}:\d{2}/.test(local), local);
await st(() => window.__cvStore.getState().setSettings({ timeFormat: "dtg-zulu" }));

check("no job, no job line", (await page.locator(".cv-dock-strip .cv-job").count()) === 0);
await st(() => window.__cvStore.getState().setJobs([{ id: 7, kind: "backup", state: "running", phase: "saving", done: 2, total: 5, startedMs: Date.now() - 5000 }]));
await settle(page);
const line = page.locator(".cv-dock-strip .cv-job");
check("a running job shows in the strip", (await line.count()) === 1);
check("with what it is and how far it has got", /Backup.*2 of 5/.test(await line.innerText()), await line.innerText());
check("and Cancel", (await line.locator("button", { hasText: "Cancel" }).count()) === 1);
check("the top bar does not repeat it while the dock is in sight", (await page.locator(".cv-topbar .cv-jobs").count()) === 0);

await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
await settle(page);
// Along the window's foot, which stands in for the dock's strip there. Not
// in the top bar, where it took the room of the project's name and of the
// save state.
check("a screen over the dock puts the job line along the window's foot instead", (await page.locator(".cv-foot .cv-jobs .cv-job").count()) === 1 && (await page.locator(".cv-foot .cv-job").isVisible()));
check("with its Cancel", (await page.locator(".cv-foot .cv-job button", { hasText: "Cancel" }).count()) === 1);
check("and not in the top bar", (await page.locator(".cv-topbar .cv-jobs").count()) === 0);
await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
await settle(page);
check("and back", (await page.locator(".cv-foot .cv-jobs").count()) === 0 && (await line.count()) === 1);
// Diagram on the rail is the diagram alone: the dock is folded to its strip.
check("Diagram on the rail folds the dock, the job line still in its strip", (await page.locator(".cv-panel.is-collapsed .cv-dock-strip .cv-job").count()) === 1);
await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
await settle(page);

await page.locator(".cv-panel button", { hasText: /^Hide$/ }).click();
await settle(page);
check("folded away, the dock still shows the strip", (await page.locator(".cv-panel.is-collapsed .cv-dock-strip .cv-job").count()) === 1);
await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
await settle(page);
await st(() => window.__cvStore.getState().setJobs([]));

// ------------------------------ maximised only while open along the bottom
// Maximise gives the dock the diagram's room. That is for a dock open along
// the bottom: left over from a bottom tab, it must not take the diagram away
// once the dock is folded, with nothing drawn in its place.
{
  const diagram = () => page.locator(".cv-main").isVisible();
  await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).click();
  await settle(page);
  await page.locator('.cv-panel [data-region="dock-max"]').click();
  await settle(page);
  check("Maximise gives the dock the diagram's room", !(await diagram()));
  await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
  await settle(page);
  check("a tab that opens down the right leaves the diagram in sight", await diagram());
  await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
  await settle(page);
  check("and folding the dock from there keeps the diagram", (await page.locator(".cv-panel.is-collapsed").count()) === 1 && await diagram());
  await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
  await settle(page);
  await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).click();
  await settle(page);
  check("back on the bottom tab the dock is maximised as it was left", !(await diagram()));
  await page.locator(".cv-panel button", { hasText: /^Hide$/ }).click();
  await settle(page);
  check("a maximised dock folded away gives the diagram back", (await page.locator(".cv-panel.is-collapsed").count()) === 1 && await diagram());
  await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
  await settle(page);
  await st(() => window.__cvStore.getState().setPresenting(true));
  await settle(page);
  check("and presenting shows the diagram, not an empty window", await diagram());
  await st(() => window.__cvStore.getState().setPresenting(false));
  await settle(page);
  await page.locator('.cv-panel [data-region="dock-max"]').click();
  await settle(page);
  check("Restore brings the diagram back beside the dock", await diagram());
}

// --------------------------------------------- not checked, and the counts
{
  await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).click();
  await settle(page);
  // This project has never been checked, so the list says so.
  check("before any check has run, the list says so",
    (await page.locator(".cv-nocheck").count()) === 1 && /Checks have not run/.test(await page.locator(".cv-nocheck").innerText()));
  check("with Start checks on the banner", (await page.locator('[data-region="banner-start-checks"]').count()) === 1);
  // Not checked reads as the word, not "Unknown".
  check("the rows read Not checked, not Unknown",
    (await page.locator(".cv-targets .cv-status-chip.is-unknown").first().innerText()).includes("Not checked"));
  // What a device is, in the words the palette has for it.
  const types = await page.locator(".cv-targets tbody tr[data-id] td:nth-child(4)").allInnerTexts();
  check("the Type column says what a device is in words", types.length > 0 && types.every((x) => x === "Access switch"), JSON.stringify(types));
  // The top bar's health counts are buttons into the list.
  const notChecked = page.locator('.cv-topbar [data-region="count-unknown"]');
  check("the top bar counts the two as not checked", /2/.test(await notChecked.innerText()) && (await notChecked.getAttribute("title")) === "Show the Not checked list");
  // Down count opens the list filtered to Down.
  await page.locator('.cv-topbar [data-region="count-down"]').click();
  await settle(page);
  check("clicking the Down count opens the list filtered to Down",
    (await st(() => window.__cvStore.getState().dockTab)) === "objects" &&
    (await page.locator('.cv-panel-seg button.is-on').innerText()) === "Down");
  // Up relabelled from Healthy.
  check("the Up count carries the new word", (await page.locator('.cv-topbar [data-region="count-healthy"]').getAttribute("title")) === "Show the Up list");
  await page.locator('.cv-panel-seg button', { hasText: "All" }).click();
  await settle(page);
}

// --------------------------------------------- an empty list says which empty
// What the list's last row says, and whether it reaches the table's right
// edge as the heading above it does.
const lastRow = () => page.evaluate(() => {
  const table = document.querySelector(".cv-panel table.cv-targets");
  const cell = table?.querySelector("tbody tr:last-child td");
  if (!table || !cell) return null;
  const t = table.getBoundingClientRect();
  const c = cell.getBoundingClientRect();
  return { text: cell.innerText.trim(), tableRight: Math.round(t.right), cellRight: Math.round(c.right), columns: table.querySelectorAll("thead th").length, span: cell.colSpan };
});
{
  await page.locator(".cv-panel-search").fill("no-such-device");
  await settle(page);
  const none = await lastRow();
  check("a filter that matches nothing says so", /Nothing matches this filter/.test(none?.text ?? ""), JSON.stringify(none));
  check("in a row as wide as the table", none !== null && none.span === none.columns && none.cellRight >= none.tableRight - 1, JSON.stringify(none));
  await page.locator(".cv-panel-search").fill("");
  await settle(page);
}

// --------------------------------------------- what was said does not stay
// The line at the top of the dock says what was last done. It goes when it
// is put away, when a run starts after it has been read, and by itself.
{
  const line = page.locator(".cv-panel .cv-panel-message");
  // What it says now, without waiting for it to be there: it may be gone.
  const said = async () => (await line.allInnerTexts()).join(" ");
  const say = async (text) => {
    await st((text) => window.__cvStore.getState().setStatusMessage(text), text);
    // Somebody is at the window to read it.
    await page.mouse.move(400, 300);
    await page.mouse.move(410, 310);
    await settle(page);
  };
  await say("Arranged 2 devices into 2 layers.");
  check("what was done is said at the top of the dock", /Arranged 2 devices/.test(await said()));
  const away = line.getByRole("button", { name: "Put this message away" });
  check("with a button that puts it away", (await away.count()) === 1);
  if (await away.count()) await away.click();
  await settle(page);
  check("which does", (await line.count()) === 0, await said());

  await say("Applied 2 of 2 changes.");
  await page.waitForTimeout(3300);
  await st(() => window.__cvStore.getState().applyJobEvent({ id: 21, kind: "backup", state: "running", phase: "saving", done: 0, total: 2, startedMs: Date.now() }));
  await settle(page);
  check("a run that starts takes what was said before it off the dock", (await line.count()) === 0, await said());
  await st(() => window.__cvStore.getState().setJobs([]));

  await say("Loaded the Example profile. Passwords are not part of a profile.");
  check("the next thing said is shown", /Loaded the Example profile/.test(await said()));
  await page.waitForTimeout(4000);
  check("and is still there a few seconds on", (await line.count()) === 1);
  await page.waitForTimeout(8000);
  await settle(page);
  check("left alone, it goes by itself", (await line.count()) === 0, await said());

  // The same thing said again is a new line with its own time: a refusal
  // repeated nine seconds after the first must not go a second later.
  await say("Give a login first.");
  await page.waitForTimeout(8000);
  await say("Give a login first.");
  await page.waitForTimeout(4000);
  check("said again in the same words, it stays its own time", (await line.count()) === 1, await said());
  await away.click().catch(() => undefined);
  await settle(page);
}

// ------------------------------------------------------------- pop out

const side = page.locator('[data-action="dock-side"]');
check("on a wide-table tab the dock offers to dock to the right", (await side.innerText()) === "Dock to the right");
const below = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas") };
check("and starts along the bottom, under the canvas", below.panel.y >= below.canvas.y + below.canvas.height - 1,
  JSON.stringify(below));
await side.click();
await settle(page);
const right = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas"), inspector: await box(".cv-inspector"), main: await box(".cv-main") };
check("Pop out puts the dock down the right of the window",
  right.panel.x >= right.canvas.x + right.canvas.width && right.panel.x + right.panel.width >= 1498, JSON.stringify(right));
check("the full height of the body", right.panel.height > 800, `${right.panel.height}`);
check("without the inspector running under it", right.inspector.x + right.inspector.width <= right.panel.x + 1, JSON.stringify(right));
check("and the button now reads Dock below", (await side.innerText()) === "Dock below");
check("the tabs still answer", (await page.locator('.cv-panel button[role="tab"]').count()) === 12);

// F5 hides the dock wherever it is.
await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
await page.keyboard.press("F5");
// The window is asked for full screen, which answers in its own time;
// leaving presentation before it has been entered leaves the window full screen.
await page.waitForFunction(() => window.__full === true);
await settle(page);
check("presenting hides the popped-out dock", (await page.locator(".cv-panel").isVisible()) === false);
await page.keyboard.press("Escape");
await settle(page);
check("and Escape brings it back where it was", (await page.locator(".cv-panel").isVisible()) === true && (await box(".cv-panel")).x > 800);

// Remembered on this machine, like the panels.
await page.reload({ waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page);
}
check("the side is remembered across a reopen", (await box(".cv-panel")).x > 800 && (await side.innerText()) === "Dock below");
await side.click();
await settle(page);
const back = { panel: await box(".cv-panel"), canvas: await box(".cv-canvas") };
check("Dock below puts it back under the canvas", back.panel.y >= back.canvas.y + back.canvas.height - 1 && back.panel.width > 1200,
  JSON.stringify(back));
check("and that is remembered too, keyed by the tab",
  (await st(() => JSON.parse(localStorage.getItem("corelens.view.dockPlacements") ?? "{}"))).objects === "bottom");

// ---------------------------------------------- a window of its own
// The dock moved into a second window: the same panel, drawn from the same
// state, with the main window's room given back to the diagram.
{
  const canvasBefore = await box(".cv-canvas");
  const [dock] = await Promise.all([
    page.context().waitForEvent("page"),
    page.locator('[data-action="dock-window"]').click(),
  ]);
  await dock.waitForSelector(".cv-panel.is-detached");
  await settle(page);
  check("the dock opens in a window of its own", (await dock.locator(".cv-panel.is-detached").count()) === 1);
  check("and leaves the main window", (await page.locator(".cv-panel").count()) === 0);
  // A maximise left on does not empty the main window while the dock is away.
  await st(() => window.__cvStore.getState().setDockMax(true));
  await settle(page);
  check("a dock maximised before it left takes nothing from the main window", await page.locator(".cv-main").isVisible());
  await st(() => window.__cvStore.getState().setDockMax(false));
  await settle(page);
  const canvasAfter = await box(".cv-canvas");
  check("whose diagram takes the room it had", canvasAfter.height > canvasBefore.height + 100 || canvasAfter.width > canvasBefore.width + 100,
    JSON.stringify({ before: canvasBefore, after: canvasAfter }));
  const look = await dock.evaluate(() => {
    const panel = document.querySelector(".cv-panel");
    const r = panel.getBoundingClientRect();
    const cs = getComputedStyle(panel);
    return { w: r.width, h: r.height, vw: innerWidth, vh: innerHeight, bg: cs.backgroundColor, font: getComputedStyle(document.body).fontFamily,
      sheets: document.querySelectorAll("style, link[rel=stylesheet]").length, title: document.title };
  });
  const mainBg = await page.evaluate(() => { const e = document.createElement("i"); e.style.color = "var(--chrome)"; document.body.appendChild(e); const c = getComputedStyle(e).color; e.remove(); return c; });
  check("it fills its window", look.w >= look.vw - 1 && look.h >= look.vh - 1, JSON.stringify(look));
  check("dressed in the application's own stylesheet", look.sheets > 0 && look.bg === mainBg, JSON.stringify({ bg: look.bg, mainBg, sheets: look.sheets }));
  check("and named for the project", /Corelens Desktop/.test(look.title) && /Dock/.test(look.title), look.title);
  check("every tab is there", (await dock.locator('.cv-panel button[role="tab"]').count()) === 12);

  // One program, one state: a click in that window is a change in this one.
  await dock.locator('.cv-panel button[role="tab"]', { hasText: "Event timeline" }).click();
  await settle(page);
  check("a tab chosen there is the tab the application is on", (await st(() => window.__cvStore.getState().dockTab)) === "events");
  await dock.locator('.cv-panel button[role="tab"]', { hasText: /^Monitored objects/ }).click();
  await settle(dock);
  check("the monitored objects are listed there", (await dock.locator(".cv-panel tr", { hasText: "CORE-SW1" }).count()) >= 1);
  await dock.locator(".cv-panel tr", { hasText: "ACCESS-SW7" }).first().click();
  await settle(page);
  check("and choosing a row there selects the device on the diagram here",
    (await st(() => window.__cvStore.getState().selectedNodeId)) === "n2", String(await st(() => window.__cvStore.getState().selectedNodeId)));
  // …and a change made here is drawn there.
  await st(() => window.__cvStore.getState().updateNodeData("n1", { label: "CORE-RENAMED" }));
  await settle(dock);
  check("a device renamed in the main window is renamed in the dock's", (await dock.locator(".cv-panel tr", { hasText: "CORE-RENAMED" }).count()) >= 1);

  // Other screens do not take a detached dock away.
  check("the side and hide buttons give way to the one that brings it back",
    (await dock.locator('[data-action="dock-side"]').count()) === 0 && (await dock.locator('[data-action="dock-window"]').getAttribute("aria-pressed")) === "true");

  await dock.locator('[data-action="dock-window"]').click();
  await settle(page);
  check("the button there brings the dock back", (await page.locator(".cv-panel").count()) === 1 && (await st(() => window.__cvStore.getState().dockDetached)) === false);
  check("and its window closes", dock.isClosed());

  // Closing the window itself is the other way back.
  const [again] = await Promise.all([
    page.context().waitForEvent("page"),
    page.locator('[data-action="dock-window"]').click(),
  ]);
  await again.waitForSelector(".cv-panel.is-detached");
  await again.close();
  await settle(page);
  check("closing the dock's window puts the dock back in the main one",
    (await page.locator(".cv-panel").count()) === 1 && (await st(() => window.__cvStore.getState().dockDetached)) === false);
  check("and nothing was thrown on the way", pageErrors.length === 0, pageErrors.join(" | ").slice(0, 300));
}

// One tab that fails does not take the others with it. The sweep's tab
// opens on the subnet the project keeps and asks the backend what it holds;
// the stub answers that question with nothing it can use, which is enough
// to break that one tab.
{
  await st(() => { const s = window.__cvStore.getState(); s.setPanelOpen(true); s.requestPanelTab("discover"); });
  await settle(page);
  const broke = (await page.locator(".cv-panel .cv-boundary").filter({ hasText: /stopped working/ }).count()) > 0;
  check("(the fixture breaks the Ping sweep tab)", broke);
  const strip = page.locator('.cv-panel button[role="tab"]');
  check("the tab strip is still there", (await strip.count()) > 3, String(await strip.count()));
  await strip.filter({ hasText: /^Backups/ }).first().click().catch(() => {});
  await settle(page);
  check("and another tab opens and works",
    (await st(() => window.__cvStore.getState().dockTab)) === "backup" && (await page.locator(".cv-panel").filter({ hasText: /stopped working/ }).count()) === 0);
}

// ------------------------------------------- a long branch, drawn in part
// A branch of more rows than are drawn at once shows a window of them with
// a row above or below for the rest. Two sites: HQ with 150 devices, DC
// with 300; the first 150 of each are named "zq", the rest of DC "wv".
{
  const errorsBefore = pageErrors.length;
  await st(() => {
    const s = window.__cvStore.getState();
    const add = (id, label, site) => s.addNode({
      id, type: "device", position: { x: 600 + (Number(id.slice(1)) % 20) * 90, y: (id[0] === "h" ? 0 : 1200) + Math.floor(Number(id.slice(1)) / 20) * 90 }, width: 76, height: 76,
      data: { label, deviceType: "access-switch", site, tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
    });
    const pad = (i) => String(i).padStart(3, "0");
    for (let i = 0; i < 150; i += 1) add(`h${pad(i)}`, `HQ-zq${pad(i)}`, "HQ");
    for (let i = 0; i < 300; i += 1) add(`d${pad(i)}`, i < 150 ? `DC-zq${pad(i)}` : `DC-wv${pad(i)}`, "DC");
    s.select(null, null);
    s.setPanelOpen(true);
    s.requestPanelTab("objects");
  });
  await settle(page);
  // Opens a site and the role under it by hand, so they stay open whatever is selected.
  const openByHand = async (site) => {
    for (let step = 0; step < 2; step += 1) {
      const clicked = await page.evaluate((site) => {
        const rows = [...document.querySelectorAll(".cv-panel table tr.cv-tree-branch")];
        const at = rows.findIndex((r) => r.querySelector(".cv-tree-label")?.textContent === site);
        if (at < 0) return "no site";
        if (rows[at].getAttribute("aria-expanded") !== "true") { rows[at].click(); return "site"; }
        const role = rows[at + 1];
        if (role && role.getAttribute("aria-expanded") !== "true") { role.click(); return "role"; }
        return "";
      }, site);
      await settle(page);
      if (!clicked) return;
    }
  };
  await openByHand("HQ");
  await openByHand("DC");
  const drawnRow = (id) => page.locator(`.cv-panel table tr[data-id="${id}"]`).count();
  const moreBefore = (id) => page.locator(`.cv-panel table tr.cv-tree-more:has(+ tr[data-id="${id}"]) button`);
  const moreAfter = (id) => page.locator(`.cv-panel table tr[data-id="${id}"] + tr.cv-tree-more button`);
  const focused = () => page.evaluate(() => {
    const a = document.activeElement;
    return a?.closest("tr")?.getAttribute("data-id") ?? (a?.closest(".cv-panel") ? `${a.tagName} in the dock` : a?.tagName ?? "nothing");
  });
  const filter = page.locator('.cv-panel input[aria-label="Filter the list"]');

  // A window chosen with "show earlier" does not outlive a new filter.
  await st(() => window.__cvStore.getState().select("d250", null));
  await settle(page);
  check("(a selection deep in a long branch draws a window around it)", (await drawnRow("d250")) === 1 && (await drawnRow("d199")) === 0 && (await moreBefore("d200").count()) === 1);
  await moreBefore("d200").click();
  await settle(page);
  check("(and Show earlier draws the hundred before it)", (await drawnRow("d100")) === 1 && (await moreBefore("d100").count()) === 1);
  await st(() => window.__cvStore.getState().select(null, null));
  await settle(page);
  await filter.fill("zq");
  await settle(page);
  check("a filter draws a branch's matches from the first, not from where an earlier window was",
    (await drawnRow("d000")) === 1 && (await page.locator(".cv-panel table tr.cv-tree-more button", { hasText: /earlier/ }).count()) === 0,
    `d000 drawn: ${await drawnRow("d000")}; earlier rows: ${await page.locator(".cv-panel table tr.cv-tree-more button", { hasText: /earlier/ }).count()}`);
  await filter.fill("");
  await settle(page);

  // The keyboard keeps its place when the last "show earlier" or "show more" goes.
  await st(() => window.__cvStore.getState().select("h149", null));
  await settle(page);
  const earlier = moreBefore("h050");
  check("(a selection at the end of a branch draws the rows before it, and a row for the rest)", (await earlier.count()) === 1);
  await earlier.focus();
  await page.keyboard.press("Enter");
  await settle(page);
  check("Show earlier from the keyboard, when it draws the last of them, leaves the focus on the first row it drew",
    (await drawnRow("h000")) === 1 && (await focused()) === "h000", await focused());
  await st(() => window.__cvStore.getState().select(null, null));
  await settle(page);
  const more = moreAfter("d099");
  check("(with nothing selected a long branch draws its first hundred, and a row for the rest)", (await more.count()) === 1);
  await more.focus();
  await page.keyboard.press("Enter");
  await settle(page);
  check("Show more from the keyboard keeps the focus on the button while there are more", (await drawnRow("d199")) === 1 && (await moreAfter("d199").evaluate((b) => b === document.activeElement).catch(() => false)));
  await page.keyboard.press("Enter");
  await settle(page);
  check("and when it draws the last of them, the focus is on the first row it drew",
    (await drawnRow("d299")) === 1 && (await focused()) === "d200", await focused());

  // In the dock's own window, the table scrolls to a selection made
  // elsewhere even while the main window draws no frames, as when it is
  // minimised: frames are asked of the window the dock is in.
  const [dock] = await Promise.all([
    page.context().waitForEvent("page"),
    page.locator('[data-action="dock-window"]').click(),
  ]);
  await dock.waitForSelector(".cv-panel.is-detached");
  await dock.locator('.cv-panel button[role="tab"]', { hasText: "Event timeline" }).click();
  await settle(dock);
  await st(() => {
    window.__cvHeldFrame = window.requestAnimationFrame;
    window.requestAnimationFrame = () => 0;
    window.__cvStore.getState().select("d290", null);
  });
  await dock.locator('.cv-panel button[role="tab"]', { hasText: /^Monitored objects/ }).click();
  await settle(dock);
  const inView = await dock.evaluate(() => {
    const row = document.querySelector('.cv-panel table tr[data-id="d290"]');
    if (!row) return "not drawn";
    const r = row.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + 20, r.top + r.height / 2);
    return hit && row.contains(hit) ? "in view" : `out of view at ${Math.round(r.top)}`;
  });
  await st(() => { window.requestAnimationFrame = window.__cvHeldFrame; });
  check("in the dock's own window the selected row is scrolled into view while the main window draws no frames", inView === "in view", inView);
  await dock.locator('[data-action="dock-window"]').click();
  await settle(page);
  check("and nothing was thrown in the long branch", pageErrors.length === errorsBefore, pageErrors.slice(errorsBefore).join(" | ").slice(0, 300));
}

// A project with nothing drawn: the list says that, not that a filter hides
// what there is.
{
  await st(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await st(() => window.__cvStore.getState().createProject({ name: "Nothing drawn" }));
  await settle(page);
  await st(() => { const s = window.__cvStore.getState(); s.setPanelOpen(true); s.requestPanelTab("objects"); });
  await settle(page);
  const empty = await lastRow();
  check("with nothing drawn and no filter set, the list does not speak of a filter", empty !== null && !/filter/i.test(empty.text), JSON.stringify(empty));
  check("it says nothing is drawn yet", /Nothing drawn yet/.test(empty?.text ?? ""), JSON.stringify(empty));
  check("in a row as wide as the table", empty !== null && empty.span === empty.columns && empty.cellRight >= empty.tableRight - 1, JSON.stringify(empty));
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall dock checks passed");
