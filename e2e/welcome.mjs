// The welcome on first launch: shown once per install, keyed on the stored
// marker and nothing else, so a fresh profile sees it even when the shared
// folder already lists projects, and a database that has the marker never
// does. Skip, Escape and Finish all remember it. Its update question starts
// unticked, and nothing is sent before it is answered yes. The App Store
// edition is not asked. Help and the start screen show it again.
//
// Every "restart" is a fresh browser page; what the stubbed backend keeps
// (its settings table) lives here, in the harness, and is handed to each.
// Stubbed backend. Invented names and paths only.
//
//     npm run dev            # in another terminal
//     node e2e/welcome.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const ROOT = "/srv/shared-projects";
const DATA_DIR = "/home/someone/.local/share/com.example.corelens";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const meta = (id, name) => ({ id, name, customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false });
const project = { meta: meta("w-local", "Welcome lab"), documentVersion: 1, document: { nodes: [], edges: [], probes: [], canvas: {} } };
const shared = { [`${ROOT}/branch-3`]: { meta: meta("w-shared", "Branch 3 refresh") } };

/** The stubbed backend's memory between restarts. */
const backend = { stored: {}, edition: undefined, projects: [] };

const browser = await chromium.launch();
let page = null;

/** A fresh page, as a restart: the backend's settings carry over from the
 *  last page unless `fresh` replaces them, as another profile would. */
const start = async (fresh) => {
  if (page) {
    backend.stored = await page.evaluate(() => window.__stored);
    await page.close();
  }
  if (fresh) backend.stored = fresh;
  page = await browser.newPage({ viewport: { width: 1400, height: 950 } });
  await page.addInitScript(({ stored, edition, projects, shared, DATA_DIR }) => {
    window.__stored = { ...stored };
    window.__calls = [];
    let next = 1;
    const snake = (m) => ({ ...m, created_at: m.createdAt, updated_at: m.updatedAt });
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        if (cmd === "list_projects") return Promise.resolve(projects.map((p) => snake(p.meta)));
        if (cmd === "load_project") { const p = projects.find((x) => x.meta.id === args.id); return Promise.resolve(p ? { meta: snake(p.meta), document_version: 1, document: p.document } : null); }
        if (cmd === "save_project") return Promise.resolve(null);
        // This harness alone leaves the marker to what the backend holds.
        if (cmd === "get_settings") return Promise.resolve({ ...window.__stored });
        if (cmd === "set_setting") {
          if (args.value) window.__stored[args.key] = args.value; else delete window.__stored[args.key];
          return Promise.resolve();
        }
        if (cmd === "create_workspace") { if (window.__failWs) return Promise.reject("the workspace could not be made"); return Promise.resolve({ id: "ws-" + args.name.toLowerCase().replace(/\W+/g, "-"), name: args.name, createdMs: 1 }); }
        if (cmd === "set_workspace_setting") {
          const answer = () => (window.__failLocalOnly ? Promise.reject("the setting could not be stored") : Promise.resolve({ aiLocalOnly: args.value ?? undefined }));
          // Held, the answer waits until the harness lets it go.
          return window.__holdLocalOnly ? new Promise((r) => { window.__releaseLocalOnly = r; }).then(answer) : answer();
        }
        if (cmd === "list_shared_projects") return Promise.resolve(Object.entries(shared).map(([folder, p]) => ({ folder, ...p.meta, updated_at: p.meta.updatedAt, lock: null })));
        if (cmd === "app_info") return Promise.resolve({ version: "2.30.0", data_dir: DATA_DIR, document_version: 1, ...(edition ? { edition } : {}) });
        if (cmd === "check_for_update") return Promise.resolve({ current: "2.30.0", available: null });
        if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
        return Promise.resolve([]);
      },
    };
  }, { stored: backend.stored, edition: backend.edition, projects: backend.projects, shared, DATA_DIR });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
};

const welcome = () => page.locator('[data-region="welcome"]');
const step = async () => welcome().getAttribute("data-step");
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).length, cmd);
const stored = () => page.evaluate(() => ({ ...window.__stored }));
const next = async () => { await welcome().locator('[data-action="welcome-next"]').click(); await settle(page); };
/** Everything the welcome says, every step of it, gathered by walking it. */
const walkText = async () => {
  let all = "";
  for (;;) {
    all += `\n${await welcome().innerText()}`;
    if ((await welcome().locator('[data-action="welcome-next"]').count()) === 0) return all;
    await next();
  }
};

