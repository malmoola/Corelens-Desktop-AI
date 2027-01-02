// Security hardening, driven through the real app with the Tauri bridge stubbed
// (Phase 7): structured inputs carry only what the backend declares,
// a refused start is shown as the backend words it, the vault opens
// from the system keychain when this machine keeps its key, and the
// credential use log, and errors in the page reaching the app's log.
// Invented names, documentation addresses, obviously fake secrets.
//
//     npm run dev            # in another terminal
//     node e2e/security.mjs
//     CPU=6 node e2e/security.mjs   # the same on a page slowed six times
import { chromium, settle, until, openSettingsSection, answerAsk } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
// A slowdown for the page, as on a busy machine or a dev server's first,
// uncached load: the checks wait for what they look at, not for a fixed time.
const CPU = Number(process.env.CPU ?? 1);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "security", name: "Security lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [{ id: "pr1", projectId: "security", objectKind: "node", objectId: "a", name: "Ping", kind: "icmp", target: "192.0.2.10", intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, enabled: true, maintenance: false, isPrimary: true, notes: "document only" }],
    pages: [{ id: "p1", name: "Core", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" }, edges: [],
      nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: "CORE-SW1", deviceType: "core-switch", tags: [], addresses: [{ id: "x", label: "Mgmt", address: "192.0.2.10", isPrimary: true }] } }] }],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
