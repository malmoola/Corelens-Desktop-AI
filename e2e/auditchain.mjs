// Settings → Audit → The ledger: verified against the key this computer signs
// with or one typed in, each chain's verdict in words (intact with its last
// signed checkpoint and key, the first broken record, a key that is not the
// one checked against, a gap a pruning declared and one no key signed), the
// export saved through the save dialog, and the page saying how to check an
// export elsewhere and what the ledger cannot show. Clear says it empties
// only the activity list; deleting a project says what the ledger keeps and
// offers that project's chain to save first. The stub answers as Rust does
// and records every message the page sends. Invented names and obviously
// fake fingerprints only.
import { chromium, settle, openSettingsSection, answerAsk } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const KEY = "ab".repeat(32);
const OTHER = "cd".repeat(32);
/** The key the computer signed with before a vault was discarded and made again. */
const EARLIER = "ef".repeat(32);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "ledger", name: "Example project", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, key, now, earlier }) => {
  window.__calls = [];
  window.__open = null;
  window.__tampered = false;
  window.__pruned = false;
  window.__gap = false;
  window.__declared = false;
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  // One chain as Rust reports it.
  const chain = (name, records, pinned) => {
    const signed = { headSeq: records, atMs: now, reason: "unlock", fingerprint: key };
    const base = { name, records, chain: { chain: name, checked: records, head: [records, "00"], broken: null, erased: [] }, checkpoints: 2, pinnedCheckpoints: 2, unsignedAfter: 0, owed: [], keyChanges: [] };
    if (pinned !== key) return { ...base, ok: false, problem: { kind: "unpinnedKey", fingerprint: key, declared: false }, lastSigned: null, pinnedCheckpoints: 0, unsignedAfter: records };
    if (window.__tampered && name !== "app") return { ...base, ok: false, chain: { ...base.chain, checked: 2, head: null, broken: { seq: 3, reason: { kind: "bodyAltered" } } }, problem: null, lastSigned: signed };
    const pruned = { below: 41, anchorSeq: 52, atMs: now, cutoffMs: now - 90 * 86400000, removed: 40 };
    if (window.__gap && name !== "app") return { ...base, ok: false, chain: { ...base.chain, erased: [], pruned }, problem: { kind: "unsignedGap", below: 41, anchorSeq: 52 }, lastSigned: signed };
    if (window.__pruned && name !== "app") return { ...base, ok: true, problem: null, lastSigned: signed, chain: { ...base.chain, erased: [], pruned } };
    return { ...base, ok: true, problem: null, lastSigned: signed, chain: { ...base.chain, erased: name === "app" ? [] : [{ seq: 4, reason: "held a secret" }] } };
  };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: false, listening: false, error: null, executable: "corelens-desktop-ai", setups: [] });
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve({ localOnly: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "audit_verify") {
        if (window.__declared) {
          // The application's chain declares a change from `earlier` to `key`:
          // intact only when both are checked against.
          const keys = (args.key ?? "").split(",").map((k) => k.replace(/[\s:]/g, "").toLowerCase()).filter(Boolean);
          const pinnedKeys = keys.length ? keys : [key];
          const app = pinnedKeys.includes(key) && pinnedKeys.includes(earlier)
            ? chain("app", 2, key)
            : { ...chain("app", 2, key), ok: false, problem: { kind: "unpinnedKey", fingerprint: earlier, declared: true }, lastSigned: null };
          return Promise.resolve({ pinned: pinnedKeys, pinnedIsCurrent: !args.key, currentKey: key, chains: [app] });
        }
        const typed = (args.key ?? "").replace(/[\s:]/g, "").toLowerCase();
        if (args.key && !/^[0-9a-f]{64}$/.test(typed)) return Promise.reject("A key's fingerprint is 64 hexadecimal digits.");
        const pinned = args.key ? typed : key;
        const withProject = args.scope === "project" || (!args.scope && window.__open);
        const chains = [...(withProject && window.__open ? [chain(`project:${window.__open}`, 12, pinned)] : []), chain("app", 2, pinned)];
        return Promise.resolve({ pinned: [pinned], pinnedIsCurrent: !args.key, currentKey: key, chains });
      }
      if (cmd === "audit_export") return Promise.resolve('{"format":"corelens-ledger","type":"header","version":1}\n');
      if (cmd === "audit_records") return Promise.resolve({ records: [], matching: 0, total: 0, kinds: [], devices: [] });
      if (cmd === "mcp_activity") return Promise.resolve(window.__open ? [
        { id: 2, atMs: now, projectId: window.__open, tool: "run_show_command", arguments: "{}", device: "SW-EXAMPLE-1", address: "192.0.2.1", command: "show version", outcome: "ok", result: "Example output", bytes: 14, durationMs: 5 },
        { id: 1, atMs: now - 1000, projectId: window.__open, tool: "list_devices", arguments: "{}", device: "", address: "", command: "", outcome: "ok", result: "[]", bytes: 2, durationMs: 1 },
      ] : []);
      if (cmd === "mcp_clear_activity") return Promise.resolve(2);
      if (cmd === "delete_project") return Promise.resolve();
      if (cmd === "pick_export_target" && window.__cancelSave) return Promise.resolve(null);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: "/nowhere/example-project-ledger.jsonl" });
      if (cmd === "save_export") return Promise.resolve();
      return Promise.resolve([]);
    },
  };
}, { p: project, key: KEY, now: NOW, earlier: EARLIER });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);

