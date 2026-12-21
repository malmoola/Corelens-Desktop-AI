// The licence in the window: Settings → Licence says the state in a
// sentence with the licence's details, Load licence… asks the backend and
// shows what it answered, and the trial's days, an expiry close by or
// read-only are a short notice on the start screen and in the top bar that
// opens Settings → Licence, which also says what read-only keeps and stops.
// About says the state as well, for every state; the App Store's copy says
// once where it came from and is asked for nothing. This computer's request
// code is shown to copy or save as a request file, and a licence for another
// computer is refused with that reason. The state itself is worked out in
// Rust; the stub stands in for it. Invented customers, licence ids and
// request codes only.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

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

// An invented request code, written the way the backend writes one.
const CODE = "0ABCD-EFGHJ-KMNPQ-RSTVW-XYZ01-23";
const blank = { readOnly: false, daysLeft: null, trialEnds: null, customer: null, licenceId: null, expiry: null, seats: null, features: [], problem: null, problemKind: null, problemExpiry: null, requestCode: CODE, machineProblem: null, clockBack: false, edition: "direct" };
const ELSEWHERE = "This licence (LIC-EXAMPLE-9) was issued for another computer, whose request code is 1ZZZZ-ZZZZZ-ZZZZZ-ZZZZZ-ZZZZZ-ZZ.";
const VIEWS = {
  trial: { ...blank, state: "trial", daysLeft: 9, trialEnds: "2026-12-17" },
  over: { ...blank, state: "trialOver", readOnly: true, trialEnds: "2026-12-17", problem: "This licence's signature does not match: the file was changed after it was issued, or it was not issued for this program." },
  expiring: { ...blank, state: "expiring", daysLeft: 6, customer: "Example Co", licenceId: "LIC-EXAMPLE-1", expiry: "2027-01-10", seats: 3, features: ["ai"] },
  licensed: { ...blank, state: "licensed", daysLeft: 300, customer: "Example Co", licenceId: "LIC-EXAMPLE-2", expiry: "2027-12-31", seats: 5, features: ["ai", "collection"] },
  expired: { ...blank, state: "expired", readOnly: true, daysLeft: 0, customer: "Example Co", licenceId: "LIC-EXAMPLE-3", expiry: "2026-11-30", seats: 2, features: [] },
  store: { ...blank, state: "notRequired", edition: "store", requestCode: null },
  elsewhere: { ...blank, state: "trial", daysLeft: 9, trialEnds: "2026-12-17", problem: ELSEWHERE, problemKind: "otherComputer" },
  noMachine: { ...blank, state: "trial", daysLeft: 9, trialEnds: "2026-12-17", requestCode: null, machineProblem: "Corelens could not read this computer's identifier, so it cannot make a request code or check a licence against this computer. /etc/machine-id is empty. Running systemd-machine-id-setup as root, or dbus-uuidgen --ensure where there is no systemd, writes one." },
};

const browser = await chromium.launch();

/** A fresh page whose backend reports `view`; Load licence… answers with
 *  `loads` (a view, or a string or a reason it is refused with). */
const open = async (view, loads = null, width = 1500, p = project) => {
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  await page.addInitScript(({ p, view, loads }) => {
    window.__calls = [];
    window.__listeners = {};
    window.__copied = [];
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: (text) => { window.__copied.push(text); return Promise.resolve(); } } });
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; window["_" + id] = cb; return id; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") { (window.__listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "app_info") return Promise.resolve({ version: "2.22.16", dataDir: "/nowhere", documentVersion: 1, edition: view.edition });
        if (cmd === "licence_status") return Promise.resolve(view);
        if (cmd === "licence_load") return typeof loads === "string" || loads?.kind ? Promise.reject(loads) : Promise.resolve(loads);
        if (cmd === "licence_save_request") return Promise.resolve("/home/example/corelens-licence-request.json");
        return Promise.resolve([]);
      },
    };
  }, { p, view, loads });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  return page;
};

const openSettings = async (page) => {
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await openSettingsSection(page, "licence");
};