// ---------------------------------- a fresh profile, a shared folder with projects
await start({ sharedProjectsFolder: ROOT });
check("the shared folder lists its projects on the start screen", (await page.locator('[data-region="shared-projects"] .cv-shared-row').count()) === 1);
check("and the welcome appears anyway: it is keyed on its marker, not on projects", (await welcome().count()) === 1);
check("it is a dialog with a name", (await welcome().getAttribute("role")) === "dialog" && (await welcome().getAttribute("aria-label")) === "Welcome to Corelens");
check("it starts with what Corelens does", (await step()) === "what" && /network engineers/.test(await welcome().innerText()));
check("five steps in the copy that checks for updates", /Step 1 of 5/i.test(await welcome().innerText()), await welcome().innerText());
check("the Next button has the focus", await welcome().locator('[data-action="welcome-next"]').evaluate((b) => b === document.activeElement));
await next();
check("then where the data lives, by its folder", (await step()) === "data" && (await welcome().locator('[data-region="welcome-data-dir"]').innerText()) === DATA_DIR);
const sends = await welcome().locator('[data-region="welcome-sends"] li').evaluateAll((els) => els.map((e) => e.getAttribute("data-sends")));
check("nothing leaves unless started, with the list: updates, AI, Meraki, your devices", JSON.stringify(sends) === JSON.stringify(["update", "ai", "meraki", "devices"]), JSON.stringify(sends));
check("which says so in as many words", /Nothing leaves this computer unless you start it/.test(await welcome().innerText()));
check("the AI line names an assistant connected to Corelens too", /assistant you connect/.test(await welcome().locator('[data-sends="ai"]').innerText()));
await next();
check("then the vault and AI", (await step()) === "safe" && /encrypted vault[\s\S]*passphrase[\s\S]*system keychain/.test(await welcome().innerText()) && /off until you agree/.test(await welcome().innerText()));
await welcome().locator('[data-action="welcome-back"]').click();
await settle(page);
check("Back goes back a step", (await step()) === "data");
await next();
await next();
check("the step before the last asks about updates", (await step()) === "updates" && /updates\.ritajit\.com/.test(await welcome().innerText()));
const tick = welcome().locator('[data-field="welcome-update-check"]');
check("its box starts unticked", !(await tick.isChecked()));
check("nothing has been sent while it was being read", (await sent("check_for_update")) === 0);
check("nor stored", (await stored()).welcomeSeen === undefined && (await stored()).updateCheckOnStart === undefined);
await tick.check();
check("ticking it sends nothing either", (await sent("check_for_update")) === 0);
await next();
check("the last step is the first workspace", (await step()) === "workspace");
check("it offers Finish, not Skip", (await welcome().locator('[data-action="welcome-finish"]').count()) === 1 && (await welcome().locator('[data-action="welcome-skip"]').count()) === 0);
const wsName = welcome().locator('[data-field="welcome-workspace-name"]');
const wsLocal = welcome().locator('[data-field="welcome-workspace-local-only"]');
check("its name starts empty and its local-only box is unticked and unavailable", (await wsName.inputValue()) === "" && !(await wsLocal.isChecked()) && (await wsLocal.isDisabled()));
await wsName.fill("Acme Retail");
check("naming it makes the local-only box available", !(await wsLocal.isDisabled()));
await wsLocal.check();
check("naming and ticking make nothing yet", (await sent("create_workspace")) === 0 && (await sent("set_workspace_setting")) === 0);
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("Finish closes the welcome", (await welcome().count()) === 0);
check("and remembers it was seen", (await stored()).welcomeSeen === "1");
const made = await page.evaluate(() => window.__calls.filter((x) => x.cmd === "create_workspace" || x.cmd === "set_workspace_setting"));
check("and made the named workspace once, local only", made.length === 2 && made[0].cmd === "create_workspace" && made[0].args.name === "Acme Retail" && made[1].args.key === "aiLocalOnly" && made[1].args.value === "1" && made[1].args.workspaceId === "ws-acme-retail", JSON.stringify(made));
check("and the answer yes turns the at-start check on", (await stored()).updateCheckOnStart === "1");
check("for the next start: nothing is sent now", (await sent("check_for_update")) === 0);

await start();
check("after Finish, a restart shows no welcome", (await welcome().count()) === 0);
check("and only now, answered yes, does the check go out", (await sent("check_for_update")) === 1, String(await sent("check_for_update")));

// ---------------------------------- Skip persists, and asks nothing
await start({});
check("a fresh profile with no projects at all sees it too", (await welcome().count()) === 1);
await next();
await welcome().locator('[data-action="welcome-skip"]').click();
await settle(page);
check("Skip closes it", (await welcome().count()) === 0);
check("and remembers it was seen", (await stored()).welcomeSeen === "1");
check("leaving updates off", (await stored()).updateCheckOnStart === undefined);
await start();
check("after Skip, a restart shows no welcome", (await welcome().count()) === 0);
check("and sends nothing", (await sent("check_for_update")) === 0);

