// The window closed, the application quit, an update installed, a version
// gone back to: each asks the page first, which saves what is not saved and
// lets the window go. A save that fails or does not end is said in a
// question with two ways on, and a page that is view only saves nothing.
// The backend is a stand-in that asks as the real one does; invented names.
//
//     npm run dev            # in another terminal
//     node e2e/closing.mjs
import { chromium, settle as idle } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOTS = process.env.SHOTS;
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x) => ({
  id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
});
const project = {
  meta: { id: "p-annex", name: "Harbour Annex", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [device("n1", "ANNEX-SW1", 0), device("n2", "ANNEX-SW2", 200)], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ project }) => {
  const snake = (m) => ({ ...m, created_at: m.createdAt ?? m.created_at, updated_at: m.updatedAt ?? m.updated_at });
  // What is stored outlives the page here, as the database does.
  const stored = () => JSON.parse(sessionStorage.getItem("stored") ?? JSON.stringify(project));
  const heard = new Map();
  const callbacks = new Map();
  window.__answers = [];
  window.__notes = [];
  window.__calls = [];
  window.__saving = "at once";
  window.__stored = stored;
  /** The backend's question, as the close button puts it. */
  window.__leave = (turn, why) => callbacks.get(heard.get("corelens://leaving"))?.({ event: "corelens://leaving", id: 1, payload: { turn, why } });
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { callbacks.set(next, cb); return next++; },
    async invoke(cmd, args = {}) {
      window.__calls.push(cmd);
      if (cmd === "plugin:event|listen") { heard.set(args.event, args.handler); return next++; }
      if (cmd === "leaving_note") { window.__notes.push(args.unsaved); return null; }
      if (cmd === "leaving_answer") { window.__answers.push([args.turn, args.said]); return null; }
      if (cmd === "list_projects") return [snake(stored().meta)];
      if (cmd === "load_project") { const p = stored(); return { meta: snake(p.meta), document_version: 1, document: p.document }; }
      if (cmd === "save_project") {
        if (window.__saving === "fails") throw "the disk is full";
        if (window.__saving === "never ends") return new Promise(() => {});
        if (window.__saving === "slowly") await new Promise((r) => setTimeout(r, 1500));
        const m = args.package.meta;
        sessionStorage.setItem("stored", JSON.stringify({ ...project, meta: { ...project.meta, ...m, updatedAt: m.updated_at ?? m.updatedAt }, document: args.package.document }));
        return null;
      }
      if (cmd === "device_neighbours") return { state: "noRun", runId: null, readMs: 0, hostname: null, os: null, neighbors: [], portChannels: [], commands: [], failure: null };
      if (cmd === "get_settings") return { welcomeSeen: "1" };
      if (cmd === "licence_status") return { readOnly: Boolean(window.__readOnly) };
      if (cmd === "vault_status") return { exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 };
      return [];
    },
  };
}, { project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

const st = (fn, arg) => page.evaluate(fn, arg);
const start = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await idle(page);
  await page.locator(".cv-project-card", { hasText: "Harbour Annex" }).first().locator(".cv-project-open").click();
  await page.waitForFunction(() => window.__cvStore.getState().meta?.id === "p-annex");
  await idle(page);
};
const draw = (name) => st((n) => window.__cvStore.getState().addPage(n), name);
const answered = (turn, said) => page.waitForFunction(([t, s]) => window.__answers.some((a) => a[0] === t && a[1] === s), [turn, said], { timeout: 15000 }).then(() => true, () => false);
const storedPages = () => st(() => (window.__stored().document.pages ?? []).map((p) => p.name));
const ask = page.locator('[data-region="ask"]');
const cover = page.locator('[data-region="leaving"]');

// ------------------------------------------------ closed a moment after a change
await start();
check("the backend is told the page listens, and has nothing unsaved", (await st(() => window.__notes[0])) === false);
await draw("Drawn a second ago");
await page.waitForFunction(() => window.__notes.at(-1) === true).catch(() => undefined);
check("and that there is unsaved work, once there is", (await st(() => window.__notes.at(-1))) === true);
await st(() => { window.__saving = "slowly"; window.__leave(1, "close"); });
await page.waitForTimeout(900);
check("while it saves the window says so, and nothing more can be drawn", (await cover.count()) === 1 && /Saving your work/.test(await cover.innerText()));
if (SHOTS) await page.screenshot({ path: `${SHOTS}/closing-saving.png` });
check("the window goes once it is saved", (await answered(1, "go")) && (await storedPages()).includes("Drawn a second ago"), JSON.stringify(await storedPages()));

// ------------------------------------------ what is typed in a field and not left
await start();
// A field for several devices at once takes what is typed when it is left.
await st(() => {
  const s = window.__cvStore.getState();
  s.setActivePage(s.doc.pages[0].id);
  s.onNodesChange(["n1", "n2"].map((id) => ({ type: "select", id, selected: true })));
});
await idle(page);
{
  await page.locator('.cv-inspector input[aria-label="Vendor for every selected device"]').fill("TYPED-LAST");
  await st(() => window.__leave(2, "quit"));
  check("what was typed in a field that was not left is saved as well", (await answered(2, "go")) && (await st(() => JSON.stringify(window.__stored()))).includes("TYPED-LAST"));
}

