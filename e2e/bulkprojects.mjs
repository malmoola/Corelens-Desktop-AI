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
const packageFile = (name, vault, workspace, logins = [{ id: "old-cred" }]) => JSON.stringify({
  meta: { id: `x-${name}`, name, customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: doc(`${name.toUpperCase()}-SW1`, vault ? "old-cred" : undefined),
  ...(vault ? { vault: { vaultVersion: 1, salt: "s", verifier: "v", credentials: logins } } : {}),
  ...(workspace ? { workspace } : {}),
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ projects, files }) => {
  let next = 1;
  window.__calls = [];
  window.__open = null;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  // The files the file dialog gives; a later part of the check changes them.
  window.__files = files;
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
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: !window.__locked, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "unlock_vault") {
        if (args.passphrase !== "this-machines-phrase") return Promise.reject("That passphrase does not unlock this vault.");
        window.__locked = false;
        return Promise.resolve(null);
      }
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(null); }
      if (cmd === "project_workspace_stamp") return Promise.resolve({ name: "Example Customer", localOnly: false, assistants: true });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: "/tmp/picked" });
      if (cmd === "export_vault") return Promise.resolve({ vaultVersion: 1, salt: "s", verifier: "v", credentials: (args.ids ?? []).map((id) => ({ id, project: window.__open })) });
      if (cmd === "save_projects") return Promise.resolve(args.projects.map((p) => `/tmp/picked/${p.name}${p.yaml === null ? ".corelens" : ""}`));
      if (cmd === "plugin:dialog|open") return Promise.resolve(Object.keys(window.__files).map((n) => `/home/user/${n}`));
      if (cmd === "read_import") return Promise.resolve(window.__files[args.path.split("/").pop()]);
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces, placement: { here: "w-example" } });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "ai_settings") return Promise.resolve({ localOnlyApp: false });
      if (cmd === "place_imported_project") return Promise.resolve({ workspaceId: args.workspaceId ?? "w-made", made: !args.workspaceId, madeLocalOnly: false, keptAssistantsOut: false });
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "import_vault") {
        if (window.__locked) return Promise.reject("The vault is locked — unlock it before using a saved credential.");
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
{
  // The frame is the application's own line, not the browser's grooved one,
  // and what is under it keeps clear of it.
  const frame = await exportPanel.locator('[data-field="bulk-form"]').evaluate((f) => {
    const cs = getComputedStyle(f);
    const line = document.createElement("i");
    line.style.color = "var(--line)";
    f.append(line);
    const own = getComputedStyle(line).color;
    line.remove();
    return { style: cs.borderTopStyle, colour: cs.borderTopColor, own, gap: Math.round(f.nextElementSibling.getBoundingClientRect().top - f.getBoundingClientRect().bottom) };
  });
  check("Export as is framed as the rest of the application is, clear of the list under it", frame.style === "solid" && frame.colour === frame.own && frame.gap >= 6, JSON.stringify(frame));
}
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
check("the package of a project with a login carries it and is named so, one without carries none and is not", JSON.stringify(saved?.projects.map((p) => [p.name, "vault" in JSON.parse(p.json)])) === JSON.stringify([["alpha-site-with-credentials", true], ["beta-site", false]]), JSON.stringify(saved?.projects.map((p) => p.name)));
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
const titleCase = await question.locator("h2").evaluate((h) => getComputedStyle(h).textTransform);
check("its title is written as the other dialogs' are, not in capitals", titleCase === "none" && (await question.locator("h2").innerText()) === "Which workspace do the 2 projects join?", titleCase);
const asked = await question.innerText();
check("and it speaks of both projects, not of one", !/\bIt comes from\b|\bbring it in\b|Bring it into/.test(asked) && /Bring them into|bring them in/.test(asked), asked);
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
check("the result says what came in and what did not", /Delta site \(imported\) was imported with 1 saved credential\./.test(await importPanel.innerText()) && /notes\.corelens was not imported/.test(await importPanel.innerText()), await importPanel.innerText());
await importPanel.locator("button", { hasText: "Close" }).click();

// --- A wrong passphrase ------------------------------------------------------
// Known before anything is made: said beside the field, where another can be
// typed, and leaving the logins behind is the person's choice.
await reset();
await page.locator("button", { hasText: /^Import projects$/ }).click();
await importPanel.waitFor();
await importPanel.locator('[data-field="bulk-passphrase"]').fill("not-the-phrase");
await importPanel.locator('[data-action="bulk-import-run"]').click();
await settle(page);
check("a wrong passphrase is said before the workspace is asked and before anything is made",
  (await question.count()) === 0 && (await calls("save_project")).length === 0 && /does not open/.test(await importPanel.innerText()) && /Delta site/.test(await importPanel.locator('[role="alert"]').innerText().catch(() => "")), await importPanel.innerText());
if ((await question.count()) > 0) await question.locator("button", { hasText: "Not now" }).click();
await importPanel.locator('[data-field="bulk-passphrase"]').fill("the-right-phrase");
await settle(page);
check("typing another takes that away", (await importPanel.locator('[role="alert"]').count()) === 0);
await importPanel.locator('[data-field="bulk-passphrase"]').press("Enter");
await settle(page);
check("and the right one goes on to the workspace", (await question.count()) === 1);
if ((await question.count()) > 0) await question.locator("button", { hasText: "Not now" }).click();
await importPanel.locator('[data-field="bulk-passphrase"]').fill("not-the-phrase");
await importPanel.locator('[data-action="bulk-import-run"]').click();
await settle(page);
const without = importPanel.locator('[data-action="bulk-import-without"]');
check("the projects can be brought in without those logins", (await without.count()) === 1);
if ((await without.count()) > 0) await without.click();
await question.waitFor();
await question.locator('[data-action="import-workspace-confirm"]').click();
await importPanel.locator('[data-region="bulk-imported"]').waitFor();
{
  const said = await importPanel.locator('[data-region="bulk-imported"] li').allInnerTexts();
  check("the project comes in without its credentials and says why, in sentences",
    said.some((l) => /^Delta site \(imported\) was imported\. Its saved credentials were left in the file: /.test(l)) && (await calls("import_vault")).every((c) => c.args.checkOnly === true), JSON.stringify(said));
  check("a file that carried no credentials is not said to have brought 0", said.some((l) => /^Echo site \(imported\) was imported\.$/.test(l)) && !said.some((l) => /\b0 saved/.test(l)), JSON.stringify(said));
  check("and one that is not a project says why in the same sentence", said.some((l) => /^notes\.corelens was not imported: its text is not a project/.test(l)), JSON.stringify(said));
  check("each line ends as a sentence does", said.every((l) => /[.!?]$/.test(l) && !/\.\./.test(l)), JSON.stringify(said));
}

// --- Files that do not all come from one workspace ---------------------------
// The first is from before workspaces and names none; the second names one
// that was local only. The question says neither that the first comes from
// there, nor nothing about the file that says nothing.
await importPanel.locator("button", { hasText: "Close" }).click();
await reset();
await st((files) => { window.__files = files; }, {
  "foxtrot.corelens": packageFile("Foxtrot site", false),
  "golf.corelens": packageFile("Golf site", false, { name: "Northwind Lab", localOnly: true, assistants: false }),
});
await page.locator("button", { hasText: /^Import projects$/ }).click();
await importPanel.waitFor();
await importPanel.locator('[data-action="bulk-import-run"]').click();
await question.waitFor();
await settle(page);
{
  const asked = await question.innerText();
  check("files of different origins: the question does not say the first comes from the workspace the second names",
    /do not all come from one workspace/.test(asked) && /Northwind Lab/.test(asked) && !/the first of them comes from/.test(asked), asked);
  check("it says that one file says nothing about where it belongs", /1 of the files was exported before workspaces/.test(asked), asked);
  check("and that the workspace chosen becomes local only, as one of them was", (await question.locator('[data-note="madeLocalOnly"]').count()) === 1, asked);
  await question.locator("button", { hasText: "Not now" }).click();
}

// --- This computer's own vault locked -----------------------------------------
// No passphrase of the file's can open anything then: what is asked for is
// the vault's own, there, and the import goes on from it.
await importPanel.locator("button", { hasText: "Close" }).click();
await reset();
await st((files) => { window.__files = files; window.__locked = true; }, {
  "hotel.corelens": packageFile("Hotel site", true),
  "india.corelens": packageFile("India site", true, undefined, []),
});
const unlock = async (region) => {
  await region.locator(".cv-keep-cred-form input[type=password]").fill("this-machines-phrase");
  await region.locator(".cv-keep-cred-form button", { hasText: "Unlock and import" }).click();
  await settle(page);
};
await page.locator("button", { hasText: /^Import projects$/ }).click();
await importPanel.waitFor();
{
  const listed = await importPanel.locator('[data-region="bulk-files"] li').allInnerTexts();
  check("only the file that holds a login is said to carry one, though both were exported with theirs", /Hotel site; carries/.test(listed.join("|")) && !/India site; carries/.test(listed.join("|")) && /1 file/.test(await importPanel.innerText()), listed.join(" | "));
}
await importPanel.locator('[data-field="bulk-passphrase"]').fill("the-right-phrase");
await importPanel.locator('[data-action="bulk-import-run"]').click();
await settle(page);
{
  const said = await importPanel.innerText();
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  check("with this computer's vault locked, the right passphrase is not refused and no other is asked for", !/Type another passphrase/.test(said) && /vault is locked/.test(said) && (await calls("import_vault")).length === 0, said);
  check("the projects can still be brought in without their logins", (await importPanel.locator('[data-action="bulk-import-without"]').count()) === 1, said);
  check("and the vault is unlocked there", (await importPanel.locator(".cv-keep-cred-form").count()) === 1, said);
  const wide = await importPanel.locator(".cv-keep-cred-form input[type=password]").evaluate((i) => Math.round(i.getBoundingClientRect().width));
  check("in a field of ordinary width", wide >= 200, String(wide));
}
if ((await importPanel.locator(".cv-keep-cred-form").count()) === 1) {
  await unlock(importPanel);
  check("after which the import goes on to the workspace, with the passphrase as typed", (await question.count()) === 1 && (await importPanel.locator('[role="alert"]').count()) === 0 && (await calls("import_vault")).at(-1)?.args.passphrase === "the-right-phrase", await importPanel.innerText());
  await question.locator("button", { hasText: "Not now" }).click();
}
await importPanel.locator("button", { hasText: "Close" }).click();

// The import of one file asks the same way.
await reset();
await st((files) => { window.__files = files; window.__locked = true; }, { "juliet.corelens": packageFile("Juliet site", true) });
await page.locator("button", { hasText: /^Import projects$/ }).click();
await question.waitFor();
await question.locator('[data-action="import-workspace-confirm"]').click();
const single = page.locator(".cv-import-vault");
await single.waitFor();
await single.locator('input[type="password"]').first().fill("the-right-phrase");
await single.locator("button", { hasText: /^Import credentials$/ }).click();
await settle(page);
check("one file with the vault locked: the vault is unlocked there too, and nothing is made before", (await single.locator(".cv-keep-cred-form").count()) === 1 && (await calls("save_project")).length === 0, await single.innerText());
if ((await single.locator(".cv-keep-cred-form").count()) === 1) {
  await unlock(single);
  check("after which the project comes in with its login", (await st(() => window.__cvStore.getState().meta?.name ?? null)) === "Juliet site (imported)" && (await calls("import_vault")).some((c) => !c.args.checkOnly), JSON.stringify(await calls("import_vault")));
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
