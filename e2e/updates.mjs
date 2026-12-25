// Asking the update address for a newer release: a button under Settings,
// and a tick for doing it at start that is off until somebody ticks it.
// The stub stands in for the backend and records every message the page
// sends, which is how this proves the one thing that matters most: with the
// tick off, nothing is sent on load. Invented versions and notes only.
//
// Every "restart" is a fresh browser page: the dev server serves the app as
// a few hundred modules, and a Chromium page reloaded a fourth time runs
// out of resources. What the stubbed backend keeps (the one setting) lives
// here, in the harness, and is handed to each page.
import { readFileSync } from "node:fs";
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "up", name: "Updates", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

/** The stubbed backend's memory: the settings table, and what the next
 *  check finds (none | newer | refused | install-fails). */
const backend = { stored: {}, found: "none", version: "2.9.0", previous: "older", goBack: "ok", kept: null, policyOff: false };

/** What is kept on the computer for going back: the copy taken before this
 *  version first opened the data, and one file of data set aside. */
const KEPT = {
  current: "2.9.0",
  folder: "/nowhere/before-update",
  copy: { file: "data-before-2.9.0-1755913600000.db", openedBy: "2.9.0", leftBy: "2.8.4", atMs: NOW - 86_400_000, bytes: 5 * 1_048_576, schema: 39, path: "/nowhere/before-update/data-before-2.9.0-1755913600000.db", restorable: true, whyNot: null },
  missed: null,
  setAside: [{ file: "data-set-aside-from-2.9.0.db", path: "/nowhere/before-update/data-set-aside-from-2.9.0.db", atMs: NOW - 3_600_000, bytes: 7 * 1_048_576 }],
  setAsideAs: "data-set-aside-from-2.9.0-2.db",
  putBack: null,
  note: null,
  restoreRefused: null,
};
backend.kept = structuredClone(KEPT);

const browser = await chromium.launch();
let page = null;

/** A fresh page, as a restart of the app: the backend's memory comes with
 *  it, and what the page changed is read back when it is closed. */
const start = async () => {
  if (page) {
    backend.stored = await page.evaluate(() => window.__stored);
    await page.close();
  }
  page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
  await page.addInitScript(({ p, stored, found, version, previous, goBack, kept, policyOff }) => {
    window.__stored = { ...stored };
    window.__version = version;
    window.__found = found;
    window.__previous = previous;
    window.__goBack = goBack;
    window.__kept = kept;
    window.__calls = [];
    let next = 1;
    // What the page listens for, so that a step of a going-back can be told
    // to it as the application tells it.
    const callbacks = {};
    const listeners = {};
    window.__emit = (event, payload) => { for (const handler of listeners[event] ?? []) callbacks[handler]?.({ event, id: 0, payload }); };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(callback) { const id = next++; callbacks[id] = callback; return id; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") {
          (listeners[args.event] ??= []).push(args.handler);
          return Promise.resolve(next++);
        }
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__stored });
        if (cmd === "set_setting") {
          if (args.value) window.__stored[args.key] = args.value; else delete window.__stored[args.key];
          return Promise.resolve();
        }
        if (cmd === "app_info") return Promise.resolve({ version: window.__version, dataDir: "/nowhere", documentVersion: 1 });
        if (cmd === "check_for_update") {
          if (window.__found === "refused") return Promise.reject("updates.ritajit.com could not be reached. Check this computer's connection and try again.");
          if (window.__found === "none") return Promise.resolve({ current: "2.9.0", available: null });
          return Promise.resolve({ current: "2.9.0", available: { version: "2.9.1", notes: "**Fixes**\n- An invented fix.", date: "2026-10-20T09:00:00Z" } });
        }
        if (cmd === "install_update") {
          if (window.__found === "install-fails") return Promise.reject("The download's signature does not match Corelens's key, so it was not installed.");
          return new Promise(() => {}); // success never returns: the process restarted
        }
        // Going back to the version before: what the address offers
        // (older | none | refused | keep-refused | restore-refused |
        // not-listed), what is kept on the computer, and how going back
        // ends (ok | busy | late: past the point of calling it off |
        // put-back-refused: data set aside that cannot be put back).
        if (cmd === "previous_version_check") {
          if (window.__previous === "refused") return Promise.reject("updates.ritajit.com could not be reached. Check this computer's connection and try again.");
          if (window.__previous === "none") return Promise.resolve({ current: "2.9.0", previous: null, kept: window.__kept });
          const keepRefused = window.__previous === "keep-refused" ? "Version 2.8.4 cannot open the data as this version keeps it, so the data cannot be left as it is." : null;
          const restoreRefused = window.__previous === "restore-refused" ? "The copy that is kept is your data as version 2.8.6 left it, and version 2.8.4 is older than that and cannot open it." : null;
          const listsWhatIsKept = window.__previous !== "not-listed";
          return Promise.resolve({ current: "2.9.0", previous: { version: "2.8.4", notes: null, date: "2026-10-01T09:00:00Z", keepRefused, restoreRefused, listsWhatIsKept }, kept: window.__kept });
        }
        if (cmd === "kept_data") return Promise.resolve(window.__kept);
        if (cmd === "kept_copy_delete") {
          window.__kept = { ...window.__kept, copy: null, restoreRefused: "There is no copy of the data from before this version first opened it." };
          return Promise.resolve(window.__kept);
        }
        if (cmd === "set_aside_delete") {
          window.__kept = { ...window.__kept, setAside: window.__kept.setAside.filter((f) => f.file !== args.file) };
          return Promise.resolve(window.__kept);
        }
        if (cmd === "go_back") {
          if (window.__goBack === "busy") return Promise.reject("Corelens cannot go back to the previous version while work is running: a crawl. Stop it or let it finish, then try again.");
          // Success never returns: the installer took over. It ends before
          // that only when it is called off.
          return new Promise((_, refuse) => { window.__goingBack = refuse; });
        }
        if (cmd === "go_back_cancel") {
          if (window.__goBack === "late") return Promise.reject("Going back is past its download and can no longer be called off: the background work is stopped or the data is being made ready.");
          window.__goingBack?.("Going back was called off. Nothing was changed.");
          return Promise.resolve();
        }
        if (cmd === "set_aside_put_back") {
          if (window.__goBack === "put-back-refused") return Promise.reject("data-set-aside-from-2.9.0.db cannot be put back: a newer version of Corelens set it aside (its schema is 41, and this version's is 40); install that version to put it back.");
          window.__kept = { ...window.__kept, putBack: args.file };
          return Promise.resolve(window.__kept);
        }
        if (cmd === "set_aside_put_back_cancel") {
          window.__kept = { ...window.__kept, putBack: null };
          return Promise.resolve(window.__kept);
        }
        if (cmd === "kept_note_read") {
          window.__kept = { ...window.__kept, note: null };
          return Promise.resolve(window.__kept);
        }
        if (cmd === "admin_policy" && policyOff) {
          return Promise.resolve({ aiMode: null, aiProviders: null, updateCheckOff: true, telnetOff: false, changesOff: false, requireApprover: false, auditSyslog: null, sharedProjectsOff: false, mcpBridgeOff: false, entries: [{ key: "updateCheck", value: "off", origin: "the computer's policy" }], problems: [], looked: [] });
        }
        return Promise.resolve([]);
      },
    };
  }, { p: project, stored: backend.stored, found: backend.found, version: backend.version, previous: backend.previous, goBack: backend.goBack, kept: backend.kept, policyOff: backend.policyOff });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
};

