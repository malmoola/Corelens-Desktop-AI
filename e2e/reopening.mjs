// A page that starts again never leaves the window on the line that says
// the project is being opened again. The opening waits on the backend at
// every step, so the stub here can be told to keep an answer back, to give
// it late, or to refuse. What is held: a question the opening does not
// depend on is passed over and the project opens; so is the closing of the
// shells, which the opening asks for too as it lets go of the project
// before, and with that still unanswered the project closes by hand and
// opens by hand; an opening that cannot finish is given up at its limit,
// the start screen is drawn and says what happened and what was kept; an
// answer that arrives after that opens nothing behind the start screen and
// takes nothing from what it says, nor from a project opened by hand since;
// a refusal and a project that is gone are
// said on the start screen too; a project of 150 devices opens again inside
// the limit; a page that ends three times in a row is held to the start
// screen after the second and can be opened by hand; and the work that was
// not saved is offered back whichever way the project is opened. A page
// that ended unsaid had kept a note of how much it was drawing, which the
// page after it hands to the log: numbers and one word, once, and not at
// all after a page that left on purpose.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/reopening.mjs
import { siteProject } from "./bench-project.mjs";
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const ID = "ro";
/** The limits the page holds itself to (src/state/pageRestart.ts), and what
 *  a loaded machine may add before a check calls it late. */
const ANSWER_MS = 5000;
const STEP_MS = 4000;
const OPENING_MS = 20_000;
/** What each thing asked as a project is let go is given (src/state/store.ts). */
const LET_GO_MS = 4000;
const SLACK_MS = 8000;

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
const nodes = [
  device("fw", "FW-A", 700, 600, "firewall", "192.0.2.1"),
  device("core", "CORE-A", 120, 520, "core-switch", "192.0.2.2"),
  device("d1", "DIST-A", 900, 60, "distribution-switch", "192.0.2.3"),
  device("d2", "DIST-B", 60, 60, "distribution-switch", "192.0.2.4"),
  device("s1", "SW-A", 420, 380, "access-switch", "192.0.2.11"),
  device("s2", "SW-B", 640, 200, "access-switch", "192.0.2.12"),
];
const edges = [link("l1", "fw", "core"), link("l2", "core", "d1"), link("l3", "core", "d2"), link("l4", "d1", "s1"), link("l5", "d2", "s2")];
const meta = (id, name) => ({ id, name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false });
const small = { meta: meta(ID, "Reopening"), document_version: 1, document: { nodes, edges, probes: [], canvas: {} } };
// A site as a discovery draws it: 150 devices, 190 links, without the
// drawings, which the stub's storage has no room for.
const site = siteProject({ art: false });
const large = { meta: meta("ro-site", "Reopening a site"), document_version: 1, document: site.document };

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ projects }) => {
  // The backend's own memory, which outlives the page: see e2e/reloadkeeps.mjs.
  const KEY = "__backend";
  const read = () => JSON.parse(sessionStorage.getItem(KEY) ?? "null")
    ?? { open: null, saved: Object.fromEntries(projects.map((p) => [p.meta.id, p])), holdSaves: false, hold: [], slow: {}, fail: {}, gone: [], calls: [] };
  const write = (b) => sessionStorage.setItem(KEY, JSON.stringify(b));
  write(read());
  window.__backend = { read, write };
  // A page whose process is ended says nothing as it goes. One that is
  // reloaded does: kept from the page while a check asks for the first.
  window.addEventListener("pagehide", (e) => { if (sessionStorage.getItem("__silent") === "1") e.stopImmediatePropagation(); }, true);
  // When the line that says the project is being opened again was on screen.
  window.__line = { first: null, last: null };
  const look = () => {
    if (document.querySelector('[data-region="reopening"]')) {
      const now = performance.now();
      window.__line.first ??= now;
      window.__line.last = now;
    }
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const b = read();
      if (["set_open_project", "get_open_project", "load_project", "ssh_close_all", "job_list", "log_page_note"].includes(cmd)) {
        b.calls.push({ cmd, args });
        write(b);
      }
      const answer = () => {
        const b = read();
        const said = (value) => { write(b); return value; };
        if (b.fail[cmd]) throw b.fail[cmd];
        if (cmd === "get_open_project") return said({ project: b.open });
        if (cmd === "set_open_project") { b.open = args.projectId ?? null; return said(null); }
        if (cmd === "list_projects") return said(Object.values(b.saved).filter((s) => !b.gone.includes(s.meta.id)).map((s) => s.meta));
        if (cmd === "load_project") return said(b.gone.includes(args.id) ? null : (b.saved[args.id] ?? null));
        if (cmd === "save_project") { b.saved[args.package.meta.id] = args.package; return said(null); }
        if (cmd === "get_settings") return said({ welcomeSeen: "1" });
        if (cmd === "job_list") return said([]);
        if (cmd === "session_status") return said({ session_id: null, project_id: null, state: "stopped", probe_count: 0 });
        if (cmd === "ssh_close_all") return said(0);
        return said([]);
      };
      // An answer kept back never comes; a save still on its way when the
      // page goes is one of those.
      if (b.hold.includes(cmd) || (cmd === "save_project" && b.holdSaves)) return new Promise(() => {});
      if (b.slow[cmd]) return new Promise((resolve, reject) => setTimeout(() => { try { resolve(answer()); } catch (e) { reject(e); } }, b.slow[cmd]));
      try { return Promise.resolve(answer()); } catch (e) { return Promise.reject(e); }
    },
  };
}, { projects: [small, large] });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