// ------------------------------------------------------------ the trial
{
  const page = await open(VIEWS.trial);
  const notice = page.locator('[data-action="licence-notice"]');
  check("the start screen counts the trial down", (await notice.textContent())?.trim() === "Trial: 9 days left", await notice.textContent());
  check("quietly", (await notice.getAttribute("data-tone")) === "trial");
  await notice.click();
  await settle(page);
  const state = page.locator('[data-field="licence-state"]');
  check("the notice opens Settings → Licence", await state.isVisible());
  check("which says the trial's days and its last day", (await state.textContent())?.includes("Trial: 9 days left, to 2026-12-17."), await state.textContent());
  check("the Licence section is in the application's settings", await page.locator('.cv-settings-nav-item', { hasText: "Licence" }).count() === 1);
  check("Load licence… is offered", await page.locator('[data-action="licence-load"]').isEnabled());

  // Inside a project: the notice is in the top bar too.
  await page.locator('[data-action="app-settings"]').click();
  await page.locator(".cv-project-open").first().click();
  await settle(page);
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
  check("Settings says why and what to do", (await state.textContent())?.includes("the 14-day trial ended on 2026-12-17. Projects can be looked at; load a licence file"), await state.textContent());
  check("and why a licence file there is not used", (await page.locator('[data-field="licence-problem"]').textContent())?.includes("signature does not match"));
  await page.locator('[data-action="licence-load"]').click();
  await settle(page);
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
  await settle(page);
  const said = page.locator('[data-field="licence-said"]');
  check("a refused licence is said with the reason", (await said.textContent())?.startsWith("That licence was not loaded: This licence's signature does not match"), await said.textContent());
  check("as an alert", (await said.getAttribute("role")) === "alert");
  check("and the state is unchanged", (await page.locator('[data-field="licence-state"]').getAttribute("data-state")) === "trialOver");
  await page.close();
}

// ------------------------------------------------------------ this computer's request code
{
  const page = await open(VIEWS.trial);
  await openSettings(page);
  const code = page.locator('[data-field="licence-request-code"]');
  check("Settings → Licence shows this computer's request code", (await code.textContent())?.trim() === CODE, await code.textContent());
  const request = await page.locator('[data-field="licence-request"]').innerText();
  check("with what to do with it", /This computer’s request code/.test(request) && /Send this code to your supplier to get a licence for this computer/.test(request), request);
  check("and that it reveals nothing and is never sent by Corelens", /one-way hash/.test(request) && /never sends it anywhere/.test(request), request);
  await page.locator('[data-action="licence-request-copy"]').click();
  await settle(page);
  check("Copy puts the code on the clipboard", (await page.evaluate(() => window.__copied)).join() === CODE);
  check("and says so", (await page.locator('[data-field="licence-request-said"]').textContent())?.trim() === "Request code copied.");
  await page.locator('[data-field="licence-request-label"]').fill("Office laptop");
  await page.locator('[data-action="licence-request-save"]').click();
  await settle(page);
  const saves = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "licence_save_request").map((c) => c.args));
  check("Save request file… asks the backend with the label, and nothing else", saves.length === 1 && JSON.stringify(saves[0]) === JSON.stringify({ label: "Office laptop" }), JSON.stringify(saves));
  check("and says where it was saved", (await page.locator('[data-field="licence-request-said"]').textContent())?.includes("Request file saved to /home/example/corelens-licence-request.json."));
  await page.close();
}

// ------------------------------------------------------------ no identifier: no request code
{
  const page = await open(VIEWS.noMachine);
  await openSettings(page);
  check("without the computer's identifier no request code is shown", await page.locator('[data-field="licence-request-code"]').count() === 0);
  check("nor anything to copy or save", await page.locator('[data-action="licence-request-copy"], [data-action="licence-request-save"]').count() === 0);
  const said = await page.locator('[data-field="licence-request-problem"]').textContent();
  check("and it says why, plainly", /cannot make a request code/.test(said ?? "") && /\/etc\/machine-id is empty/.test(said ?? ""), said);
  check("once, not twice over", (said ?? "").match(/request code/g)?.length === 1, said);
  check("and what to do: how the system makes one, or the supplier", /systemd-machine-id-setup/.test(said ?? "") && /contact your supplier/.test(said ?? ""), said);
  check("while the trial goes on", (await page.locator('[data-field="licence-state"]').getAttribute("data-state")) === "trial");
  await page.close();
}