/** The start screen's Settings, where the application's are; the Updates block. */
const openSettings = async () => {
  await start();
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await openSettingsSection(page, "updates");
  return page.locator('[data-region="updates"]');
};
/** Into the project, where the top bar is. */
const openProject = async () => {
  await start();
  await page.locator(".cv-project-open").first().click();
  await settle(page);
};
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).length, cmd);
const setFound = async (found) => { backend.found = found; await page.evaluate((f) => { window.__found = f; }, found); };
const setPrevious = async (previous) => { backend.previous = previous; await page.evaluate((v) => { window.__previous = v; }, previous); };
const setGoBack = async (goBack) => { backend.goBack = goBack; await page.evaluate((v) => { window.__goBack = v; }, goBack); };
const lastSent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).at(-1)?.args ?? null, cmd);
/** The window's own question, and its two buttons. */
const question = () => page.locator('[data-region="ask"]');
const answer = async (yes) => { await question().locator(`[data-action="${yes ? "ask-yes" : "ask-no"}"]`).click(); await settle(page); };

// ------------------------------------------------- off by default: silence
let updates = await openSettings();
check("the start screen's Settings has an Updates block", (await updates.count()) === 1);
check("it says when Corelens asks for updates, true with the tick on as with it off, and where it asks", /asks for updates only when you press the button, or at each start while the tick below is on[\s\S]*updates\.ritajit\.com/.test(await updates.innerText()), (await updates.innerText()).slice(0, 200));
check("the at-start tick is off until somebody ticks it", !(await updates.locator('[data-field="update-on-start"]').isChecked()));
check("and nothing was sent on load", (await sent("check_for_update")) === 0, String(await sent("check_for_update")));
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
check("the top bar announces nothing", (await page.locator('[data-action="update-available"]').count()) === 0);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
check("a project's Settings has no Updates block: it is the application's", (await page.locator('[data-region="updates"]').count()) === 0);
updates = await openSettings();

// ------------------------------------------------- the button: up to date
await updates.locator('[data-action="check-updates"]').click();
await settle(page);
check("pressing the button sends one check", (await sent("check_for_update")) === 1, String(await sent("check_for_update")));
check("and says this is the latest version, by number", /latest version, 2\.9\.0/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());
check("with nothing to install", (await updates.locator('[data-action="install-update"]').count()) === 0);

// ------------------------------------------------- the button: the address unreachable
await setFound("refused");
await updates.locator('[data-action="check-updates"]').click();
await settle(page);
check("a check that cannot reach the update address says so, in its words",
  /Could not check: updates\.ritajit\.com could not be reached\. Check this computer's connection/.test(await updates.locator('[data-hint="updates"]').innerText()),
  await updates.locator('[data-hint="updates"]').innerText());
const inkOf = (el) => el.evaluate((e) => getComputedStyle(e).color);
const helpInk = await inkOf(updates.locator("p.cv-help").first());
check("in the colour of a failure, not of the help beside it", (await inkOf(updates.locator('[data-hint="updates"]'))) !== helpInk);
check("and the button can be pressed again", await updates.locator('[data-action="check-updates"]').isEnabled());