// ------------------------------------------------- the application's chain, on the start screen
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "audit");
let ledger = page.locator('[data-region="audit"] [data-region="ai-ledger"]');
check("the start screen's Settings → Audit has the ledger", (await ledger.count()) === 1);
check("and Settings → AI no longer does", (await page.locator('[data-region="ai"] [data-region="ai-ledger"]').count()) === 0);
const words = await ledger.innerText();
check("it says how to check an export on another computer, and that without a key it never says intact",
  /corelens-desktop-ai --verify-audit <file> --key <fingerprint>/.test(words) && /Without --key it never says intact/.test(words), words.slice(0, 400));
check("it says a database put back whole is shown only by a copy kept elsewhere",
  /Putting the whole database back to an earlier checkpoint/.test(words) && /Only a copy kept somewhere else, such as an earlier export, shows that/.test(words));
check("it says the calls the --mcp proxy refused on its own are in the application's chain, and never that they are left out",
  /those the corelens-desktop-ai --mcp proxy refused while this window was closed or Local only was on included/.test(words) && !/are not in the ledger/.test(words), words.slice(0, 400));
const retention = await page.locator('[data-region="ai"] [data-region="ai-retention"]').innerText();
check("the retention says the ledger is kept as long, never cut to fit a size, and pruned only with the vault unlocked, with a signed record",
  /The ledger is kept for the same time but never cut to fit a size/.test(retention) && /pruned only while the vault is unlocked, each chain with a signed record of what was removed/.test(retention), retention);
check("nothing is verified until asked", (await sent("audit_verify")).length === 0 && (await ledger.locator('[data-region="ledger-result"]').count()) === 0);

await ledger.locator('[data-action="ledger-verify"]').click();
await settle(page);
let asked = await sent("audit_verify");
check("Verify with no key typed asks Rust once, with no key, for the application's chain", asked.length === 1 && asked[0].args.key === null && asked[0].args.scope === "app", JSON.stringify(asked));
let rows = ledger.locator('[data-region="ledger-chains"] li');
check("only the application's chain is checked with no project open", (await rows.count()) === 1 && (await rows.first().getAttribute("data-chain")) === "app");
const appLine = await rows.first().innerText();
check("it is intact, with its records, its last signed checkpoint and the key",
  /^The application: Intact: 2 records, last signed checkpoint at .+, key [0-9a-f]{64}$/.test(appLine.trim()) && appLine.includes(KEY) && (await rows.first().getAttribute("data-ok")) === "true", appLine);
check("and says it was checked against the key this computer signs with now",
  new RegExp(`Checked against the key this computer signs with now, ${KEY}`).test(await ledger.locator('[data-hint="ledger-pinned"]').innerText()));

// ------------------------------------------------- deleting a project
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-btn.is-danger", { hasText: /^Delete$/ }).first().click();
await settle(page);
const dialog = page.locator('[data-region="project-delete"]');
check("Delete asks first, in a dialog", (await dialog.count()) === 1);
const dialogWords = await dialog.innerText();
check("the dialog says the ledger keeps the project's records with their content erased, and the deletion is recorded",
  /Its records in the ledger stay, numbered and hash-chained, with their content erased/.test(dialogWords) && /application’s chain records the deletion/.test(dialogWords), dialogWords);
