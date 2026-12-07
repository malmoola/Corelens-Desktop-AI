// Settings → AI after an upgrade that kept every workspace letting AI
// assistants in: the notice names those workspaces, each can be kept out
// from it, and Got it puts it away. The stub stands in for the backend and
// records every message the page sends. Invented names only.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const WORKSPACES = [
  { id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true },
  { id: "ws-example", name: "Example Corp", createdMs: 1, unassigned: false },
  { id: "ws-other", name: "Other Org", createdMs: 2, unassigned: false },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1400, height: 1000 } });
await page.addInitScript((workspaces) => {
  window.__calls = [];
  // Which workspaces let assistants in, and whether the notice is pending.
  window.__allowed = new Set(workspaces.map((w) => w.id));
  window.__pending = true;
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  const status = () => ({
    enabled: false,
    localOnly: false,
    listening: false,
    error: null,
    executable: "corelens-desktop-ai",
    setups: [],
    allowedNotice: window.__pending ? workspaces.filter((w) => window.__allowed.has(w.id)) : [],
  });
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve([]);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces, placement: {} });
      if (cmd === "mcp_status") return Promise.resolve(status());
      if (cmd === "mcp_allowed_notice_dismiss") { window.__pending = false; return Promise.resolve(status()); }
      if (cmd === "set_workspace_setting") {
        if (args.key === "mcpAllowed" && args.value == null) window.__allowed.delete(args.workspaceId);
        return Promise.resolve({});
      }
      if (cmd === "mcp_activity") return Promise.resolve([]);
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve({ localOnly: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      return Promise.resolve([]);
    },
  };
}, WORKSPACES);
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "ai");

const notice = page.locator('[data-region="mcp-allowed-notice"]');
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const listed = async () => notice.locator("li span").allInnerTexts();

check("the notice is in Settings → AI, beside the assistants' switch", (await notice.count()) === 1 && (await page.locator('[data-region="ai-mcp"] [data-region="mcp-allowed-notice"]').count()) === 1);
check("it names every workspace that still lets assistants in", JSON.stringify(await listed()) === JSON.stringify(["Unassigned", "Example Corp", "Other Org"]), JSON.stringify(await listed()));
check("and says why, with the count", /only where its workspace lets assistants in/.test(await notice.innerText()) && /These 3 workspaces existed before the update/.test(await notice.innerText()), (await notice.innerText()).slice(0, 300));
check("it changes nothing by being shown", (await sent("set_workspace_setting")).length === 0 && (await sent("mcp_allowed_notice_dismiss")).length === 0);

await notice.locator('li[data-workspace="ws-example"] [data-action="mcp-keep-out"]').click();
await settle(page);
const off = await sent("set_workspace_setting");
check("Keep assistants out turns that workspace's switch off, and only it",
  off.length === 1 && off[0].args.workspaceId === "ws-example" && off[0].args.key === "mcpAllowed" && off[0].args.value === null, JSON.stringify(off));
check("and the workspace leaves the list", JSON.stringify(await listed()) === JSON.stringify(["Unassigned", "Other Org"]), JSON.stringify(await listed()));
check("the count follows", /These 2 workspaces/.test(await notice.innerText()));

await notice.locator('li[data-workspace="ws-other"] [data-action="mcp-keep-out"]').click();
await settle(page);
check("with one left it speaks of one", /This workspace existed before the update/.test(await notice.innerText()), (await notice.innerText()).slice(0, 200));

await notice.locator('[data-action="mcp-allowed-notice-done"]').click();
await settle(page);
check("Got it puts the notice away", (await sent("mcp_allowed_notice_dismiss")).length === 1 && (await notice.count()) === 0);
check("and keeps nobody else out", (await sent("set_workspace_setting")).length === 2);

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