const backend = () => page.evaluate(() => window.__backend.read());
const tell = (patch) => page.evaluate((x) => window.__backend.write({ ...window.__backend.read(), ...x }), patch);
const openId = () => page.evaluate(() => window.__cvStore.getState().meta?.id ?? null);
/** What the window says, as a person reads it. */
const shown = () => page.evaluate(() => document.body.innerText);
const startSaid = () => page.locator('[data-region="start-status"]').innerText().catch(() => "");
/** Which screen the window has come to rest on, if either. */
const screen = () => page.evaluate(() => (document.querySelector(".react-flow__node") ? "project" : document.querySelector(".cv-project-open") ? "start" : document.querySelector('[data-region="reopening"]') ? "line" : "nothing"));
/** Starts the page again and waits for it to leave the line, for no longer
 *  than `limit`. Returns where it came to and how long that took. */
const restart = async (limit) => {
  await page.reload({ waitUntil: "load" });
  const from = Date.now();
  const at = await until(screen, (s) => s === "project" || s === "start", { timeout: limit });
  return { at, ms: Date.now() - from };
};
const lineMs = () => page.evaluate(() => (window.__line.first === null ? 0 : window.__line.last - window.__line.first));
const card = (id) => page.locator(`[data-project="${id}"] .cv-project-open`);
const openByHand = async (id) => {
  await card(id).click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);
};
const where = () => page.evaluate(() =>
  Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, { x: Math.round(n.position.x), y: Math.round(n.position.y) }])));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// ------------------------------------------------- a project open, then again
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
check("a first start shows the start screen and no line", (await screen()) === "start" && (await lineMs()) === 0);
await openByHand(ID);
check("the project is open, and the backend knows which", (await openId()) === ID && (await backend()).open === ID);

let r = await restart(OPENING_MS + SLACK_MS);
await settle(page);
check("a page that starts again opens the project again", r.at === "project" && (await openId()) === ID, JSON.stringify(r));
check("and the window says so where a person reads it", /opened again as it was last saved/.test(await shown()), (await shown()).slice(-300));

// --------------------------- a question the opening does not depend on, unanswered
await tell({ hold: ["job_list"] });
r = await restart(OPENING_MS + SLACK_MS);
check("the jobs never listed: the project opens all the same", r.at === "project" && (await openId()) === ID, JSON.stringify(r));
check(`within the ${STEP_MS / 1000} seconds that question is given`, r.ms <= STEP_MS + SLACK_MS, `${r.ms} ms`);
await settle(page);
check("and says the page started again", /opened again as it was last saved/.test(await shown()));
await tell({ hold: [] });

