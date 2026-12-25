// Settings → Audit: the ledger at three scopes. On the start screen, the
// application's chain and any workspace; inside a project, the project,
// its workspace and the application. What verifying proves and what it
// cannot is said first. Records are listed newest first and narrowed by
// kind, device and time, each filter reaching Rust; a workspace's chains are
// verified and labelled by their projects; the ledger exports as JSON lines
// (a workspace's as its own signed file), the records as CSV with the same
// filter, and a project's change record. A redacted record and an erased one
// say so. Settings → AI keeps its activity list and no longer has the
// ledger. The stub answers as Rust does and records every message the page
// sends. Invented names, documentation addresses and fake keys only.
//
//     npm run dev            # in another terminal
//     node e2e/audit.mjs
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const KEY = "ab".repeat(32);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
const errors = [];
page.on("pageerror", (e) => errors.push(String(e).slice(0, 300)));
await page.addInitScript(({ now, key }) => {
  window.__calls = [];
  window.__open = null;
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  const meta = (id, name) => ({ id, name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: now, updated_at: now, archived: false });
  const projects = [meta("pa", "Branch refresh"), meta("pb", "Core swap"), meta("pc", "Wireless survey")];
  const tree = {
    workspaces: [
      { id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true },
      { id: "wa", name: "Example Corp A", createdMs: now, unassigned: false },
      { id: "wb", name: "Example Corp B", createdMs: now, unassigned: false },
    ],
    placement: { pa: "wa", pb: "wa", pc: "wb" },
  };
  const rec = (chain, seq, minutesAgo, kind, body, more = {}) => ({
    chain, projectId: chain.startsWith("project:") ? chain.slice(8) : null,
    project: { "project:pa": "Branch refresh", "project:pb": "Core swap", "project:pc": "Wireless survey" }[chain] ?? null,
    seq, atMs: now - minutesAgo * 60000, kind, actor: "an MCP client", devices: body && body.device ? [body.device] : [], body, ...more,
  });
  const all = {
    app: [
      rec("app", 1, 300, "signing_key", { fingerprint: key }),
      rec("app", 2, 200, "local_only", { workspace: "wa", on: true }),
      rec("app", 3, 100, "refused", { tool: "list_devices", workspace: null }),
    ],
    wa: [
      rec("project:pa", 1, 90, "tool.call", { device: "SW-EXAMPLE-1", command: "show version" }),
      rec("project:pa", 2, 60, "change.proposed", { device: "SW-EXAMPLE-2", lines: ["interface Gi1/0/1", " shutdown"] }),
      rec("project:pb", 1, 30, "local_only", { workspace: "[another workspace]", note: "moved from [another workspace]" }, { redacted: true }),
      rec("project:pb", 2, 20, "tool.call", null, { erased: "the project was deleted" }),
      rec("app", 2, 200, "local_only", { workspace: "wa", on: true }),
    ],
    wb: [rec("project:pc", 1, 50, "tool.call", { device: "SW-OTHER-1" })],
    pa: [],
  };
  all.pa = all.wa.filter((r) => r.chain === "project:pa");
  const listing = (args) => {
    const id = args.id ?? (args.scope === "project" ? window.__open : args.scope === "workspace" ? tree.placement[window.__open] : null);
    const rows = args.scope === "app" ? all.app : args.scope === "workspace" ? all[id] ?? [] : all[id] ?? [];
    const ok = (r) => (!args.kind || (args.kind.endsWith(".") ? r.kind.startsWith(args.kind) : r.kind === args.kind))
      && (!args.device || r.devices.some((d) => d.toLowerCase().includes(args.device.toLowerCase())))
      && (args.fromMs == null || r.atMs >= args.fromMs) && (args.toMs == null || r.atMs <= args.toMs);
    const found = rows.filter(ok).sort((a, b) => b.atMs - a.atMs);
    return { records: found.slice(0, args.limit ?? 500), matching: found.length, total: rows.length, kinds: [...new Set(rows.map((r) => r.kind))].sort(), devices: [...new Set(rows.flatMap((r) => r.devices))].sort() };
  };
  const chain = (name, records) => ({ name, records, ok: true, chain: { chain: name, checked: records, head: [records, "00"], broken: null, erased: [] }, problem: null,
    lastSigned: { headSeq: records, atMs: now, reason: "unlock", fingerprint: key }, checkpoints: 1, pinnedCheckpoints: 1, unsignedAfter: 0, owed: [], keyChanges: [] });
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve(projects);
      if (cmd === "list_workspaces") return Promise.resolve(tree);
      if (cmd === "load_project") { const m = projects.find((p) => p.id === args.id); return Promise.resolve({ meta: m, document_version: 1, document: { nodes: [], edges: [], probes: [], canvas: {} } }); }
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(); }
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(args?.projectId ? { exportFolder: "/nowhere/exports" } : {}) });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: false, listening: false, error: null, executable: "corelens-desktop-ai", setups: [] });
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve({ localOnly: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "model-a", openai: "model-b", ollama: "model-c" }, openaiBaseUrl: "https://api.example.test/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "audit_records") return Promise.resolve(listing(args));
      if (cmd === "audit_records_csv") return Promise.resolve("time,at_ms,chain\n");
      if (cmd === "audit_verify") {
        const ws = args.scope === "workspace" ? (args.id ?? tree.placement[window.__open]) : null;
        const chains = args.scope === "app" ? [chain("app", 3)]
          : ws ? [...Object.entries(tree.placement).filter(([, w]) => w === ws).map(([p]) => chain(`project:${p}`, 2)), chain("app", 3)]
          : [chain(`project:${window.__open}`, 2), chain("app", 3)];
        return Promise.resolve({ pinned: [key], pinnedIsCurrent: true, currentKey: key, chains });
      }
      if (cmd === "audit_export") return Promise.resolve('{"type":"header"}\n');
      if (cmd === "audit_export_workspace") return Promise.resolve('{"type":"header","scope":"workspace"}\n');
      if (cmd === "change_export") return Promise.resolve("# Changes\n");
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { now: NOW, key: KEY });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const last = async (cmd) => (await sent(cmd)).at(-1);