// ------------------------------------------------- the button: a newer release
await setFound("newer");
await updates.locator('[data-action="check-updates"]').click();
await settle(page);
check("a newer release is named with the version in hand", /Corelens 2\.9\.1 is available\. You have 2\.9\.0\./.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());
const found = updates.locator('[data-region="update-found"]');
check("its date is shown", /Published 2026-10-20/.test(await found.innerText()), (await found.innerText()).slice(0, 200));
await found.locator("summary", { hasText: "What changed" }).click();
check("its notes open on request", /An invented fix/.test(await found.innerText()));
check("and the install button says it restarts", (await found.locator('[data-action="install-update"]').innerText()).includes("Install and restart"));
check("every check was one request; nothing else was sent", (await sent("check_for_update")) === 3 && (await sent("install_update")) === 0);
// Inside a project, the top bar carries it; pressing it saves and closes
// the project and opens the start screen's Settings at the update.
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
check("the top bar now offers the update", (await page.locator('[data-action="update-available"]').innerText()).includes("Update to 2.9.1"));
await page.locator('[data-action="update-available"]').click();
await settle(page);
check("pressing it closes the project and opens the start screen's Settings at the update",
  (await page.evaluate(() => window.__cvStore.getState().meta)) === null && (await found.locator('[data-action="install-update"]').count()) === 1);

// ------------------------------------------------- installing: a refused download
await setFound("install-fails");
await found.locator('[data-action="install-update"]').click();
await settle(page);
check("installing sends the install", (await sent("install_update")) === 1);
check("and a download whose signature fails says it was not installed",
  /was not installed/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());
check("an install that failed is said to be that, not a check that failed",
  /^Could not install: /.test(await updates.locator('[data-hint="updates"]').innerText()) && !/Could not check/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());

// ------------------------------------------------- installing: the download runs
await setFound("newer");
await updates.locator('[data-action="check-updates"]').click();
await settle(page);
await updates.locator('[data-action="install-update"]').click();
await settle(page);
check("while downloading, the buttons wait", !(await updates.locator('[data-action="check-updates"]').isEnabled()));
check("and the line says it is downloading", /Downloading/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());

// ------------------------------------------------- the tick: kept, and acted on at start
backend.found = "none";
updates = await openSettings();
await updates.locator('[data-field="update-on-start"]').check();
await settle(page);
const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "updateCheckOnStart").at(-1)?.args);
check("ticking it is kept, as the one setting", saved?.value === "1", JSON.stringify(saved));
backend.found = "newer";
await openProject();
check("after a restart one check was sent at start, before any button", (await sent("check_for_update")) === 1, String(await sent("check_for_update")));
check("the top bar says what it found", (await page.locator('[data-action="update-available"]').innerText()).includes("Update to 2.9.1"));
await page.locator('[data-action="update-available"]').click();
await settle(page);
check("and pressing that opens Settings at the update", (await page.locator('[data-region="updates"] [data-action="install-update"]').count()) === 1);
check("where the tick is still on", await page.locator('[data-region="updates"] [data-field="update-on-start"]').isChecked());

// A failed automatic check stays quiet: nobody pressed anything.
backend.found = "refused";
await openProject();
check("an automatic check that cannot reach the update address announces nothing in the top bar", (await page.locator('[data-action="update-available"]').count()) === 0);
await page.evaluate(() => window.__cvStore.getState().closeProject());
await settle(page);
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "updates");
updates = page.locator('[data-region="updates"]');
check("but Settings says why, for whoever looks", /Could not check/.test(await updates.locator('[data-hint="updates"]').innerText()));

// Off again: silence again.
await updates.locator('[data-field="update-on-start"]').uncheck();
await settle(page);
const cleared = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "updateCheckOnStart").at(-1)?.args);
check("unticking clears the setting rather than storing a no", cleared?.value === null, JSON.stringify(cleared));
backend.found = "newer";
updates = await openSettings();
check("and with it off, a restart sends nothing again", (await sent("check_for_update")) === 0, String(await sent("check_for_update")));

// ------------------------------------------------- going back to the version before
// Under the update check: nothing asked of anyone until the button, the
// choice about the data, the question before it starts, a refusal in its
// words, and what is kept on the computer for it.
backend.found = "none";
updates = await openSettings();
let goBack = updates.locator('[data-region="go-back"]');
check("the Updates block offers going back to the previous version", (await goBack.count()) === 1 && /Go back to the previous version/.test(await goBack.innerText()));
check("and says it asks the update address once, and changes nothing until told",
  /sends one request[\s\S]*updates\.ritajit\.com[\s\S]*nothing is downloaded or changed until you say so/.test(await goBack.innerText()), (await goBack.innerText()).slice(0, 300));