// ------------------------------------------ the shells that never say they closed
// Asked once for what the page before left running and once by the opening
// itself, which lets go of the project before it. Neither decides whether
// the project opens.
await tell({ hold: ["ssh_close_all"] });
r = await restart(OPENING_MS + SLACK_MS);
check("the shells never said closed: the project opens all the same", r.at === "project" && (await openId()) === ID, JSON.stringify(r));
check(`within the ${(STEP_MS + LET_GO_MS) / 1000} seconds those two waits are given`, r.ms <= STEP_MS + LET_GO_MS + SLACK_MS, `${r.ms} ms`);
await settle(page);
check("and says the page started again", /opened again as it was last saved/.test(await shown()));
// By hand, with the shells still not answering: closed, then opened.
let from = Date.now();
await page.locator(".cv-more summary").click();
await page.locator(".cv-more button", { hasText: "Close project" }).first().click();
let came = await until(screen, (s) => s === "start", { timeout: LET_GO_MS + SLACK_MS });
check("closed by hand with the shells still not answering, the start screen comes", came === "start" && (await openId()) === null, `${came} after ${Date.now() - from} ms`);
check("and the backend was told no project is open", (await backend()).open === null, String((await backend()).open));
from = Date.now();
await card(ID).click();
came = await until(screen, (s) => s === "project", { timeout: LET_GO_MS + SLACK_MS });
check("opened from the list with the shells still not answering, the project comes", came === "project" && (await openId()) === ID, `${came} after ${Date.now() - from} ms`);
await settle(page);
await tell({ hold: [] });

// ------------------------------ work not saved, then an opening that cannot finish
// The save that would follow the arrangement is still on its way when the
// page goes, so the arrangement is in the recovery slot and nowhere else.
const scattered = await where();
await tell({ holdSaves: true });
await page.locator('[data-region="arrange-layers"]').click();
const arranged = await until(where, (now) => !same(now, scattered));
check("an arrangement made and not yet saved", !same(arranged, scattered));

// The project itself is never read: nothing can open without it.
await tell({ hold: ["load_project"] });
r = await restart(OPENING_MS + STEP_MS + SLACK_MS);
check("an opening that cannot finish leaves the line for the start screen", r.at === "start", JSON.stringify(r));
check(`no later than its limit of ${OPENING_MS / 1000} seconds`, r.ms <= OPENING_MS + STEP_MS + SLACK_MS && r.ms >= OPENING_MS - 1000, `${r.ms} ms`);
check("the line said why the project was opening again", (await lineMs()) > 0);
let said = await startSaid();
check("the start screen says the project did not open again in that time", new RegExp(`did not open again within ${OPENING_MS / 1000} seconds`).test(said), said);
check("and that it is as last saved, with the later work on offer", /as it was last saved/.test(said) && /offered back/.test(said), said);
check("no project is open in the page", (await openId()) === null);
check("and the backend was told none is", (await backend()).open === null, String((await backend()).open));
check("the start screen lists the project", (await card(ID).count()) === 1);

// Opened by hand, the work that was not saved is offered back.
await tell({ hold: [], holdSaves: false });
await openByHand(ID);
check("opened by hand it is as it was last saved", same(await where(), scattered), JSON.stringify(await where()));
const offer = page.locator(".cv-recovery").filter({ hasText: "Unsaved work" });
check("and the arrangement is offered back", (await offer.count()) === 1);
await offer.getByRole("button", { name: "Restore it" }).click();
await settle(page);
check("restored, every device stands where the arrangement put it", same(await where(), arranged), JSON.stringify(await where()));

