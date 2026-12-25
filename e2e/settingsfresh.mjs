// What Settings says is what holds now: each section reads its list when it
// is shown, a login gone with the vault is not waited for, a refusal is said
// where the thing was typed, a chain nobody signed yet is told from a broken
// one and signed on request, local only says which provider comes back, and
// About names every kind of request the application can make. The stub
// answers as Rust does, from a state the page's own calls change. Invented
// names and documentation addresses only.
import { chromium, settle, answerAsk, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1766600000000;
const KEY = "3f".repeat(32);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "fresh", name: "Example fresh", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {}, credentialDefaults: { ssh: "cred-ssh" } },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p, now, key }) => {
  window.__calls = [];
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  // What the backend holds.
  const b = window.__backend = {
    vault: false,
    records: [],
    hostKeys: [],
    logins: [{ id: "cred-ssh", label: "This project (SSH)", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false, forWorkspace: false }],
    settings: { welcomeSeen: "1", sftpHost: "files.example.net", sftpCredentialId: "cred-sftp-gone" },
    signed: false,
    missing: false,
    locked: false,
    localOnly: false,
    provider: "anthropic",
    context: 32768,
    // The addresses kept for Ollama, and the one local only sets aside.
    ollama: "http://192.0.2.10:11434",
    ollamaAside: null,
    licence: { kind: "malformed", message: "This is not a readable Corelens licence file: it is not the expected JSON (expected value at line 1 column 1).", expiry: null },
  };
  const note = (kind, chain = "app") => b.records.push({ chain, projectId: null, project: null, seq: b.records.length + 1, atMs: now, kind, actor: "the engineer", devices: [], body: {} });
  const ai = () => ({
    localOnly: b.localOnly, localOnlyApp: b.localOnly, chatEnabled: true, agreed: true, provider: b.localOnly ? "ollama" : b.provider, providerAfter: b.localOnly && b.provider !== "ollama" ? b.provider : null,
    models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3", local: "example/model-a" },
    openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: b.ollama ?? "http://localhost:11434",
    contextTokens: { ollama: b.context, local: 32768 }, localBaseUrl: "http://localhost:1234/v1",
    maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10,
    keys: { anthropic: true, openai: false }, mayChange: { anthropic: true, openai: true, ollama: false, snowflake: true, local: false },
  });
  const chain = (name, records, signed) => ({
    name, records, ok: signed, chain: { chain: name, checked: records, head: [records, "00"], broken: null, erased: [], pruned: null },
    problem: signed ? null : { kind: "noSignedCheckpoint" }, ...(signed ? {} : { unsigned: b.missing ? "missing" : "notYet" }),
    ...(signed && b.fromHere && name !== "app" ? { signedFrom: { seq: records, atMs: now } } : {}),
    lastSigned: signed ? { headSeq: records, atMs: now, reason: "asked for", fingerprint: key } : null,
    checkpoints: signed ? 1 : 0, pinnedCheckpoints: signed ? 1 : 0, unsignedAfter: signed ? 0 : records, owed: [], keyChanges: [],
  });
  const verdict = () => ({ pinned: [key], pinnedIsCurrent: true, currentKey: key, chains: [chain("project:fresh", 12, b.signed), chain("app", 3, true)] });
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(); }
      if (cmd === "get_settings") return Promise.resolve({ ...b.settings });
      if (cmd === "set_setting") { if (args.value === null) delete b.settings[args.key]; else b.settings[args.key] = args.value; return Promise.resolve(); }
      if (cmd === "app_info") return Promise.resolve({ version: "2.32.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "vault_status") return Promise.resolve({ exists: b.vault, unlocked: b.vault && !b.locked, credentials: window.__open ? b.logins.length : 0, allCredentials: 3, unownedCredentials: 0, managerConnections: 2, merakiKey: true, minimumPassphrase: 12, keptInKeychain: false });
      if (cmd === "create_vault") { b.vault = true; note("signing_key"); note("local_only"); note("credential.used"); return Promise.resolve(); }
      if (cmd === "discard_vault") { b.vault = false; b.logins = []; return Promise.resolve(3); }
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }, { id: "ws1", name: "Example Lab", createdMs: 1, unassigned: false }], placement: { fresh: "ws1" } });
      if (cmd === "list_credentials") return window.__listFails ? Promise.reject("the database could not be read") : Promise.resolve(window.__open ? b.logins : []);
      if (cmd === "ssh_test_credential") { b.hostKeys = [{ host: "192.0.2.10:22", fingerprint: "SHA256:fixturefixturefixture" }]; return Promise.resolve({ outcome: "reached", detail: "", millis: 40 }); }
      if (cmd === "list_host_keys") return Promise.resolve(b.hostKeys);
      if (cmd === "audit_records") return Promise.resolve({ records: [...b.records].reverse(), matching: b.records.length, total: b.records.length, kinds: [...new Set(b.records.map((r) => r.kind))], devices: [] });
      if (cmd === "audit_verify") return Promise.resolve(verdict());
      if (cmd === "audit_sign") { if (b.locked) return Promise.reject("The vault is locked, so nothing can be signed: the signing key opens with it. Unlock it, then press Sign now again."); b.signed = true; return Promise.resolve(verdict()); }
      if (cmd === "audit_sign_from_here") { b.signed = true; b.fromHere = true; return Promise.resolve(verdict()); }
      if (cmd === "forward_status") return Promise.resolve({ configured: false, enabled: false, host: "", port: 6514, transport: "tls", caPem: null, optedInMs: null, sentSeq: 0, headSeq: 0, pending: 0, lastSentMs: null, lastError: null, lastErrorMs: null, offReason: null });
      if (cmd === "advisories_settings") return Promise.resolve({ cisco: true, nvd: true, kev: true, paloAlto: true, ciscoClientId: false, ciscoClientSecret: false, nvdKey: false, localOnly: b.localOnly });
      if (cmd === "ai_settings") return Promise.resolve(ai());
      if (cmd === "ai_setting_set") {
        if (args.key === "aiLocalOnly") {
          b.localOnly = args.value === "1";
          if (b.localOnly) { b.ollamaAside = b.ollama; b.ollama = null; }
          else { b.ollama ??= b.ollamaAside; b.ollamaAside = null; }
        }
        if (args.key === "aiOllamaBaseUrl") {
          if (b.localOnly && args.value && !/\/\/localhost[:/]/.test(args.value)) return Promise.reject("Local only is on for every workspace, so Ollama's address must be this computer (localhost, 127.0.0.1 or ::1).");
          b.ollama = args.value?.trim() || null;
        }
        if (args.key === "aiContext.ollama") {
          const n = Number(args.value);
          if (!Number.isInteger(n) || n < 2048 || n > 1048576) return Promise.reject("A context length is a whole number of tokens from 2048 to 1048576, such as 32768.");
          b.context = n;
        }
        return Promise.resolve(ai());
      }
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: b.localOnly, listening: false, error: null, executable: "corelens-desktop-ai", setups: [] });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "licence_status") return Promise.resolve({ state: "trial", readOnly: false, daysLeft: 9, trialEnds: "2027-01-03", customer: null, licenceId: null, expiry: null, seats: null, features: [], problem: null, problemKind: null, problemExpiry: null, requestCode: "0ABCD-EFGHJ-KMNPQ-RSTVW-XYZ01-23", machineProblem: null, clockBack: false });
      if (cmd === "licence_load") return Promise.reject(b.licence);
      if (cmd === "meraki_app_key") return Promise.resolve({ set: b.vault, label: "Meraki Dashboard API key", movedFrom: null });
      if (cmd === "check_vault_passphrase") return args.passphrase === "fixture vault passphrase" ? Promise.resolve() : Promise.reject("That is not this vault's passphrase. Exporting a workspace's logins asks for it again, even while the vault is open.");
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "export_workspace_vault") return args.vaultPassphrase === "fixture vault passphrase" ? Promise.resolve(1) : Promise.reject("That is not this vault's passphrase. Exporting a workspace's logins asks for it again, even while the vault is open.");
      if (cmd === "plugin:dialog|open") return Promise.resolve("/nowhere/example-lab-logins.json");
      if (cmd === "read_import") return Promise.resolve('{"format":"corelens-workspace-logins","version":1,"sealed":"Zml4dHVyZQ=="}');
      if (cmd === "import_workspace_vault") return args.passphrase === "fixture file passphrase" ? Promise.resolve({ count: 1, ids: {}, already: 2, differ: ["Example cores"], beside: ["Example edge"] }) : Promise.reject("That passphrase does not open this file. It is the passphrase typed when the logins were exported, not this vault's.");
      return Promise.resolve([]);
    },
  };
}, { p: project, now: NOW, key: KEY });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const shot = async (name) => { if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }); };
const settings = page.locator('[data-action="app-settings"]');
// A control that is not there fails its own part and not the ones after it.
page.setDefaultTimeout(8000);
const part = async (name, steps) => {
  try {
    await steps();
  } catch (e) {
    check(name, false, String(e).split("\n")[0]);
    if (await page.locator('[data-region="ask"]').count()) await answerAsk(page, false);
  }
};