check("nothing is exported or deleted until asked", (await sent("audit_export")).length === 0 && (await sent("delete_project")).length === 0);
// A save dialog that is cancelled wrote nothing, and what is deleted next
// could not be saved again: it is not said to be saved.
await page.evaluate(() => { window.__cancelSave = true; });
await dialog.locator('[data-action="project-delete-export-ledger"]').click();
await settle(page);
check("a cancelled save dialog is not said to have saved the ledger", (await sent("pick_export_target")).length === 1 && (await sent("save_export")).length === 0 && (await dialog.locator('[role="status"]').count()) === 0);
await page.evaluate(() => { window.__cancelSave = false; window.__calls.length = 0; });
await dialog.locator('[data-action="project-delete-export-ledger"]').click();
await settle(page);
let exports = await sent("audit_export");
check("Export its ledger first asks Rust for that project's chain by its id", exports.length === 1 && exports[0].args.projectId === "ledger", JSON.stringify(exports));
check("and saves it through the save dialog under the project's name",
  (await sent("save_export")).length === 1 && (await sent("pick_export_target"))[0]?.args.filename === "example-project-ledger.jsonl", JSON.stringify(await sent("pick_export_target")));
check("it says it was saved, and the project is still there", /Saved/.test(await dialog.locator('[role="status"]').innerText().catch(() => "")) && (await sent("delete_project")).length === 0);
await dialog.locator('[data-action="project-delete-confirm"]').click();
await settle(page);
const deleted = await sent("delete_project");
check("Delete permanently then deletes that project", deleted.length === 1 && deleted[0].args.id === "ledger" && (await dialog.count()) === 0, JSON.stringify(deleted));

// ------------------------------------------------- inside the project
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "audit");
ledger = page.locator('[data-region="audit"] [data-region="ai-ledger"]');
check("a project's Settings → Audit has the ledger as well", (await ledger.count()) === 1 && (await page.locator('[data-region="ai-project"] [data-region="ai-ledger"]').count()) === 0);
await ledger.locator('[data-action="ledger-verify"]').click();
await settle(page);
rows = ledger.locator('[data-region="ledger-chains"] li');
check("the project's chain and the application's are both checked", (await rows.count()) === 2 && (await rows.first().getAttribute("data-chain")) === "project" && (await rows.nth(1).getAttribute("data-chain")) === "app");
const projectLine = await rows.first().innerText();
check("the project's chain: intact, 12 records, its checkpoint and key", /This project: Intact: 12 records, last signed checkpoint at .+, key /.test(projectLine) && projectLine.includes(KEY), projectLine);
check("an erased body is reported, its hash kept", /1 record’s content was erased; its hash is kept/.test(projectLine), projectLine);
check("the whole result is marked intact", (await ledger.locator('[data-region="ledger-result"]').getAttribute("data-ok")) === "true");

// A chain pruned to its retention: intact, the gap said with its anchor.
await page.evaluate(() => { window.__pruned = true; });
await ledger.locator('[data-action="ledger-verify"]').click();
await settle(page);
const prunedLine = await rows.first().innerText();
check("a pruned chain is intact, the gap declared with the record that says so",
  (await rows.first().getAttribute("data-ok")) === "true" && /Records 1 to 40 were removed, being older than the retention, as record 52 says; last pruned at /.test(prunedLine), prunedLine);
// A gap no checkpoint by the key signs.
await page.evaluate(() => { window.__pruned = false; window.__gap = true; });
await ledger.locator('[data-action="ledger-verify"]').click();
await settle(page);
const gapLine = await rows.first().innerText();
check("a gap whose record no pinned key signed is not intact, and says why",
  (await rows.first().getAttribute("data-ok")) === "false" && /Not intact: records below 41 were removed, and no checkpoint by the key checked against signs record 52, which says so/.test(gapLine), gapLine);
await page.evaluate(() => { window.__gap = false; });

// Clear empties the activity list only, and says the ledger keeps the calls.
await openSettingsSection(page, "aiproject");
const activity = page.locator('[data-region="ai-project"] [data-region="ai-mcp-activity"]');
await activity.locator('[data-action="ai-refresh"]').click();
await settle(page);
await activity.locator('[data-action="ai-clear"]').click();
const ask = await answerAsk(page, true) ?? "";
check("Clear asks first and says only the list is emptied, the ledger keeping its record of each call",
  /Delete all 2 entries of this list\?/.test(ask) && /Only the list is emptied: the ledger keeps its record of each call/.test(ask), ask);
