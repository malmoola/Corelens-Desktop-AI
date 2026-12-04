// The licence in the window: Settings → Licence says the state in a
// sentence with the licence's details, Load licence… asks the backend and
// shows what it answered, and the trial's days, an expiry close by or
// read-only are a short notice on the start screen and in the top bar that
// opens Settings → Licence. The state itself is worked out in Rust; the
// stub stands in for it. Invented customers and licence ids only.
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "lic", name: "Licence", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const blank = { readOnly: false, daysLeft: null, trialEnds: null, customer: null, licenceId: null, expiry: null, seats: null, features: [], problem: null, clockBack: false, edition: "direct" };
const VIEWS = {
  trial: { ...blank, state: "trial", daysLeft: 9, trialEnds: "2026-12-17" },
  over: { ...blank, state: "trialOver", readOnly: true, trialEnds: "2026-12-17", problem: "This licence's signature does not match: the file was changed after it was issued, or it was not issued for this program." },
  expiring: { ...blank, state: "expiring", daysLeft: 6, customer: "Example Co", licenceId: "LIC-EXAMPLE-1", expiry: "2027-01-10", seats: 3, features: ["ai"] },
  licensed: { ...blank, state: "licensed", daysLeft: 300, customer: "Example Co", licenceId: "LIC-EXAMPLE-2", expiry: "2027-12-31", seats: 5, features: ["ai", "collection"] },
};

const browser = await chromium.launch();

/** A fresh page whose backend reports `view`; Load licence… answers with
 *  `loads` (a view, or a string it is refused with). */
const open = async (view, loads = null, width = 1500) => {
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  await page.addInitScript(({ p, view, loads }) => {
    window.__calls = [];
    window.__listeners = {};
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; window["_" + id] = cb; return id; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") { window.__listeners[args.event] = args.handler; return Promise.resolve(next++); }
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({});
        if (cmd === "app_info") return Promise.resolve({ version: "2.22.16", dataDir: "/nowhere", documentVersion: 1, edition: "direct" });
        if (cmd === "licence_status") return Promise.resolve(view);
        if (cmd === "licence_load") return typeof loads === "string" ? Promise.reject(loads) : Promise.resolve(loads);
        return Promise.resolve([]);
      },
    };
  }, { p: project, view, loads });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await page.waitForTimeout(500);
  return page;
};

const openSettings = async (page) => {
  await page.locator('[data-action="app-settings"]').click();
  await page.waitForTimeout(300);
};

// ------------------------------------------------------------ the trial
{
  const page = await open(VIEWS.trial);
  const notice = page.locator('[data-action="licence-notice"]');
  check("the start screen counts the trial down", (await notice.textContent())?.trim() === "Trial: 9 days left", await notice.textContent());
  check("quietly", (await notice.getAttribute("data-tone")) === "trial");
  await notice.click();
  await page.waitForTimeout(400);
  const state = page.locator('[data-field="licence-state"]');
  check("the notice opens Settings → Licence", await state.isVisible());
  check("which says the trial's days and its last day", (await state.textContent())?.includes("Trial: 9 days left, to 2026-12-17."), await state.textContent());
  check("the Licence section is in the application's settings", await page.locator('.cv-settings-nav-item', { hasText: "Licence" }).count() === 1);
  check("Load licence… is offered", await page.locator('[data-action="licence-load"]').isEnabled());

  // Inside a project: the notice is in the top bar too.
  await page.locator('[data-action="app-settings"]').click();
  await page.locator(".cv-project-open").first().click();
  await page.waitForTimeout(700);
  const bar = page.locator('.cv-topbar [data-action="licence-notice"]');
  check("the top bar shows the trial as well, shorter", (await bar.textContent())?.trim() === "Trial: 9 days" && (await bar.getAttribute("title"))?.startsWith("Trial: 9 days left."), await bar.getAttribute("title"));
  await page.close();
}

