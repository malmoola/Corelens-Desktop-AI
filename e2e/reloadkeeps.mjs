// A page that starts again comes back in the project it was in. The stub
// stands in for the backend and, like the real one, outlives the page: what
// it holds (which project is open, what was saved, what is running) is kept
// in session storage, which a reload does not clear. What is held: a first
// start shows the start screen; an arrangement is kept in the recovery slot
// the moment it is applied; a page reloaded with a save still in flight
// reopens the same project, says the page started again and offers the
// arrangement back, with every device where the arrangement put it; a
// reload after the save needs no offer; what was running behind the old
// page is stopped and said; a project that is gone leaves the start screen;
// and a failure in the window's own frame shows what failed with a way on
// instead of an empty window.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/reloadkeeps.mjs
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const ID = "rk";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, deviceType, address) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [{ id: `${id}-a`, label: "mgmt", address }], locked: false, maintenance: false, showDetails: false },
});
const link = (id, source, target) => ({
  id, source, target, type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
});

// A firewall, a core, two distribution switches and three access switches,
// scattered the way a crawl leaves them.
const nodes = [
  device("fw", "FW-A", 700, 600, "firewall", "192.0.2.1"),
  device("core", "CORE-A", 120, 520, "core-switch", "192.0.2.2"),
  device("d1", "DIST-A", 900, 60, "distribution-switch", "192.0.2.3"),
  device("d2", "DIST-B", 60, 60, "distribution-switch", "192.0.2.4"),
  device("s1", "SW-A", 420, 380, "access-switch", "192.0.2.11"),
  device("s2", "SW-B", 640, 200, "access-switch", "192.0.2.12"),
  device("s3", "SW-C", 300, 40, "access-switch", "192.0.2.13"),
];
const edges = [
  link("l1", "fw", "core"), link("l2", "core", "d1"), link("l3", "core", "d2"),
  link("l4", "d1", "s1"), link("l5", "d1", "s2"), link("l6", "d2", "s3"), link("l7", "d2", "s1"),
];
const project = {
  meta: { id: ID, name: "Reload", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false },
  document_version: 1,
  document: { nodes, edges, probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  // The backend's own memory. Written before the page's first script and
  // read again by every page that starts after it.
  const KEY = "__backend";
  const read = () => JSON.parse(sessionStorage.getItem(KEY) ?? "null")
    ?? { open: null, saved: { [p.meta.id]: p }, holdSaves: false, jobs: [], monitoring: false, shells: 0, refused: 0, calls: [] };
  const write = (b) => sessionStorage.setItem(KEY, JSON.stringify(b));
  write(read());
  window.__backend = { read, write };
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const b = read();
      const said = (answer) => { write(b); return Promise.resolve(answer); };
      if (["set_open_project", "get_open_project", "load_project", "save_project", "stop_validation", "ssh_close_all", "log_client_error"].includes(cmd)) {
        b.calls.push({ cmd, args: cmd === "save_project" ? { id: args.package.meta.id } : args });
      }
      if (cmd === "get_open_project") return said({ project: b.open });
      if (cmd === "set_open_project") {
        // A change of project ends what was running in the one before.
        if ((args.projectId ?? null) !== b.open) b.jobs = [];
        b.open = args.projectId ?? null;
        return said(null);
      }
      if (cmd === "list_projects") return said(Object.values(b.saved).map((s) => s.meta));
      if (cmd === "load_project") return said(b.saved[args.id] ?? null);
      if (cmd === "save_project") {
        write(b);
        // A save still on its way when the page goes never answers.
        if (b.holdSaves) return new Promise(() => {});
        b.saved[args.package.meta.id] = args.package;
        return said(null);
      }
      // While a project is open, only that project's settings are answered for.
      if (cmd === "get_settings") {
        if (b.open && (args.projectId ?? "") !== b.open) { b.refused += 1; write(b); return Promise.reject("That belongs to a project other than the one that is open."); }
        return said({ welcomeSeen: "1" });
      }
      if (cmd === "job_list") return said(b.jobs);
      if (cmd === "session_status") return said({ session_id: b.monitoring ? "s1" : null, project_id: b.monitoring ? b.open : null, state: b.monitoring ? "running" : "stopped", probe_count: b.monitoring ? 3 : 0 });
      if (cmd === "stop_validation") { b.monitoring = false; return said({ session_id: null, project_id: null, state: "stopped", probe_count: 0 }); }
      if (cmd === "ssh_close_all") { const n = b.shells; b.shells = 0; return said(n); }
      return said([]);
    },
  };
}, { p: project });
// The failure a check below brings about on purpose is not news.
let induced = false;
page.on("pageerror", (e) => { if (!induced) console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });

const backend = () => page.evaluate(() => window.__backend.read());
const tell = (patch) => page.evaluate((x) => window.__backend.write({ ...window.__backend.read(), ...x }), patch);
const calls = async (cmd) => (await backend()).calls.filter((c) => c.cmd === cmd);
const where = () => page.evaluate(() =>
  Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, { x: Math.round(n.position.x), y: Math.round(n.position.y) }])));
const openId = () => page.evaluate(() => window.__cvStore.getState().meta?.id ?? null);
const status = () => page.evaluate(() => window.__cvStore.getState().statusMessage ?? "");
/** Where the copy kept for recovery has each device: it holds what differs
 *  from the project as it was last saved, which is the backend's. */
const slot = async () => {
  const kept = await page.evaluate((id) => JSON.parse(localStorage.getItem(`corelens.recovery.${id}`) ?? "null"), ID);
  if (!kept) return null;
  const at = (nodes) => Object.fromEntries(nodes.filter((n) => n.position).map((n) => [n.id, { x: Math.round(n.position.x), y: Math.round(n.position.y) }]));
  if (kept.document) return at(kept.document.pages[0].nodes);
  return { ...(await savedPlaces()), ...at((kept.change.pages[0].nodes?.put ?? []).map((n) => ({ id: n.id, ...n.set }))) };
};

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
/** Where the copy the backend holds has each device. */
const savedPlaces = async () => {
  const doc = (await backend()).saved[ID].document;
  return Object.fromEntries((doc.pages?.[0]?.nodes ?? doc.nodes).map((n) => [n.id, { x: Math.round(n.position.x), y: Math.round(n.position.y) }]));
};
/** Reloads the page and waits for it to come to rest on whichever screen. */
const reload = async () => {
  await page.reload({ waitUntil: "networkidle" });
  await until(() => page.evaluate(() => document.querySelector(".cv-project-open, .react-flow__node") !== null), Boolean);
  await settle(page);
};

// ------------------------------------------------------------ a first start
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
check("a first start shows the start screen", (await page.locator(".cv-project-open").count()) === 1 && (await openId()) === null);
check("having asked the backend whether a project is open", (await calls("get_open_project")).length === 1, JSON.stringify(await calls("get_open_project")));
check("and opened nothing", (await calls("load_project")).length === 0 && (await backend()).open === null);

await page.locator(".cv-project-open").first().click();
await page.waitForSelector(".react-flow__node");
await settle(page);
check("opening the project tells the backend which", (await backend()).open === ID);
const scattered = await where();

// ------------------------------------- an arrangement, then the page goes
// The save that would follow is still on its way when the page is lost.
await tell({ holdSaves: true });
await page.locator('[data-region="arrange-layers"]').click();
const arranged = await until(where, (now) => !same(now, scattered));
const moved = Object.keys(arranged).filter((id) => !same(arranged[id], scattered[id]));
check("Arrange by layer moves the devices", moved.length >= 5, `${moved.length} moved`);
check("the firewall above the core, the core above distribution, distribution above access",
  arranged.fw.y < arranged.core.y && arranged.core.y < arranged.d1.y && arranged.d1.y < arranged.s1.y, JSON.stringify(arranged));
check("the arrangement is in the recovery slot as soon as it is applied", same(await slot(), arranged), JSON.stringify(await slot()));
check("before any save of it has come back", same(await savedPlaces(), scattered), JSON.stringify(await savedPlaces()));

await reload();
await tell({ holdSaves: false });
check("after a reload the start screen is not shown", (await page.locator(".cv-project-open").count()) === 0);
check("the same project is open", (await openId()) === ID, String(await openId()));
check("and the backend still has it as the open one", (await backend()).open === ID);
check("the diagram is drawn with every device", (await page.locator(".react-flow__node").count()) === nodes.length, `${await page.locator(".react-flow__node").count()} drawn`);
check("the page that started asked for no settings but the open project's", (await backend()).refused === 0, `${(await backend()).refused} refused`);
check("the status line says the page started again", /page (stopped|started)/i.test(await status()) && /opened again/.test(await status()), await status());
check("as it was last saved", same(await where(), scattered), JSON.stringify(await where()));
const offer = page.locator(".cv-recovery").filter({ hasText: "Unsaved work" });
check("and the unsaved arrangement is offered back", (await offer.count()) === 1);
check("which the status line points to", /Restore it/.test(await status()), await status());
await offer.getByRole("button", { name: "Restore it" }).click();
await settle(page);
check("restored, every device stands where the arrangement put it", same(await where(), arranged), JSON.stringify(await where()));
check("and the restored work is saved", same(await savedPlaces(), arranged), JSON.stringify(await savedPlaces()));