check("opening the page asked nobody for a version and went back to nothing", (await sent("previous_version_check")) === 0 && (await sent("go_back")) === 0);
check("what is kept on this computer was read, which sends nothing", (await sent("kept_data")) >= 1);
check("no version is offered before it is asked for", (await goBack.locator('[data-region="previous-found"]').count()) === 0);
// The copy kept before this version, with its date and size.
{
  const copy = goBack.locator('[data-field="kept-copy"]');
  const text = (await copy.innerText()).replace(/\s+/g, " ");
  check("the kept copy is listed with the version it was taken before and its size",
    /before version 2\.9\.0 first opened your data: 5\.0 MB\./.test(text) && /as version 2\.8\.4 left it/.test(text), text);
  check("with its date", /Taken on \S+/.test(text), text);
  check("and can be shown in its folder or deleted", (await copy.locator('[data-action="show-in-folder"]').count()) === 1 && (await copy.locator('[data-action="delete-kept-copy"]').count()) === 1);
  await copy.locator('[data-action="show-in-folder"]').click();
  await settle(page);
  const shown = await lastSent("open_attachment");
  check("Show in folder opens the folder, not the file", shown?.path === KEPT.copy.path && shown?.reveal === true, JSON.stringify(shown));
  check("it says what the copy holds", /saved logins in their encrypted form included/.test(await goBack.locator('[data-region="kept-copy"]').innerText()));
  const aside = goBack.locator('[data-region="set-aside"] li');
  check("data set aside is listed, each file with its size", (await aside.count()) === 1 && /data-set-aside-from-2\.9\.0\.db[\s\S]*7\.0 MB/.test(await aside.first().innerText()), await aside.first().innerText());
  check("with Show in folder and Delete", (await aside.first().locator('[data-action="show-in-folder"]').count()) === 1 && (await aside.first().locator('[data-action="delete-set-aside"]').count()) === 1);
}

// Asking: nothing older, the address out of reach, an older version.
await setPrevious("none");
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
check("asking sends one request", (await sent("previous_version_check")) === 1, String(await sent("previous_version_check")));
check("an address that offers nothing older says so, and offers nothing",
  /offers no version before 2\.9\.0 to go back to/.test(await goBack.locator('[data-hint="go-back"]').innerText()) && (await goBack.locator('[data-action="go-back"]').count()) === 0,
  await goBack.locator('[data-hint="go-back"]').innerText());