// ------------------------------------------------- the start screen
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "audit");
const audit = page.locator('[data-region="audit"]');
check("the application's Settings lists Audit in its sections", (await page.locator(".cv-settings-nav-item", { hasText: /^Audit$/ }).count()) === 1);
check("and has the Audit section", (await audit.count()) === 1 && (await audit.getAttribute("data-scope")) === "app");
const proves = await audit.locator('[data-hint="audit-proves"]').innerText();
check("it says what verifying proves: tampering shows only against a fingerprint noted beforehand",
  /to someone who noted this computer’s key fingerprint beforehand/.test(proves) && /checks against that fingerprint rather than whatever key the computer holds then/.test(proves), proves);
check("and that it proves nothing against whoever holds this computer", /What it cannot prove: anything against whoever holds this computer/.test(proves), proves);
check("Settings → AI keeps its own parts and no longer has the ledger", (await page.locator('[data-region="ai"] [data-region="ai-ledger"]').count()) === 0 && (await page.locator('[data-region="ai"] [data-region="ai-retention"]').count()) === 1);
check("the scopes offered there are the application and a workspace", JSON.stringify(await audit.locator('[data-field="audit-scope"] button').evaluateAll((b) => b.map((x) => x.dataset.scope))) === '["app","workspace"]');

let asked = await last("audit_records");
check("the application's records are asked for at once, unfiltered", asked?.scope === "app" && asked.kind === null && asked.device === null && asked.fromMs === null && asked.toMs === null, JSON.stringify(asked));
let rows = audit.locator('[data-region="audit-records"] > li');
check("listed newest first", JSON.stringify(await rows.evaluateAll((l) => l.map((x) => x.dataset.seq))) === '["3","2","1"]');
check("with the count", /3 records match, of 3/.test(await audit.locator('[data-hint="audit-count"]').innerText()));
const first = await rows.first().locator("summary").innerText();
check("each with its time, kind, chain, number and who acted", /refused · the application · record 3 · an MCP client/.test(first), first);

// Kind.
await audit.locator('[data-field="audit-kind"]').selectOption("local_only");
await settle(page);
asked = await last("audit_records");
check("choosing a kind asks Rust for that kind", asked?.kind === "local_only" && (await rows.count()) === 1, JSON.stringify(asked));
check("and the count says how many match", /1 record matches, of 3/.test(await audit.locator('[data-hint="audit-count"]').innerText()));
await audit.locator('[data-action="audit-clear-filter"]').click();
await settle(page);
check("Show all clears the filter", (await last("audit_records")).kind === null && (await rows.count()) === 3);

// Verify the application's chain.
await audit.locator('[data-action="ledger-verify"]').click();
await settle(page);
asked = await last("audit_verify");
check("Verify checks the application's chain alone", asked?.scope === "app" && (await audit.locator('[data-region="ledger-chains"] li').count()) === 1, JSON.stringify(asked));

