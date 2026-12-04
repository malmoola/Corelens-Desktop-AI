// Security hardening, driven through the real app with the Tauri bridge stubbed
// (Phase 7): structured inputs carry only what the backend declares,
// a refused start is shown as the backend words it, the vault opens
// from the system keychain when this machine keeps its key, and the
// credential use log, and errors in the page reaching the app's log.
// Invented names, documentation addresses, obviously fake secrets.
//
//     npm run dev            # in another terminal
//     node e2e/security.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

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
      if (cmd === "forget_host_key") return Promise.resolve(args.host !== "192.0.2.10:22" ? args.host.startsWith("tls:192.0.2.10:443") || args.host === "[2001:db8::10]:22" : true);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "unlock_vault_from_keychain") return Promise.resolve(window.__keychain);
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: window.__keychain === "opened", credentials: 1, minimumPassphrase: 12, keptInKeychain: window.__kept });
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(null); }
      // As the backend answers: a project's logins inside it, none outside.
      if (cmd === "list_credentials") return Promise.resolve(!window.__open ? [] : [{ id: "cred-ssh", label: "Read-only SSH", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false }]);
      if (cmd === "remember_vault_key") { window.__kept = true; return Promise.resolve(null); }
      if (cmd === "forget_vault_key") { window.__kept = false; return Promise.resolve(null); }
      if (cmd === "list_credential_use") return Promise.resolve([
        { credentialId: "cred-ssh", label: "Read-only SSH", purpose: "Crawl", target: "CORE-SW1 (192.0.2.10)", firstMs: 1756000000000, lastMs: 1756000600000, uses: 3 },
        { credentialId: "cred-old", label: "Retired SNMP", purpose: "SNMP uptime check", target: "192.0.2.20", firstMs: 1755000000000, lastMs: 1755000000000, uses: 1 },
      ]);
      if (cmd === "export_credential_use") return Promise.resolve(args.format === "csv" ? "credential_id,label,purpose,target\r\ncred-ssh,Read-only SSH,Crawl,CORE-SW1 (192.0.2.10)\r\n" : '[{"credentialId":"cred-ssh"}]');
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      if (cmd === "start_validation") return Promise.reject("Validation was started 10 times in the last minute, which is more than a person does. Wait 42 s and try again.");
      if (cmd === "save_project") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.waitForTimeout(600);
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

// ------------------------------------------------------------ keychain
check("the app asks the keychain once, at start", (await calls("unlock_vault_from_keychain")).length === 1);
// The vault's lock is one of the application's settings, on the start screen.
check("the start screen itself lists no saved credentials until Settings is pressed", (await page.locator(".cv-vault").count()) === 0);
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(400);
const keep = page.getByLabel("Open by itself on this computer");
check("an open vault offers to open by itself, and shows that it does", (await keep.count()) === 1 && (await keep.isChecked()));
await keep.click();
await page.waitForTimeout(400);
check("unticking forgets the kept key", (await calls("forget_vault_key")).length === 1 && !(await keep.isChecked()));
await keep.click();
await page.waitForTimeout(400);
check("ticking keeps it again", (await calls("remember_vault_key")).length === 1 && (await keep.isChecked()));

// --------------------------------- nothing of a project on the start screen
// A saved login and a remembered host key each belong to a project. With no
// project open there is no list of either, no way to show a secret, and the
// backend is not even asked for them.
check("the start screen lists no saved login", (await page.locator(".cv-vault-table").count()) === 0 && !/Read-only SSH|reader/.test(await page.locator(".cv-vault").textContent()));
check("there is no way to show a saved secret", (await page.locator(".cv-eye").count()) === 0 && (await page.locator('[aria-label^="Show the secret"]').count()) === 0);
check("no host key is listed either", (await page.locator(".cv-hostkeys").count()) === 0 && (await calls("list_host_keys")).length === 0);
check("no login can be added from there", (await page.locator('[data-action="add-credential"]').count()) === 0);
check("and it says where logins are kept", /kept inside the project/.test(await page.locator('[data-region="logins-live-in-projects"]').textContent()));
check("no command that reads a secret back is ever called", (await calls("reveal_credential")).length === 0 && (await calls("assign_credential")).length === 0);