if (CPU > 1) await (await page.context().newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: CPU });
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__calls = [];
  window.__keychain = "opened";
  window.__kept = true;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      // Three kinds of row the list holds: an SSH host, a pinned certificate,
      // and an IPv6 host. Forgetting answers whether a row was removed.
      // A row the page cannot draw, for the render error below.
      if (cmd === "list_host_keys" && window.__brokenHostKeys) return Promise.resolve([null]);
      if (cmd === "list_host_keys") return Promise.resolve([
        { host: "192.0.2.10:22", fingerprint: "SHA256:fixture-ssh" },
        { host: "tls:192.0.2.10:443", fingerprint: "SHA256:fixture-tls" },
        { host: "[2001:db8::10]:22", fingerprint: "SHA256:fixture-v6" },
      ]);
      // A device API met for the first time: no login goes to it until approved.
      if (cmd === "api_certificates_waiting") return Promise.resolve(window.__waiting ?? []);
      if (cmd === "api_certificate_decide") {
        window.__waiting = (window.__waiting ?? []).filter((w) => w.host !== args.host);
        return Promise.resolve();
      }
      if (cmd === "forget_host_key") return Promise.resolve(args.host !== "192.0.2.10:22" ? args.host.startsWith("tls:192.0.2.10:443") || args.host === "[2001:db8::10]:22" : true);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "unlock_vault_from_keychain") return Promise.resolve(window.__keychain);
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: window.__keychain === "opened", credentials: 1, minimumPassphrase: 12, keptInKeychain: window.__kept });
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(null); }
      // As the backend answers: a project's logins inside it, none outside.
      if (cmd === "list_credentials") return Promise.resolve(!window.__open ? [] : [
        { id: "cred-ssh", label: "Read-only SSH", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false, forWorkspace: false },
        { id: "cred-shared", label: "Shared SNMP", kind: "snmp", username: "", detail: "", hasSecondSecret: false, forWorkspace: true },
      ]);
      // The open project is in a customer's workspace.
      if (cmd === "list_workspaces") return Promise.resolve({
        workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0 }, { id: "ws1", name: "Example Lab", createdMs: 1 }],
        placement: { [p.meta.id]: window.__unassigned ? "unassigned" : "ws1" },
      });
      if (cmd === "export_vault") return Promise.resolve({ salt: "fixture", items: args.ids.map((id) => ({ id, secretCiphertext: "fixture-ciphertext" })) });
      // A workspace's logins are sealed in Rust under the passphrase given.
      // Rust writes the sealed file where the save dialog pointed and
      // answers how many went; the sealed text never reaches the page.
      if (cmd === "export_workspace_vault") return args.vaultPassphrase === "fixture vault passphrase"
        ? Promise.resolve(1)
        : Promise.reject("That is not this vault's passphrase. Exporting a workspace's logins asks for it again, even while the vault is open.");
      if (cmd === "plugin:dialog|open") return Promise.resolve("/nowhere/example-lab-logins.json");
      if (cmd === "read_import") return Promise.resolve('{"format":"corelens-workspace-logins","version":1,"sealed":"Zml4dHVyZS1zZWFsZWQ="}');
      if (cmd === "import_workspace_vault") return args.passphrase === "fixture file passphrase"
        ? Promise.resolve({ count: 2, ids: { "cred-a": "cred-a", "cred-b": "cred-b" } })
        : Promise.reject("That passphrase does not open this file. It is the passphrase typed when the logins were exported, not this vault's.");
      if (cmd === "credentials_tried_in_turn") return Promise.resolve(window.__told ? 0 : 3);
      if (cmd === "credentials_tried_in_turn_settle") { window.__told = true; return Promise.resolve(null); }
      if (cmd === "save_credential") return Promise.resolve("cred-new");
      if (cmd === "remember_vault_key") { window.__kept = true; return Promise.resolve(null); }
      if (cmd === "forget_vault_key") { window.__kept = false; return Promise.resolve(null); }
      // The workspace's log: its logins' uses, from any of its projects.
      if (cmd === "list_credential_use" && args.workspace) return Promise.resolve(window.__wsLogCleared ? [] : [
        { credentialId: "cred-shared", label: "Shared SNMP", purpose: "Crawl", target: "EDGE-FW1 (192.0.2.40)", firstMs: 1756100000000, lastMs: 1756100000000, uses: 1 },
        { credentialId: "cred-shared", label: "Shared SNMP", purpose: "Credential test", target: "192.0.2.41", firstMs: 1756200000000, lastMs: 1756200000000, uses: 2 },
      ]);
      if (cmd === "clear_credential_use" && args.workspace) { window.__wsLogCleared = true; return Promise.resolve(2); }
      if (cmd === "list_credential_use") return Promise.resolve([
        { credentialId: "cred-ssh", label: "Read-only SSH", purpose: "Crawl", target: "CORE-SW1 (192.0.2.10)", firstMs: 1756000000000, lastMs: 1756000600000, uses: 3 },
        { credentialId: "cred-old", label: "Retired SNMP", purpose: "SNMP uptime check", target: "192.0.2.20", firstMs: 1755000000000, lastMs: 1755000000000, uses: 1 },
      ]);
      if (cmd === "export_credential_use" && args.workspace) return Promise.resolve(args.format === "csv" ? "credential_id,label,purpose,target\r\ncred-shared,Shared SNMP,Crawl,EDGE-FW1 (192.0.2.40)\r\n" : '[{"credentialId":"cred-shared"}]');
      if (cmd === "export_credential_use") return Promise.resolve(args.format === "csv" ? "credential_id,label,purpose,target\r\ncred-ssh,Read-only SSH,Crawl,CORE-SW1 (192.0.2.10)\r\n" : '[{"credentialId":"cred-ssh"}]');
      if (cmd === "pick_export_target") return Promise.resolve(window.__cancelSave ? null : { token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      if (cmd === "start_validation") return Promise.reject("Validation was started 10 times in the last minute, which is more than a person does. Wait 42 s and try again.");
      if (cmd === "save_project") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);
// Waits until `ok` holds and answers whether it did; the harness's hang
// guard is the only limit, so a slow machine is not a failure.
const holds = async (ok) => (await until(ok, (v) => v === true)) === true;
// The page has started once its start screen is drawn and it has asked
// the keychain; how long that takes depends on the machine and the dev
// server, so the checks below wait for it rather than for a fixed time.
await page.locator('[data-action="app-settings"]').waitFor();
await holds(async () => (await calls("unlock_vault_from_keychain")).length > 0);
// A second ask would come from the same start, so give it the time a
// start takes before counting.
await settle(page);

// ------------------------------------------------------------ keychain
check("the app asks the keychain once, at start", (await calls("unlock_vault_from_keychain")).length === 1);
// The vault's lock is one of the application's settings, on the start screen.
check("the start screen itself lists no saved credentials until Settings is pressed", (await page.locator(".cv-vault").count()) === 0);
await page.locator('[data-action="app-settings"]').click();
await openSettingsSection(page, "vault");
const keep = page.getByLabel("Open by itself on this computer");
check("an open vault offers to open by itself, and shows that it does", await holds(async () => (await keep.count()) === 1 && (await keep.isChecked())));
await keep.click();
await settle(page);
check("unticking forgets the kept key", (await calls("forget_vault_key")).length === 1 && !(await keep.isChecked()));
await keep.click();
await settle(page);
check("ticking keeps it again", (await calls("remember_vault_key")).length === 1 && (await keep.isChecked()));

// --------------------------------- nothing of a project on the start screen
// A saved login and a remembered host key each belong to a project. With no
// project open there is no list of either, no way to show a secret, and the
// backend is not even asked for them.
check("the start screen lists no saved login", (await page.locator(".cv-vault-table").count()) === 0 && !/Read-only SSH|reader/.test(await page.locator(".cv-vault").textContent()));
check("there is no way to show a saved secret", (await page.locator(".cv-eye").count()) === 0 && (await page.locator('[aria-label^="Show the secret"]').count()) === 0);
check("no host key is listed either", (await page.locator(".cv-hostkeys").count()) === 0 && (await calls("list_host_keys")).length === 0);
check("no login can be added from there", (await page.locator('[data-action="add-credential"]').count()) === 0);
check("it says that secrets are encrypted in the vault and its key can be kept in the system keychain", /encrypted in Corelens's vault; its key can be kept in the system keychain/.test(await page.locator('[data-region="logins-live-in-projects"]').textContent()));
check("and it says where logins are kept", /kept for the project they were typed into, or for every project of its workspace/.test(await page.locator('[data-region="logins-live-in-projects"]').textContent()));
check("no command that reads a secret back is ever called", (await calls("reveal_credential")).length === 0 && (await calls("assign_credential")).length === 0);

// --------------------------------------------- what the backend is sent
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator("button", { hasText: "Start checks" }).first().click();
await settle(page);
const sent = (await calls("start_validation")).at(-1)?.args.probes?.[0];
check("a probe is sent with the engine's fields only", sent && sent.target === "192.0.2.10" && !("notes" in sent) && !("is_primary" in sent) && !("isPrimary" in sent), JSON.stringify(sent));
// ------------------------------------------------------- rate limit
const shown = await page.locator(".cv-panel-message, [role=status], .cv-topbar").allTextContents();
check("a start the backend refuses for coming too often says why", shown.some((t) => /more than a person does\. Wait 42 s/.test(t)), JSON.stringify(shown).slice(0, 400));

// ------------------------------------------------------- the use log
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "credentials");
check("inside the project its logins are named, with no secret and no eye", (await page.locator('[data-region="project-credentials"] .cv-vault-table tr', { hasText: "Read-only SSH" }).count()) === 1 && (await page.locator(".cv-eye").count()) === 0 && !/Secret/.test(await page.locator('[data-region="project-credentials"] .cv-vault-table thead').textContent()));
// ------------------------------- logins kept for a whole workspace
// A login is the project's or every project of its workspace's. The choice
// is named, the workspace's logins are marked, the one export carries only
// those, and no secret is shown or sent anywhere here.
{
  const region = page.locator('[data-region="project-credentials"]');
  check("a workspace's login is marked as the workspace's, the project's as the project's",
    (await region.locator('tr', { hasText: "Shared SNMP" }).locator('[data-owner="workspace"]').count()) === 1 &&
    (await region.locator('tr', { hasText: "Read-only SSH" }).locator('[data-owner="project"]').count()) === 1);
  // The workspace's export asks a passphrase of its own, says what goes
  // and what earlier exports still hold, and is sealed in Rust.
  await region.locator('[data-action="workspace-vault-export"]').click();
  await settle(page);
  const note = await region.locator('[data-region="workspace-export-note"]').textContent();
  check("the workspace export says only the workspace's logins go, under a passphrase of its own", /Only the logins Example Lab keeps for all its projects go: no project's own login and nothing of another workspace/.test(note) && /not this vault's/.test(note), note);
  check("and that earlier exports of the whole vault or a project still hold them", /Earlier exports of the whole vault or of a project still hold these logins/.test(note), note);
  const save = region.locator('[data-action="workspace-vault-export-save"]');
  await region.locator('[data-field="export-passphrase"]').fill("fixture file passphrase");
  await region.locator('[data-field="export-passphrase-again"]').fill("fixture file passphrase");
  check("without this vault's passphrase typed again, nothing can be exported", await save.isDisabled() && /This vault.s passphrase, asked again/.test(await region.innerText()));
  await region.locator('[data-field="export-vault-passphrase"]').fill("fixture vault passphrase");
  await region.locator('[data-field="export-passphrase"]').fill("short");
  await region.locator('[data-field="export-passphrase-again"]').fill("short");
  check("a passphrase under the vault's minimum cannot export", await save.isDisabled());
  await region.locator('[data-field="export-passphrase"]').fill("fixture file passphrase");
  await region.locator('[data-field="export-passphrase-again"]').fill("fixture file passphrase, not the same");
  await save.click();
  await settle(page);
  check("two passphrases that differ export nothing", (await calls("export_workspace_vault")).length === 0 && /do not match/.test(await region.innerText()));
  await region.locator('[data-field="export-passphrase-again"]').fill("fixture file passphrase");
  // The save dialog cancelled: nothing is sealed, so nothing is exported or
  // said to be, and the form stays open with its passphrase.
  await page.evaluate(() => { window.__cancelSave = true; });
  await save.click();
  await settle(page);
  await page.evaluate(() => { window.__cancelSave = false; });
  check("a cancelled save dialog exports nothing", (await calls("pick_export_target")).length === 1 && (await calls("export_workspace_vault")).length === 0 && !/Exported/.test(await region.innerText()) && (await region.locator('[data-field="export-passphrase"]').count()) === 1);
  // A vault passphrase that is not this vault's: Rust refuses, the page
  // says so and the form stays open.
  await region.locator('[data-field="export-vault-passphrase"]').fill("not this vault's passphrase");
  await save.click();
  await settle(page);
  check("a wrong vault passphrase exports nothing and is said as Rust words it", /not this vault.s passphrase/.test(await region.innerText()) && !/Exported/.test(await region.innerText()) && (await region.locator('[data-field="export-vault-passphrase"]').count()) === 1);
  await region.locator('[data-field="export-vault-passphrase"]').fill("fixture vault passphrase");
  await save.click();
  await settle(page);
  const exported = (await calls("export_workspace_vault")).at(-1)?.args;
  check("the workspace export sends this vault's passphrase, the file's and the dialog's token alone, no login ids", JSON.stringify(exported) === '{"vaultPassphrase":"fixture vault passphrase","passphrase":"fixture file passphrase","token":"t1"}', JSON.stringify(exported));
  check("the page-side export of the vault's ciphertext is not used for it", (await calls("export_vault")).length === 0);
  check("the file is written by Rust under the workspace's name, never by the page", (await calls("save_export")).length === 0 && (await calls("pick_export_target")).at(-1)?.args.filename === "example-lab-logins.json");
  check("it says how many went, and the form closes", /Exported 1 login of the workspace\./.test(await region.innerText()) && (await region.locator('[data-field="export-passphrase"]').count()) === 0);

  // Importing a file of a workspace's logins into this project's workspace.
  await region.locator('[data-action="workspace-vault-import"]').click();
  await settle(page);
  check("importing says the logins become the workspace's", /becomes one of every project of Example Lab/.test(await region.locator('[data-region="workspace-vault-import-form"]').innerText()));
  const importSave = region.locator('[data-action="workspace-vault-import-save"]');
  check("nothing can be imported before a file is chosen", await importSave.isDisabled());
  await region.locator('[data-action="workspace-vault-choose"]').click();
  await settle(page);
  check("the chosen file is named", /File: example-lab-logins\.json/.test(await region.locator('[data-region="workspace-vault-file"]').textContent()));
  await region.locator('[data-field="import-passphrase"]').fill("not the file passphrase");
  await importSave.click();
  await settle(page);
  check("a wrong passphrase is said as Rust words it", /does not open this file/.test(await region.innerText()));
  await region.locator('[data-field="import-passphrase"]').fill("fixture file passphrase");
  await importSave.click();
  await settle(page);
  const imported = (await calls("import_workspace_vault")).at(-1)?.args;
  check("the file's text and its passphrase are sent to Rust", imported?.passphrase === "fixture file passphrase" && /corelens-workspace-logins/.test(imported?.contents ?? ""), JSON.stringify(imported));
  check("it says how many came in, and where", /Imported 2 logins into Example Lab\./.test(await region.innerText()) && (await region.locator('[data-region="workspace-vault-import-form"]').count()) === 0);
  await region.locator('[data-action="add-credential"]').click();
  await settle(page);
  const ownerSelect = region.locator('[data-field="login-owner"]');
  check("adding a login offers this project or every project of the workspace", (await ownerSelect.locator("option").allTextContents()).join("|") === "This project|Every project of Example Lab");
  await ownerSelect.selectOption("workspace");
  check("choosing the workspace says who can use it", /Every project of Example Lab, now and later/.test(await region.locator('[data-region="shared-with-workspace"]').textContent()));
  await region.locator(".cv-vault-add input").first().fill("Fixture login");
  await region.locator(".cv-vault-add input[type=password]").first().fill("PLAINTEXT-FIXTURE-0000");
  await region.locator(".cv-vault-add .cv-btn-start").click();
  await settle(page);
  check("it is saved for the workspace", (await calls("save_credential")).at(-1)?.args.credential.forWorkspace === true);
  // Replacing a workspace login for this project alone says it leaves the workspace first.
  await region.locator('tr', { hasText: "Shared SNMP" }).locator('[data-action="replace-credential"]').click();
  await settle(page);
  check("replacing a workspace's login starts as the workspace's, with no warning", (await ownerSelect.inputValue()) === "workspace" && (await region.locator('[data-region="moves-out-of-workspace"]').count()) === 0);
  await ownerSelect.selectOption("project");
  check("choosing this project says, before saving, that the login leaves the workspace", /takes it out of Example Lab/.test(await region.locator('[data-region="moves-out-of-workspace"]').textContent()));
  await region.locator(".cv-vault-add input[type=password]").first().fill("PLAINTEXT-FIXTURE-1111");
  await region.locator(".cv-vault-add .cv-btn-start").click();
  await settle(page);
  const moved = (await calls("save_credential")).at(-1)?.args.credential;
  check("and the save is for the project, over the same login", moved?.forWorkspace === false && moved?.id === "cred-shared", JSON.stringify(moved));
  check("no stored secret was shown on the page", !/PLAINTEXT-FIXTURE/.test(await page.locator("body").innerText()));
  // A project in Unassigned has no workspace to share with: no choice, no column.
  await page.evaluate(() => { window.__unassigned = true; });
  await page.locator(".cv-nav-item").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
  await settle(page);
  await openSettingsSection(page, "credentials");
  const region2 = page.locator('[data-region="project-credentials"]');
  await region2.locator('[data-action="add-credential"]').click();
  await settle(page);
  check("in Unassigned a login cannot be kept for a workspace", (await region2.locator('[data-field="login-owner"]').count()) === 0 && (await region2.locator('[data-owner]').count()) === 0 && (await region2.locator('[data-action="workspace-vault-export"]').count()) === 0 && (await region2.locator('[data-action="workspace-vault-import"]').count()) === 0);
  await region2.locator('[data-action="add-credential"]').click();
  await page.evaluate(() => { window.__unassigned = false; });
}
// Logins saved before new ones were kept to chosen devices: said once, with
// the choice to change them all.
{
  const notice = page.locator('[data-region="earlier-logins"]');
  check("the notice says how many earlier logins are tried in turn", /3 logins/.test(await notice.innerText()));
  await notice.locator('[data-action="earlier-logins-all"]').click();
  await settle(page);
  const said = (await calls("credentials_tried_in_turn_settle")).map((c) => c.args.only);
  check("one button keeps them all to chosen devices, and the notice goes", JSON.stringify(said) === "[true]" && (await notice.count()) === 0, JSON.stringify(said));
}
// A login may be kept to the devices it is chosen for.
{
  const tick = page.locator('[data-region="project-credentials"] .cv-vault-table tr', { hasText: "Read-only SSH" }).locator('[data-field="only-where-chosen"]');
  check("a saved login is tried in turn unless it is said otherwise", (await tick.count()) === 1 && !(await tick.isChecked()));
  await tick.click();
  await settle(page);
  const said = (await calls("credential_only_where_chosen")).at(-1)?.args;
  check("the tick keeps that login to where it is chosen", said?.id === "cred-ssh" && said?.only === true, JSON.stringify(said));
}
// Delete asks before it removes a saved login: one click used to remove it
// from the vault, with no question and no way back.
{
  const row = page.locator('[data-region="project-credentials"] .cv-vault-table tr', { hasText: "Read-only SSH" });
  await row.getByRole("button", { name: "Delete" }).click();
  const asked = await answerAsk(page, false);
  check("Delete on a saved login asks first, naming it", (await calls("delete_credential")).length === 0 && /Delete Read-only SSH\?/.test(asked ?? ""), asked ?? "no question");
  check("and keeping it removes nothing", (await calls("delete_credential")).length === 0 && (await row.getByRole("button", { name: "Delete" }).count()) === 1);
  await row.getByRole("button", { name: "Delete" }).click();
  await answerAsk(page, true);
  check("the second, explicit click is what deletes it", (await calls("delete_credential")).at(-1)?.args.id === "cred-ssh", JSON.stringify(await calls("delete_credential")));
}
check("and its host keys have a section of their own", (await page.locator('[data-region="project-hostkeys"]').count()) === 1);
// Forget names the row it is on. The row's id was cut at its first colon,
// so a pinned certificate's was asked for as host "tls" and an IPv6 host's
// as "[2001", nothing was removed, and the line said "Forgot".
{
  const before = (await calls("list_host_keys")).length;
  await openSettingsSection(page, "hostkeys");
  check("the host keys are read when their section is shown", (await calls("list_host_keys")).length === before + 1);
  const keys = page.locator('[data-region="project-hostkeys"]');
  for (const id of ["tls:192.0.2.10:443", "[2001:db8::10]:22"]) {
    await keys.locator("tr", { hasText: id }).getByRole("button").click();
    check(`Forget on ${id} asks first, naming it`, (await answerAsk(page, true) ?? "").includes(id));
    const asked = (await calls("forget_host_key")).at(-1)?.args;
    check(`Forget on ${id} asks for that row`, asked?.host === id, JSON.stringify(asked));
    check("and says so because it was removed", new RegExp(`Forgot ${id.replace(/[[\]]/g, "\\$&")}`).test(await keys.innerText()), (await keys.innerText()).slice(-160));
  }
  // Certificates that wait are shown by fingerprint, and only the button
  // pressed decides, about the certificate shown.
  check("nothing about waiting certificates while none waits", (await page.locator('[data-region="api-certificates"]').count()) === 0);
  const waits = (host, fingerprint) => ({ kind: "api", host, port: 443, certificate: { fingerprint, subject: "CN=fw1.example.net", issuer: "CN=fw1.example.net", validFrom: "2026-01-01 00:00 UTC", validUntil: "2030-01-01 00:00 UTC", expired: false } });
  await page.evaluate((w) => { window.__waiting = w; }, [waits("192.0.2.40", "aa".repeat(32)), waits("192.0.2.41", "bb".repeat(32))]);
  await openSettingsSection(page, "credentials");
  await openSettingsSection(page, "hostkeys");
  await settle(page);
  const waiting = page.locator('[data-region="api-certificates"]');
  check("a device API's first certificate is shown with its fingerprint", (await waiting.innerText().catch(() => "")).includes("aa".repeat(32)) && /No login was sent/.test(await waiting.innerText().catch(() => "")));
  check("showing it approves nothing", (await calls("api_certificate_decide")).length === 0);
  await waiting.locator('tr[data-host="192.0.2.40"] [data-action="api-certificate-approve"]').click();
  await settle(page);
  const yes = (await calls("api_certificate_decide")).at(-1)?.args;
  check("Approve names that address and the fingerprint shown", yes?.kind === "api" && yes?.host === "192.0.2.40" && yes?.port === 443 && yes?.fingerprint === "aa".repeat(32) && yes?.approve === true, JSON.stringify(yes));
  await waiting.locator('tr[data-host="192.0.2.41"] [data-action="api-certificate-refuse"]').click();
  await settle(page);
  const no = (await calls("api_certificate_decide")).at(-1)?.args;
  check("Do not approve says no for the other", no?.host === "192.0.2.41" && no?.approve === false, JSON.stringify(no));
  check("and neither waits any more", (await waiting.locator("tbody tr").count()) === 0);
  // A device an assistant asked for, met for the first time: its SSH key.
  await page.evaluate((w) => { window.__waiting = [w]; }, { kind: "ssh", host: "192.0.2.50", port: 22, certificate: { fingerprint: "SHA256:fixture", subject: "", issuer: "", validFrom: "", validUntil: "", expired: false } });
  await openSettingsSection(page, "credentials");
  await openSettingsSection(page, "hostkeys");
  await settle(page);
  check("a device's SSH key waits by its address and fingerprint", /192\.0\.2\.50\s/.test(await waiting.innerText()) && (await waiting.innerText()).includes("SHA256:fixture") && !/issued by/.test(await waiting.innerText()), await waiting.innerText());
  await waiting.locator('tr[data-host="192.0.2.50"] [data-action="api-certificate-approve"]').click();
  await settle(page);
  const ssh = (await calls("api_certificate_decide")).at(-1)?.args;
  check("and is approved as that device's own", ssh?.kind === "ssh" && ssh?.host === "192.0.2.50" && ssh?.port === 22 && ssh?.fingerprint === "SHA256:fixture" && ssh?.approve === true, JSON.stringify(ssh));
  // A row the backend did not find is not called forgotten.
  await page.evaluate(() => { const was = window.__TAURI_INTERNALS__.invoke; window.__TAURI_INTERNALS__.invoke = (cmd, args) => (cmd === "forget_host_key" ? Promise.resolve(false) : was(cmd, args)); });
  await keys.locator("tr", { hasText: "192.0.2.10:22" }).first().getByRole("button").click();
  await answerAsk(page, true);
  check("a row that was not removed is not said to be forgotten", !/Forgot 192\.0\.2\.10:22/.test(await keys.innerText()) && /Nothing was removed/.test(await keys.innerText()), (await keys.innerText()).slice(-160));
}
// Settings read again with the project back in its workspace.
await page.locator(".cv-nav-item").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "credentials");
await page.getByText("Where they were used").click();
await settle(page);
const log = page.locator(".cv-credential-use");
check("the use log lists where each credential went", (await log.locator("tr", { hasText: "CORE-SW1 (192.0.2.10)" }).count()) === 1 && /Crawl/.test(await log.textContent()));
check("a deleted credential is still named in the log", (await log.locator("td", { hasText: "Retired SNMP (deleted)" }).count()) === 1);
check("and it says the log stays on this machine", /never sent anywhere/.test(await log.textContent()));
check("the log opens on the project's own lines", (await calls("list_credential_use")).at(-1)?.args.workspace === false && (await log.locator('[data-region="use-log-scope"]').getAttribute("data-of")) === "project");
await log.locator('[data-field="use-log-credential"]').selectOption("cred-ssh");
await settle(page);
check("one credential's use can be picked out", (await calls("list_credential_use")).at(-1)?.args.credentialId === "cred-ssh");
const savesBefore = (await calls("save_export")).length;
await log.locator('[data-action="credential-use-export-csv"]').click();
await settle(page);
await log.locator('[data-action="credential-use-export-json"]').click();
await settle(page);
check("the use log is exported as CSV and as JSON", JSON.stringify((await calls("export_credential_use")).map((c) => c.args.format)) === '["csv","json"]' && (await calls("save_export")).length === savesBefore + 2);
const useFiles = (await calls("pick_export_target")).map((c) => c.args.filename).slice(-2);
check("each under the project's name, with its own extension", /-credential-use-[\d-]{17}\.csv$/.test(useFiles[0] ?? "") && /-credential-use-[\d-]{17}\.json$/.test(useFiles[1] ?? ""), JSON.stringify(useFiles));
check("what is saved is what Corelens exported", Buffer.from(String((await calls("save_export")).at(-2)?.args.contentsB64 ?? ""), "base64").toString("utf8").startsWith("credential_id,label"));
check("the project's export is the project's log", (await calls("export_credential_use")).every((c) => c.args.workspace === false));
// The workspace's log: every use of a login the workspace shares.
check("the log can be shown for the workspace, by name", (await log.locator('[data-field="use-log-of"] option', { hasText: "Workspace Example Lab" }).count()) === 1);
await log.locator('[data-field="use-log-of"]').selectOption("workspace");
await settle(page);
const wsAsk = (await calls("list_credential_use")).at(-1)?.args;
check("choosing it asks for the workspace's log, every login", wsAsk?.workspace === true && wsAsk?.credentialId === null, JSON.stringify(wsAsk));
check("which lists the workspace login's uses from elsewhere, and says whose log it is",
  (await log.locator("tr", { hasText: "EDGE-FW1 (192.0.2.40)" }).count()) === 1 && (await log.locator("tr", { hasText: "192.0.2.41" }).count()) === 1
  && (await log.locator("tr", { hasText: "CORE-SW1" }).count()) === 0 && /Example Lab's/.test(await log.locator('[data-region="use-log-scope"]').innerText()));
check("its credential list offers only the workspace's logins",
  JSON.stringify(await log.locator('[data-field="use-log-credential"] option').allInnerTexts()) === '["All","Shared SNMP"]', JSON.stringify(await log.locator('[data-field="use-log-credential"] option').allInnerTexts()));
await log.locator('[data-field="use-log-credential"]').selectOption("cred-shared");
await settle(page);
check("and one of them can be picked out, still in the workspace's log", (await calls("list_credential_use")).at(-1)?.args.workspace === true && (await calls("list_credential_use")).at(-1)?.args.credentialId === "cred-shared");
await log.locator('[data-action="credential-use-export-csv"]').click();
await settle(page);
check("the workspace's log is exported as the workspace's, under its name",
  (await calls("export_credential_use")).at(-1)?.args.workspace === true && /^example-lab-workspace-credential-use-[\d-]{17}\.csv$/.test((await calls("pick_export_target")).at(-1)?.args.filename ?? ""),
  JSON.stringify((await calls("pick_export_target")).at(-1)?.args));
check("what is saved is the workspace's lines, and no secret", /EDGE-FW1/.test(Buffer.from(String((await calls("save_export")).at(-1)?.args.contentsB64 ?? ""), "base64").toString("utf8")));
await log.locator('[data-action="credential-use-clear"]').click();
check("Clear on the use log asks first", (await calls("clear_credential_use")).length === 0 && /use log/.test(await answerAsk(page, true) ?? ""));
check("Clear in the workspace's view clears the workspace's log", (await calls("clear_credential_use")).at(-1)?.args.workspace === true);
await log.locator('[data-field="use-log-of"]').selectOption("project");
await settle(page);
check("back to the project, the project's log is asked for again", (await calls("list_credential_use")).at(-1)?.args.workspace === false && (await log.locator("tr", { hasText: "CORE-SW1 (192.0.2.10)" }).count()) === 1);

// ------------------------------------------- errors reach the app's log
// A part that fails to render, a promise nobody handled and an exception
// nothing caught are each sent once, with the error's kind and stack; a
// refusal's text is not sent at all.
{
  await openSettingsSection(page, "hostkeys");
  await page.evaluate(() => { window.__brokenHostKeys = true; });
  await page.locator('[data-region="project-hostkeys"] tr', { hasText: "192.0.2.10:22" }).first().getByRole("button").click();
  await answerAsk(page, true);
  const rendered = await calls("log_client_error");
  check("a part that fails to render is reported once, under its name", rendered.length === 1 && rendered[0].args.error.where === "The tools" && rendered[0].args.error.kind === "TypeError" && /HostKeySettings/.test(rendered[0].args.error.stack), JSON.stringify(rendered).slice(0, 400));
  check("with exactly the fields the backend declares", rendered.length === 1 && Object.keys(rendered[0].args).join() === "error" && Object.keys(rendered[0].args.error).sort().join() === "kind,message,stack,where", JSON.stringify(rendered[0]?.args).slice(0, 200));
  check("and the rest of the app says what stopped", /The tools stopped working/.test(await page.locator(".cv-boundary").first().innerText()));
  await page.evaluate(() => { void Promise.reject(new RangeError("fixture rejection")); });
  await settle(page);
  const rejected = (await calls("log_client_error")).slice(1);
  check("a promise nobody handled is reported once", rejected.length === 1 && rejected[0].args.error.where === "promise" && rejected[0].args.error.kind === "RangeError" && rejected[0].args.error.message === "fixture rejection", JSON.stringify(rejected).slice(0, 400));
  await page.evaluate(() => { setTimeout(() => { throw new SyntaxError("fixture uncaught"); }, 0); });
  await page.evaluate(() => { void Promise.reject("Could not log in to CORE-SW1 (192.0.2.10)"); });
  await settle(page);
  const later = (await calls("log_client_error")).slice(2).map((c) => c.args.error);
  check("an exception nothing caught is reported from the window", later.some((e) => e.where === "window" && e.kind === "SyntaxError" && e.message === "fixture uncaught"), JSON.stringify(later).slice(0, 400));
  check("a refusal's text, which names what it was about, is not sent", later.some((e) => e.where === "promise" && e.kind === "string" && e.message === "") && !JSON.stringify(later).includes("CORE-SW1"), JSON.stringify(later).slice(0, 400));
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