// A workspace.
await audit.locator('[data-field="audit-scope"] button[data-scope="workspace"]').click();
await settle(page);
check("Workspace offers every workspace", JSON.stringify(await audit.locator('[data-field="audit-workspace"] option').allInnerTexts()) === '["Unassigned","Example Corp A","Example Corp B"]');
await audit.locator('[data-field="audit-workspace"]').selectOption({ label: "Example Corp A" });
await settle(page);
asked = await last("audit_records");
check("choosing one asks for that workspace's records", asked?.scope === "workspace" && asked.id === "wa", JSON.stringify(asked));
check("a verdict from another scope does not stay", (await audit.locator('[data-region="ledger-result"]').count()) === 0);
check("its projects' records and the application's that name it are listed", (await rows.count()) === 5);
const redacted = audit.locator('[data-region="audit-records"] > li[data-redacted="true"]');
check("a record with another workspace's name replaced says so", (await redacted.count()) === 1 && /another workspace’s name replaced/.test(await redacted.innerText()));
await redacted.locator("summary").click();
check("and its content shows the replacement", /\[another workspace\]/.test(await redacted.locator("pre").innerText()));
const erased = audit.locator('[data-region="audit-records"] > li[data-chain="project:pb"][data-seq="2"]');
check("an erased record says its content was erased", /content erased/.test(await erased.innerText()));
await erased.locator("summary").click();
check("and why, its hash kept", /Its content was erased \(the project was deleted\); its hash is kept/.test(await erased.locator("pre").innerText()));
check("each record names its project", /Core swap/.test(await erased.locator("summary").innerText()));

// Device, then time.
await audit.locator('[data-field="audit-device"]').fill("sw-example-2");
await settle(page);
asked = await last("audit_records");
check("typing a device asks Rust for it", asked?.device === "sw-example-2" && (await rows.count()) === 1 && (await rows.first().getAttribute("data-kind")) === "change.proposed", JSON.stringify(asked));
check("the devices the scope names are offered", JSON.stringify(await audit.locator("#audit-devices option").evaluateAll((o) => o.map((x) => x.value))) === '["SW-EXAMPLE-1","SW-EXAMPLE-2"]');
await audit.locator('[data-field="audit-device"]').fill("");
{
  // Empty, neither says a time; filled in only in part, it says so.
  const any = audit.locator(".cv-any-time-said");
  // What the engine writes into an empty one is behind it, not seen.
  check("empty, From and To say any time, and nothing that looks like one", JSON.stringify(await any.allInnerTexts()) === '["Any time","Any time"]' && (await audit.locator('input.is-any[type="datetime-local"]').count()) === 2, JSON.stringify(await any.allInnerTexts()));
  if (process.env.SHOTS) await audit.locator('[data-region="audit-filters"]').screenshot({ path: `${process.env.SHOTS}/audit-any-time.png` });
  const from = audit.locator('[data-field="audit-from"]');
  await from.click();
  await page.keyboard.press("ArrowUp");
  const half = audit.locator('[data-hint="audit-from-part"]');
  check("while it is filled in it says that it limits nothing yet", /Any time, until both/.test(await half.innerText().catch(() => "")));
  await audit.locator('[data-field="audit-device"]').focus();
  check("and left with one part changed it still says so", (await from.inputValue()) === "" && (await half.count()) === 1 && (await any.count()) === 1);
}
await audit.locator('[data-field="audit-from"]').fill("2025-01-01T00:00");
await audit.locator('[data-field="audit-to"]').fill("2030-12-31T23:59");
check("filled in, both say their time alone", (await audit.locator('.cv-any-time-said, [data-hint="audit-from-part"], [data-hint="audit-to-part"]').count()) === 0);
await settle(page);
asked = await last("audit_records");
check("a time range reaches Rust as milliseconds", asked?.fromMs === new Date("2025-01-01T00:00").getTime() && asked.toMs === new Date("2030-12-31T23:59").getTime(), JSON.stringify(asked));

// CSV of what is listed, then the workspace's ledger.
await audit.locator('[data-action="audit-export-csv"]').click();
await settle(page);
const csv = await last("audit_records_csv");
check("the CSV is asked for with the same scope and filter", csv?.scope === "workspace" && csv.id === "wa" && csv.fromMs === asked.fromMs && csv.toMs === asked.toMs, JSON.stringify(csv));
check("and saved under the workspace's name", (await last("pick_export_target"))?.filename .replace(/-\d{4}-\d\d-\d\d-\d{6}/, "-<when>") === "example-corp-a-workspace-ledger-records-<when>.csv", JSON.stringify(await last("pick_export_target")));
await audit.locator('[data-action="ledger-export"]').click();
await settle(page);
check("Export ledger saves the workspace's own file", (await last("audit_export_workspace"))?.workspaceId === "wa" && (await sent("audit_export")).length === 0
  && /^example-corp-a-workspace-ledger-[\d-]{17}\.jsonl$/.test((await last("pick_export_target"))?.filename ?? ""), JSON.stringify(await last("pick_export_target")));