await setPrevious("refused");
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
check("an address that cannot be reached says so, in its words",
  /Could not ask: updates\.ritajit\.com could not be reached\. Check this computer's connection/.test(await goBack.locator('[data-hint="go-back"]').innerText()), await goBack.locator('[data-hint="go-back"]').innerText());
check("in the colour of a failure there too", (await inkOf(goBack.locator('[data-hint="go-back"]'))) !== (await inkOf(goBack.locator("p.cv-help").first())));
check("and the button can be pressed again", await goBack.locator('[data-action="ask-previous"]').isEnabled());
await setPrevious("older");
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
check("the version before is named with the version in hand", /Corelens 2\.8\.4 is the version before this one\. You have 2\.9\.0\./.test(await goBack.locator('[data-hint="go-back"]').innerText()), await goBack.locator('[data-hint="go-back"]').innerText());
const previous = goBack.locator('[data-region="previous-found"]');
check("its date is shown", /Published 2026-10-01/.test(await previous.innerText()));
{
  const what = (await previous.locator('[data-hint="go-back-what"]').innerText()).replace(/\s+/g, " ");
  check("what going back does is said in two sentences", what.split(". ").length === 2 && /signed installer of version 2\.8\.4, closes, and starts again/.test(what) && /has to finish first\.$/.test(what), what);
}

// The choice: the data kept as it is unless the person chooses otherwise.
check("keeping the data as it is now is what is chosen", (await previous.locator('[data-field="go-back-keep"]').isChecked()) && !(await previous.locator('[data-field="go-back-restore"]').isChecked()));
{
  const hint = (await previous.locator('[data-hint="go-back-restore"]').innerText()).replace(/\s+/g, " ");
  check("putting the copy back names its size and the file the data is set aside in", /\(5\.0 MB\) becomes your data/.test(hint) && /in the file data-set-aside-from-2\.9\.0-2\.db/.test(hint), hint);
  check("and that the file is never deleted for the person", /never deleted for you/.test(hint), hint);
}
check("both choices are reached with the keyboard, as one group", await previous.evaluate((el) => [...el.querySelectorAll('input[type="radio"]')].every((r) => r.name === "go-back-data" && !r.disabled)));

// The question before it starts; "no" goes back to nothing.
await previous.locator('[data-action="go-back"]').click();
await settle(page);
check("going back is asked once more, in the window's own dialog", (await question().count()) === 1
  && /Go back to Corelens 2\.8\.4\?[\s\S]*Your data stays as it is now\./.test(await question().innerText()), await question().innerText().catch(() => ""));
check("the keyboard starts on the answer that changes nothing", await page.evaluate(() => document.activeElement?.getAttribute("data-action") === "ask-no"));
check("whose words say so", (await question().locator('[data-action="ask-no"]').innerText()) === "Stay on this version" && (await question().locator('[data-action="ask-yes"]').innerText()) === "Go back to 2.8.4");
check("nothing was sent by asking", (await sent("go_back")) === 0);
await page.keyboard.press("Escape");
await settle(page);
check("Escape is no: nothing is sent", (await question().count()) === 0 && (await sent("go_back")) === 0);

// A refusal, in the application's words.
await setGoBack("busy");
await previous.locator('[data-action="go-back"]').click();
await settle(page);
await answer(true);
check("saying yes sends the version that was shown and the choice", JSON.stringify(await lastSent("go_back")) === JSON.stringify({ version: "2.8.4", data: "keep" }), JSON.stringify(await lastSent("go_back")));
check("a going-back that is refused says why, in the application's words",
  /Corelens did not go back: Corelens cannot go back to the previous version while work is running: a crawl\./.test(await goBack.locator('[data-hint="go-back-problem"]').innerText()),
  await goBack.locator('[data-hint="go-back-problem"]').innerText().catch(() => ""));
check("nothing is left over the window, and it can be asked again", (await page.locator('[data-region="going-back"]').count()) === 0 && (await previous.locator('[data-action="go-back"]').isEnabled()));

// Putting the copy back: chosen by hand, asked in its own words, and the
// window is held while it is under way.
await setGoBack("ok");
await previous.locator('[data-field="go-back-restore"]').check();
await settle(page);
await previous.locator('[data-action="go-back"]').click();
await settle(page);
{
  const asked = (await question().innerText()).replace(/\s+/g, " ");
  check("the question for a restore names the file the data is set aside in", /put back your data as it was on/.test(asked) && /set aside in the file data-set-aside-from-2\.9\.0-2\.db/.test(asked), asked);
  check("and that what was done since will not be in the data put back", /will not be in the data put back/.test(asked), asked);
  check("its yes says what it does", (await question().locator('[data-action="ask-yes"]').innerText()) === "Go back and put the copy back");
}
await answer(true);
check("the restore is sent as chosen", JSON.stringify(await lastSent("go_back")) === JSON.stringify({ version: "2.8.4", data: "restore" }), JSON.stringify(await lastSent("go_back")));
{
  const going = page.locator('[data-region="going-back"]');
  check("while it is under way a notice says so over the window", (await going.count()) === 1 && /Going back to Corelens 2\.8\.4/.test(await going.innerText()) && /Downloading the installer/.test(await going.innerText()), await going.innerText().catch(() => ""));
  check("and says nothing can be changed until it has ended", /Nothing can be changed until this has ended/.test(await going.innerText()));
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  check("the keyboard does not reach what is behind it", await page.evaluate(() => !document.activeElement?.closest('[data-region="updates"]') || !!document.activeElement?.closest('[data-region="going-back"]') || document.activeElement === document.body));
  // Every button of the page that is in sight lies under the notice.
  const reached = await page.evaluate(() => [...document.querySelectorAll('[data-region="updates"] button, [data-region="updates"] input')]
    .map((el) => ({ el, b: el.getBoundingClientRect() }))
    .filter(({ b }) => b.width > 0 && b.top >= 0 && b.bottom <= window.innerHeight)
    .map(({ el, b }) => ({ name: el.getAttribute("data-action") ?? el.getAttribute("data-field"), at: document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2) }))
    .map(({ name, at }) => ({ name, over: !!at?.closest(".cv-modal-backdrop") })));
  check("nor does the pointer", reached.length > 0 && reached.every((r) => r.over), JSON.stringify(reached));

  // Called off while the installer downloads: nothing has been changed.
  const cancel = going.locator('[data-action="cancel-go-back"]');
  check("while the installer downloads, going back can be called off, and the notice says nothing has been changed",
    (await cancel.count()) === 1 && (await cancel.isEnabled()) && /Nothing has been changed yet/.test(await going.locator('[data-hint="going-back-cancel"]').innerText()), await going.innerText());
  check("nothing was called off by showing the button", (await sent("go_back_cancel")) === 0);
  await cancel.click();
  await settle(page);
  check("calling it off is sent once", (await sent("go_back_cancel")) === 1, String(await sent("go_back_cancel")));
  check("the notice is gone and the page can be used again", (await page.locator('[data-region="going-back"]').count()) === 0 && (await previous.locator('[data-action="go-back"]').isEnabled()));
  check("it is said as called off, with nothing changed, and not as a failure",
    /Going back was called off\. Nothing was changed\./.test(await goBack.locator('[data-hint="go-back-note"]').innerText().catch(() => "")) && (await goBack.locator('[data-hint="go-back-problem"]').count()) === 0,
    await goBack.innerText());
}
// Past its download it is not called off: the refusal is said, the notice
// stays, and the button goes with the step it belonged to.
await setGoBack("late");
await previous.locator('[data-action="go-back"]').click();
await settle(page);
await answer(true);
{
  const going = page.locator('[data-region="going-back"]');
  await going.locator('[data-action="cancel-go-back"]').click();
  await settle(page);
  check("a calling-off that comes too late is refused in the application's words, and the notice stays",
    (await going.count()) === 1 && /Could not call it off: Going back is past its download and can no longer be called off/.test(await going.locator('[data-hint="going-back-cancel-problem"]').innerText().catch(() => "")),
    await going.innerText().catch(() => ""));
  await page.evaluate(() => window.__emit("corelens://go-back", { phase: "stop" }));
  await settle(page);
  check("once the background work is being stopped there is no button to call it off",
    (await going.locator('[data-action="cancel-go-back"]').count()) === 0 && /Stopping the checks and closing terminal sessions/.test(await going.locator('[data-hint="going-back"]').innerText()), await going.innerText());
  await page.evaluate(() => window.__emit("corelens://go-back", { phase: "install" }));
  await settle(page);
  const step = await going.locator('[data-hint="going-back"]').innerText();
  check("the installer's step names no one system: an approval may be asked for on any of them",
    /Starting the installer[\s\S]*Your system may ask for an administrator.s approval/.test(step) && !/Windows|macOS/.test(step) && (await going.locator('[data-action="cancel-go-back"]').count()) === 0, step);
}
await setGoBack("ok");

