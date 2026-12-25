// Settings, one section at a time: the list down the left picks the one
// section shown on the right, for the application's settings and for a
// project's. What is held: the first visit opens the first section; a
// section chosen is the only one shown; the choice is remembered on this
// computer when Settings is opened again; a link to a section (the licence
// notice, the update sign) opens that section; the list is a tab list that
// works by keyboard (arrows, Home, End, Enter, Space) with one tab stop.
// Invented names only.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "ss", name: "Sections", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
const trial = { state: "trial", readOnly: false, daysLeft: 9, trialEnds: "2026-12-17", customer: null, licenceId: null, expiry: null, seats: null, features: [], problem: null, problemKind: null, problemExpiry: null, requestCode: "0ABCD-EFGHJ-KMNPQ-RSTVW-XYZ01-23", machineProblem: null, clockBack: false };

const browser = await chromium.launch();

/** A fresh page in `context` (one context is one computer: its
 *  localStorage is shared by the pages opened in it). */
const open = async (context) => {
  const page = await context.newPage();
  await page.addInitScript(({ p, trial }) => {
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
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "app_info") return Promise.resolve({ version: "2.24.6", dataDir: "/nowhere", documentVersion: 1 });
        if (cmd === "licence_status") return Promise.resolve(trial);
        return Promise.resolve([]);
      },
    };
  }, { p: project, trial });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  return page;
};

/** The sections on show, by their ids, in the settings shown. */
const shown = (page) => page.evaluate(() => [...document.querySelectorAll("[data-settings-section]")]
  .filter((el) => el.getClientRects().length > 0)
  .map((el) => el.dataset.settingsSection));
const selected = (page) => page.evaluate(() => [...document.querySelectorAll('.cv-settings-nav-item[aria-selected="true"]')].map((el) => el.dataset.section));
const focused = (page) => page.evaluate(() => document.activeElement?.dataset?.section ?? null);

// ------------------------------------------ the application's settings
{
  const computer = await browser.newContext({ viewport: { width: 1500, height: 950 } });
  let page = await open(computer);
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  check("the first visit opens the first section, and only it", JSON.stringify(await shown(page)) === '["display"]', JSON.stringify(await shown(page)));
  check("its entry in the list is the selected one", JSON.stringify(await selected(page)) === '["display"]', JSON.stringify(await selected(page)));

  // The list is a tab list, each entry a tab that names the panel it shows.
  const list = page.locator(".cv-settings-nav-group");
  // FMC and ISE are a project's: the application's list has no entry for them.
  const SECTIONS = ["display", "terminal", "licence", "updates", "shared", "vault", "merakikey", "ai", "advisories", "audit", "support"];
  check("the list is a tab list", (await list.getAttribute("role")) === "tablist" && (await list.getAttribute("aria-orientation")) === "vertical");
  const tabs = await page.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => ({
    role: el.getAttribute("role"), id: el.dataset.section, controls: el.getAttribute("aria-controls"), tabindex: el.getAttribute("tabindex"),
  })));
  check("every entry is a tab that controls its section", JSON.stringify(tabs.map((x) => x.id)) === JSON.stringify(SECTIONS) && tabs.every((x) => x.role === "tab" && x.controls === `settings-${x.id}`), JSON.stringify(tabs));
  check("each tab's section is in the page", (await page.evaluate((ids) => ids.every((id) => !!document.getElementById(id)), tabs.map((x) => x.controls))));
  check("one tab stop, on the selected tab", tabs.filter((x) => x.tabindex === "0").map((x) => x.id).join() === "display", JSON.stringify(tabs.map((x) => x.tabindex)));
  const panel = await page.locator("#settings-display").evaluate((el) => ({ role: el.getAttribute("role"), by: el.getAttribute("aria-labelledby") }));
  const tabId = await page.locator('.cv-settings-nav-item[data-section="display"]').getAttribute("id");
  check("the section shown is the tab's panel", panel.role === "tabpanel" && !!tabId && panel.by === tabId, JSON.stringify({ panel, tabId }));

  // A click shows that section alone.
  await page.locator('.cv-settings-nav-item[data-section="ai"]').click();
  await settle(page);
  check("clicking AI shows AI, and only AI", JSON.stringify(await shown(page)) === '["ai"]', JSON.stringify(await shown(page)));
  check("and selects it", JSON.stringify(await selected(page)) === '["ai"]' && (await page.locator(".cv-settings-nav-item.is-current").innerText()) === "AI");
  check("every other section is still there, out of sight", (await page.locator("[data-settings-section]").count()) === SECTIONS.length, String(await page.locator("[data-settings-section]").count()));
  await page.locator('.cv-settings-nav-item[data-section="support"]').click();
  await settle(page);
  check("clicking Support shows Support alone", JSON.stringify(await shown(page)) === '["support"]', JSON.stringify(await shown(page)));
  check("with its control in reach", await page.locator('[data-region="support"] button').first().isVisible());

  // By keyboard: the arrows move the focus, Enter or Space shows the section.
  await page.locator('.cv-settings-nav-item[data-section="support"]').focus();
  await page.keyboard.press("Home");
  check("Home goes to the first tab", (await focused(page)) === "display", String(await focused(page)));
  await page.keyboard.press("ArrowDown");
  check("Down goes to the next", (await focused(page)) === "terminal", String(await focused(page)));
  check("and the tab stop moves with it", (await page.locator('.cv-settings-nav-item[tabindex="0"]').evaluateAll((els) => els.map((el) => el.dataset.section))).join() === "terminal");
  check("moving alone does not change the section", JSON.stringify(await shown(page)) === '["support"]', JSON.stringify(await shown(page)));
  await page.keyboard.press("Enter");
  await settle(page);
  check("Enter shows the focused section", JSON.stringify(await shown(page)) === '["terminal"]' && JSON.stringify(await selected(page)) === '["terminal"]', JSON.stringify(await shown(page)));
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  check("Up goes back, round to the last from the first", (await focused(page)) === "support", String(await focused(page)));
  await page.keyboard.press("Home");
  await page.keyboard.press("End");
  check("End goes to the last tab", (await focused(page)) === "support", String(await focused(page)));
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press(" ");
  await settle(page);
  check("Space shows the focused section", JSON.stringify(await shown(page)) === '["audit"]', JSON.stringify(await shown(page)));
  await page.keyboard.press("Tab");
  const after = await page.evaluate(() => document.activeElement?.closest("[data-settings-section]")?.dataset.settingsSection ?? document.activeElement?.className ?? null);
  check("Tab leaves the list for the section shown", after === "audit", String(after));

  // Remembered on this computer: chosen, closed, opened again.
  await page.locator('.cv-settings-nav-item[data-section="ai"]').click();
  await settle(page);
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  check("reopened, Settings shows the section last chosen", JSON.stringify(await shown(page)) === '["ai"]', JSON.stringify(await shown(page)));
  await page.close();
  page = await open(computer);
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  check("and after a restart", JSON.stringify(await shown(page)) === '["ai"]' && JSON.stringify(await selected(page)) === '["ai"]', JSON.stringify(await shown(page)));

  // A link to a section opens that section: the licence notice.
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await page.locator('[data-action="licence-notice"]').first().click();
  await settle(page);
  check("the licence notice opens Licence, alone", JSON.stringify(await shown(page)) === '["licence"]' && JSON.stringify(await selected(page)) === '["licence"]', JSON.stringify(await shown(page)));
  check("with the licence's state in view", await page.locator('[data-field="licence-state"]').isVisible());
  // From inside a project too: the project is closed and Licence opened.
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator('.cv-topbar [data-action="licence-notice"]').click();
  await settle(page);
  check("from a project, the notice opens Licence, alone", JSON.stringify(await shown(page)) === '["licence"]', JSON.stringify(await shown(page)));
  await page.close();
  await computer.close();
}

