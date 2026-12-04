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
import { chromium } from "playwright";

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
const backend = { stored: {}, found: "none", edition: undefined };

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
  await page.addInitScript(({ p, stored, found, edition }) => {
    window.__stored = { ...stored };
    window.__edition = edition;
    window.__found = found;
    window.__calls = [];
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ ...window.__stored });
        if (cmd === "set_setting") {
          if (args.value) window.__stored[args.key] = args.value; else delete window.__stored[args.key];
          return Promise.resolve();
        }
        if (cmd === "app_info") return Promise.resolve({ version: "2.9.0", dataDir: "/nowhere", documentVersion: 1, ...(window.__edition ? { edition: window.__edition } : {}) });
        if (cmd === "check_for_update") {
          if (window.__found === "refused") return Promise.reject("Could not reach updates.ritajit.com: connection refused");
          if (window.__found === "none") return Promise.resolve({ current: "2.9.0", available: null });
          return Promise.resolve({ current: "2.9.0", available: { version: "2.9.1", notes: "**Fixes**\n- An invented fix.", date: "2026-10-20T09:00:00Z" } });
        }
        if (cmd === "install_update") {
          if (window.__found === "install-fails") return Promise.reject("The download's signature does not match Corelens's key, so it was not installed.");
          return new Promise(() => {}); // success never returns: the process restarted
        }
        return Promise.resolve([]);
      },
    };
  }, { p: project, stored: backend.stored, found: backend.found, edition: backend.edition });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await page.waitForTimeout(500);
};

/** The start screen's Settings, where the application's are; the Updates block. */
const openSettings = async () => {
  await start();
  await page.locator('[data-action="app-settings"]').click();
  await page.waitForTimeout(400);
  return page.locator('[data-region="updates"]');
};
/** Into the project, where the top bar is. */
const openProject = async () => {
  await start();
  await page.locator(".cv-project-open").first().click();
  await page.waitForTimeout(700);
};
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).length, cmd);
const setFound = async (found) => { backend.found = found; await page.evaluate((f) => { window.__found = f; }, found); };

// ------------------------------------------------- off by default: silence
let updates = await openSettings();
check("the start screen's Settings has an Updates block", (await updates.count()) === 1);
check("it says Corelens never asks for updates on its own, and where it asks", /never asks for updates on its own[\s\S]*updates\.ritajit\.com/.test(await updates.innerText()), (await updates.innerText()).slice(0, 200));
check("the at-start tick is off until somebody ticks it", !(await updates.locator('[data-field="update-on-start"]').isChecked()));
check("and nothing was sent on load", (await sent("check_for_update")) === 0, String(await sent("check_for_update")));
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(300);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(700);
check("the top bar announces nothing", (await page.locator('[data-action="update-available"]').count()) === 0);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await page.waitForTimeout(400);
check("a project's Settings has no Updates block: it is the application's", (await page.locator('[data-region="updates"]').count()) === 0);
updates = await openSettings();

// ------------------------------------------------- the button: up to date
await updates.locator('[data-action="check-updates"]').click();
await page.waitForTimeout(400);
check("pressing the button sends one check", (await sent("check_for_update")) === 1, String(await sent("check_for_update")));
check("and says this is the latest version, by number", /latest version, 2\.9\.0/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());
check("with nothing to install", (await updates.locator('[data-action="install-update"]').count()) === 0);

// ------------------------------------------------- the button: the address unreachable
await setFound("refused");
await updates.locator('[data-action="check-updates"]').click();
await page.waitForTimeout(400);
check("a check that cannot reach the update address says so, in its words",
  /Could not check: Could not reach updates\.ritajit\.com: connection refused/.test(await updates.locator('[data-hint="updates"]').innerText()),
  await updates.locator('[data-hint="updates"]').innerText());
check("and the button can be pressed again", await updates.locator('[data-action="check-updates"]').isEnabled());

// ------------------------------------------------- the button: a newer release
await setFound("newer");
await updates.locator('[data-action="check-updates"]').click();
await page.waitForTimeout(400);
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
await page.waitForTimeout(300);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(700);
check("the top bar now offers the update", (await page.locator('[data-action="update-available"]').innerText()).includes("Update to 2.9.1"));
await page.locator('[data-action="update-available"]').click();
await page.waitForTimeout(700);
check("pressing it closes the project and opens the start screen's Settings at the update",
  (await page.evaluate(() => window.__cvStore.getState().meta)) === null && (await found.locator('[data-action="install-update"]').count()) === 1);