// What is kept: deleted only when asked, and asked first.
updates = await openSettings();
goBack = updates.locator('[data-region="go-back"]');
await goBack.locator('[data-action="delete-kept-copy"]').click();
await settle(page);
check("deleting the copy is asked first", (await question().count()) === 1 && /Delete the copy of your data from/.test(await question().innerText()) && /going back can only keep your data as it is now/.test(await question().innerText()));
await answer(false);
check("no deletes nothing", (await sent("kept_copy_delete")) === 0 && (await goBack.locator('[data-field="kept-copy"]').count()) === 1);
await goBack.locator('[data-action="delete-kept-copy"]').click();
await settle(page);
await answer(true);
check("yes deletes it", (await sent("kept_copy_delete")) === 1);
check("and the page says no copy is kept", (await goBack.locator('[data-field="kept-copy"]').count()) === 0 && /No copy is kept\./.test(await goBack.locator('[data-field="kept-copy-none"]').innerText()));
check("and that it was deleted", /The copy was deleted\./.test(await goBack.locator('[data-hint="go-back-note"]').innerText()));
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
{
  const found = goBack.locator('[data-region="previous-found"]');
  const hint = await found.locator('[data-hint="go-back-restore"]').innerText();
  check("without a copy, putting it back is not offered, and why is said", !(await found.locator('[data-field="go-back-restore"]').isEnabled()) && /Not offered: There is no copy of the data/.test(hint), hint);
  check("keeping the data is still offered", (await found.locator('[data-field="go-back-keep"]').isChecked()) && (await found.locator('[data-action="go-back"]').isEnabled()));
}
// Data set aside is made the data again when asked: at the next start, and
// called off until then.
{
  const row = goBack.locator('[data-region="set-aside"] li').first();
  check("data set aside can be put back, and the list says so", (await row.locator('[data-action="put-back-set-aside"]').count()) === 1 && /any of them can be made your data again/.test(await goBack.locator('[data-region="set-aside"]').innerText()));
  await row.locator('[data-action="put-back-set-aside"]').click();
  await settle(page);
  const asked = (await question().innerText()).replace(/\s+/g, " ");
  check("putting it back is asked first, and says when it happens and what becomes of the data as it is",
    /Make data-set-aside-from-2\.9\.0\.db your data again\?/.test(asked) && /when it next starts/.test(asked) && /first set aside, whole, in a file of its own/.test(asked) && /Nothing changes until you close Corelens and start it again/.test(asked), asked);
  await answer(false);
  check("no asks for nothing", (await sent("set_aside_put_back")) === 0);
  await row.locator('[data-action="put-back-set-aside"]').click();
  await settle(page);
  await answer(true);
  check("yes asks for that file", JSON.stringify(await lastSent("set_aside_put_back")) === JSON.stringify({ file: "data-set-aside-from-2.9.0.db" }), JSON.stringify(await lastSent("set_aside_put_back")));
  check("the row says it becomes the data at the next start",
    /Becomes your data when Corelens next starts\./.test(await row.locator('[data-hint="put-back-pending"]').innerText().catch(() => "")) && /Close Corelens and start it again/.test(await goBack.locator('[data-hint="go-back-note"]').innerText()), await row.innerText());
  check("a file that is about to be the data is not offered for deletion", (await row.locator('[data-action="delete-set-aside"]').count()) === 0 && (await row.locator('[data-action="put-back-set-aside"]').count()) === 0);
  await row.locator('[data-action="call-off-put-back"]').click();
  await settle(page);
  check("it can be called off", (await sent("set_aside_put_back_cancel")) === 1 && (await row.locator('[data-hint="put-back-pending"]').count()) === 0 && (await row.locator('[data-action="delete-set-aside"]').count()) === 1
    && /It was called off: your data stays as it is\./.test(await goBack.locator('[data-hint="go-back-note"]').innerText()));
  await setGoBack("put-back-refused");
  await row.locator('[data-action="put-back-set-aside"]').click();
  await settle(page);
  await answer(true);
  check("a refusal is said in the application's words", /Could not do that: data-set-aside-from-2\.9\.0\.db cannot be put back: a newer version of Corelens set it aside/.test(await goBack.locator('[data-hint="go-back-note"]').innerText()), await goBack.locator('[data-hint="go-back-note"]').innerText());
  await setGoBack("ok");
}
await goBack.locator('[data-action="delete-set-aside"]').click();
await settle(page);
check("deleting data set aside is asked first, by its file's name", /Delete data-set-aside-from-2\.9\.0\.db\?[\s\S]*nothing else does/.test(await question().innerText()));
await answer(true);
check("yes deletes that file", JSON.stringify(await lastSent("set_aside_delete")) === JSON.stringify({ file: "data-set-aside-from-2.9.0.db" }), JSON.stringify(await lastSent("set_aside_delete")));
check("and the list is gone with its last file", (await goBack.locator('[data-region="set-aside"]').count()) === 0);
backend.kept = await page.evaluate(() => window.__kept);

