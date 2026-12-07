// Customer workspaces on the project screen: the first-run state, making
// one (local only ticked or not), projects grouped under them, moving a
// project after a question that says what the move changes, rename,
// search by a workspace's name, a new project and Map a network asking
// which workspace, and deleting one with its projects. The backend is a
// stub that keeps the workspace rules the way the Rust does: names unique
// ignoring case, Unassigned neither renamed nor deleted, a deleted
// workspace's projects and settings gone with it. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/workspaces.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const stub = ({ now, names }) => {
  const meta = (id, name) => ({ id, name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: now, updated_at: now, archived: false });
  const db = {
    projects: names.map((n, i) => meta(`p${i + 1}`, n)),
    workspaces: [],
    placement: Object.fromEntries(names.map((_, i) => [`p${i + 1}`, "unassigned"])),
    settings: {},
    appLocalOnly: false,
    folders: [],
    folderPlacement: {},
  };
  window.__db = db;
  window.__calls = [];
  let next = 1;
  const refuse = (m) => Promise.reject(new Error(m));
  const taken = (name, except) =>
    name.toLowerCase() === "unassigned" || db.workspaces.some((w) => w.id !== except && w.name.toLowerCase() === name.toLowerCase());
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_projects") return Promise.resolve(db.projects);
      if (cmd === "save_project") {
        const m = args.package.meta;
        if (!db.projects.some((p) => p.id === m.id)) db.placement[m.id] = args.workspaceId || "unassigned";
        db.projects = [meta(m.id, m.name), ...db.projects.filter((p) => p.id !== m.id)];
        window.__saved = window.__saved ?? {};
        window.__saved[m.id] = args.package;
        return Promise.resolve(null);
      }
      if (cmd === "load_project") return Promise.resolve(window.__saved?.[args.id] ?? null);
      if (cmd === "list_project_folders") return Promise.resolve({ folders: db.folders, placement: db.folderPlacement });
      if (cmd === "list_workspaces") {
        const sorted = [...db.workspaces].sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
        return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }, ...sorted], placement: db.placement });
      }
      if (cmd === "create_workspace") {
        const name = String(args.name).trim();
        if (!name) return refuse("A workspace needs a name.");
        if (taken(name)) return refuse(`There is already a workspace called “${name}”.`);
        const w = { id: `w${next++}`, name, createdMs: now, unassigned: false };
        db.workspaces.push(w);
        return Promise.resolve(w);
      }
      if (cmd === "rename_workspace") {
        if (args.id === "unassigned") return refuse("Unassigned cannot be renamed.");
        const name = String(args.name).trim();
        if (taken(name, args.id)) return refuse(`There is already a workspace called “${name}”.`);
        db.workspaces.find((w) => w.id === args.id).name = name;
        return Promise.resolve(null);
      }
      if (cmd === "delete_workspace") {
        if (args.id === "unassigned") return refuse("Unassigned cannot be deleted.");
        const gone = Object.entries(db.placement).filter(([, w]) => w === args.id).map(([p]) => p);
        db.projects = db.projects.filter((p) => !gone.includes(p.id));
        for (const p of gone) delete db.placement[p];
        delete db.settings[args.id];
        db.workspaces = db.workspaces.filter((w) => w.id !== args.id);
        return Promise.resolve(gone.length);
      }
      if (cmd === "move_project_to_workspace") {
        if (args.workspaceId !== "unassigned" && !db.workspaces.some((w) => w.id === args.workspaceId)) return refuse("That workspace no longer exists.");
        db.placement[args.id] = args.workspaceId;
        return Promise.resolve(null);
      }
      if (cmd === "workspace_login_count") {
        const name = db.workspaces.find((w) => w.id === args.workspaceId)?.name;
        return Promise.resolve((window.__logins ?? { "Example Corp A": 1, "Example Corp B": 2 })[name] ?? 0);
      }
      if (cmd === "get_workspace_settings") return Promise.resolve({ ...(db.settings[args.workspaceId] ?? {}) });
      if (cmd === "set_workspace_setting") {
        const s = (db.settings[args.workspaceId] ??= {});
        if (args.value) s[args.key] = args.value; else delete s[args.key];
        return Promise.resolve({ ...s });
      }
      if (cmd === "ai_settings") {
        return Promise.resolve({ localOnly: db.appLocalOnly, localOnlyApp: db.appLocalOnly, chatEnabled: false, provider: "anthropic", models: { anthropic: "model-a", openai: "model-b", ollama: "model-c" }, openaiBaseUrl: "https://api.example.test/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      }
      if (cmd === "audit_export") return Promise.resolve(`{"seq":1,"project":"${args.projectId}"}\n`);
      if (cmd === "audit_export_workspace") return Promise.resolve(`{"type":"header","scope":"workspace","workspace":"${args.workspaceId}"}\n`);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t", path: `/tmp/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
};

const browser = await chromium.launch();
const calls = (page, cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);

// ---------------------------------------------------------------- first run
{
  const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e).slice(0, 200)));
  await page.addInitScript(stub, { now: NOW, names: [] });
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);

  const map = page.locator('[data-region="start-map"]');
  const pick = map.locator('select[data-field="workspace"]');
  check("before the first project, Map a network asks which workspace", (await pick.count()) === 1);
  check("Unassigned until another is chosen", (await pick.locator("option:checked").innerText()) === "Unassigned");
  await pick.selectOption({ label: "New workspace…" });
  await map.locator('input[data-field="workspace-name"]').fill("Example Corp A");
  await map.locator('input[data-field="workspace-local-only"]').check();
  await map.getByLabel("Address or name to start from").fill("192.0.2.1");
  await map.locator('button[type="submit"]').click();
  await settle(page);
  const made = await calls(page, "create_workspace");
  check("a new workspace named there is made first", made.length === 1 && made[0].name === "Example Corp A", JSON.stringify(made));
  const set = await calls(page, "set_workspace_setting");
  check("local only, as ticked", set.length === 1 && set[0].key === "aiLocalOnly" && set[0].value === "1", JSON.stringify(set));
  const saved = await calls(page, "save_project");
  const wid = await page.evaluate(() => window.__db.workspaces[0]?.id);
  check("and the mapped network's project is made in it", saved.length >= 1 && saved[0].workspaceId === wid, JSON.stringify(saved.map((s) => s.workspaceId)));
  check("with no error on the way", errors.length === 0, errors.join(" | "));
  await page.close();
}