// ------------------------------------------------- installing: a refused download
await setFound("install-fails");
await found.locator('[data-action="install-update"]').click();
await page.waitForTimeout(400);
check("installing sends the install", (await sent("install_update")) === 1);
check("and a download whose signature fails says it was not installed",
  /was not installed/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());
check("an install that failed is said to be that, not a check that failed",
  /^Could not install: /.test(await updates.locator('[data-hint="updates"]').innerText()) && !/Could not check/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());

// ------------------------------------------------- installing: the download runs
await setFound("newer");
await updates.locator('[data-action="check-updates"]').click();
await page.waitForTimeout(400);
await updates.locator('[data-action="install-update"]').click();
await page.waitForTimeout(300);
check("while downloading, the buttons wait", !(await updates.locator('[data-action="check-updates"]').isEnabled()));
check("and the line says it is downloading", /Downloading/.test(await updates.locator('[data-hint="updates"]').innerText()), await updates.locator('[data-hint="updates"]').innerText());

// ------------------------------------------------- the tick: kept, and acted on at start
backend.found = "none";
updates = await openSettings();
await updates.locator('[data-field="update-on-start"]').check();
await page.waitForTimeout(300);
const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "updateCheckOnStart").at(-1)?.args);
check("ticking it is kept, as the one setting", saved?.value === "1", JSON.stringify(saved));
backend.found = "newer";
await openProject();
check("after a restart one check was sent at start, before any button", (await sent("check_for_update")) === 1, String(await sent("check_for_update")));
check("the top bar says what it found", (await page.locator('[data-action="update-available"]').innerText()).includes("Update to 2.9.1"));
await page.locator('[data-action="update-available"]').click();
await page.waitForTimeout(700);
check("and pressing that opens Settings at the update", (await page.locator('[data-region="updates"] [data-action="install-update"]').count()) === 1);
check("where the tick is still on", await page.locator('[data-region="updates"] [data-field="update-on-start"]').isChecked());

// A failed automatic check stays quiet: nobody pressed anything.
backend.found = "refused";
await openProject();
check("an automatic check that cannot reach the update address announces nothing in the top bar", (await page.locator('[data-action="update-available"]').count()) === 0);
await page.evaluate(() => window.__cvStore.getState().closeProject());
await page.waitForTimeout(500);
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(400);
updates = page.locator('[data-region="updates"]');
check("but Settings says why, for whoever looks", /Could not check/.test(await updates.locator('[data-hint="updates"]').innerText()));

// Off again: silence again.
await updates.locator('[data-field="update-on-start"]').uncheck();
await page.waitForTimeout(300);
const cleared = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "updateCheckOnStart").at(-1)?.args);
check("unticking clears the setting rather than storing a no", cleared?.value === null, JSON.stringify(cleared));
backend.found = "newer";
updates = await openSettings();
check("and with it off, a restart sends nothing again", (await sent("check_for_update")) === 0, String(await sent("check_for_update")));

// ------------------------------------------------- the App Store edition
// The store updates it; the application has no update check of its own.
// Even a tick stored by an earlier install sends nothing.
backend.edition = "store";
// Stored on the page that is closed next, as the harness carries it over.
await page.evaluate(() => { window.__stored.updateCheckOnStart = "1"; });
updates = await openSettings();
await page.waitForTimeout(500);
check("the stored tick is there to be ignored", await page.evaluate(() => window.__stored.updateCheckOnStart === "1"));
check("the App Store edition sends no check at start, whatever was stored", (await sent("check_for_update")) === 0, String(await sent("check_for_update")));
check("and its Settings has no Updates block", (await updates.count()) === 0);
const store = page.locator('[data-region="updates-store"]');
check("but says the App Store keeps it up to date", (await store.count()) === 1 && /App Store/.test(await store.innerText()));
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(300);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(700);
check("and the top bar announces nothing", (await page.locator('[data-action="update-available"]').count()) === 0);
// A copy that was bought says so, and does not invite passing it on.
await page.locator("details.cv-more > summary").click();
await page.locator("details.cv-more button", { hasText: "About" }).click();
await page.waitForTimeout(400);
{
  const about = await page.locator(".cv-modal").innerText();
  check("About in the App Store edition says where the copy came from", /This copy came from the Mac App Store\./.test(about), about.slice(0, 300));
  check("and that it is not to be passed on, where the other copy is licensed under the publisher's own terms", /It is not to be passed on\./.test(about) && !/Corelens Desktop AI is commercial software\./.test(about) && !/is free/i.test(about));
  check("and still has no key, activation or registration", /No licence key, no activation, no registration/.test(about));
  check("and says it never checks for updates, where the other copy names the update address", /never checks for updates/.test(about) && !/updates\.ritajit\.com/.test(about), about.slice(-500));
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