// ---------------------------- an answer that arrives after the opening was given up
await tell({ slow: { load_project: OPENING_MS + 5000 } });
r = await restart(OPENING_MS + STEP_MS + SLACK_MS);
check("a project read too slowly: the start screen at the limit", r.at === "start" && /did not open again within/.test(await startSaid()), JSON.stringify(r));
const loadsBefore = (await backend()).calls.filter((c) => c.cmd === "load_project").length;
// The read comes back now. Nothing may open behind the start screen.
await page.waitForTimeout(9000);
check("the project read late opens nothing behind the start screen", (await screen()) === "start" && (await openId()) === null, await screen());
check("and the backend is not left answering for it", (await backend()).open === null, String((await backend()).open));
check("the page asked for it once and not again", (await backend()).calls.filter((c) => c.cmd === "load_project").length === loadsBefore);
check("the start screen still works: its settings were read for no project", (await page.locator(".cv-project-open").count()) >= 1);
check("and still says why it is there", /did not open again within/.test(await startSaid()), await startSaid());
await tell({ slow: {} });
await openByHand(ID);
check("and the project opens by hand", (await openId()) === ID);

// ------------------ given up while the project before it was still being let go
// The licence answers slowly, so the opening has only reached the closing
// of the shells when its limit comes, and that never answers. The wait for
// it runs out after the start screen is up: what was waiting there must
// take nothing from the screen, nor from a project opened on it since.
await tell({ slow: { licence_status: OPENING_MS - STEP_MS - 1000 }, hold: ["ssh_close_all"] });
r = await restart(OPENING_MS + STEP_MS + SLACK_MS);
check("given up while it was letting go of the project before: the start screen at the limit", r.at === "start" && /did not open again within/.test(await startSaid()), JSON.stringify(r));
await page.waitForTimeout(LET_GO_MS + 2000);
check("that wait running out afterwards leaves what the start screen says", /did not open again within/.test(await startSaid()) && /as it was last saved/.test(await startSaid()), await startSaid());
check("and no project open, here or in the backend", (await openId()) === null && (await backend()).open === null, `${await openId()} / ${(await backend()).open}`);
await tell({ slow: {} });
await card(ID).click();
came = await until(screen, (s) => s === "project", { timeout: LET_GO_MS + SLACK_MS });
check("the project opens from the list, the shells still not answering", came === "project" && (await openId()) === ID, came);
await settle(page);
const stood = await where();
await page.waitForTimeout(LET_GO_MS + 2000);
check("and stays open as it was, whatever was still waiting", (await openId()) === ID && same(await where(), stood) && (await backend()).open === ID, `${await openId()} / ${(await backend()).open}`);
await tell({ hold: [] });

// ------------------------------------------------------ an opening that is refused
await tell({ fail: { load_project: "the database is locked" } });
r = await restart(OPENING_MS + SLACK_MS);
said = await startSaid();
check("an opening the backend refuses leaves the start screen at once", r.at === "start" && r.ms < OPENING_MS, JSON.stringify(r));
check("which says why", /could not be opened again: the database is locked\./.test(said), said);
check("and what was kept", /as it was last saved/.test(said) && /offered back/.test(said), said);
check("the backend has no project open", (await backend()).open === null);
await tell({ fail: {} });

// ------------------------------------------------------------ a project that is gone
await openByHand(ID);
await tell({ gone: [ID] });
r = await restart(OPENING_MS + SLACK_MS);
said = await startSaid();
check("a project that is gone leaves the start screen", r.at === "start", JSON.stringify(r));
check("which says it could not be found", /could not be found/.test(said), said);
await tell({ gone: [] });

// --------------------------------------------------------------- a site of 150 devices
await page.reload({ waitUntil: "load" });
await until(screen, (s) => s === "start");
await settle(page);
await openByHand("ro-site");
check("a site of 150 devices is open", (await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.length)) === 150);
r = await restart(OPENING_MS + SLACK_MS);
await page.waitForFunction(() => document.querySelectorAll(".react-flow__node").length > 0);
await settle(page);
check("started again, the site is opened again inside the limit", r.at === "project" && r.ms < OPENING_MS && (await openId()) === "ro-site", JSON.stringify(r));
check("with all of its devices", (await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.length)) === 150);
check("and the line gone", (await page.locator('[data-region="reopening"]').count()) === 0);
console.log(`     the line stood for ${Math.round(await lineMs())} ms, the site drawn ${r.ms} ms after the page started`);