// ------------------------------------------------------------ a licence for another computer
{
  const page = await open(VIEWS.trial, { kind: "otherComputer", message: ELSEWHERE, expiry: null });
  await openSettings(page);
  await page.locator('[data-action="licence-load"]').click();
  await settle(page);
  const said = page.locator('[data-field="licence-said"]');
  check("loading a licence for another computer says that is why", /^That licence was not loaded: This licence was issued for another computer\./.test((await said.textContent()) ?? ""), await said.textContent());
  check("and what to do", (await said.textContent())?.includes("send this computer’s request code to your supplier"));
  check("as an alert, with the state unchanged", (await said.getAttribute("role")) === "alert" && (await page.locator('[data-field="licence-state"]').getAttribute("data-state")) === "trial");
  await page.close();
}
{
  const page = await open(VIEWS.elsewhere);
  await openSettings(page);
  const problem = page.locator('[data-field="licence-problem"]');
  check("a kept licence for another computer is said in the page's words", (await problem.textContent())?.startsWith("The licence file in the data folder is not being used: This licence was issued for another computer.") && (await problem.getAttribute("data-kind")) === "otherComputer", await problem.textContent());
  await page.close();
}
{
  const page = await open(VIEWS.trial, { kind: "unbound", message: "x", expiry: null });
  await openSettings(page);
  await page.locator('[data-action="licence-load"]').click();
  await settle(page);
  check("a licence tied to no computer is refused as such", (await page.locator('[data-field="licence-said"]').textContent())?.includes("not tied to a computer"));
  await page.close();
}
{
  const page = await open(VIEWS.trial, { kind: "expired", message: "x", expiry: "2026-11-30" });
  await openSettings(page);
  await page.locator('[data-action="licence-load"]').click();
  await settle(page);
  check("an expired licence is refused with its date", (await page.locator('[data-field="licence-said"]').textContent())?.trim() === "That licence was not loaded: This licence expired on 2026-11-30.");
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
  // The backend's periodic check finds the file changed: the event arrives
  // at every listener the window registered for it.
  await page.waitForFunction(() => window.__listeners?.["corelens://licence"] !== undefined);
  await page.evaluate((v) => {
    for (const id of window.__listeners["corelens://licence"]) window["_" + id]?.({ event: "corelens://licence", id: 1, payload: v });
  }, VIEWS.over);
  await settle(page);
  check("a check that finds it read-only reaches the window at once", (await page.locator('[data-action="licence-notice"]').first().textContent())?.trim() === "Read-only: licence needed");
  // At 900 px the top bar stays one row with the notice on it.
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.evaluate((v) => {
    for (const id of window.__listeners["corelens://licence"] ?? []) window["_" + id]?.({ event: "corelens://licence", id: 2, payload: v });
  }, VIEWS.over);
  await settle(page);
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

// ------------------------------------------------------------ expired
{
  const page = await open(VIEWS.expired);
  const notice = page.locator('[data-action="licence-notice"]');
  check("an expired licence is read-only on the start screen", (await notice.textContent())?.trim() === "Read-only: licence needed" && (await notice.getAttribute("data-tone")) === "readOnly");
  await openSettings(page);
  const state = page.locator('[data-field="licence-state"]');
  check("Settings says whose licence expired, when, and what to do", (await state.textContent())?.trim() === "Read-only: the licence for Example Co expired on 2026-11-30. Projects can be looked at; load a new licence file to work in them again.", await state.textContent());
  check("with the expired licence's details", (await page.locator('[data-field="licence-details"]').textContent())?.includes("LIC-EXAMPLE-3"));
  check("and Load licence… still offered", await page.locator('[data-action="licence-load"]').isEnabled());
  await page.close();
}

// ------------------------------------------------------------ what read-only means, in every state that can reach it
for (const name of ["trial", "over", "expiring", "licensed", "expired"]) {
  const page = await open(VIEWS[name]);
  await openSettings(page);
  const means = page.locator('[data-field="licence-read-only-means"]');
  const text = (await means.count()) ? await means.innerText() : "";
  check(`${name}: Settings → Licence says what read-only means`,
    /What read-only means/.test(text) && /Keeps working: opening projects/.test(text) && /Nothing is hidden or deleted\./.test(text)
      && /Waits for a licence: adding, editing, moving and saving anything in a project/.test(text) && /connecting to devices, every export, report and print, new collection runs, crawls and backups/.test(text) && /approving an investigation, starting a live session/.test(text) && /proposing, approving or applying changes to devices/.test(text), text.slice(0, 300));
  await page.close();
}

// ------------------------------------------------------------ About says the state, for every state
const ABOUT = {
  trial: ["Trial: 9 days left, to 2026-12-17.", "trial"],
  over: ["Read-only: the 14-day trial ended on 2026-12-17.", "trialOver"],
  expiring: ["The licence for Example Co expires on 2027-01-10, in 6 days.", "expiring"],
  licensed: ["Licensed to Example Co until 2027-12-31.", "licensed"],
  expired: ["Read-only: the licence for Example Co expired on 2026-11-30.", "expired"],
};
for (const [name, [said, state]] of Object.entries(ABOUT)) {
  const page = await open(VIEWS[name]);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator("details.cv-more > summary").click();
  await page.locator("details.cv-more button", { hasText: "About" }).click();
  await settle(page);
  const line = page.locator('.cv-modal [data-field="about-licence-state"]');
  check(`About says the ${name} state`, (await line.count()) === 1 && (await line.textContent())?.startsWith(said) && (await line.getAttribute("data-state")) === state, await line.textContent().catch(() => ""));
  const about = await page.locator(".cv-modal").innerText();
  check(`About in the ${name} state calls Corelens commercial software, with its trial and licence file`, /Corelens Desktop AI is commercial software\./.test(about) && /14-day trial/.test(about) && /Settings → Licence/.test(about) && !/is free/i.test(about));
  check(`About in the ${name} state points at the full terms in LICENSE.txt`, /The full terms are in LICENSE\.txt/.test(about));
  check(`About in the ${name} state says Corelens is not affiliated with the companies it names`, /Corelens is not affiliated with or endorsed by any of them\./.test(about));
  if (name === "over" || name === "expired") {
    const colour = await line.evaluate((el) => getComputedStyle(el).color);
    check(`About says ${name} in the chrome's colour for down`, colour === "rgb(255, 98, 89)", colour);
  }
  await page.close();
}
// The App Store's copy: its state is the lead that says where it came from,
// said once, and it is not sent to a licence that does not cover it.
{
  const page = await open(VIEWS.store);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator("details.cv-more > summary").click();
  await page.locator("details.cv-more button", { hasText: "About" }).click();
  await settle(page);
  const about = await page.locator(".cv-modal").innerText();
  const said = about.match(/This copy came from the (Mac )?App Store/g) ?? [];
  check("About in the App Store's copy says once that it came from the Mac App Store", said.length === 1 && said[0] === "This copy came from the Mac App Store", said.join(" | "));
  check("About in the App Store's copy says Apple licenses it, and nothing of a trial", /Apple’s standard licence agreement/.test(about) && !/14-day trial/.test(about) && !/commercial software/.test(about));
  check("About in the App Store's copy does not point at LICENSE.txt for its terms", !/LICENSE\.txt/.test(about) && /© 2026 Ritaj LLC\. All rights reserved\./.test(about), about.slice(0, 600));
  check("About in the App Store's copy says Corelens is not affiliated with the companies it names", /Corelens is not affiliated with or endorsed by any of them\./.test(about));
  await page.close();
}

// ------------------------------------------------------------ the App Store's copy: nothing asked of it
{
  const page = await open(VIEWS.store);
  check("the App Store's copy shows no notice", await page.locator('[data-action="licence-notice"]').count() === 0);
  await openSettings(page);
  check("its Settings says no licence file is needed", (await page.locator('[data-field="licence-state"]').textContent())?.includes("No licence file is needed."));
  check("and offers no Load licence…", await page.locator('[data-action="licence-load"]').count() === 0);
  check("nor a request code", await page.locator('[data-field="licence-request"]').count() === 0);
  check("nor what read-only means, which it never is", await page.locator('[data-field="licence-read-only-means"]').count() === 0);
  await page.close();
}

// ------------------------------------------------------------ view only, inside a project
{
  const drawn = structuredClone(project);
  drawn.document.nodes = [{ id: "n1", type: "device", position: { x: 200, y: 200 }, data: { label: "R1", deviceType: "router", addresses: [] } },
    { id: "n2", type: "device", position: { x: 1400, y: 900 }, data: { label: "R2", deviceType: "router", addresses: [] } }];
  const page = await open(VIEWS.over, VIEWS.licensed, 1500, drawn);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  const banner = page.locator('[data-region="view-only-banner"]');
  check("after the trial a banner over the project says view only", /View only/.test((await banner.textContent().catch(() => "")) ?? ""));
  const calls = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).length, cmd);
  const said = () => page.evaluate(() => document.body.innerText.includes("so this waits for a licence"));
  check("opening a project only to look says no more than the banner", !(await said()));
  const node = page.locator(".react-flow__node").first();
  const place = async () => { const b = await node.boundingBox(); return b && { x: Math.round(b.x), y: Math.round(b.y) }; };
  const before = await place();
  await page.mouse.move(before.x + 20, before.y + 20);
  await page.mouse.down();
  await page.mouse.move(before.x + 160, before.y + 120, { steps: 6 });
  await page.mouse.up();
  await settle(page);
  check("a device cannot be dragged", JSON.stringify(await place()) === JSON.stringify(before), JSON.stringify([before, await place()]));
  // A drag that moves nothing draws a selection box instead: let go of it.
  await page.mouse.click(before.x + 250, before.y + 20);
  await settle(page);
  await node.click();
  await settle(page);
  check("it can still be selected", await page.locator(".react-flow__node.selected, .cv-device.is-selected").count() > 0);
  await page.keyboard.press("Delete");
  await settle(page);
  check("nor deleted", await page.locator(".react-flow__node").count() === 2);
  check("and the reason is said", await said());
  await page.locator(".cv-btn-start:not(.cv-btn-update)").click();
  await settle(page);
  check("checks do not start", await calls("start_validation") === 0);
  await page.locator('[data-region="save"]').click();
  await settle(page);
  check("nothing is saved", await calls("save_project") === 0);
  await page.locator(".cv-topbar details.cv-dropdown > summary", { hasText: "Export" }).click();
  const section = page.locator(".cv-dropdown-section", { hasText: "Diagram" });
  if ((await section.getAttribute("aria-expanded")) !== "true") await section.click();
  await page.locator(".cv-dropdown-menu button", { hasText: "Diagram as SVG" }).click();
  await settle(page);
  check("the reason is said for an export too", await said());
  check("nothing is exported, and no dialog asks where", await calls("pick_export_target") === 0 && await calls("save_export") === 0);
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  await page.locator('[data-action="view-only-licence"]').click();
  await settle(page);
  check("the banner's button opens Settings → Licence", await page.locator('[data-action="licence-load"]').isVisible());
  await page.close();
}
{
  // The licence ends while a project is open, and one is loaded again.
  const page = await open(VIEWS.licensed);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  const banner = page.locator('[data-region="view-only-banner"]');
  check("licensed: no view-only banner", await banner.count() === 0);
  const say = (v) => page.evaluate((x) => { for (const id of window.__listeners["corelens://licence"] ?? []) window["_" + id]?.({ event: "corelens://licence", id: 3, payload: x }); }, v);
  await say(VIEWS.expired);
  await settle(page);
  check("a licence that ends while a project is open locks it at once", await banner.count() === 1);
  await say(VIEWS.licensed);
  await settle(page);
  check("and a licence unlocks it at once", await banner.count() === 0);
  await page.close();
}

// ------------------------------------------------------------ the floating Ask AI button's setting
{
  const page = await open(VIEWS.licensed);
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await openSettingsSection(page, "display");
  const box = page.locator('[data-field="ask-ai-button"]');
  check("the Ask AI button is shown until switched off", await box.isChecked());
  await box.evaluate((el) => el.click());
  await page.locator('[data-action="app-settings"]').click();
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  check("switched off, the button is gone from the project", await page.locator('[data-action="ask-ai"]').count() === 0);
  check("and the choice is kept on this computer", await page.evaluate(() => localStorage.getItem("corelens.view.askAiButton")) === "0");
  await page.keyboard.press("Control+Shift+A");
  await settle(page);
  check("the chat still opens from the keyboard", await page.locator(".cv-ai-chat, [data-region='ai-chat']").count() > 0);
  await page.close();
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
