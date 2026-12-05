// The question asked before a project from a file joins a workspace: the
// workspace of the name the file carries is proposed, what joining changes
// is said first, nothing is made until it is confirmed, a file from before
// workspaces goes where the person puts it, and an export carries its
// workspace's name and two switches. Driven through the real app with the
// Tauri bridge stubbed. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/importworkspace.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" };
const document = {
  activePageId: "p1",
  probes: [],
  pages: [{ id: "p1", name: "Core", canvas, nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
    data: { label: "CORE-SW1", deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, addresses: [] } }], edges: [] }],
};
const project = { meta: { id: "here", name: "Main site", createdAt: NOW, updatedAt: NOW }, document };
const file = (workspace) => ({
  meta: { id: "there", name: "Second site", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document,
  ...(workspace === undefined ? {} : { workspace }),
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__calls = [];
  window.__exports = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  // Example Customer allows assistants and is not local only; Quiet
  // Customer is local only.
  const settings = { unassigned: {}, "w-example": { mcpAllowed: "1" }, "w-quiet": { aiLocalOnly: "1" } };
  const workspaces = [
    { id: "unassigned", name: "Unassigned", createdMs: 0 },
    { id: "w-example", name: "Example Customer", createdMs: 1 },
    { id: "w-quiet", name: "Quiet Customer", createdMs: 2 },
  ];
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "plugin:dialog|open") return Promise.resolve("/home/user/second-site.corelens");
      if (cmd === "read_import") return Promise.resolve(JSON.stringify(window.__file));
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "set_open_project") return Promise.resolve(null);
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces, placement: { here: "w-example" } });
      if (cmd === "get_workspace_settings") return Promise.resolve(settings[args.workspaceId] ?? {});
      if (cmd === "ai_settings") return Promise.resolve({ localOnlyApp: false });
      if (cmd === "place_imported_project") {
        const id = args.workspaceId ?? "w-made";
        return Promise.resolve({ workspaceId: id, made: !args.workspaceId, madeLocalOnly: args.fromLocalOnly === true && settings[id]?.aiLocalOnly !== "1", keptAssistantsOut: args.fromAssistants === false && settings[id]?.mcpAllowed === "1" });
      }
      if (cmd === "project_workspace_stamp") return Promise.resolve({ name: "Example Customer", localOnly: false, assistants: true });
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: "/tmp/picked" });
      if (cmd === "save_export") {
        const bytes = Uint8Array.from(atob(args.contentsB64), (c) => c.charCodeAt(0));
        window.__exports.push({ path: args.path, text: new TextDecoder().decode(bytes) });
        return Promise.resolve(null);
      }
      if (cmd === "save_project_folder") { window.__exports.push({ path: "folder", text: args.json }); return Promise.resolve("/tmp/picked/main-site"); }
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.waitForTimeout(600);

