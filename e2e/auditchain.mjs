// Settings → AI → The ledger: verified against the key this computer signs
// with or one typed in, each chain's verdict in words (intact with its last
// signed checkpoint and key, the first broken record, a key that is not the
// one checked against), the export saved through the save dialog, and the
// page saying how to check an export elsewhere and what the ledger cannot
// show. The stub answers as Rust does and records every message the page
// sends. Invented names and obviously fake fingerprints only.
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const KEY = "ab".repeat(32);
const OTHER = "cd".repeat(32);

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
await page.addInitScript(({ p, key, now }) => {
  window.__calls = [];
  window.__open = null;
  window.__tampered = false;
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  // One chain as Rust reports it.
  const chain = (name, records, pinned) => {
    const signed = { headSeq: records, atMs: now, reason: "unlock", fingerprint: key };
    const base = { name, records, chain: { chain: name, checked: records, head: [records, "00"], broken: null, erased: [] }, checkpoints: 2, pinnedCheckpoints: 2, unsignedAfter: 0, owed: [], keyChanges: [] };
    if (pinned !== key) return { ...base, ok: false, problem: { kind: "unpinnedKey", fingerprint: key, declared: false }, lastSigned: null, pinnedCheckpoints: 0, unsignedAfter: records };
    if (window.__tampered && name !== "app") return { ...base, ok: false, chain: { ...base.chain, checked: 2, head: null, broken: { seq: 3, reason: { kind: "bodyAltered" } } }, problem: null, lastSigned: signed };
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
        const typed = (args.key ?? "").replace(/[\s:]/g, "").toLowerCase();
        if (args.key && !/^[0-9a-f]{64}$/.test(typed)) return Promise.reject("A key's fingerprint is 64 hexadecimal digits.");
        const pinned = args.key ? typed : key;
        const chains = [...(window.__open ? [chain(`project:${window.__open}`, 12, pinned)] : []), chain("app", 2, pinned)];
        return Promise.resolve({ pinned: [pinned], pinnedIsCurrent: !args.key, currentKey: key, chains });
      }
      if (cmd === "audit_export") return Promise.resolve('{"format":"corelens-ledger","type":"header","version":1}\n');
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: "/nowhere/example-project-ledger.jsonl" });
      if (cmd === "save_export") return Promise.resolve();
      return Promise.resolve([]);
    },
  };
}, { p: project, key: KEY, now: NOW });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.waitForTimeout(500);
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);

// ------------------------------------------------- the application's chain, on the start screen
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(500);
let ledger = page.locator('[data-region="ai"] [data-region="ai-ledger"]');
check("the start screen's Settings → AI has the ledger", (await ledger.count()) === 1);
const words = await ledger.innerText();
check("it says how to check an export on another computer, and that without a key it never says intact",
  /corelens-desktop-ai --verify-audit <file> --key <fingerprint>/.test(words) && /Without --key it never says intact/.test(words), words.slice(0, 400));
check("it says a database put back whole is shown only by a copy kept elsewhere",
  /Putting the whole database back to an earlier checkpoint/.test(words) && /Only a copy kept somewhere else, such as an earlier export, shows that/.test(words));
check("it says the --mcp proxy's own refusals are not in the ledger", /--mcp proxy refuses on its own.*are not in the ledger/s.test(words));
check("nothing is verified until asked", (await sent("audit_verify")).length === 0 && (await ledger.locator('[data-region="ledger-result"]').count()) === 0);

await ledger.locator('[data-action="ledger-verify"]').click();
await page.waitForTimeout(300);
let asked = await sent("audit_verify");
check("Verify with no key typed asks Rust once, with no key", asked.length === 1 && asked[0].args.key === null, JSON.stringify(asked));
let rows = ledger.locator('[data-region="ledger-chains"] li');
check("only the application's chain is checked with no project open", (await rows.count()) === 1 && (await rows.first().getAttribute("data-chain")) === "app");
const appLine = await rows.first().innerText();
check("it is intact, with its records, its last signed checkpoint and the key",
  /^The application: Intact: 2 records, last signed checkpoint at .+, key [0-9a-f]{64}$/.test(appLine.trim()) && appLine.includes(KEY) && (await rows.first().getAttribute("data-ok")) === "true", appLine);
check("and says it was checked against the key this computer signs with now",
  new RegExp(`Checked against the key this computer signs with now, ${KEY}`).test(await ledger.locator('[data-hint="ledger-pinned"]').innerText()));

// ------------------------------------------------- inside the project
await page.locator('[data-action="app-settings"]').click();
await page.waitForTimeout(300);
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(700);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await page.waitForTimeout(500);
ledger = page.locator('[data-region="ai-project"] [data-region="ai-ledger"]');
check("a project's Settings has the ledger as well", (await ledger.count()) === 1);
await ledger.locator('[data-action="ledger-verify"]').click();
await page.waitForTimeout(300);
rows = ledger.locator('[data-region="ledger-chains"] li');
check("the project's chain and the application's are both checked", (await rows.count()) === 2 && (await rows.first().getAttribute("data-chain")) === "project" && (await rows.nth(1).getAttribute("data-chain")) === "app");
const projectLine = await rows.first().innerText();
check("the project's chain: intact, 12 records, its checkpoint and key", /This project: Intact: 12 records, last signed checkpoint at .+, key /.test(projectLine) && projectLine.includes(KEY), projectLine);
check("an erased body is reported, its hash kept", /1 record’s content was erased; its hash is kept/.test(projectLine), projectLine);
check("the whole result is marked intact", (await ledger.locator('[data-region="ledger-result"]').getAttribute("data-ok")) === "true");

// A key that is not the one the chain was signed with.
await ledger.locator('[data-field="ledger-key"]').fill(OTHER.toUpperCase().match(/.{4}/g).join(" "));
await ledger.locator('[data-field="ledger-key"]').press("Enter");
await page.waitForTimeout(300);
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
await page.waitForTimeout(300);
check("a changed record is named: broken at record 3, and why",
  /This project: Broken at record 3: its content is not the content the chain holds the hash of/.test(await rows.first().innerText()) && (await rows.first().getAttribute("data-ok")) === "false",
  await rows.first().innerText());
check("the application's chain still reads intact beside it", (await rows.nth(1).getAttribute("data-ok")) === "true");

// What Rust refuses is shown, and no stale verdict stays.
await ledger.locator('[data-field="ledger-key"]').fill("not a key");
await ledger.locator('[data-action="ledger-verify"]').click();
await page.waitForTimeout(300);
check("a fingerprint Rust refuses is said, and the last verdict goes",
  /64 hexadecimal digits/.test(await ledger.locator('[role="alert"]').innerText().catch(() => "")) && (await ledger.locator('[data-region="ledger-result"]').count()) === 0);

// ------------------------------------------------- export
await ledger.locator('[data-action="ledger-export"]').click();
await page.waitForTimeout(300);
check("Export asks Rust for the ledger and saves it through the save dialog", (await sent("audit_export")).length === 1 && (await sent("save_export")).length === 1);
check("under the project's name, as JSON lines", (await sent("pick_export_target"))[0]?.args.filename === "example-project-ledger.jsonl", JSON.stringify(await sent("pick_export_target")));

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