// --------------------------------------------- what the backend is sent
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(300);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(800);
await page.locator("button", { hasText: "Start checks" }).first().click();
await page.waitForTimeout(500);
const sent = (await calls("start_validation")).at(-1)?.args.probes?.[0];
check("a probe is sent with the engine's fields only", sent && sent.target === "192.0.2.10" && !("notes" in sent) && !("is_primary" in sent) && !("isPrimary" in sent), JSON.stringify(sent));
// ------------------------------------------------------- rate limit
const shown = await page.locator(".cv-panel-message, [role=status], .cv-topbar").allTextContents();
check("a start the backend refuses for coming too often says why", shown.some((t) => /more than a person does\. Wait 42 s/.test(t)), JSON.stringify(shown).slice(0, 400));

// ------------------------------------------------------- the use log
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await page.waitForTimeout(500);
check("inside the project its logins are named, with no secret and no eye", (await page.locator('[data-region="project-credentials"] .cv-vault-table tr', { hasText: "Read-only SSH" }).count()) === 1 && (await page.locator(".cv-eye").count()) === 0 && !/Secret/.test(await page.locator('[data-region="project-credentials"] .cv-vault-table thead').textContent()));
// Delete asks before it removes a saved login: one click used to remove it
// from the vault, with no question and no way back.
{
  const row = page.locator('[data-region="project-credentials"] .cv-vault-table tr', { hasText: "Read-only SSH" });
  await row.getByRole("button", { name: "Delete" }).click();
  await page.waitForTimeout(300);
  check("Delete on a saved login asks first, naming it", (await calls("delete_credential")).length === 0 && /Delete Read-only SSH\?/.test(await row.innerText()), await row.innerText());
  await row.getByRole("button", { name: "Keep it" }).click();
  await page.waitForTimeout(200);
  check("and keeping it removes nothing", (await calls("delete_credential")).length === 0 && (await row.getByRole("button", { name: "Delete" }).count()) === 1);
  await row.getByRole("button", { name: "Delete" }).click();
  await row.getByRole("button", { name: "Delete it" }).click();
  await page.waitForTimeout(300);
  check("the second, explicit click is what deletes it", (await calls("delete_credential")).at(-1)?.args.id === "cred-ssh", JSON.stringify(await calls("delete_credential")));
}
check("and its host keys have a section of their own", (await page.locator('[data-region="project-hostkeys"]').count()) === 1 && (await calls("list_host_keys")).length >= 1);
// Forget names the row it is on. The row's id was cut at its first colon,
// so a pinned certificate's was asked for as host "tls" and an IPv6 host's
// as "[2001", nothing was removed, and the line said "Forgot".
{
  const keys = page.locator('[data-region="project-hostkeys"]');
  for (const id of ["tls:192.0.2.10:443", "[2001:db8::10]:22"]) {
    await keys.locator("tr", { hasText: id }).getByRole("button").click();
    await page.waitForTimeout(300);
    const asked = (await calls("forget_host_key")).at(-1)?.args;
    check(`Forget on ${id} asks for that row`, asked?.host === id, JSON.stringify(asked));
    check("and says so because it was removed", new RegExp(`Forgot ${id.replace(/[[\]]/g, "\\$&")}`).test(await keys.innerText()), (await keys.innerText()).slice(-160));
  }
  // A row the backend did not find is not called forgotten.
  await page.evaluate(() => { const was = window.__TAURI_INTERNALS__.invoke; window.__TAURI_INTERNALS__.invoke = (cmd, args) => (cmd === "forget_host_key" ? Promise.resolve(false) : was(cmd, args)); });
  await keys.locator("tr", { hasText: "192.0.2.10:22" }).first().getByRole("button").click();
  await page.waitForTimeout(300);
  check("a row that was not removed is not said to be forgotten", !/Forgot 192\.0\.2\.10:22/.test(await keys.innerText()) && /Nothing was removed/.test(await keys.innerText()), (await keys.innerText()).slice(-160));
}
await page.getByText("Where they were used").click();
await page.waitForTimeout(400);
const log = page.locator(".cv-credential-use");
check("the use log lists where each credential went", (await log.locator("tr", { hasText: "CORE-SW1 (192.0.2.10)" }).count()) === 1 && /Crawl/.test(await log.textContent()));
check("a deleted credential is still named in the log", (await log.locator("td", { hasText: "Retired SNMP (deleted)" }).count()) === 1);
check("and it says the log stays on this machine", /never sent anywhere/.test(await log.textContent()));
await log.locator("select").selectOption("cred-ssh");
await page.waitForTimeout(300);
check("one credential's use can be picked out", (await calls("list_credential_use")).at(-1)?.args.credentialId === "cred-ssh");
await log.locator('[data-action="credential-use-export-csv"]').click();
await page.waitForTimeout(300);
await log.locator('[data-action="credential-use-export-json"]').click();
await page.waitForTimeout(300);
check("the use log is exported as CSV and as JSON", JSON.stringify((await calls("export_credential_use")).map((c) => c.args.format)) === '["csv","json"]' && (await calls("save_export")).length === 2);
const useFiles = (await calls("pick_export_target")).map((c) => c.args.filename);
check("each under the project's name, with its own extension", /-credential-use\.csv$/.test(useFiles[0] ?? "") && /-credential-use\.json$/.test(useFiles[1] ?? ""), JSON.stringify(useFiles));
check("what is saved is what Corelens exported", Buffer.from(String((await calls("save_export"))[0]?.args.contentsB64 ?? ""), "base64").toString("utf8").startsWith("credential_id,label"));