// ------------------------------------------------- a project's settings
{
  const computer = await browser.newContext({ viewport: { width: 1500, height: 950 } });
  let page = await open(computer);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
  await settle(page);
  check("a project's Settings opens at its first section, alone", JSON.stringify(await shown(page)) === '["logins"]', JSON.stringify(await shown(page)));
  check("its list is a tab list too", (await page.locator(".cv-settings-nav-group").getAttribute("role")) === "tablist");
  await page.locator('.cv-settings-nav-item[data-section="sftp"]').click();
  await settle(page);
  check("clicking SFTP shows it alone", JSON.stringify(await shown(page)) === '["sftp"]', JSON.stringify(await shown(page)));
  check("with its fields in reach", await page.locator('[data-field="sftp-host"]').isVisible());
  await page.locator('.cv-settings-nav-item[data-section="sftp"]').focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await settle(page);
  check("the keyboard picks the next section", JSON.stringify(await shown(page)) === '["meraki"]', JSON.stringify(await shown(page)));
  await page.close();
  page = await open(computer);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
  await settle(page);
  check("a project's Settings remembers its section apart", JSON.stringify(await shown(page)) === '["meraki"]', JSON.stringify(await shown(page)));
  // A page's own switches are on the canvas's right-click menu, where the
  // page is: a project's Settings has no section for them.
  const entries = await page.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => el.dataset.section));
  check("a project's Settings lists its sections, with none for the page",
    JSON.stringify(entries) === JSON.stringify(["logins", "folders", "sftp", "meraki", "managers", "credentials", "hostkeys", "aiproject", "audit"]), JSON.stringify(entries));
  check("and holds no second switch for folding parallel links", (await page.locator('[data-field="fold-parallel"], [data-region="page-drawing"]').count()) === 0);
  // A computer that last had that section open: the stored name is not
  // found, and Settings opens at its first section.
  await page.evaluate(() => localStorage.setItem("corelens.settings.section.project", "page"));
  await page.close();
  page = await open(computer);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
  await settle(page);
  check("a section remembered from before it went opens the first one instead", JSON.stringify(await shown(page)) === '["logins"]' && JSON.stringify(await selected(page)) === '["logins"]', JSON.stringify(await shown(page)));
  await page.close();
  await computer.close();
}

await browser.close();
console.log(failures ? `\n${failures} failing` : "\nall passed");
process.exit(failures ? 1 : 0);
