// Export projects and Import projects on the start screen: several projects
// written into one folder in one of three forms (packages without saved
// credentials, packages with them, folders for version control) and nothing
// else; several files brought in at once into one workspace, none opened,
// each one's credentials only with the passphrase, and no project left open
// on the backend after either. Driven through the real app with the Tauri
// bridge stubbed. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/bulkprojects.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" };
const doc = (label, credentialId) => ({
  activePageId: "p1",
  probes: [],
  credentialDefaults: credentialId ? { ssh: credentialId } : undefined,
  pages: [{ id: "p1", name: "Core", canvas, nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
    data: { label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, addresses: [], ...(credentialId ? { sshCredentialId: credentialId } : {}) } }], edges: [] }],
});
const projects = [
  { id: "p-a", name: "Alpha site", document: doc("ALPHA-SW1", "cred-a") },
  { id: "p-b", name: "Beta site", document: doc("BETA-SW1") },
  { id: "p-c", name: "Gamma site", document: doc("GAMMA-SW1") },
];
const packageFile = (name, vault) => JSON.stringify({
  meta: { id: `x-${name}`, name, customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: doc(`${name.toUpperCase()}-SW1`, vault ? "old-cred" : undefined),
  ...(vault ? { vault: { vaultVersion: 1, salt: "s", verifier: "v", credentials: [{ id: "old-cred" }] } } : {}),
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ projects, files }) => {
  let next = 1;
  window.__calls = [];
  window.__open = null;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  const workspaces = [
    { id: "unassigned", name: "Unassigned", createdMs: 0 },
    { id: "w-example", name: "Example Customer", createdMs: 1 },
  ];
  const meta = (p) => ({ id: p.id, name: p.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: 1, updated_at: 1, archived: false });
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args, open: window.__open });
      if (cmd === "list_projects") return Promise.resolve(projects.map(meta));
      if (cmd === "load_project") {
        const p = projects.find((x) => x.id === args.id);
        return Promise.resolve(p ? { meta: meta(p), document_version: 1, document: p.document } : null);
      }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(null); }
      if (cmd === "project_workspace_stamp") return Promise.resolve({ name: "Example Customer", localOnly: false, assistants: true });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: "/tmp/picked" });
      if (cmd === "export_vault") return Promise.resolve({ vaultVersion: 1, salt: "s", verifier: "v", credentials: (args.ids ?? []).map((id) => ({ id, project: window.__open })) });
      if (cmd === "save_projects") return Promise.resolve(args.projects.map((p) => `/tmp/picked/${p.name}${p.yaml === null ? ".corelens" : ""}`));
      if (cmd === "plugin:dialog|open") return Promise.resolve(Object.keys(files).map((n) => `/home/user/${n}`));
      if (cmd === "read_import") return Promise.resolve(files[args.path.split("/").pop()]);
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces, placement: { here: "w-example" } });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "ai_settings") return Promise.resolve({ localOnlyApp: false });
      if (cmd === "place_imported_project") return Promise.resolve({ workspaceId: args.workspaceId ?? "w-made", made: !args.workspaceId, madeLocalOnly: false, keptAssistantsOut: false });
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "import_vault") {
        if (args.passphrase !== "the-right-phrase") return Promise.reject("The passphrase does not open these credentials.");
        return Promise.resolve({ count: 1, ids: { "old-cred": "new-cred" } });
      }
      return Promise.resolve([]);
    },
  };
}, { projects, files: { "delta.corelens": packageFile("Delta site", true), "echo.corelens": packageFile("Echo site", false), "notes.corelens": "not json" } });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const calls = (cmd) => st((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const reset = () => st(() => { window.__calls = []; });

// --- Export --------------------------------------------------------------------
const exportPanel = page.locator('[data-region="bulk-export"]');
await page.locator('[data-action="bulk-export"]').click();
await settle(page);
const forms = await exportPanel.locator('input[name="bulk-form"]').evaluateAll((els) => els.map((e) => e.value));
check("Export projects offers the three forms and nothing else", JSON.stringify(forms) === JSON.stringify(["package", "withCredentials", "versionControl"]), JSON.stringify(forms));
check("every project is ticked to begin with", (await exportPanel.locator('input[data-field="bulk-project"]:checked').count()) === 3);

await reset();
await exportPanel.locator('[data-project="p-c"] input').click();
await exportPanel.locator('[data-action="bulk-export-run"]').click();
await page.locator('[data-hint="bulk-exported"]').waitFor();
let saved = (await calls("save_projects")).at(-1)?.args;
check("packages without credentials: one file per ticked project, written in one call", saved?.projects.length === 2 && saved.projects.every((p) => p.yaml === null) && JSON.stringify(saved.projects.map((p) => p.name)) === JSON.stringify(["alpha-site", "beta-site"]), JSON.stringify(saved?.projects.map((p) => p.name)));
check("and no vault in them, none read, no project opened", saved.projects.every((p) => !("vault" in JSON.parse(p.json))) && (await calls("export_vault")).length === 0 && (await calls("set_open_project")).length === 0);
check("each carries its workspace's name and switches", saved.projects.every((p) => JSON.parse(p.json).workspace?.name === "Example Customer"));
check("the panel says where they went", /2 projects written to \/tmp\/picked/.test(await exportPanel.innerText()));

await reset();
await exportPanel.locator('input[value="withCredentials"]').check();
await exportPanel.locator('[data-action="bulk-export-run"]').click();
await settle(page);
saved = (await calls("save_projects")).at(-1)?.args;
const vaults = await calls("export_vault");
check("with credentials: each project's own logins, read with that project open", vaults.length === 2 && vaults[0].open === "p-a" && JSON.stringify(vaults[0].args.ids) === JSON.stringify(["cred-a"]) && vaults[1].open === "p-b" && vaults[1].args.ids.length === 0, JSON.stringify(vaults.map((v) => [v.open, v.args.ids])));
check("each package carries its vault, named as with credentials", saved?.projects.every((p) => "vault" in JSON.parse(p.json) && p.name.endsWith("-with-credentials")), JSON.stringify(saved?.projects.map((p) => p.name)));
check("and no project is left open after", await st(() => window.__open) === null);

await reset();
await exportPanel.locator('input[value="versionControl"]').check();
await exportPanel.locator('[data-action="bulk-export-run"]').click();
await settle(page);
saved = (await calls("save_projects")).at(-1)?.args;
check("for version control: a folder per project with its readable copy, never credentials", saved?.projects.every((p) => typeof p.yaml === "string" && p.yaml.length > 0 && !("vault" in JSON.parse(p.json))) && (await calls("export_vault")).length === 0);
await exportPanel.locator("button", { hasText: "Close" }).click();

// --- Import --------------------------------------------------------------------
await reset();
await page.locator("button", { hasText: /^Import projects$/ }).click();
const importPanel = page.locator('[data-region="bulk-import"]');
await importPanel.waitFor();
check("several files chosen: listed, the one that is not a project said so, nothing made yet",
  (await importPanel.locator('li[data-readable="yes"]').count()) === 2 && (await importPanel.locator('li[data-readable="no"]').count()) === 1 && (await calls("save_project")).length === 0);
check("the passphrase is asked once, for the file that carries credentials", /1 file carries them/.test(await importPanel.innerText()));
await importPanel.locator('[data-field="bulk-passphrase"]').fill("the-right-phrase");
await importPanel.locator('[data-action="bulk-import-run"]').click();
const question = page.locator('[data-region="import-workspace"]');
await question.waitFor();
check("one workspace question for all of them", /which workspace do the 2 projects join/i.test(await question.innerText()), await question.innerText());
await question.locator('[data-action="import-workspace-confirm"]').click();
await importPanel.locator('[data-region="bulk-imported"]').waitFor();
const madeOnes = (await calls("save_project")).map((c) => c.args);
const names = [...new Set(madeOnes.map((a) => a.package.meta.name))];
check("both projects are made in the workspace chosen", JSON.stringify(names) === JSON.stringify(["Delta site (imported)", "Echo site (imported)"]) && madeOnes.every((a) => a.workspaceId === "unassigned"), JSON.stringify(madeOnes.map((a) => [a.package.meta.name, a.workspaceId])));
const imported = (await calls("import_vault")).filter((c) => !c.args.checkOnly);
const delta = madeOnes.filter((a) => a.package.meta.name === "Delta site (imported)");
check("Delta's credentials go into Delta, opened for it, and its login follows the new id",
  imported.length === 1 && imported[0].open === delta[0].package.meta.id && delta.at(-1).package.document.pages[0].nodes[0].data.sshCredentialId === "new-cred", JSON.stringify(imported.map((c) => c.open)));
check("none of them is opened in the window, and no project is left open on the backend", (await st(() => window.__cvStore.getState().meta)) === null && await st(() => window.__open) === null);
check("the result says what came in and what did not", /Delta site \(imported\), with 1 saved credential/.test(await importPanel.innerText()) && /notes\.corelens was not imported/.test(await importPanel.innerText()), await importPanel.innerText());
await importPanel.locator("button", { hasText: "Close" }).click();

// --- A wrong passphrase ------------------------------------------------------
await reset();
await page.locator("button", { hasText: /^Import projects$/ }).click();
await importPanel.waitFor();
await importPanel.locator('[data-field="bulk-passphrase"]').fill("not-the-phrase");
await importPanel.locator('[data-action="bulk-import-run"]').click();
await question.waitFor();
await question.locator('[data-action="import-workspace-confirm"]').click();
await importPanel.locator('[data-region="bulk-imported"]').waitFor();
check("a wrong passphrase brings the project in without its credentials and says why",
  /Delta site \(imported\), with 0 saved credentials Its saved logins were left in the file/.test(await importPanel.innerText()) && (await calls("import_vault")).every((c) => c.args.checkOnly === true), await importPanel.innerText());

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