// ------------------------------------------- errors reach the app's log
// A part that fails to render, a promise nobody handled and an exception
// nothing caught are each sent once, with the error's kind and stack; a
// refusal's text is not sent at all.
{
  await page.evaluate(() => { window.__brokenHostKeys = true; });
  await page.locator('[data-region="project-hostkeys"] tr', { hasText: "192.0.2.10:22" }).first().getByRole("button").click();
  await page.waitForTimeout(1000);
  const rendered = await calls("log_client_error");
  check("a part that fails to render is reported once, under its name", rendered.length === 1 && rendered[0].args.error.where === "The tools" && rendered[0].args.error.kind === "TypeError" && /HostKeySettings/.test(rendered[0].args.error.stack), JSON.stringify(rendered).slice(0, 400));
  check("with exactly the fields the backend declares", rendered.length === 1 && Object.keys(rendered[0].args).join() === "error" && Object.keys(rendered[0].args.error).sort().join() === "kind,message,stack,where", JSON.stringify(rendered[0]?.args).slice(0, 200));
  check("and the rest of the app says what stopped", /The tools stopped working/.test(await page.locator(".cv-boundary").first().innerText()));
  await page.evaluate(() => { void Promise.reject(new RangeError("fixture rejection")); });
  await page.waitForTimeout(800);
  const rejected = (await calls("log_client_error")).slice(1);
  check("a promise nobody handled is reported once", rejected.length === 1 && rejected[0].args.error.where === "promise" && rejected[0].args.error.kind === "RangeError" && rejected[0].args.error.message === "fixture rejection", JSON.stringify(rejected).slice(0, 400));
  await page.evaluate(() => { setTimeout(() => { throw new SyntaxError("fixture uncaught"); }, 0); });
  await page.evaluate(() => { void Promise.reject("Could not log in to CORE-SW1 (192.0.2.10)"); });
  await page.waitForTimeout(800);
  const later = (await calls("log_client_error")).slice(2).map((c) => c.args.error);
  check("an exception nothing caught is reported from the window", later.some((e) => e.where === "window" && e.kind === "SyntaxError" && e.message === "fixture uncaught"), JSON.stringify(later).slice(0, 400));
  check("a refusal's text, which names what it was about, is not sent", later.some((e) => e.where === "promise" && e.kind === "string" && e.message === "") && !JSON.stringify(later).includes("CORE-SW1"), JSON.stringify(later).slice(0, 400));
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