// ---------------------------------------------- three pages in a row that end unsaid
// From a project opened by hand: closed and opened, as a person does.
await page.evaluate(() => window.__cvStore.getState().closeProject());
await until(screen, (s) => s === "start");
await settle(page);
await openByHand("ro-site");
/** What the pages so far have handed to the log about the page before them. */
const notes = async () => (await backend()).calls.filter((c) => c.cmd === "log_page_note").map((c) => c.args);
check("no page so far has handed the log a note: each one before left on purpose", (await notes()).length === 0, JSON.stringify(await notes()));
const kept = await until(() => page.evaluate(() => JSON.parse(localStorage.getItem("corelens.pageRestart.note") ?? "null")), (n) => n !== null && n.devices === 150);
check("the page keeps a note of how much it is drawing: numbers and one word", kept.devices === 150 && kept.links === 190 && kept.pages === 1 && kept.lastAction === "project-opened"
  && Object.values(kept).every((v) => v === null || typeof v === "number" || typeof v === "boolean" || /^[a-z-]*$/.test(v)), JSON.stringify(kept));
await page.evaluate(() => sessionStorage.setItem("__silent", "1"));
r = await restart(OPENING_MS + SLACK_MS);
check("the page ends without a word: the first start after it opens the project again", r.at === "project" && (await openId()) === "ro-site", JSON.stringify(r));
let handed = await until(notes, (n) => n.length >= 1);
check("and hands the log what the page that ended had noted, once", handed.length === 1 && handed[0].note.devices === 150 && handed[0].note.links === 190 && handed[0].note.pages === 1
  && handed[0].note.inFront === 340 && handed[0].note.lastAction === "project-opened" && handed[0].note.monitoring === false, JSON.stringify(handed));
check("as numbers and one word, with nothing of the project's own text", JSON.stringify(Object.keys(handed[0].note).sort()) === JSON.stringify(["ageSeconds", "devices", "heapMb", "inFront", "jobs", "lastAction", "lastActionSeconds", "links", "monitoring", "pages", "shells", "upSeconds"])
  && Object.entries(handed[0].note).every(([k, v]) => (k === "lastAction" ? /^[a-z-]{1,24}$/.test(v) : k === "monitoring" ? typeof v === "boolean" : k === "heapMb" ? v === null || Number.isInteger(v) : Number.isInteger(v) && v >= 0)), JSON.stringify(handed[0]));
r = await restart(OPENING_MS + SLACK_MS);
said = await startSaid();
check("it ends again within the minute: the second start stays on the start screen", r.at === "start" && (await openId()) === null, JSON.stringify(r));
check("which says the project was not opened again this time, and what was kept", /not opened again this time/.test(said) && /offered back/.test(said), said);
check("with no project open in the backend", (await backend()).open === null);
handed = await notes();
check("the page that was held back hands over the note of the second ending too", handed.length === 2 && handed[1].note.devices === 150, JSON.stringify(handed));
r = await restart(ANSWER_MS + SLACK_MS);
check("a page that ended with no project open had noted nothing", (await notes()).length === 2);
check("a third start finds no project open and shows the start screen", r.at === "start" && (await lineMs()) === 0, JSON.stringify(r));
await settle(page);
await openByHand("ro-site");
check("from where the project opens by hand", (await openId()) === "ro-site");
r = await restart(OPENING_MS + SLACK_MS);
check("and a page that ends after that is a first ending again: the project is opened again", r.at === "project" && (await openId()) === "ro-site", JSON.stringify(r));
await page.evaluate(() => sessionStorage.removeItem("__silent"));

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall reopening checks passed");