// ------------------------------------------- a list read when it is shown
await settings.click();
await settle(page);
await openSettingsSection(page, "merakikey");
check("before there is a vault no Meraki key is set", /No key is set/.test(await page.locator('[data-hint="meraki-key-state"]').innerText()));
await openSettingsSection(page, "vault");
await part("a vault can be made", async () => {
  const vault = page.locator('[data-region="machine-vault"]');
  await vault.locator('input[type="password"]').nth(0).fill("abcde");
  await settle(page);
  check("a passphrase that is too short says how much more, beside the button that is off", /7 more characters/.test(await vault.innerText()) && (await vault.locator(".cv-btn-start").isDisabled()), (await vault.innerText()).slice(-200));
  await vault.locator('input[type="password"]').nth(0).fill("fixture vault passphrase");
  await vault.locator('input[type="password"]').nth(1).fill("another passphrase");
  await settle(page);
  check("and two that differ say so before anything is pressed", /do not match/.test(await vault.innerText()));
  await vault.locator('input[type="password"]').nth(1).fill("fixture vault passphrase");
  await vault.locator(".cv-btn-start").click();
  await settle(page);
});
await openSettingsSection(page, "audit");
const audit = page.locator('[data-region="audit"]');
check("Audit lists the records made since Settings was opened", /3 records match, of 3/.test(await audit.locator('[data-hint="audit-count"]').innerText().catch(() => "")), await audit.locator('[data-hint="audit-count"]').innerText().catch(() => "no count"));
check("and can export them", await audit.locator('[data-action="audit-export-csv"]').isEnabled());
await part("record kinds", async () => {
  // The kinds are named in words, in the list and in the filter.
  const listed = await audit.locator('[data-region="audit-records"]').innerText().catch(() => "");
  const offered = (await audit.locator('[data-field="audit-kind"] option').allInnerTexts()).join(" | ");
  check("a record's kind is said in words", /Signing key made/.test(listed) && /Saved login used/.test(listed) && !/signing_key|credential\.used|local_only/.test(listed), listed.slice(0, 300));
  check("and so is it in the filter", /Signing key made/.test(offered) && !/signing_key/.test(offered), offered);
});
await openSettingsSection(page, "merakikey");
check("the Meraki key set meanwhile is shown when its section is", /^Set:/.test(await page.locator('[data-hint="meraki-key-state"]').innerText()));
await part("the Meraki key's one place", async () => {
  const words = await page.locator('[data-region="meraki-key"]').innerText();
  await page.locator('[data-action="meraki-key-forget"]').click();
  const ask = await answerAsk(page, false);
  check("the Meraki key is said to be kept in one place, the vault", /in the vault/.test(words) && /from the vault/.test(ask ?? "") && !/keychain/.test(`${words} ${ask}`), `${words} // ${ask}`);
});