// Read-only, or a copy from before another version: the reason is said.
backend.kept = { ...structuredClone(KEPT), restoreRefused: "Corelens Desktop AI is read-only because its 14-day trial has ended, so it cannot put an earlier copy of the data back. Load a licence file in Settings \u2192 Licence to use it again." };
updates = await openSettings();
goBack = updates.locator('[data-region="go-back"]');
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
{
  const found = goBack.locator('[data-region="previous-found"]');
  const hint = await found.locator('[data-hint="go-back-restore"]').innerText();
  check("a read-only copy is not offered the restore, in the application's words", !(await found.locator('[data-field="go-back-restore"]').isEnabled()) && /Not offered: Corelens Desktop AI is read-only/.test(hint), hint);
  check("and may still go back with its data kept", (await found.locator('[data-field="go-back-keep"]').isChecked()) && (await found.locator('[data-action="go-back"]').isEnabled()));
}
// A version that cannot run on the data as it is: nothing is chosen for
// the person, and the button waits for their choice.
backend.kept = structuredClone(KEPT);
backend.previous = "keep-refused";
updates = await openSettings();
goBack = updates.locator('[data-region="go-back"]');
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
{
  const found = goBack.locator('[data-region="previous-found"]');
  check("a version that cannot open the data as it is says so", /Not offered: Version 2\.8\.4 cannot open the data as this version keeps it/.test(await found.locator('[data-hint="go-back-keep"]').innerText()));
  check("putting the copy back is never chosen for the person", !(await found.locator('[data-field="go-back-keep"]').isEnabled()) && !(await found.locator('[data-field="go-back-restore"]').isChecked()) && !(await found.locator('[data-action="go-back"]').isEnabled()));
  await found.locator('[data-field="go-back-restore"]').check();
  await settle(page);
  check("the button works once they choose it", await found.locator('[data-action="go-back"]').isEnabled());
}
// A version that cannot open the copy: putting it back is not offered,
// for the reason the application gave.
backend.previous = "restore-refused";
updates = await openSettings();
goBack = updates.locator('[data-region="go-back"]');
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
{
  const found = goBack.locator('[data-region="previous-found"]');
  const hint = await found.locator('[data-hint="go-back-restore"]').innerText();
  check("a version too old for the copy is not offered it, and why is said", !(await found.locator('[data-field="go-back-restore"]').isEnabled()) && /Not offered: The copy that is kept is your data as version 2\.8\.6 left it, and version 2\.8\.4 is older than that/.test(hint), hint);
  check("keeping the data is still what is chosen", (await found.locator('[data-field="go-back-keep"]').isChecked()) && (await found.locator('[data-action="go-back"]').isEnabled()));
  check("a version with a page of its own for what is kept is not said to lack one", (await found.locator('[data-hint="go-back-kept-there"]').count()) === 0);
}
// A version from before this part: it cannot show or delete what is kept,
// which is said with the folder, before going back and in the question.
backend.previous = "not-listed";
updates = await openSettings();
goBack = updates.locator('[data-region="go-back"]');
await goBack.locator('[data-action="ask-previous"]').click();
await settle(page);
{
  const found = goBack.locator('[data-region="previous-found"]');
  const there = (await found.locator('[data-hint="go-back-kept-there"]').innerText().catch(() => "")).replace(/\s+/g, " ");
  check("a version that cannot show or delete what is kept is said to, with the folder the files stay in",
    /Version 2\.8\.4 has no page for what is kept on this computer/.test(there) && /stay in the folder \/nowhere\/before-update until you delete them there yourself, or on this page before you go back/.test(there), there);
  await found.locator('[data-action="go-back"]').click();
  await settle(page);
  const asked = (await question().innerText()).replace(/\s+/g, " ");
  check("and the question says it once more", /Your data stays as it is now\. Version 2\.8\.4 cannot show or delete what is kept for going back: the files stay in the folder \/nowhere\/before-update/.test(asked), asked);
  await answer(false);
}
backend.previous = "older";