const cleared = await sent("mcp_clear_activity");
check("and clears the open project's list", cleared.length === 1 && cleared[0].args.allProjects === false, JSON.stringify(cleared));

// A key that is not the one the chain was signed with.
await openSettingsSection(page, "audit");
await ledger.locator('[data-field="ledger-key"]').fill(OTHER.toUpperCase().match(/.{4}/g).join(" "));
await ledger.locator('[data-field="ledger-key"]').press("Enter");
await settle(page);
asked = await sent("audit_verify");
check("Enter in the key field verifies against what was typed", asked.at(-1)?.args.key === OTHER.toUpperCase().match(/.{4}/g).join(" "), JSON.stringify(asked.at(-1)));
check("a wrong key fails: not intact, naming the key that signed",
  (await ledger.locator('[data-region="ledger-result"]').getAttribute("data-ok")) === "false"
  && /Not intact: a checkpoint is signed by key (ab)+, which is not the one checked against/.test(await rows.first().innerText()),
  await rows.first().innerText());
check("and says the typed key was the one checked against, and which key this computer signs with",
  new RegExp(`Checked against the key you typed, ${OTHER}`).test(await ledger.locator('[data-hint="ledger-pinned"]').innerText())
  && new RegExp(`This computer signs with ${KEY} now`).test(await ledger.locator('[data-hint="ledger-current-key"]').innerText()));

// A chain whose record was changed.
await page.evaluate(() => { window.__tampered = true; });
await ledger.locator('[data-field="ledger-key"]').fill("");
await ledger.locator('[data-action="ledger-verify"]').click();
await settle(page);
check("a changed record is named: broken at record 3, and why",
  /This project: Broken at record 3: its content is not the content the chain holds the hash of/.test(await rows.first().innerText()) && (await rows.first().getAttribute("data-ok")) === "false",
  await rows.first().innerText());
check("the application's chain still reads intact beside it", (await rows.nth(1).getAttribute("data-ok")) === "true");

// A key change the application's chain declares (a vault discarded and
// made again) is told apart from tampering in its first words, and the
// earlier key is offered to be checked against as well.
{
  await page.evaluate(() => { window.__declared = true; window.__tampered = false; });
  await ledger.locator('[data-field="ledger-key"]').fill("");
  await ledger.locator('[data-action="ledger-verify"]').click();
  await settle(page);
  const said = await rows.first().innerText();
  check("a declared key change says so first, not as tampering", /^The application:\s*Key change declared, not intact until both keys are checked/.test(said) && !/Not intact/.test(said), said);
  check("and names the earlier key", said.includes(EARLIER), said);
  const offer = ledger.locator('[data-action="ledger-add-declared-key"]');
  check("the earlier key is offered to check against as well", (await offer.count()) === 1);
  await offer.click();
  await settle(page);
  check("pressing it verifies against both keys, which holds", (await sent("audit_verify")).at(-1)?.args.key === `${KEY}, ${EARLIER}`
    && (await ledger.locator('[data-region="ledger-result"]').getAttribute("data-ok")) === "true"
    && (await ledger.locator('[data-field="ledger-key"]').inputValue()) === `${KEY}, ${EARLIER}`, JSON.stringify((await sent("audit_verify")).at(-1)?.args));
  await page.evaluate(() => { window.__declared = false; });
}

// What Rust refuses is shown, and no stale verdict stays.
await ledger.locator('[data-field="ledger-key"]').fill("not a key");
await ledger.locator('[data-action="ledger-verify"]').click();
await settle(page);
check("a fingerprint Rust refuses is said, and the last verdict goes",
  /64 hexadecimal digits/.test(await ledger.locator('[role="alert"]').innerText().catch(() => "")) && (await ledger.locator('[data-region="ledger-result"]').count()) === 0);

// ------------------------------------------------- export
await page.locator('[data-region="audit"] [data-action="ledger-export"]').click();
await settle(page);
// The delete dialog's export came first; this is the second.
exports = await sent("audit_export");
check("Export asks Rust for the open project's ledger and saves it through the save dialog",
  exports.length === 2 && exports[1].args.projectId === null && (await sent("save_export")).length === 2, JSON.stringify(exports));
check("under the project's name, as JSON lines", /^example-project-ledger-[\d-]{17}\.jsonl$/.test((await sent("pick_export_target"))[1]?.args.filename ?? ""), JSON.stringify(await sent("pick_export_target")));

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