// ----------------------------------------------------------- a save that fails
await start();
await draw("Not on disk");
await st(() => { window.__saving = "fails"; window.__leave(3, "close"); });
await ask.waitFor();
{
  const said = await ask.innerText();
  check("a save that fails is said, with the reason and what becomes of the work", /could not be saved: the disk is full\./.test(said) && /offered to you when you next open the project/.test(said), said);
  const buttons = await ask.locator("button").allInnerTexts();
  check("with the two ways on", JSON.stringify(buttons) === JSON.stringify(["Keep open", "Close without saving"]), buttons.join(" | "));
  check("the backend knows the person is being asked", await answered(3, "asking"));
  check("Tab stays in the question", stayedInside(await walkKeyboard(page, '[data-region="ask"]')));
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/closing-failed.png` });
}
await page.keyboard.press("Escape");
check("Escape keeps the window open", await answered(3, "stay"));
await idle(page);
check("with the project as it was, still unsaved, and in use", (await cover.count()) === 0 && (await st(() => window.__cvStore.getState().dirty)) && (await st(() => window.__cvStore.getState().doc.pages.some((p) => p.name === "Not on disk"))));
await st(() => window.__leave(4, "close"));
await ask.waitFor();
await ask.locator('[data-action="ask-yes"]').click();
check("Close without saving goes", await answered(4, "go"));
await start();
check("and the next opening offers the work", /Not on disk/.test(await st(() => Object.values(localStorage).join(" "))) && (await st(() => window.__cvStore.getState().recovery !== null)));
await st(() => window.__cvStore.getState().restoreRecovery());
check("which is all there when taken", await st(() => window.__cvStore.getState().doc.pages.some((p) => p.name === "Not on disk")));
await st(() => window.__cvStore.getState().saveProject());

// ------------------------------------------------ with another dialog open
{
  const over = (region) => st((r) => {
    const at = document.elementFromPoint(window.innerWidth / 2, window.innerHeight / 2);
    const box = document.querySelector(`[data-region="${r}"]`)?.getBoundingClientRect();
    const on = box && document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    return Boolean(at?.closest(`[data-region="${r}"]`) || on?.closest(`[data-region="${r}"]`));
  }, region);
  await st(() => {
    const s = window.__cvStore.getState();
    s.setActivePage(s.doc.pages[0].id);
    s.select("n1", null);
  });
  await idle(page);
  await page.locator('[data-action="neighbours-device"]').click();
  await page.locator('[data-region="neighbours"]').waitFor();
  await draw("Under a dialog");
  await st(() => { window.__saving = "slowly"; window.__leave(20, "close"); });
  await cover.waitFor();
  check("the cover lies over a dialog that is open", await over("leaving"));
  await answered(20, "go");
  await start();
  await st(() => {
    const s = window.__cvStore.getState();
    s.setActivePage(s.doc.pages[0].id);
    s.select("n1", null);
  });
  await idle(page);
  await page.locator('[data-action="neighbours-device"]').click();
  await page.locator('[data-region="neighbours"]').waitFor();
  await draw("Under a dialog, not on disk");
  await st(() => { window.__saving = "fails"; window.__leave(21, "close"); });
  await ask.waitFor();
  check("and so does the question", await over("ask"));
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/closing-over-dialog.png` });
  await page.keyboard.press("Escape");
  check("which has the keyboard: Escape keeps the window open", (await answered(21, "stay")) && (await page.locator('[data-region="neighbours"]').count()) === 1);
  await st(async () => { window.__saving = "at once"; await window.__cvStore.getState().saveProject(); });
  await start();
}

// ------------------------------------------------------ a save that does not end
await draw("Never written");
await st(() => { window.__saving = "never ends"; window.__leave(5, "update"); });
await ask.waitFor({ timeout: 15000 });
check("a save that does not end is given five seconds", /had not ended after 5 seconds/.test(await ask.innerText()), await ask.innerText());
check("an update says what going on means for it", (await ask.locator('[data-action="ask-yes"]').innerText()) === "Install without saving");
await ask.locator('[data-action="ask-no"]').click();
check("and is not installed when told to keep the project open", await answered(5, "stay"));

// ----------------------------------------------------------- closing the project
await start();
await draw("Not on disk either");
await st(() => { window.__saving = "fails"; void window.__cvStore.getState().closeProject(); });
await ask.waitFor();
check("Close project asks the same", /could not be saved/.test(await ask.innerText()));
await ask.locator('[data-action="ask-no"]').click();
// Looked at as it is said: the autosave, which goes on trying, says its own
// failure on the same line a moment later.
check("and leaves it open, saying so", await page.waitForFunction(() => window.__cvStore.getState().meta?.id === "p-annex" && /^Not closed/.test(window.__cvStore.getState().statusMessage ?? ""), null, { polling: 20, timeout: 5000 }).then(() => true, () => false),
  await st(() => window.__cvStore.getState().statusMessage ?? ""));
await st(async () => { window.__saving = "at once"; await window.__cvStore.getState().closeProject(); });
check("saved, it closes without a word", (await ask.count()) === 0 && (await st(() => window.__cvStore.getState().meta)) === null);

// -------------------------------------------- nothing open, and view only
await st(() => window.__leave(6, "close"));
check("with no project open the window goes at once", await answered(6, "go"));
await page.addInitScript(() => { window.__readOnly = true; });
await start();
{
  const before = await st(() => window.__calls.filter((c) => c === "save_project").length);
  await st(() => window.__leave(7, "close"));
  check("view only, it goes at once and nothing is saved", (await answered(7, "go")) && (await st(() => window.__calls.filter((c) => c === "save_project").length)) === before && (await ask.count()) === 0);
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