const st = (fn, arg) => page.evaluate(fn, arg);
const calls = (cmd) => st((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const question = page.locator('[data-region="import-workspace"]');
const importFile = async (workspace) => {
  await st((f) => { window.__file = f; window.__calls = []; }, file(workspace));
  await page.locator("button", { hasText: /^Import project$/ }).click();
  await page.waitForTimeout(600);
};
const notes = async () => question.locator("[data-note]").evaluateAll((els) => els.map((e) => e.dataset.note));
const made = async () => (await calls("save_project")).filter((a) => a.package.meta.id !== "here");

// --- A file from a local-only workspace of a name that is here ----------------
await importFile({ name: "example customer", localOnly: true, assistants: false });
check("a project from a file asks which workspace it joins, and nothing is made first", (await question.count()) === 1 && (await made()).length === 0 && (await calls("place_imported_project")).length === 0);
check("the workspace of the same name is proposed, whatever its case", (await question.locator('[data-field="import-workspace"]').inputValue()) === "w-example" && (await question.locator('[data-hint="import-proposed"]').count()) === 1);
check("where it comes from is said", /comes from the workspace example customer\. There, local only held\./.test(await question.innerText()), await question.innerText());
check("joining is said to make the workspace local only and keep assistants out, so it never lands less private",
  JSON.stringify(await notes()) === JSON.stringify(["madeLocalOnly", "keptAssistantsOut"]), JSON.stringify(await notes()));
check("the confirm names the workspace", /Bring it into Example Customer/.test(await question.locator('[data-action="import-workspace-confirm"]').textContent()));

await question.locator('[data-field="import-workspace"]').selectOption("w-quiet");
await page.waitForTimeout(400);
check("another workspace can be chosen, and what joining it changes follows the choice", JSON.stringify(await notes()) === "[]", JSON.stringify(await notes()));
await question.locator('[data-field="import-workspace"]').selectOption("w-example");
await page.waitForTimeout(400);
await question.locator('[data-action="import-workspace-confirm"]').click();
await page.waitForTimeout(900);
const placed = (await calls("place_imported_project")).at(-1);
check("confirmed, the workspace chosen is made ready with the file's switches",
  placed?.workspaceId === "w-example" && placed?.newName === null && placed?.fromLocalOnly === true && placed?.fromAssistants === false, JSON.stringify(placed));
check("and the project is made in it", (await made()).some((a) => a.workspaceId === "w-example" && a.package.meta.name === "Second site (imported)"), JSON.stringify((await made()).map((a) => a.workspaceId)));
check("the status line says the workspace became local only", /Example Customer is now local only/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")), await st(() => window.__cvStore.getState().statusMessage ?? ""));

// --- Not now ------------------------------------------------------------------
await st(() => window.__cvStore.getState().closeProject());
await page.waitForTimeout(600);
await importFile({ name: "Example Customer", localOnly: false, assistants: true });
check("a project from a laxer workspace changes nothing where it lands", JSON.stringify(await notes()) === JSON.stringify(["notLocalOnly", "assistantsIn"]), JSON.stringify(await notes()));
await question.locator("button", { hasText: "Not now" }).click();
await page.waitForTimeout(400);
check("Not now brings nothing in and changes no workspace", (await question.count()) === 0 && (await made()).length === 0 && (await calls("place_imported_project")).length === 0);

// --- A file from before workspaces -----------------------------------------------
await importFile(undefined);
check("a file from before workspaces says it holds nothing and starts on Unassigned",
  (await question.locator('[data-note="noStamp"]').count()) === 1 && (await question.locator('[data-field="import-workspace"]').inputValue()) === "unassigned");
await question.locator('[data-field="import-workspace"]').selectOption({ label: "New workspace…" });
await page.waitForTimeout(300);
check("a new workspace needs a name before it can be confirmed", await question.locator('[data-action="import-workspace-confirm"]').isDisabled());
await question.locator('[data-field="import-workspace-name"]').fill("Fresh Customer");
await page.waitForTimeout(300);
await question.locator('[data-action="import-workspace-confirm"]').click();
await page.waitForTimeout(900);
const fresh = (await calls("place_imported_project")).at(-1);
check("it goes where the person put it, with no switches claimed for it",
  fresh?.workspaceId === null && fresh?.newName === "Fresh Customer" && fresh?.fromLocalOnly === null && fresh?.fromAssistants === null, JSON.stringify(fresh));
check("and is made in the workspace made for it", (await made()).some((a) => a.workspaceId === "w-made"));

// --- A workspace name that is not here -----------------------------------------------
await st(() => window.__cvStore.getState().closeProject());
await page.waitForTimeout(600);
await importFile({ name: "Brand New Co", localOnly: true, assistants: false });
check("a name not here proposes a new workspace of that name",
  (await question.locator('[data-hint="import-new-proposed"]').count()) === 1 && (await question.locator('[data-field="import-workspace-name"]').inputValue()) === "Brand New Co"
  && /Make Brand New Co and bring it in/.test(await question.locator('[data-action="import-workspace-confirm"]').textContent()));
await page.keyboard.press("Escape");
await page.waitForTimeout(300);
check("Escape leaves it, nothing made", (await question.count()) === 0 && (await made()).length === 0);

// --- What an export carries --------------------------------------------------------
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(800);
const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
const exportButton = async (name) => {
  await menu.locator("summary").click();
  await page.waitForTimeout(150);
  const section = menu.locator('[data-group="project"] .cv-dropdown-section');
  if ((await section.count()) && (await section.getAttribute("aria-expanded")) !== "true") await section.click();
  await menu.locator("button", { hasText: name }).first().click();
  await page.waitForTimeout(700);
};
await st(() => { window.__exports = []; });
await exportButton("Project package (.corelens)");
const pkg = JSON.parse((await st(() => window.__exports.at(-1)?.text ?? "null")) ?? "null");
check("a project package carries its workspace's name and its two switches, and nothing else of it",
  JSON.stringify(pkg?.workspace) === JSON.stringify({ name: "Example Customer", localOnly: false, assistants: true }) && !("vault" in (pkg ?? {})), JSON.stringify(pkg?.workspace));
await exportButton("Project as a folder");
const folder = JSON.parse((await st(() => window.__exports.at(-1)?.text ?? "null")) ?? "null");
check("so does the folder export", JSON.stringify(folder?.workspace) === JSON.stringify({ assistants: true, localOnly: false, name: "Example Customer" }), JSON.stringify(folder?.workspace));

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