// ------------------------------------------ a reload after the save is in
await reload();
check("a reload after the save reopens the project", (await openId()) === ID && (await page.locator(".cv-project-open").count()) === 0);
check("with the devices where the arrangement put them", same(await where(), arranged), JSON.stringify(await where()));
check("and nothing to offer back", (await page.locator(".cv-recovery").count()) === 0);
check("the status line says so without pointing at an offer", /opened again/.test(await status()) && !/Restore it/.test(await status()), await status());

// -------------------------------- what was running behind the page that went
await tell({ jobs: [{ id: 7, kind: "crawl", state: "running", phase: "", done: 3, total: 9, startedMs: NOW }], monitoring: true, shells: 2 });
const stopsBefore = (await calls("stop_validation")).length;
await reload();
check("a reload with work running reopens the project", (await openId()) === ID);
check("monitoring the old page started is stopped", (await calls("stop_validation")).length === stopsBefore + 1 && (await backend()).monitoring === false);
check("its terminal sessions are closed", (await backend()).shells === 0);
check("its job is ended with the project's change", (await backend()).jobs.length === 0);
const stopped = await status();
check("and the status line says what was stopped", /monitoring/i.test(stopped) && /1 job\b/.test(stopped) && /2 terminal sessions/.test(stopped), stopped);

// ------------------------------------------- the frame of the window fails
// The store keeps the project whatever the window's frame does.
induced = true;
await page.evaluate(() => {
  window.__kept = window.__cvStore.getState().settings;
  window.__cvStore.setState({ settings: null });
});
await until(() => page.locator('[data-region="window-failed"]').count(), (n) => n === 1);
const failed = page.locator('[data-region="window-failed"]');
check("a failure outside every panel shows a message, not an empty window", (await failed.count()) === 1);
const told = await failed.innerText().catch(() => "");
check("it says the window stopped and that the project is kept", /window stopped working/i.test(told) && /still open/.test(told), told);
check("it shows what failed", /null|undefined|settings|highContrast/i.test(await failed.locator(".cv-boundary-detail").innerText().catch(() => "")), told);
check("the failure reaches the application's log", (await calls("log_client_error")).length >= 1);
check("the project is still open behind it", (await openId()) === ID);
check("it offers Try again and Reload the window",
  (await failed.locator('[data-action="window-retry"]').count()) === 1 && (await failed.locator('[data-action="window-reload"]').count()) === 1);
await page.evaluate(() => window.__cvStore.setState({ settings: window.__kept }));
await failed.locator('[data-action="window-retry"]').click();
await page.waitForSelector(".react-flow__node");
await settle(page);
check("Try again draws the window again, in the same project", (await page.locator('[data-region="window-failed"]').count()) === 0
  && (await page.locator(".react-flow__node").count()) === nodes.length && (await openId()) === ID);

await page.evaluate(() => window.__cvStore.setState({ settings: null }));
await until(() => page.locator('[data-region="window-failed"]').count(), (n) => n === 1);
await Promise.all([
  page.waitForEvent("load"),
  page.locator('[data-action="window-reload"]').click(),
]);
await until(() => page.evaluate(() => document.querySelector(".cv-project-open, .react-flow__node") !== null), Boolean);
await settle(page);
induced = false;
check("Reload the window starts the page again in the same project", (await openId()) === ID && (await page.locator(".react-flow__node").count()) === nodes.length);

// ------------------------------------------------ the open project is gone
// Another project is, so the start screen has a card to show.
await page.evaluate(() => {
  const b = window.__backend.read();
  const other = b.saved[b.open];
  b.saved = { other: { ...other, meta: { ...other.meta, id: "other", name: "Other" } } };
  window.__backend.write(b);
});
await reload();
check("a project that is no longer there leaves the start screen", (await openId()) === null && (await page.locator(".react-flow__node").count()) === 0
  && (await page.locator(".cv-project-open").count()) === 1);
check("and the backend with no project open", (await backend()).open === null);
check("and says the project could not be found", /could not be found/.test(await status()), await status());
check("the start screen reads this computer's settings once no project is open", (await backend()).refused === 0, `${(await backend()).refused} refused`);

// The frame failing on the start screen: Try again comes back to it.
induced = true;
await page.evaluate(() => {
  window.__kept = window.__cvStore.getState().settings;
  window.__cvStore.setState({ settings: null });
});
await until(() => page.locator('[data-region="window-failed"]').count(), (n) => n === 1);
await page.evaluate(() => window.__cvStore.setState({ settings: window.__kept }));
await page.locator('[data-action="window-retry"]').click();
await settle(page);
induced = false;
check("Try again on the start screen draws the start screen again", (await page.locator('[data-region="window-failed"]').count()) === 0
  && (await page.locator(".cv-project-open").count()) === 1,
  `${await page.locator('[data-region="window-failed"]').count()} failed, ${await page.locator(".cv-project-open").count()} cards: ${(await page.locator("body").innerText()).slice(0, 300)}`);

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall reload checks passed");