// ---------------------------------- Escape is Skip
await start({});
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes it and remembers it", (await welcome().count()) === 0 && (await stored()).welcomeSeen === "1");

// ---------------------------------- a ticked box left by Back and Skip is not a yes
await start({});
await next(); await next(); await next();
await welcome().locator('[data-field="welcome-update-check"]').check();
await welcome().locator('[data-action="welcome-back"]').click();
await settle(page);
await welcome().locator('[data-action="welcome-skip"]').click();
await settle(page);
check("a tick abandoned by Skip turns nothing on", (await stored()).updateCheckOnStart === undefined && (await stored()).welcomeSeen === "1");
check("Skip makes no workspace", (await sent("create_workspace")) === 0);

// ---------------------------------- the workspace step: empty, failing
await start({});
await next(); await next(); await next(); await next();
check("Finish with the name empty makes no workspace", (await step()) === "workspace");
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("and closes, remembering it", (await welcome().count()) === 0 && (await sent("create_workspace")) === 0 && (await stored()).welcomeSeen === "1");
await start({});
await page.evaluate(() => { window.__failWs = true; });
await next(); await next(); await next(); await next();
await welcome().locator('[data-field="welcome-workspace-name"]').fill("Broken Co");
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("a workspace that cannot be made is said and the welcome stays open", (await welcome().count()) === 1 && /could not be made/.test(await welcome().locator('[data-region="welcome-workspace-problem"]').innerText()) && (await stored()).welcomeSeen === undefined);

// Made, but local only could not be set: Finish again marks the workspace
// already made rather than making a second of the same name.
await start({});
await page.evaluate(() => { window.__failLocalOnly = true; });
await next(); await next(); await next(); await next();
await welcome().locator('[data-field="welcome-workspace-name"]').fill("Half Co");
await welcome().locator('[data-field="welcome-workspace-local-only"]').check();
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("a workspace made but not marked local only is said and the welcome stays open", (await welcome().count()) === 1 && /not marked local only/.test(await welcome().locator('[data-region="welcome-workspace-problem"]').innerText()) && (await stored()).welcomeSeen === undefined);
await page.evaluate(() => { window.__failLocalOnly = false; });
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
const retried = await page.evaluate(() => window.__calls.filter((x) => x.cmd === "create_workspace" || x.cmd === "set_workspace_setting"));
check("Finish again makes no second workspace and marks the one made local only", retried.filter((x) => x.cmd === "create_workspace").length === 1 && retried.length === 3 && retried[2].cmd === "set_workspace_setting" && retried[2].args.workspaceId === "ws-half-co" && retried[2].args.key === "aiLocalOnly" && retried[2].args.value === "1", JSON.stringify(retried));
check("and closes, remembering it", (await welcome().count()) === 0 && (await stored()).welcomeSeen === "1");

// Made, not marked, and the name then changed: Finish still marks the one
// made, and makes no second; the name cannot be changed under it.
await start({});
await page.evaluate(() => { window.__failLocalOnly = true; });
await next(); await next(); await next(); await next();
await welcome().locator('[data-field="welcome-workspace-name"]').fill("Ren Co");
await welcome().locator('[data-field="welcome-workspace-local-only"]').check();
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("made but not marked, again", /not marked local only/.test(await welcome().locator('[data-region="welcome-workspace-problem"]').innerText()));
await page.evaluate(() => { window.__failLocalOnly = false; });
{
  // Typed into as a person would: a field that cannot be changed takes
  // nothing, where waiting for it to become editable only waited out the
  // harness's hang guard.
  const field = welcome().locator('[data-field="welcome-workspace-name"]');
  check("the name of the workspace made cannot be changed under it", !(await field.isEditable()));
  await field.focus();
  await page.keyboard.press("End");
  await page.keyboard.type(" Ltd");
  await settle(page);
  check("and typing into it changes nothing", (await field.inputValue()) === "Ren Co", await field.inputValue());
}
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
const renamed = await page.evaluate(() => window.__calls.filter((x) => x.cmd === "create_workspace" || x.cmd === "set_workspace_setting"));
check("a changed name makes no second workspace while the first is not marked, and Finish marks the first", renamed.filter((x) => x.cmd === "create_workspace").length === 1 && renamed.at(-1).cmd === "set_workspace_setting" && renamed.at(-1).args.workspaceId === "ws-ren-co" && renamed.at(-1).args.value === "1", JSON.stringify(renamed));
check("and then closes", (await welcome().count()) === 0 && (await stored()).welcomeSeen === "1");