// ------------------------------------------------------------ read-only, then a licence loaded
{
  const page = await open(VIEWS.over, VIEWS.licensed);
  const notice = page.locator('[data-action="licence-notice"]');
  check("read-only is said on the start screen", (await notice.textContent())?.trim() === "Read-only: licence needed");
  check("plainly", (await notice.getAttribute("data-tone")) === "readOnly");
  const colour = await notice.evaluate((el) => getComputedStyle(el).color);
  check("in the chrome's colour for down", colour === "rgb(255, 98, 89)", colour);
  await openSettings(page);
  const state = page.locator('[data-field="licence-state"]');
  check("Settings says why and what to do", (await state.textContent())?.includes("the 14-day trial ended on 2026-12-17. Load a licence file"), await state.textContent());
  check("and why a licence file there is not used", (await page.locator('[data-field="licence-problem"]').textContent())?.includes("signature does not match"));
  await page.locator('[data-action="licence-load"]').click();
  await page.waitForTimeout(400);
  check("Load licence… asks the backend, with nothing from the page", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "licence_load").map((c) => JSON.stringify(c.args)))).join() === "{}");
  check("the loaded licence is shown", (await state.textContent())?.includes("Licensed to Example Co until 2027-12-31."), await state.textContent());
  const details = await page.locator('[data-field="licence-details"]').textContent();
  check("with its id, customer, expiry, seats and features", ["LIC-EXAMPLE-2", "Example Co", "2027-12-31", "5", "ai, collection"].every((s) => details?.includes(s)), details);
  check("and said", (await page.locator('[data-field="licence-said"]').textContent())?.trim() === "Licence loaded.");
  await page.close();
}

// ------------------------------------------------------------ a refused file
{
  const page = await open(VIEWS.over, "This licence's signature does not match: the file was changed after it was issued, or it was not issued for this program.");
  await openSettings(page);
  await page.locator('[data-action="licence-load"]').click();
  await page.waitForTimeout(400);
  const said = page.locator('[data-field="licence-said"]');
  check("a refused licence is said with the reason", (await said.textContent())?.startsWith("That licence was not loaded: This licence's signature does not match"), await said.textContent());
  check("as an alert", (await said.getAttribute("role")) === "alert");
  check("and the state is unchanged", (await page.locator('[data-field="licence-state"]').getAttribute("data-state")) === "trialOver");
  await page.close();
}

// ------------------------------------------------------------ expiring
{
  const page = await open(VIEWS.expiring);
  const notice = page.locator('[data-action="licence-notice"]');
  check("an expiry close by is a warning", (await notice.textContent())?.trim() === "Licence expires in 6 days" && (await notice.getAttribute("data-tone")) === "expiring");
  await openSettings(page);
  check("Settings asks for the renewal", (await page.locator('[data-field="licence-state"]').textContent())?.includes("expires on 2027-01-10, in 6 days. Load its renewal"));
  await page.close();
}

// ------------------------------------------------------------ licensed: nothing in the chrome; an event updates it
{
  const page = await open(VIEWS.licensed, null, 900);
  check("licensed: no notice", await page.locator('[data-action="licence-notice"]').count() === 0);
  // The backend's periodic check finds the file changed: the event arrives.
  await page.evaluate((v) => {
    const id = window.__listeners["corelens://licence"];
    window["_" + id]?.({ event: "corelens://licence", id: 1, payload: v });
  }, VIEWS.over);
  await page.waitForTimeout(300);
  check("a check that finds it read-only reaches the window at once", (await page.locator('[data-action="licence-notice"]').first().textContent())?.trim() === "Read-only: licence needed");
  // At 900 px the top bar stays one row with the notice on it.
  await page.locator(".cv-project-open").first().click();
  await page.waitForTimeout(700);
  await page.evaluate((v) => {
    for (const [event, id] of Object.entries(window.__listeners)) if (event === "corelens://licence") window["_" + id]?.({ event, id: 2, payload: v });
  }, VIEWS.over);
  await page.waitForTimeout(300);
  check("the top bar says read-only", (await page.locator('.cv-topbar [data-action="licence-notice"]').textContent())?.trim() === "Read-only");
  const covered = await page.evaluate(() => {
    const bar = document.querySelector(".cv-topbar");
    const out = [];
    for (const el of bar.querySelectorAll("button, summary")) {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) continue;
      const d = el.closest("details");
      if (d && !d.open && el.tagName !== "SUMMARY") continue;
      const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
      if (!top || !el.contains(top)) out.push((el.getAttribute("aria-label") ?? el.textContent ?? "").trim().slice(0, 30));
    }
    return out;
  });
  check("at 900 px every top-bar control can still be clicked", covered.length === 0, JSON.stringify(covered));
  await page.close();
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