// ------------------------------------------- a file that is no licence
await openSettingsSection(page, "licence");
await page.locator('[data-action="licence-load"]').click();
await settle(page);
await part("a file that is no licence", async () => {
  const said = await page.locator('[data-field="licence-said"]').innerText();
  check("a file that is no licence is refused in plain words, once", /is not a Corelens licence file/.test(said) && /your supplier sent/.test(said) && !/JSON|expected value|readable/.test(said) && (said.match(/licence file/g) ?? []).length <= 2, said);
});

// ------------------------------------------- AI: local only, context length
await openSettingsSection(page, "ai");
await part("AI's local only and context length", async () => {
  const ai = page.locator('[data-region="ai"]');
  const box = ai.locator('[data-field="ai-local-only"]');
  await box.click();
  await settle(page);
  check("local only runs the chat on Ollama", (await ai.locator('[data-field="ai-provider"]').inputValue()) === "ollama");
  const line = await ai.locator('[data-hint="ai-provider-after"]').innerText().catch(() => "");
  check("and says that the provider chosen comes back", /Anthropic/.test(line) && /when local only is off/.test(line), line);
  await openSettingsSection(page, "advisories");
  check("Known advisories knows local only was turned on since", (await page.locator('[data-hint="advisories-local-only"]').count()) === 1);
  await openSettingsSection(page, "ai");
  await box.click();
  await settle(page);
  check("turned off, the earlier provider is there and the line is gone", (await ai.locator('[data-field="ai-provider"]').inputValue()) === "anthropic" && (await ai.locator('[data-hint="ai-provider-after"]').count()) === 0);
  await openSettingsSection(page, "advisories");
  check("and so does Known advisories", (await page.locator('[data-hint="advisories-local-only"]').count()) === 0);
  await openSettingsSection(page, "ai");

  await ai.locator('[data-field="ai-provider-shown"]').selectOption("ollama");
  await settle(page);
  const context = ai.locator('[data-field="ai-context-ollama"]');
  await context.fill("0");
  await context.press("Tab");
  await settle(page);
  const near = await context.evaluate((el) => {
    const said = el.closest('[data-region="ai-providers"]').querySelector('[role="alert"]');
    if (!said) return null;
    const a = el.getBoundingClientRect(), r = said.getBoundingClientRect();
    return { text: said.innerText, below: Math.round(r.top - a.bottom) };
  });
  await shot("context");
  check("a context length out of range is refused beside the field, with the range", !!near && /from 2048 to 1048576/.test(near.text) && near.below >= 0 && near.below < 40, JSON.stringify(near));
  check("and the field is marked", (await context.getAttribute("aria-invalid")) === "true");
  await context.fill("65536");
  await context.press("Tab");
  await settle(page);
  check("a length in range is kept and the refusal goes", (await context.inputValue()) === "65536" && (await ai.locator('[data-region="ai-providers"] [role="alert"]').count()) === 0);
  // A refusal stays until its own field is put right, whatever else is done.
  await context.fill("0");
  await context.press("Tab");
  await settle(page);
  const saves = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "ai_setting_set" && c.args.key === "aiOllamaBaseUrl").length);
  const before = await saves();
  const base = ai.locator('[data-field="ai-ollama-base"]');
  await base.focus();
  await base.blur();
  await ai.locator('[data-field="ai-may-change-ollama"]').click();
  await settle(page);
  check("an address left as it was is not saved again", (await saves()) === before, `${await saves() - before} saves`);
  check("a refused context length stays refused while something else is saved", (await context.inputValue()) === "0" && (await context.getAttribute("aria-invalid")) === "true" && /from 2048 to 1048576/.test(await ai.locator('[data-region="ai-providers"] [role="alert"]').innerText().catch(() => "")));
  await context.fill("65536");
  await context.press("Tab");
  await settle(page);
  check("the length kept, typed back, takes the refusal with it", (await context.inputValue()) === "65536" && (await ai.locator('[data-region="ai-providers"] [role="alert"]').count()) === 0);

  // The address of another computer, set aside while local only is on.
  check("the address kept is in the field", (await base.inputValue()) === "http://192.0.2.10:11434", await base.inputValue());
  await box.click();
  await settle(page);
  check("local only shows this computer's address in its place", (await base.inputValue()) === "http://localhost:11434", await base.inputValue());
  await base.focus();
  await base.blur();
  await settle(page);
  await box.click();
  await settle(page);
  check("local only turned off brings the address back, in the field and in the setting", (await base.inputValue()) === "http://192.0.2.10:11434" && (await page.evaluate(() => window.__backend.ollama)) === "http://192.0.2.10:11434", `${await base.inputValue()} / ${await page.evaluate(() => window.__backend.ollama)}`);
  await base.focus();
  await base.blur();
  await settle(page);
  check("and leaving the field does not write over it", (await page.evaluate(() => window.__backend.ollama)) === "http://192.0.2.10:11434");
  await base.fill("");
  await base.blur();
  await settle(page);
  check("cleared, the field shows the address used", (await base.inputValue()) === "http://localhost:11434", await base.inputValue());
});