check("where it went is said", /Saved to \/nowhere\/example-corp-a-workspace-ledger-[\d-]{17}\.jsonl/.test(await audit.locator('[data-hint="saved-to"]').innerText()));
check("the export says it holds device output and replaces other workspaces' names",
  /holds output read from devices; another workspace’s names are replaced/.test(await audit.locator('[data-region="audit-exports"]').innerText()));
check("no change record at a workspace: it is said where it is", (await audit.locator('[data-action="audit-export-changes"]').count()) === 0 && (await audit.locator('[data-hint="audit-changes-where"]').count()) === 1);
await audit.locator('[data-action="ledger-verify"]').click();
await settle(page);
asked = await last("audit_verify");
const chainLabels = await audit.locator('[data-region="ledger-chains"] li strong').allInnerTexts();
check("Verify checks the workspace's chains, each named by its project", asked?.scope === "workspace" && asked.id === "wa"
  && JSON.stringify(chainLabels) === '["Branch refresh:","Core swap:","The application:"]', JSON.stringify({ asked, chainLabels }));

// ------------------------------------------------- inside a project
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "audit");
const inner = page.locator('[data-region="audit"]');
check("a project's Settings has Audit too", (await inner.count()) === 1 && (await page.locator(".cv-settings-nav-item", { hasText: /^Audit$/ }).count()) === 1);
check("starting at the project, with three scopes", (await inner.getAttribute("data-scope")) === "project"
  && JSON.stringify(await inner.locator('[data-field="audit-scope"] button').evaluateAll((b) => b.map((x) => x.dataset.scope))) === '["project","workspace","app"]');
asked = await last("audit_records");
check("the project's records are asked for", asked?.scope === "project" && asked.id === (await page.evaluate(() => window.__open)), JSON.stringify(asked));
check("the AI activity list stays in AI", (await page.locator('[data-region="ai-project"] [data-region="ai-mcp-activity"]').count()) === 1 && (await page.locator('[data-region="ai-project"] [data-region="ai-ledger"]').count()) === 0);
await inner.locator('[data-action="audit-export-changes"]').click();
await settle(page);
check("the change record is saved from the project's scope", (await last("change_export"))?.format === "md" && /config-changes-[\d-]{17}\.md$/.test((await last("pick_export_target"))?.filename ?? ""));
check("and goes to the project's export folder", (await last("pick_export_target"))?.folder === "/nowhere/exports", JSON.stringify(await last("pick_export_target")));
await inner.locator('[data-action="ledger-export"]').click();
await settle(page);
check("so does the project's ledger", (await last("pick_export_target"))?.folder === "/nowhere/exports", JSON.stringify(await last("pick_export_target")));
const exp = await last("audit_export");
check("Export ledger saves the project's chain and the application's", exp && exp.projectId === null && exp.scope === null, JSON.stringify(exp));
await inner.locator('[data-field="audit-scope"] button[data-scope="workspace"]').click();
await settle(page);
const open = await page.evaluate(() => window.__open);
const ws = { pa: "wa", pb: "wa", pc: "wb" }[open];
check("Workspace inside a project is the open project's own, not chosen", (await inner.locator('[data-field="audit-workspace"]').count()) === 0
  && /The workspace of the open project: Example Corp [AB]/.test(await inner.locator('[data-hint="audit-workspace"]').innerText())
  && (await last("audit_records"))?.id === ws, JSON.stringify(await last("audit_records")));
await inner.locator('[data-field="audit-scope"] button[data-scope="app"]').click();
await settle(page);
await inner.locator('[data-action="ledger-export"]').click();
await settle(page);
const appExport = await last("audit_export");
check("what is of more than this project is asked for, never put in its folder", !(await last("pick_export_target"))?.folder, JSON.stringify(await last("pick_export_target")));
check("the application's ledger exports alone, under the application's name", appExport?.scope === "app" && /^corelens-ledger-[\d-]{17}\.jsonl$/.test((await last("pick_export_target"))?.filename ?? ""), JSON.stringify(appExport));

check("no error on the page throughout", errors.length === 0, errors.join(" | "));
await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