// What a start did about a going-back that did not finish is said at the
// top of the window until it is read, on the start screen and in a project.
backend.kept = { ...structuredClone(KEPT), note: { atMs: NOW, what: "dataPutBack", from: "2.9.0", to: "2.8.4", file: "data-set-aside-from-2.9.0.db", setAside: null, why: null } };
await start();
{
  const notice = page.locator('[data-region="kept-note"]');
  const said = (await notice.innerText().catch(() => "")).replace(/\s+/g, " ");
  check("a going-back that did not finish is said at the next start, with what was done about the data",
    (await notice.count()) === 1 && /Going back to version 2\.8\.4 did not finish, and Corelens 2\.9\.0 started again\. Your data as it was when you chose to go back has been put back\./.test(said), said);
  check("it is a status, not an alarm, when the data is back", (await notice.getAttribute("role")) === "status");
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  check("it is still said inside a project until it is read", (await page.locator('[data-region="kept-note"]').count()) === 1 && (await sent("kept_note_read")) === 0);
  await page.locator('[data-region="kept-note"] [data-action="kept-note-read"]').click();
  await settle(page);
  check("once read it is gone, and that is recorded", (await page.locator('[data-region="kept-note"]').count()) === 0 && (await sent("kept_note_read")) === 1);
  backend.kept = await page.evaluate(() => window.__kept);
  await start();
  check("and it does not come back at the next start", (await page.locator('[data-region="kept-note"]').count()) === 0);
}
backend.kept = { ...structuredClone(KEPT), note: { atMs: NOW, what: "notPutBack", from: "2.9.0", to: "2.8.4", file: "data-set-aside-from-2.9.0.db", setAside: null, why: "the file could not be read" } };
await start();
{
  const notice = page.locator('[data-region="kept-note"]');
  const said = (await notice.innerText().catch(() => "")).replace(/\s+/g, " ");
  check("data that could not be put back is said as an alarm, with the file it is whole in and the way to put it back",
    (await notice.getAttribute("role")) === "alert" && /could not be put back: the file could not be read\./.test(said) && /whole in the file data-set-aside-from-2\.9\.0\.db/.test(said) && /Put this data back, under Settings/.test(said), said);
}
backend.kept = { ...structuredClone(KEPT), note: { atMs: NOW, what: "putBackAsAsked", from: null, to: null, file: "data-set-aside-from-2.9.0.db", setAside: "data-set-aside-from-2.9.0-2.db", why: null } };
await start();
{
  const said = (await page.locator('[data-region="kept-note"]').innerText().catch(() => "")).replace(/\s+/g, " ");
  check("data put back as asked is said with the file the data until then is set aside in",
    /The data set aside in data-set-aside-from-2\.9\.0\.db is your data again, as you asked\. Your data as it was until now is set aside in the file data-set-aside-from-2\.9\.0-2\.db\./.test(said), said);
}
backend.kept = structuredClone(KEPT);

// An administrator's policy that turns the update check off turns this off.
backend.policyOff = true;
updates = await openSettings();
goBack = updates.locator('[data-region="go-back"]');
check("with the update check turned off by policy, asking for the previous version is off too",
  !(await goBack.locator('[data-action="ask-previous"]').isEnabled()) && (await goBack.locator('[data-managed="updateCheck"]').count()) === 1);
check("and nothing was sent", (await sent("previous_version_check")) === 0);
backend.policyOff = false;

// ------------------------------------------------- "What's new" after an update
// The release notes compiled into the page, for the version the backend
// says is running: this build's own, read from the same file.
const released = JSON.parse(readFileSync(new globalThis.URL("../package.json", import.meta.url), "utf8")).version;
const allNotes = readFileSync(new globalThis.URL("../docs/RELEASE-NOTES.md", import.meta.url), "utf8").split("\n");
const at = allNotes.findIndex((l) => l.startsWith(`## ${released} `));
const firstLine = allNotes.slice(at + 1).find((l) => l.trim()).replace(/[*`_]/g, "").trim();
const flat = (s) => s.replace(/\s+/g, " ");
const whatsNew = () => page.locator('[data-region="whats-new"]');
const lastSeen = () => page.evaluate(() => window.__stored.lastSeenVersion);
backend.version = released;
backend.found = "newer";

// A first install: nothing stored. Nothing is shown; the version is kept.
// (What the page holds is what the next start is handed.)
await page.evaluate(() => { window.__stored = {}; });
await start();
check("a first install shows no release notes", (await whatsNew().count()) === 0);
check("and keeps the running version as seen", (await lastSeen()) === released, String(await lastSeen()));
await start();
check("nor on its next start", (await whatsNew().count()) === 0);

// An upgrade from before the markers: the schema step wrote these two.
await page.evaluate(() => { window.__stored = { welcomeSeen: "1", lastSeenVersion: "0" }; });
await start();
check("an upgraded database shows this version's notes", (await whatsNew().count()) === 1);
{
  const text = flat(await whatsNew().innerText());
  check("titled with the version", text.includes(`What\u2019s new in Corelens ${released}`), text.slice(0, 120));
  check("with the notes' own words for it", text.includes(flat(firstLine)), `${flat(firstLine).slice(0, 80)} | ${text.slice(0, 200)}`);
  check("the publisher's copy says when it asks for updates", (await whatsNew().locator('[data-hint="whats-new-updates"]').count()) === 1);
}
check("the version is kept as soon as they are shown", (await lastSeen()) === released, String(await lastSeen()));
check("showing them sent nothing: no check for updates", (await sent("check_for_update")) === 0, String(await sent("check_for_update")));
check("the keyboard starts on Close", await page.evaluate(() => document.activeElement?.getAttribute("data-action") === "whats-new-close"));
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes them", (await whatsNew().count()) === 0);
await start();
check("and they are shown once: not on the next start", (await whatsNew().count()) === 0);

// An upgrade from a version that kept its own: shown, closed by its button.
await page.evaluate(() => { window.__stored.lastSeenVersion = "2.9.0"; });
await start();
check("an upgrade from an older version shows them", (await whatsNew().count()) === 1);
await whatsNew().locator('[data-action="whats-new-close"]').click();
await settle(page);
check("Close closes them", (await whatsNew().count()) === 0);
await page.locator(".cv-project-open").first().click();
await settle(page);
check("and opening a project does not bring them back", (await whatsNew().count()) === 0);

// A copy put back to an older version is not told of it.
await page.evaluate(() => { window.__stored.lastSeenVersion = "999.0.0"; });
await start();
check("a newer version than the running one shows nothing", (await whatsNew().count()) === 0);
check("and the running version is kept, so the next upgrade is told", (await lastSeen()) === released, String(await lastSeen()));

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