// ------------------------------------------- what discarding the vault takes
await openSettingsSection(page, "vault");
await part("what discarding takes", async () => {
  await page.locator('[data-action="vault-discard"]').click();
  const ask = await answerAsk(page, false);
  check("the question before discarding names the connections and the Meraki key too", /2 saved logins/.test(ask ?? "") && /2 FMC and ISE connections/.test(ask ?? "") && /Meraki API key/.test(ask ?? ""), ask ?? "no question");
  check("with the vault open it does not say its logins cannot be read", /vault is open/.test(ask ?? "") && !/nothing to keep/.test(ask ?? ""), ask ?? "no question");
  await page.evaluate(() => { window.__backend.locked = true; window.__cvStore.getState().bumpVault(); });
  await settle(page);
  await page.locator('[data-action="vault-discard"]').click();
  const shut = await answerAsk(page, false);
  check("and with it locked says why there is nothing to keep", /cannot be read/.test(shut ?? ""), shut ?? "no question");
  await page.evaluate(() => { window.__backend.locked = false; window.__cvStore.getState().bumpVault(); });
  await settle(page);
  const logins = await page.evaluate(() => window.__backend.logins);
  await page.locator('[data-action="vault-discard"]').click();
  check("the button that discards nothing keeps the vault", (await page.locator('[data-action="ask-no"]').innerText()) === "Keep the vault");
  await page.locator('[data-action="ask-yes"]').click();
  await settle(page);
  const vault = page.locator('[data-region="machine-vault"]');
  const gone = await vault.innerText();
  await vault.locator('input[type="password"]').first().fill("abcde");
  await settle(page);
  check("the line that it was discarded goes when a new passphrase is typed", /Vault discarded/.test(gone) && !/Vault discarded/.test(await vault.innerText()), gone.slice(-120));
  await page.evaluate((l) => { window.__backend.logins = l; window.__backend.vault = true; window.__cvStore.getState().bumpVault(); }, logins);
  await settle(page);
});