// Escape while Finish is still at work: the welcome stays until it is done,
// so a failure is seen.
await start({});
await page.evaluate(() => { window.__failLocalOnly = true; window.__holdLocalOnly = true; });
await next(); await next(); await next(); await next();
await welcome().locator('[data-field="welcome-workspace-name"]').fill("Slow Co");
await welcome().locator('[data-field="welcome-workspace-local-only"]').check();
await welcome().locator('[data-action="welcome-finish"]').click();
// Finish is now waiting on the held answer.
await page.waitForFunction(() => typeof window.__releaseLocalOnly === "function");
await settle(page);
check("Back is unavailable while Finish is at work", await welcome().locator('[data-action="welcome-back"]').isDisabled());
await page.keyboard.press("Escape");
await settle(page);
await page.evaluate(() => window.__releaseLocalOnly());
await settle(page);
check("Escape while Finish is at work leaves the welcome open, and its failure is said", (await welcome().count()) === 1 && /not marked local only/.test(await welcome().locator('[data-region="welcome-workspace-problem"]').innerText()) && (await stored()).welcomeSeen === undefined);
await page.evaluate(() => { window.__failLocalOnly = false; window.__holdLocalOnly = false; window.__releaseLocalOnly = undefined; });

// ---------------------------------- an upgraded database
backend.projects = [project];
await start({ welcomeSeen: "1", lastSeenVersion: "0" });
check("a database that has the marker shows no welcome", (await welcome().count()) === 0);
check("and its projects as before", (await page.locator('[data-region="projects"] .cv-project-card').count()) === 1);
// Upgraded from an older version, it says what is new instead, once.
const news = page.locator(".cv-modal-backdrop");
check("what is new is shown in its place", (await news.count()) === 1 && /^What.s new in Corelens/.test(await news.innerText()));
await page.keyboard.press("Escape");
await settle(page);
check("and Escape closes that", (await news.count()) === 0);

// ---------------------------------- shown again: the start screen, and Help
const again = page.locator('[data-action="welcome-again"]');
check("the start screen offers it again", (await again.count()) === 1 && (await again.innerText()) === "Show the welcome again");
await again.click();
await settle(page);
check("which opens it at the beginning", (await welcome().count()) === 1 && (await step()) === "what");
await page.keyboard.press("Escape");
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator('[data-region="help"]').first().click();
await settle(page);
const helpAgain = page.locator('.cv-helpscreen [data-action="welcome-again"]');
check("Help offers it again", (await helpAgain.count()) === 1);
await helpAgain.click();
await settle(page);
check("which opens it over the project", (await welcome().count()) === 1 && (await step()) === "what");
await next(); await next(); await next();
check("with the update box unticked again", !(await welcome().locator('[data-field="welcome-update-check"]').isChecked()));
await next();
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("Finish without the tick changes no setting it was not asked to", (await stored()).updateCheckOnStart === undefined);

// ---------------------------------- the App Store edition
backend.projects = [];
backend.edition = "store";
await start({});
check("the store edition shows the welcome", (await welcome().count()) === 1);
check("in four steps: it is not asked about updates", /Step 1 of 4/i.test(await welcome().innerText()));
await next();
const storeSends = await welcome().locator('[data-region="welcome-sends"] li').evaluateAll((els) => els.map((e) => e.getAttribute("data-sends")));
check("its list leaves the update check out", JSON.stringify(storeSends) === JSON.stringify(["ai", "meraki", "devices"]), JSON.stringify(storeSends));
await welcome().locator('[data-action="welcome-back"]').click();
await settle(page);
const storeText = (await walkText()).replace(/Your first workspace[\s\S]*$/, "");
check("and no step names the update check", !/update/i.test(storeText), storeText.slice(0, 200));
await welcome().locator('[data-action="welcome-finish"]').click();
await settle(page);
check("Finish remembers it there too", (await stored()).welcomeSeen === "1" && (await stored()).updateCheckOnStart === undefined);

// ---------------------------------- no word of a sale
backend.edition = undefined;
await start({});
const directText = await walkText();
check("nothing in it suggests a purchase or a licence", !/\b(buy|bought|purchase|price|paid|pay|trial|subscri\w*|licen[cs]e|activat\w*|register)\b/i.test(directText), directText.match(/\b(buy|bought|purchase|price|paid|pay|trial|subscri\w*|licen[cs]e|activat\w*|register)\b/i)?.[0] ?? "");

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