// ----------------------------------------------------- with projects already
const page = await browser.newPage({ viewport: { width: 1500, height: 1100 } });
const errors = [];
page.on("pageerror", (e) => errors.push(String(e).slice(0, 200)));
await page.addInitScript(stub, { now: NOW, names: ["Branch refresh", "Core swap", "Wireless survey"] });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

const region = page.locator('[data-region="projects"]');
const rail = page.locator('[data-region="project-workspaces"]');
const names = () => region.locator(".cv-project-list > li[data-project] .cv-project-title").allInnerTexts();
const groupNames = () => region.locator(".cv-ws-group .cv-ws-group-name").evaluateAll((els) => els.map((e) => e.firstChild?.textContent ?? ""));
const exact = (name) => new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`);
const projectRow = (name) => region.locator(".cv-project-list > li[data-project]", { has: page.locator(".cv-project-title", { hasText: exact(name) }) });
const railItem = (name) => rail.locator(".cv-proj-side-item", { hasText: name });
const newWorkspace = async (name, localOnly) => {
  await rail.locator('[data-action="workspace-new"]').click();
  const dialog = page.locator('[data-region="workspace-create"]');
  await dialog.locator('input[data-field="workspace-name"]').fill(name);
  if (localOnly) await dialog.locator('input[data-field="workspace-local-only"]').check();
  await dialog.locator('[data-action="workspace-create"]').click();
  await settle(page);
};

// ------------------------------------------------ before any workspace
check("with only Unassigned, the list is as it was: no group headings",
  (await region.locator(".cv-ws-group").count()) === 0 && JSON.stringify(await names()) === JSON.stringify(["Branch refresh", "Core swap", "Wireless survey"]), JSON.stringify(await names()));
check("no move menu while there is nowhere to move to", (await region.locator('select[data-field="workspace-move"]').count()) === 0);
check("the rail says what a workspace is for", /customer’s projects in a workspace/.test(await rail.locator('[data-hint="workspaces-first"]').innerText()));

// ------------------------------------------------------------ making one
await newWorkspace("Example Corp A", true);
check("a workspace is made from the rail", (await page.evaluate(() => window.__db.workspaces.map((w) => w.name).join())) === "Example Corp A");
check("local only when ticked", (await page.evaluate(() => window.__db.settings[window.__db.workspaces[0].id]?.aiLocalOnly)) === "1");
check("the rail lists the workspaces with their counts", JSON.stringify(await rail.locator(".cv-proj-side-item").allInnerTexts()) === JSON.stringify(["All workspaces", "Unassigned\n3", "Example Corp A\n0"]),
  JSON.stringify(await rail.locator(".cv-proj-side-item").allInnerTexts()));
check("and opens the new one, empty", (await railItem("Example Corp A").getAttribute("aria-current")) === "true" && (await region.locator(".cv-ws-empty").count()) === 1);

await rail.locator('[data-action="workspace-new"]').click();
{
  const dialog = page.locator('[data-region="workspace-create"]');
  await dialog.locator('input[data-field="workspace-name"]').fill("example corp a");
  await dialog.locator('[data-action="workspace-create"]').click();
  await settle(page);
  check("a second workspace of the same name is refused, and says why", /already a workspace called “example corp a”/.test(await dialog.locator(".cv-error").innerText()));
  await dialog.locator("button", { hasText: /^Cancel$/ }).click();
}
await newWorkspace("Example Corp B", false);
check("a workspace not ticked is not local only", (await page.evaluate(() => Object.keys(window.__db.settings[window.__db.workspaces[1].id] ?? {}).length)) === 0);
// The bridge allowed for B, as Settings would leave it.
await page.evaluate(() => { window.__db.settings[window.__db.workspaces[1].id] = { mcpAllowed: "1" }; });

await railItem("All workspaces").click();
await settle(page);
check("projects are grouped under their workspaces; empty ones stay in the rail", JSON.stringify(await groupNames()) === JSON.stringify(["Unassigned"]), JSON.stringify(await groupNames()));
check("Unassigned can be neither renamed nor deleted",
  (await region.locator('.cv-ws-group[data-workspace="unassigned"] [data-action="workspace-rename"], .cv-ws-group[data-workspace="unassigned"] [data-action="workspace-delete"]').count()) === 0);

// ---------------------------------------------------------------- moving
const moveDialog = page.locator('[data-region="workspace-move"]');
const notes = () => moveDialog.locator("[data-note]").evaluateAll((els) => els.map((e) => e.getAttribute("data-note")));
await projectRow("Core swap").locator('select[data-field="workspace-move"]').selectOption({ label: "Example Corp B" });
await settle(page);
check("Move to workspace asks first", (await moveDialog.count()) === 1 && /Move “Core swap” to Example Corp B\?/.test(await moveDialog.locator("h2").innerText()));
check("saying B's logins can be used, the bridge is allowed and local only is off",
  JSON.stringify(await notes()) === JSON.stringify(["sharedLogins", "bridgeAllowed", "notLocalOnly"]), JSON.stringify(await notes()));
await page.keyboard.press("Escape");
await settle(page);
check("Escape keeps it where it is and moves nothing", (await moveDialog.count()) === 0 && (await calls(page, "move_project_to_workspace")).length === 0);

await projectRow("Core swap").locator('select[data-field="workspace-move"]').selectOption({ label: "Example Corp B" });
await settle(page);
await moveDialog.locator('[data-action="workspace-move-confirm"]').click();
await settle(page);
check("confirmed, it moves", JSON.stringify(await calls(page, "move_project_to_workspace")) === JSON.stringify([{ id: "p2", workspaceId: await page.evaluate(() => window.__db.workspaces[1].id) }]));
check("and is listed under its new workspace", JSON.stringify(await groupNames()) === JSON.stringify(["Unassigned", "Example Corp B"]), JSON.stringify(await groupNames()));

await projectRow("Core swap").locator('select[data-field="workspace-move"]').selectOption({ label: "Example Corp A" });
await settle(page);
check("into a local-only workspace from another: logins left behind and gained, nothing about local only or the bridge",
  JSON.stringify(await notes()) === JSON.stringify(["leavesLogins", "sharedLogins"]), JSON.stringify(await notes()));
await moveDialog.locator('[data-action="workspace-move-confirm"]').click();
await settle(page);
await projectRow("Core swap").locator('select[data-field="workspace-move"]').selectOption({ label: "Unassigned" });
await settle(page);
check("out of a local-only workspace into one that is not: said, and that it was",
  JSON.stringify(await notes()) === JSON.stringify(["leavesLogins", "notLocalOnly", "leavesLocalOnly"]), JSON.stringify(await notes()));
await moveDialog.locator("button", { hasText: "Keep it where it is" }).click();

await page.evaluate(() => { window.__db.appLocalOnly = true; });
await projectRow("Branch refresh").locator('select[data-field="workspace-move"]').selectOption({ label: "Example Corp B" });
await settle(page);
check("with this computer's Local only on, it says that still holds",
  JSON.stringify(await notes()) === JSON.stringify(["sharedLogins", "bridgeAllowed", "appLocalOnly"]), JSON.stringify(await notes()));
await moveDialog.locator("button", { hasText: "Keep it where it is" }).click();
await page.evaluate(() => { window.__logins = { "Example Corp A": 0, "Example Corp B": 0 }; });
await projectRow("Branch refresh").locator('select[data-field="workspace-move"]').selectOption({ label: "Example Corp B" });
await settle(page);
check("a workspace that keeps no logins is not said to share any",
  JSON.stringify(await notes()) === JSON.stringify(["bridgeAllowed", "appLocalOnly"]), JSON.stringify(await notes()));
await moveDialog.locator("button", { hasText: "Keep it where it is" }).click();
await page.evaluate(() => { delete window.__logins; });
await projectRow("Branch refresh").locator('select[data-field="workspace-move"]').selectOption({ label: "Example Corp B" });
await settle(page);
await moveDialog.locator('[data-action="workspace-move-confirm"]').click();
await settle(page);
await page.evaluate(() => { window.__db.appLocalOnly = false; });

// ---------------------------------------------------------------- search
const search = page.locator(".cv-proj-search");
await search.fill("corp a");
await settle(page);
check("search finds projects by their workspace's name", JSON.stringify(await names()) === JSON.stringify(["Core swap"]), JSON.stringify(await names()));
await search.fill("corp b");
await settle(page);
check("each workspace's own", JSON.stringify(await names()) === JSON.stringify(["Branch refresh"]), JSON.stringify(await names()));
await search.fill("wireless");
await settle(page);
check("and still by a project's own name", JSON.stringify(await names()) === JSON.stringify(["Wireless survey"]), JSON.stringify(await names()));
await search.fill("");

// ---------------------------------------------------------------- rename
const groupA = () => region.locator(".cv-ws-group", { has: page.locator(".cv-ws-group-name", { hasText: "Example Corp A" }) });
await groupA().locator('[data-action="workspace-rename"]').click();
await region.locator('.cv-ws-group input[aria-label="Workspace name"]').fill("example corp b");
await region.locator('[data-action="workspace-rename-confirm"]').click();
await settle(page);
check("a rename onto another's name is refused, and says why", /already a workspace called “example corp b”/.test(await region.locator(".cv-pfolder-problem").innerText()));
await region.locator('.cv-ws-group input[aria-label="Workspace name"]').fill("Example Corp C");
await region.locator('[data-action="workspace-rename-confirm"]').click();
await settle(page);
check("a rename shows in the list and the rail", (await groupNames()).includes("Example Corp C") && (await railItem("Example Corp C").count()) === 1, JSON.stringify(await groupNames()));

// ------------------------------------------------------ a new project's workspace
await railItem("Example Corp B").click();
await settle(page);
await page.locator("button", { hasText: "Create project" }).first().click();
{
  const dialog = page.locator('[role="dialog"][aria-label="Create project"]');
  const pick = dialog.locator('select[data-field="workspace"]');
  check("New project asks which workspace, starting from the one open in the rail", (await pick.locator("option:checked").innerText()) === "Example Corp B");
  await dialog.locator(".cv-field", { hasText: "Project name" }).locator("input").fill("Firewall swap");
  await pick.selectOption({ label: "New workspace…" });
  await dialog.locator('input[data-field="workspace-name"]').fill("Example Corp C");
  await dialog.locator('[data-action="project-create"]').click();
  await settle(page);
  check("a new workspace whose name is taken is refused there, and nothing is made",
    (await dialog.count()) === 1 && /already a workspace called “Example Corp C”/.test(await dialog.locator(".cv-error").innerText()) && (await calls(page, "save_project")).length === 0);
  await pick.selectOption({ label: "Example Corp B" });
  await dialog.locator('[data-action="project-create"]').click();
  await settle(page);
  const saves = await calls(page, "save_project");
  const bid = await page.evaluate(() => window.__db.workspaces.find((w) => w.name === "Example Corp B").id);
  check("the project is made in the workspace chosen", saves.length >= 1 && saves[0].workspaceId === bid, JSON.stringify(saves.map((s) => s.workspaceId)));
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
}

// ---------------------------------------------------------------- delete
await railItem("All workspaces").click();
await settle(page);
const groupB = region.locator(".cv-ws-group", { has: page.locator(".cv-ws-group-name", { hasText: "Example Corp B" }) });
await groupB.locator('[data-action="workspace-delete"]').click();
{
  const dialog = page.locator('[data-region="workspace-delete"]');
  check("Delete workspace asks first, counting its projects", /deletes 2 projects for good/.test(await dialog.innerText()), await dialog.innerText());
  const offers = dialog.locator('[data-action="workspace-delete-export-ledger"]');
  check("offering the workspace's ledger to be saved first, once, not once per project", (await offers.count()) === 1 && /Save the workspace’s ledger/.test(await offers.innerText()));
  check("saying what that one file holds: every project's chain, device output, other workspaces' names replaced",
    /every project’s chain/.test(await dialog.locator('[data-hint="workspace-delete-ledger-holds"]').innerText())
    && /output read from devices/.test(await dialog.locator('[data-hint="workspace-delete-ledger-holds"]').innerText())
    && /Other workspaces’ names are replaced/.test(await dialog.locator('[data-hint="workspace-delete-ledger-holds"]').innerText()));
  await offers.click();
  await settle(page);
  const bid = await page.evaluate(() => window.__db.workspaces.find((w) => w.name === "Example Corp B").id);
  const asked = await calls(page, "audit_export_workspace");
  check("the workspace's ledger is asked for by the workspace's id and saved under its name before anything goes",
    asked.length === 1 && asked[0].workspaceId === bid && (await calls(page, "audit_export")).length === 0
    && (await calls(page, "save_export")).length === 1 && (await calls(page, "pick_export_target"))[0]?.filename === "example-corp-b-workspace-ledger.jsonl"
    && (await dialog.locator(".cv-ws-ledgers [role=status]").count()) === 1, JSON.stringify({ asked, pick: await calls(page, "pick_export_target") }));
  const notReached = await dialog.locator('[data-hint="workspace-delete-not-reached"] li').allInnerTexts();
  check("it says what it does not reach: shared-folder copies, backup and export folders, earlier exports",
    notReached.length === 3 && /shared folder/.test(notReached[0]) && /backup and export folders/.test(notReached[1]) && /vault and ledger exports/.test(notReached[2]), JSON.stringify(notReached));
  const confirm = dialog.locator('[data-action="workspace-delete-confirm"]');
  check("and waits for the name to be typed", await confirm.isDisabled());
  await dialog.locator('input[data-field="workspace-delete-name"]').fill("example corp b");
  check("in any case", await confirm.isEnabled());
  await confirm.click();
  await settle(page);
  check("the workspace goes with its projects", (await page.evaluate(() => window.__db.workspaces.map((w) => w.name).join())) === "Example Corp C"
    && JSON.stringify((await names()).sort()) === JSON.stringify(["Core swap", "Wireless survey"]), JSON.stringify(await names()));
  check("which is said", /Deleted the workspace Example Corp B and its 2 projects/.test(await page.locator('[data-region="workspace-notice"]').innerText()));
  check("and the rail no longer lists it", (await railItem("Example Corp B").count()) === 0);
}

check("no error on the page throughout", errors.length === 0, errors.join(" | "));


// ------------------------------------------- which filter is chosen, by look
// The rail has two groups, the folders and the workspaces, each with its own
// filter. The one the person chose in each group has the look of the chosen
// section in Settings' list, and nothing else does: not a filter that is only
// the default, and not New workspace. aria-current still names the filter
// in force, default or not.
{
  const page = await browser.newPage({ viewport: { width: 1500, height: 1100 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e).slice(0, 200)));
  await page.addInitScript(stub, { now: NOW, names: ["Branch refresh", "Core swap"] });
  await page.addInitScript(() => {
    window.__db.folders.push({ id: "f1", name: "Example Folder", parentId: null });
    window.__db.folderPlacement.p1 = "f1";
    window.__db.workspaces.push({ id: "w1", name: "Example Customer", createdMs: 0, unassigned: false });
    window.__db.placement.p2 = "w1";
  });
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);

  // What makes an entry look chosen: its colours and its left rule.
  const LOOK = ["color", "backgroundColor", "borderLeftColor", "borderLeftWidth", "borderLeftStyle", "borderTopWidth", "borderRightWidth", "borderBottomWidth", "outlineStyle", "boxShadow"];
  const lookOf = (locator) => locator.evaluate((el, keys) => {
    const cs = getComputedStyle(el);
    return JSON.stringify(keys.map((k) => cs[k]));
  }, LOOK);
  // Neither hovered nor focused: a focus ring is not the chosen look.
  const away = async () => {
    await page.mouse.move(1, 1);
    await page.evaluate(() => document.activeElement?.blur());
  };

  // The chosen look, and the look of one not chosen, from Settings' list.
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await away();
  const settingsChosen = await lookOf(page.locator(".cv-settings-nav-item.is-current"));
  const settingsOther = await lookOf(page.locator(".cv-settings-nav-item:not(.is-current)").first());
  check("Settings' list has a chosen look apart from the rest", settingsChosen !== settingsOther, settingsChosen);
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);

  const folders = page.locator('[data-region="project-folders"] > .cv-proj-side-item');
  const workspaces = page.locator('[data-region="project-workspaces"] .cv-proj-side-item');
  /** The entries of a group that look chosen, by their first line. */
  const lookChosen = async (group) => {
    await away();
    const out = [];
    for (const el of await group.all()) if ((await lookOf(el)) === settingsChosen) out.push((await el.innerText()).split("\n")[0]);
    return out;
  };
  const current = (group) => group.evaluateAll((els) => els.filter((e) => e.getAttribute("aria-current") === "true").map((e) => e.innerText.split("\n")[0]));
  const say = async () => JSON.stringify({ folders: await lookChosen(folders), workspaces: await lookChosen(workspaces) });

  check("each group has a heading that says which it is",
    JSON.stringify(await page.locator('[data-region="project-folders"] > .cv-proj-side-heading, [data-region="project-workspaces"] > .cv-proj-side-heading').allInnerTexts()).toLowerCase() === '["folders","workspaces"]');
  check("on first load, with both filters at their defaults, nothing looks chosen",
    (await lookChosen(folders)).length === 0 && (await lookChosen(workspaces)).length === 0, await say());
  await away();
  check("the defaults look like any entry not chosen",
    (await lookOf(folders.filter({ hasText: "All projects" }))) === (await lookOf(folders.filter({ hasText: "Archived" })))
    && (await lookOf(workspaces.filter({ hasText: "All workspaces" }))) === (await lookOf(workspaces.filter({ hasText: "Unassigned" }))),
    JSON.stringify([await lookOf(folders.filter({ hasText: "All projects" })), await lookOf(folders.filter({ hasText: "Archived" }))]));
  check("though aria-current still names the filters in force",
    JSON.stringify(await current(folders)) === '["All projects"]' && JSON.stringify(await current(workspaces)) === '["All workspaces"]');

  await folders.filter({ hasText: "Example Folder" }).click();
  await settle(page);
  check("a folder chosen: it alone in its group looks chosen, as Settings' chosen section does",
    JSON.stringify(await lookChosen(folders)) === '["Example Folder"]' && (await lookChosen(workspaces)).length === 0, await say());
  check("and is the current one", JSON.stringify(await current(folders)) === '["Example Folder"]');

  await workspaces.filter({ hasText: "Example Customer" }).click();
  await settle(page);
  check("a workspace chosen as well: one chosen look in each group",
    JSON.stringify(await lookChosen(folders)) === '["Example Folder"]' && JSON.stringify(await lookChosen(workspaces)) === '["Example Customer"]', await say());

  await folders.filter({ hasText: "Archived" }).click();
  await settle(page);
  check("Archived chosen moves the folder group's chosen look, the workspace's stays",
    JSON.stringify(await lookChosen(folders)) === '["Archived"]' && JSON.stringify(await lookChosen(workspaces)) === '["Example Customer"]', await say());

  await folders.filter({ hasText: "All projects" }).click();
  await workspaces.filter({ hasText: "All workspaces" }).click();
  await settle(page);
  check("All projects and All workspaces, chosen by the person, look chosen",
    JSON.stringify(await lookChosen(folders)) === '["All projects"]' && JSON.stringify(await lookChosen(workspaces)) === '["All workspaces"]', await say());

  // All projects chosen is kept across a project opened and closed, as a
  // chosen folder is: the list goes while the project is open.
  await page.evaluate(() => window.__cvStore.getState().createProject({ name: "Example Project" }));
  await settle(page);
  check("with a project open the list is gone", (await folders.count()) === 0);
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  check("All projects chosen before a project was opened still looks chosen once it is closed",
    JSON.stringify(await lookChosen(folders)) === '["All projects"]', await say());

  // A folder chosen after All projects takes the choice from it: going back
  // to the top through the path above the list is not choosing All projects,
  // as All workspaces is not marked when a workspace is turned off.
  await folders.filter({ hasText: "All projects" }).click();
  await folders.filter({ hasText: "Example Folder" }).click();
  await settle(page);
  await page.locator('.cv-pfolder-crumbs button.cv-pfolder-crumb').first().click();
  await settle(page);
  check("back at the top through the path, after a folder was chosen, All projects is current but not marked",
    (await lookChosen(folders)).length === 0 && JSON.stringify(await current(folders)) === '["All projects"]', await say());
  await folders.filter({ hasText: "All projects" }).click();
  await folders.filter({ hasText: "Archived" }).click();
  await page.locator('label', { hasText: "Show archived" }).locator("input").uncheck();
  await settle(page);
  check("likewise after Archived was chosen and archived projects hidden again",
    (await lookChosen(folders)).length === 0 && JSON.stringify(await current(folders)) === '["All projects"]', await say());

  // Keyboard: Enter on a focused entry chooses it the same way.
  await workspaces.filter({ hasText: "Unassigned" }).focus();
  await page.keyboard.press("Enter");
  await settle(page);
  check("Enter on an entry chooses it, with the chosen look and aria-current",
    JSON.stringify(await lookChosen(workspaces)) === '["Unassigned"]' && JSON.stringify(await current(workspaces)) === '["Unassigned"]', await say());

  const make = page.locator('[data-region="project-workspaces"] [data-action="workspace-new"]');
  await away();
  check("New workspace is an action: never the chosen look, never current",
    (await lookOf(make)) !== settingsChosen && (await make.getAttribute("aria-current")) === null && (await make.getAttribute("aria-selected")) === null);
  check("no error on the page", errors.length === 0, errors.join(" | "));
  await page.close();
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