// ------------------------------------------- inside a project
await settings.click();
await settle(page);
// The vault was discarded and none made since: there is nothing to unlock.
await page.evaluate(() => { window.__backend.vault = false; });
await page.locator(".cv-project-card .cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "sftp");
await part("the SFTP login", async () => {
  const words = await page.locator('[data-region="snmp-backup"]').innerText();
  check("an SFTP login gone with the vault is not waited for", !/unlocking the vault/.test(words), words);
  check("the page says it is gone, as the Logins page does, and forgets it", /no longer/.test(words) && (await sent("set_setting")).some((a) => a.key === "sftpCredentialId" && a.value === null), words);
});
await page.evaluate(() => { window.__backend.vault = true; });
await openSettingsSection(page, "hostkeys");
check("no host key is remembered yet", (await page.locator(".cv-hostkey-table").count()) === 0);
await openSettingsSection(page, "logins");
await page.locator(".cv-cred-test-at input").fill("192.0.2.10");
await page.locator(".cv-cred-override button", { hasText: /^Test it$/ }).click();
await settle(page);
await openSettingsSection(page, "hostkeys");
check("the key a login's test recorded is listed when SSH host keys is shown", /192\.0\.2\.10:22/.test(await page.locator('[data-region="project-hostkeys"]').innerText()));

// ------------------------------------------- moving a workspace's logins
await page.evaluate(() => { window.__backend.logins.push({ id: "cred-ws", label: "Example cores", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false, forWorkspace: true }); });
await openSettingsSection(page, "credentials");
await part("moving a workspace's logins", async () => {
  const region = page.locator('[data-region="project-credentials"]');
  await region.locator('[data-action="workspace-vault-export"]').click();
  await settle(page);
  const form = region.locator('[data-region="workspace-vault-export-form"]');
  await form.locator('[data-field="export-vault-passphrase"]').fill("mistyped passphrase");
  await form.locator('[data-field="export-passphrase"]').fill("fixture file passphrase");
  await form.locator('[data-field="export-passphrase-again"]').fill("fixture file passphrase");
  await form.locator('[data-action="workspace-vault-export-save"]').click();
  await settle(page);
  const near = async (field) => form.locator(`[data-field="${field}"]`).evaluate((el) => {
    const said = el.closest("form, .cv-vault-add")?.querySelector('[role="alert"]');
    if (!said) return null;
    return { text: said.innerText, below: Math.round(said.getBoundingClientRect().top - el.getBoundingClientRect().bottom), inside: said.getBoundingClientRect().bottom <= innerHeight && said.getBoundingClientRect().right <= said.parentElement.getBoundingClientRect().right };
  });
  const said = await near("export-vault-passphrase");
  await shot("export-refused");
  check("a mistyped vault passphrase is said under the field it was typed in", !!said && /not this vault.s passphrase/.test(said.text) && said.below >= 0 && said.below < 30 && said.inside, JSON.stringify(said));
  check("before any file was chosen", (await sent("pick_export_target")).length === 0);
  await form.locator('[data-field="export-vault-passphrase"]').fill("fixture vault passphrase");
  await form.locator('[data-field="export-passphrase-again"]').fill("another one entirely");
  check("typing again takes the refusal away", (await form.locator('[role="alert"]').count()) === 0);
  await form.locator('[data-action="workspace-vault-export-save"]').click();
  await settle(page);
  const differ = await near("export-passphrase-again");
  check("two file passphrases that differ are said under the second", !!differ && /do not match/.test(differ.text) && differ.below >= 0 && differ.below < 30, JSON.stringify(differ));
  await form.locator("button", { hasText: "Cancel" }).click();
  await settle(page);

  await region.locator('[data-action="workspace-vault-import"]').click();
  await settle(page);
  const incoming = region.locator('[data-region="workspace-vault-import-form"]');
  await incoming.locator('[data-action="workspace-vault-choose"]').click();
  await settle(page);
  await incoming.locator('[data-field="import-passphrase"]').fill("mistyped passphrase");
  await incoming.locator('[data-action="workspace-vault-import-save"]').click();
  await settle(page);
  check("a wrong file passphrase is said inside the import's form", /does not open this file/.test(await incoming.innerText()));
  await incoming.locator('[data-field="import-passphrase"]').fill("fixture file passphrase");
  await incoming.locator('[data-action="workspace-vault-import-save"]').click();
  await settle(page);
  const words = await region.innerText();
  check("logins already there are said not to have been added again", /2 logins in the file are already/.test(words) && /Imported 1 login into/.test(words), words.slice(0, 900));
  check("and one added beside the same login under another id is named, with why", /Example edge/.test(words) && /shared project/.test(words), words.slice(0, 900));
  check("and one kept with another password is named", /Example cores/.test(words) && /left as it is/.test(words), words.slice(0, 900));
});

// ------------------------------------------- a chain nobody signed yet
await openSettingsSection(page, "audit");
await part("an unsigned chain", async () => {
  const ledger = page.locator('[data-region="audit"] [data-region="ai-ledger"]');
  await ledger.locator('[data-action="ledger-verify"]').click();
  await settle(page);
  const line = ledger.locator('[data-region="ledger-chains"] li').first();
  const words = await line.innerText();
  await shot("unsigned");
  check("a chain nothing has signed yet is whole and not yet signed, in its first words", /^This project: Whole, and not signed yet/.test(words.trim()) && !/Not intact/.test(words), words);
  check("it is not called intact either", (await line.getAttribute("data-ok")) === "false" && !/^This project: Intact/.test(words.trim()));
  await page.evaluate(() => { window.__backend.locked = true; });
  const sign = ledger.locator('[data-action="ledger-sign"]');
  await sign.click();
  await settle(page);
  check("signing with the vault locked says to unlock it", /vault is locked/.test(await ledger.locator('[role="alert"]').innerText()));
  await page.evaluate(() => { window.__backend.locked = false; });
  await sign.click();
  await settle(page);
  check("signed when asked, it is intact and signing is offered no more", /^This project: Intact: 12 records/.test((await line.innerText()).trim()) && (await sign.count()) === 0, await line.innerText());
  check("for the scope shown", JSON.stringify((await sent("audit_sign")).at(-1)) === '{"scope":"project","id":"fresh"}', JSON.stringify(await sent("audit_sign")));
  // One whose checkpoint may have been removed is not merely unsigned.
  await page.evaluate(() => { window.__backend.signed = false; window.__backend.missing = true; });
  await ledger.locator('[data-action="ledger-verify"]').click();
  await settle(page);
  const gone = await line.innerText();
  check("a chain whose checkpoint may have been removed is not intact, and no signing is offered", /^This project: Not intact/.test(gone.trim()) && /missing/.test(gone) && (await sign.count()) === 0, gone);
  // What a person can do about it is said, asked about, and done.
  const missing = ledger.locator('[data-region="ledger-missing"]');
  const can = await missing.innerText();
  check("what can be done is said: left as reported, or signed from here on with a record", /goes on being said to miss signatures/.test(can) && /signed from here on: a record/.test(can), can);
  await missing.locator('[data-action="ledger-sign-from-here"]').click();
  await settle(page);
  check("it asks first, naming the chain", /This project: a record/.test(await missing.innerText()) && (await sent("audit_sign_from_here")).length === 0, await missing.innerText());
  await shot("missing-ask");
  await missing.locator('[data-action="ledger-sign-from-here-no"]').click();
  await settle(page);
  check("left as reported, nothing is sent", (await sent("audit_sign_from_here")).length === 0 && /^This project: Not intact/.test((await line.innerText()).trim()));
  await missing.locator('[data-action="ledger-sign-from-here"]').click();
  await missing.locator('[data-action="ledger-sign-from-here-yes"]').click();
  await settle(page);
  const from = (await line.innerText()).trim();
  check("signed from here on, the verdict says from which record", /^This project: Intact from record 12 on: signatures before it were missing/.test(from) && (await missing.count()) === 0, from);
  check("and it was asked for the scope shown", JSON.stringify((await sent("audit_sign_from_here")).at(-1)) === '{"scope":"project","id":"fresh"}');
  await shot("signed-from-here");
});

// ------------------------------------------- About
await page.locator("details.cv-more > summary").click();
await page.locator("details.cv-more button", { hasText: "About" }).click();
await settle(page);
await part("About", async () => {
  const words = await page.locator('[data-region="about"]').innerText();
  await shot("about");
  check("About no longer says there is one request", !/The one request it can make/.test(words));
  for (const [what, says] of [
    ["the update check and its address", /updates\.ritajit\.com/],
    ["asking for the previous version", /previous version/],
    ["the installer's download", /GitHub/],
    ["the advisory sources", /Cisco, NIST, CISA and Palo Alto Networks/],
    ["Meraki", /Meraki/],
    ["a cloud-delivered FMC", /cloud-delivered FMC/i],
    ["an AI provider", /AI provider/],
    ["the syslog server", /syslog/],
    ["an administrator's policy that turns forwarding on", /organisation.s syslog server.*administrator.s policy.*every project/],
  ]) check(`About names ${what}`, says.test(words));
});

await browser.close();
if (failures) { console.log(`${failures} failure(s)`); process.exit(1); }
console.log("all settingsfresh checks passed");
