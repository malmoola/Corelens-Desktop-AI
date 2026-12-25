// Settings → AI: letting Claude use Corelens through MCP. Off until
// switched on; the setup commands shown with this installation's path; the
// list of what Claude asked and was given, its export and clearing; and the
// status strip naming the tool while a call runs. The stub stands in for
// the backend and records every message the page sends. Invented names and
// documentation-range addresses only.
import { chromium, recordTexts, settle, openSettingsSection, answerAsk } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "ai", name: "Example project", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const EXE = "C:\\Program Files\\Corelens Desktop AI\\corelens-desktop-ai.exe";
const ACTIVITY = [
  { id: 2, atMs: NOW + 2000, projectId: "ai", tool: "run_show_command", arguments: '{"target":"SW1","command":"show ip arp"}', device: "SW1", address: "192.0.2.10", command: "show ip arp", outcome: "ok", result: "SW1 (192.0.2.10) · Cisco IOS / IOS-XE · `show ip arp`\nInternet  192.0.2.1  0  0000.0000.0001  ARPA  Vlan10\n", bytes: 90, durationMs: 1200 },
  { id: 1, atMs: NOW + 1000, projectId: "ai", tool: "get_config", arguments: '{"target":"SW1"}', device: "SW1", address: "", command: "", outcome: "withheld", result: "This result was withheld", bytes: 24, durationMs: 4 },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, exe, activity }) => {
  window.__calls = [];
  window.__enabled = false;
  window.__ws = {};
  window.__activity = activity;
  window.__listeners = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  const status = () => ({
    // As Rust reports it: local only turns the bridge off whatever its switch.
    enabled: window.__enabled && !window.__localOnly,
    localOnly: !!window.__localOnly,
    listening: window.__enabled && !window.__localOnly,
    error: null,
    executable: exe,
    // As Rust writes them for an executable whose path has a space.
    setups: [
      { client: "claudeCode", text: `claude mcp add --transport stdio --scope user corelens -- "${exe}" --mcp` },
      { client: "claudeDesktop", text: JSON.stringify({ mcpServers: { corelens: { command: exe, args: ["--mcp"] } } }, null, 2) },
      { client: "vscode", text: JSON.stringify({ servers: { corelens: { type: "stdio", command: exe, args: ["--mcp"] } } }, null, 2) },
      { client: "vscodeCli", text: JSON.stringify({ mcpServers: { corelens: { type: "stdio", command: exe, args: ["--mcp"], tools: ["*"] } } }, null, 2) },
      { client: "copilotCli", text: `copilot mcp add corelens -- "${exe}" --mcp` },
      { client: "visualStudio", text: JSON.stringify({ servers: { corelens: { type: "stdio", command: exe, args: ["--mcp"] } } }, null, 2) },
      { client: "codex", text: `[mcp_servers.corelens]\ncommand = ${JSON.stringify(exe)}\nargs = ["--mcp"]` },
      { client: "cursor", text: JSON.stringify({ mcpServers: { corelens: { command: exe, args: ["--mcp"] } } }, null, 2) },
      { client: "windsurf", text: JSON.stringify({ mcpServers: { corelens: { command: exe, args: ["--mcp"] } } }, null, 2) },
      { client: "gemini", text: JSON.stringify({ mcpServers: { corelens: { command: exe, args: ["--mcp"] } } }, null, 2) },
      { client: "other", text: `"${exe}" --mcp` },
    ],
  });
  window.__copied = [];
  Object.defineProperty(navigator, "clipboard", { value: { writeText: (x) => { window.__copied.push(x); return Promise.resolve(); } }, configurable: true });
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { (window.__listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(args?.projectId ? { exportFolder: "/nowhere/exports" } : {}) });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve(status());
      if (cmd === "mcp_set_enabled") {
        if (args.enabled && window.__localOnly) return Promise.reject("Local only is on, so the AI bridge stays off. Turn Local only off in Settings → AI to use it.");
        window.__enabled = !!args.enabled;
        return Promise.resolve(status());
      }
      if (cmd === "mcp_activity") return Promise.resolve(window.__activity);
      if (cmd === "mcp_clear_activity") { const n = window.__activity.length; window.__activity = []; return Promise.resolve(n); }
      if (cmd === "mcp_change_record") return Promise.resolve("# Change record — Example project\n");
      if (cmd === "mcp_activity_export") {
        if (args.format === "jsonl") return Promise.resolve('{"time":"2025-10-24T00:00:00Z","id":1,"tool":"run_show_command"}\n');
        if (args.format === "csv") return Promise.resolve("id,time,tool\r\n1,2025-10-24T00:00:00Z,run_show_command\r\n");
        return Promise.reject("The activity exports as jsonl or csv.");
      }
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }, { id: "ws-a", name: "Example Corp", createdMs: 1, unassigned: false }, { id: "ws-b", name: "Other Org", createdMs: 2, unassigned: false }], placement: { ai: window.__placeIn ?? "ws-a" } });
      if (cmd === "get_workspace_settings") return Promise.resolve({ ...(window.__ws[args.workspaceId] ?? {}) });
      if (cmd === "set_workspace_setting") {
        const w = (window.__ws[args.workspaceId] ??= {});
        if (args.value == null) delete w[args.key]; else w[args.key] = args.value;
        return Promise.resolve({ ...w });
      }
      // The rest of Settings → AI, as Rust answers it with nothing set up.
      if (cmd === "ai_setting_set" && args.key === "aiLocalOnly") window.__localOnly = args.value === "1";
      if (cmd === "ai_setting_set" && args.key === "aiHoldPersonal") window.__holdPersonal = args.value === "1";
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve({ localOnly: !!window.__localOnly || window.__ws[window.__placeIn ?? "ws-a"]?.aiLocalOnly === "1", localOnlyApp: !!window.__localOnly, holdPersonal: !!window.__holdPersonal, chatEnabled: false, provider: window.__localOnly ? "ollama" : "anthropic", models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: "/nowhere/example-project-ai-change-record.md" });
      if (cmd === "save_export") return Promise.resolve();
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const id of window.__listeners[event] ?? []) {
      if (window[`_${id}`]) window[`_${id}`]({ event, id, payload });
    }
  };
}, { p: project, exe: EXE, activity: ACTIVITY });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
// The application's settings are on the start screen, before any project.
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "ai");

const ai = page.locator('[data-region="ai"]');
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);

// ------------------------------------------------- off by default
check("the start screen's Settings has an AI block, listed in the nav", (await ai.count()) === 1 && (await page.locator(".cv-settings-nav", { hasText: "AI" }).count()) === 1);
check("it names more than one assistant, and that none connects to a device",
  /Claude, GitHub Copilot, ChatGPT and Codex, Cursor, Gemini/.test(await ai.innerText()) && /The assistant never connects to a device/.test(await ai.innerText()), (await ai.innerText()).slice(0, 300));
check("and what reaches the company behind it, and that this part of Corelens sends nothing there itself",
  /reaches the company behind it \(Anthropic, GitHub, OpenAI, Google…\)/.test(await ai.innerText()) && /sends nothing to any of them itself and holds no key/.test(await ai.innerText()));
check("the switch is off until somebody turns it on", !(await ai.locator('[data-field="mcp-enabled"]').isChecked()));
check("and says nothing is listening", (await ai.locator('[data-hint="mcp-state"]').getAttribute("data-tone")) === "off");
check("nothing was asked to listen on load", (await sent("mcp_set_enabled")).length === 0);
check("the setup commands are not shown while off", (await ai.locator('[data-region="ai-setup"]').count()) === 0);

// ------------------------------------------------- switching it on
// Asked first: what an assistant is given, and that it passes it on.
const ask = page.locator('[data-region="ask"]');
await ai.locator('[data-field="mcp-enabled"]').click();
await settle(page);
check("switching assistants on asks first, saying what one is given and where it goes",
  (await ask.count()) === 1 && /^Let AI assistants on this computer use Corelens\?/.test(await ask.innerText()) && /passes that on to its own AI provider/.test(await ask.innerText()) && /Nothing goes to Ritaj LLC/.test(await ask.innerText()),
  (await ask.count()) ? (await ask.innerText()).slice(0, 200) : "no question");
check("and nothing is asked to listen while it is asked", (await sent("mcp_set_enabled")).length === 0);
await ask.locator('[data-action="ask-no"]').click();
await settle(page);
check("Cancel leaves assistants off", (await sent("mcp_set_enabled")).length === 0 && !(await ai.locator('[data-field="mcp-enabled"]').isChecked()));
await ai.locator('[data-field="mcp-enabled"]').click();
await settle(page);
await ask.locator('[data-action="ask-yes"]').click();
await settle(page);
const on = await sent("mcp_set_enabled");
check("switching on sends one request to listen", on.length === 1 && on[0].args.enabled === true, JSON.stringify(on));
check("and the state says an MCP client can use the open project", (await ai.locator('[data-hint="mcp-state"]').getAttribute("data-tone")) === "on");
const setupShown = () => ai.locator('[data-field="mcp-setup-text"]').innerText();
const clients = await ai.locator('[data-field="mcp-client"] option').allInnerTexts();
check("one dropdown names every assistant it can set up",
  JSON.stringify(clients) === JSON.stringify(["Claude Code", "Claude Desktop", "GitHub Copilot in VS Code (Local agent)", "GitHub Copilot in VS Code (Copilot CLI agent)", "GitHub Copilot CLI", "GitHub Copilot in Visual Studio or JetBrains", "ChatGPT desktop / OpenAI Codex", "Cursor", "Windsurf", "Gemini CLI", "Any other MCP client"]), JSON.stringify(clients));
check("and one setup is shown at a time", (await ai.locator('[data-field="mcp-setup-text"]').count()) === 1 && (await ai.locator('[data-action="copy-mcp-setup"]').count()) === 1);
check("Claude Code's command first, naming this installation, with --mcp", (await setupShown()) === `claude mcp add --transport stdio --scope user corelens -- "${EXE}" --mcp`, await setupShown());
await ai.locator('[data-field="mcp-client"]').selectOption("claudeDesktop");
const desktop = JSON.parse(await setupShown());
check("Claude Desktop's entry starts the same executable", desktop.mcpServers.corelens.command === EXE && desktop.mcpServers.corelens.args[0] === "--mcp");
await ai.locator('[data-field="mcp-client"]').selectOption("vscode");
const vscode = JSON.parse(await setupShown());
check("Copilot in VS Code: a stdio server under servers, and how to reach it in Agent mode",
  vscode.servers.corelens.type === "stdio" && vscode.servers.corelens.command === EXE && /Agent mode/.test(await ai.locator('[data-hint="mcp-client-hint"]').innerText()));
check("and says which agent reads it", /Local agent/.test(await ai.locator('[data-hint="mcp-client-hint"]').innerText()) && /Copilot CLI agent does not read this file/.test(await ai.locator('[data-hint="mcp-client-hint"]').innerText()));
await ai.locator('[data-field="mcp-client"]').selectOption("vscodeCli");
{
  const cli = JSON.parse(await setupShown());
  const hint = await ai.locator('[data-hint="mcp-client-hint"]').innerText();
  check("Copilot in VS Code on the Copilot CLI agent: Copilot's own file, under mcpServers, with its tools",
    cli.mcpServers.corelens.type === "stdio" && cli.mcpServers.corelens.command === EXE && cli.mcpServers.corelens.tools[0] === "*" && cli.servers === undefined && /\.copilot\\mcp-config\.json/.test(hint), hint);
}
await ai.locator('[data-field="mcp-client"]').selectOption("codex");
check("ChatGPT desktop / Codex: the config.toml entry, and what a browser cannot do",
  (await setupShown()).startsWith("[mcp_servers.corelens]\ncommand = ") && /ChatGPT in a browser cannot start a program/.test(await ai.locator('[data-hint="mcp-client-hint"]').innerText()));
await ai.locator('[data-field="mcp-client"]').selectOption("copilotCli");
await settle(page);
// "Copied" is on the button for a moment only: what it showed is recorded.
const copyLabels = await recordTexts(ai.locator('[data-action="copy-mcp-setup"]'));
await ai.locator('[data-action="copy-mcp-setup"]').click();
await settle(page);
check("Copy copies exactly the setup shown", (await page.evaluate(() => window.__copied.at(-1))) === `copilot mcp add corelens -- "${EXE}" --mcp`);
check("and says it did", (await copyLabels()).includes("Copied"), JSON.stringify(await copyLabels()));
check("the choice is remembered", (await page.evaluate(() => localStorage.getItem("corelens.ai.mcpClient"))) === "copilotCli");

check("the start screen's AI block lists no project's activity", (await page.locator('[data-region="ai-mcp-activity"]').count()) === 0 && (await page.locator('[data-region="ai-changes"]').count()) === 0);

// ------------------------------------------------- what Claude asked, inside the project
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
const mine = page.locator('[data-region="ai-project"]');
check("a project's Settings has AI in this project, and not the application's AI", (await mine.count()) === 1 && (await ai.count()) === 0 && (await page.locator('[data-field="mcp-enabled"]').count()) === 0);
const rows = mine.locator('[data-region="ai-activity"] li');
check("every call for the project is listed, newest first", (await rows.count()) === 2 && (await rows.first().getAttribute("data-tool")) === "run_show_command");
check("a call names its device and command", /run_show_command.*on SW1.*show ip arp.*answered/s.test(await rows.first().innerText()), await rows.first().innerText());
check("a withheld result says why", /withheld \(looked like a secret\)/.test(await rows.nth(1).innerText()));
await rows.first().locator("summary").click();
check("and opens to exactly what Claude was given", /Internet  192\.0\.2\.1/.test(await rows.first().locator(".cv-ai-result").innerText()));

await mine.locator('[data-action="ai-export"]').click();
await settle(page);
check("the change record is saved through the save dialog", (await sent("mcp_change_record")).length === 1 && (await sent("save_export")).length === 1);
check("in the project's export folder, without asking, and said", (await sent("pick_export_target"))[0]?.args.folder === "/nowhere/exports" && /Saved to \/nowhere\/example-project-ai-change-record\.md/.test(await mine.locator('[data-hint="saved-to"]').innerText()), JSON.stringify(await sent("pick_export_target")));
check("under the project's name", /^example-project-ai-change-record-[\d-]{17}\.md$/.test((await sent("pick_export_target"))[0]?.args.filename ?? ""), JSON.stringify(await sent("pick_export_target")));

await mine.locator('[data-action="ai-export-jsonl"]').click();
await settle(page);
await mine.locator('[data-action="ai-export-csv"]').click();
await settle(page);
const exported = (await sent("mcp_activity_export")).map((c) => c.args.format);
const exportNames = (await sent("pick_export_target")).map((c) => c.args.filename);
const exportBodies = (await sent("save_export")).map((c) => Buffer.from(String(c.args.contentsB64 ?? ""), "base64").toString("utf8"));
check("the activity is exported as JSON lines and as CSV, each through the save dialog", JSON.stringify(exported) === '["jsonl","csv"]' && (await sent("save_export")).length === 3, JSON.stringify(exported));
check("under the project's name, with the moment, so that no later file replaces one of a record since cleared, and their own extensions", /^example-project-ai-activity-[\d-]{17}\.jsonl$/.test(exportNames[1] ?? "") && /^example-project-ai-activity-[\d-]{17}\.csv$/.test(exportNames[2] ?? ""), JSON.stringify(exportNames));
check("what is saved is what Corelens exported", exportBodies[1]?.startsWith('{"time"') && exportBodies[2]?.startsWith("id,time,tool"), JSON.stringify(exportBodies));

// ------------------------------------------------- the status strip
check("nothing in the top bar while Claude is idle", (await page.locator('[data-region="ai-busy"]').count()) === 0);
await page.evaluate(() => window.__emit("corelens://mcp-activity", { tool: "run_show_command", device: "SW1", running: true, outcome: "" }));
await settle(page);
check("a running call is named in the top bar, with its device", (await page.locator('[data-region="ai-busy"]').innerText()) === "AI: run_show_command on SW1\u2026", await page.locator('[data-region="ai-busy"]').innerText().catch(() => ""));
await page.evaluate(() => window.__emit("corelens://mcp-activity", { tool: "run_show_command", device: "SW1", running: false, outcome: "ok" }));
await settle(page);
check("and goes when it ends", (await page.locator('[data-region="ai-busy"]').count()) === 0);

// ------------------------------------------------- clearing, switching off
// Clear asks first, saying how much goes: it deleted the project's whole
// record of what the AI asked and ran on one click.
const entries = await mine.locator('[data-region="ai-activity"] > li').count();
await mine.locator('[data-action="ai-clear"]').click();
const clearAsked = await answerAsk(page, false);
check("Clear asks before deleting the record, saying how many entries go",
  (await sent("mcp_clear_activity")).length === 0 && new RegExp(`\\b${entries}\\b`).test(clearAsked ?? ""), clearAsked ?? "no question");
check("and keeping it deletes nothing", (await sent("mcp_clear_activity")).length === 0 && (await mine.locator('[data-region="ai-activity"] > li').count()) === entries);
await mine.locator('[data-action="ai-clear"]').click();
await answerAsk(page, true);
check("clearing empties the list", (await mine.locator('[data-hint="ai-no-activity"]').count()) === 1 && (await sent("mcp_clear_activity")).length === 1);

// ------------------------------------------------- switching off, from the start screen again
await page.evaluate(() => window.__cvStore.getState().closeProject());
await settle(page);
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "ai");
await ai.locator('[data-field="mcp-enabled"]').uncheck();
await settle(page);
const off = await sent("mcp_set_enabled");
check("switching off asks the bridge to stop", off.length === 2 && off[1].args.enabled === false);
check("and the setup commands go with it", (await ai.locator('[data-region="ai-setup"]').count()) === 0);

// ------------------------------------------------- local only turns the bridge off
await ai.locator('[data-field="mcp-enabled"]').click();
await settle(page);
if (await ask.count()) await ask.locator('[data-action="ask-yes"]').click();
await settle(page);
check("(the bridge is on again before local only)", await ai.locator('[data-field="mcp-enabled"]').isChecked());
await ai.locator('[data-field="ai-local-only"]').click();
await settle(page);
check("with local only on, the bridge shows off, cannot be switched on, and says why",
  !(await ai.locator('[data-field="mcp-enabled"]').isChecked()) && (await ai.locator('[data-field="mcp-enabled"]').isDisabled())
  && /local only is on/i.test(await ai.locator('[data-hint="mcp-state"]').innerText()) && (await ai.locator('[data-region="ai-setup"]').count()) === 0,
  await ai.locator('[data-hint="mcp-state"]').innerText().catch(() => "no state"));
await ai.locator('[data-field="ai-local-only"]').click();
await settle(page);
check("local only off: the bridge follows its own switch again", (await ai.locator('[data-field="mcp-enabled"]').isChecked()) && !(await ai.locator('[data-field="mcp-enabled"]').isDisabled()));

// ------------------------------------------------- personal identifiers held back
const personal = ai.locator('[data-field="ai-hold-personal"]');
check("holding back personal identifiers is a tick of its own, off until ticked",
  (await personal.count()) === 1 && !(await personal.isChecked()) && (await sent("ai_setting_set")).every((c) => c.args.key !== "aiHoldPersonal"));
await personal.click();
await settle(page);
const held = (await sent("ai_setting_set")).filter((c) => c.args.key === "aiHoldPersonal");
check("ticked, it is kept and shows ticked", held.length === 1 && held[0].args.value === "1" && (await personal.isChecked()), JSON.stringify(held));
await personal.click();
await settle(page);
const unheld = (await sent("ai_setting_set")).filter((c) => c.args.key === "aiHoldPersonal");
check("unticked, it is cleared", unheld.length === 2 && unheld[1].args.value === null && !(await personal.isChecked()), JSON.stringify(unheld));

// ------------------------------------------------- the workspace's own switches, inside a project
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
const wsBox = page.locator('[data-region="ai-workspace"]');
const sign = page.locator('[data-region="workspace-sign"]');
const signState = async () => ((await sign.count()) === 1 ? await sign.getAttribute("data-state") : "none");
check("the top bar says assistants are kept out while the workspace has not let them in", (await signState()) === "assistantsOut" && /Assistants kept out/.test(await sign.innerText()), await signState());
check("a project's AI settings name its workspace and have both switches, off", (await wsBox.count()) === 1 && /This workspace: Example Corp/.test(await wsBox.innerText())
  && !(await wsBox.locator('[data-field="ws-local-only"]').isChecked()) && !(await wsBox.locator('[data-field="ws-mcp-allowed"]').isChecked()));
check("it says how the two combine with this computer's switch", /combine with this computer/.test(await wsBox.innerText()) && /Local only is off for this workspace and for this computer/.test(await wsBox.innerText()));
await wsBox.locator('[data-field="ws-mcp-allowed"]').click();
await settle(page);
const wsSet = await sent("set_workspace_setting");
check("Let assistants use Corelens writes that workspace's mcpAllowed only", wsSet.length === 1 && wsSet[0].args.workspaceId === "ws-a" && wsSet[0].args.key === "mcpAllowed" && wsSet[0].args.value === "1", JSON.stringify(wsSet));
check("and says assistants can use it", /Assistants can use this workspace/.test(await wsBox.locator('[data-hint="ws-mcp-allowed-note"]').innerText()));
check("the top bar follows it: assistants allowed", (await signState()) === "assistantsAllowed" && /Assistants allowed/.test(await sign.innerText()), await signState());
await wsBox.locator('[data-field="ws-local-only"]').click();
await settle(page);
check("Local only for this workspace writes aiLocalOnly for it, and never the application's setting",
  (await sent("set_workspace_setting")).at(-1).args.key === "aiLocalOnly" && (await sent("ai_setting_set")).filter((c) => c.args.key === "aiLocalOnly").length === 2);
check("it says the switch is the workspace's alone, and assistants are refused while it is on",
  (await wsBox.locator('[data-hint="ws-local-only-note"]').getAttribute("data-by")) === "workspace" && /refused here because local only is on/.test(await wsBox.locator('[data-hint="ws-mcp-allowed-note"]').innerText()));
check("the top bar says local only while the workspace's switch is on", (await signState()) === "localOnly" && /Local only/.test(await sign.innerText()), await signState());
await wsBox.locator('[data-field="ws-local-only"]').click();
await settle(page);
check("turning it off brings the top bar back to assistants allowed", (await signState()) === "assistantsAllowed", await signState());
check("turning it off restores the assistants' state", /Assistants can use this workspace/.test(await wsBox.locator('[data-hint="ws-mcp-allowed-note"]').innerText()));

// Another workspace has its own state.
await page.evaluate(() => window.__cvStore.getState().closeProject());
await page.evaluate(() => { window.__placeIn = "ws-b"; });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
check("the top bar shows the other workspace's own state: assistants kept out", (await signState()) === "assistantsOut", await signState());
check("a project in another workspace shows that workspace's own state", /This workspace: Other Org/.test(await wsBox.innerText()) && !(await wsBox.locator('[data-field="ws-mcp-allowed"]').isChecked()));

// This computer's switch holds everywhere and disables the workspace's.
await page.evaluate(() => { window.__localOnly = true; });
await page.evaluate(() => window.__cvStore.getState().closeProject());
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
check("while this computer's local only is on, the workspace's controls are held and say why",
  (await wsBox.locator('[data-field="ws-local-only"]').isChecked()) && (await wsBox.locator('[data-field="ws-local-only"]').isDisabled()) && (await wsBox.locator('[data-field="ws-mcp-allowed"]').isDisabled())
  && (await wsBox.locator('[data-hint="ws-local-only-note"]').getAttribute("data-by")) === "app", await wsBox.innerText());
check("and the top bar says local only, from this computer", (await signState()) === "localOnly" && /this computer/.test((await sign.getAttribute("title")) ?? ""), await signState());


// ------------------------------------------------- every workspace's switches, on the start screen
await page.evaluate(() => window.__cvStore.getState().closeProject());
await settle(page);
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "ai");
const every = page.locator('[data-region="ai-every-workspace"]');
const wsRow = (id) => every.locator(`tr[data-workspace="${id}"]`);
check("the application's Settings lists every workspace with its two switches",
  (await every.count()) === 1 && (await every.locator("tbody tr").count()) === 3
  && /Example Corp/.test(await wsRow("ws-a").innerText()) && /Other Org/.test(await wsRow("ws-b").innerText()) && /Unassigned/.test(await wsRow("unassigned").innerText())
  && (await every.locator('[data-field="ws-local-only"]').count()) === 3 && (await every.locator('[data-field="ws-mcp-allowed"]').count()) === 3,
  await every.innerText().catch(() => "missing"));
check("each workspace's values are read with the same command the project's screen uses",
  (await sent("get_workspace_settings")).some((c) => c.args.workspaceId === "ws-b") && (await sent("get_workspace_settings")).some((c) => c.args.workspaceId === "unassigned"));
check("while this computer's local only is on, every workspace's switches are held and say why",
  (await every.locator("input:not([disabled])").count()) === 0 && (await every.locator('[data-field="ws-local-only"]:checked').count()) === 3 && (await every.locator('[data-hint="ws-all-held"]').count()) === 1);
await ai.locator('[data-field="ai-local-only"]').click();
await settle(page);
check("with it off, the controls are free again and the note goes",
  (await every.locator("input[disabled]").count()) === 0 && (await every.locator('[data-hint="ws-all-held"]').count()) === 0);
check("two workspaces show their own states: Example Corp lets assistants in, Other Org keeps them out",
  (await wsRow("ws-a").getAttribute("data-state")) === "assistantsAllowed" && (await wsRow("ws-a").locator('[data-field="ws-mcp-allowed"]').isChecked())
  && (await wsRow("ws-b").getAttribute("data-state")) === "assistantsOut" && !(await wsRow("ws-b").locator('[data-field="ws-mcp-allowed"]').isChecked()));
const beforeSets = (await sent("set_workspace_setting")).length;
const appSets = (await sent("ai_setting_set")).filter((c) => c.args.key === "aiLocalOnly").length;
await wsRow("ws-b").locator('[data-field="ws-local-only"]').click();
await settle(page);
let wsSets = (await sent("set_workspace_setting")).slice(beforeSets);
check("Local only on a row writes that workspace's aiLocalOnly with the project screen's command, and never the application's",
  wsSets.length === 1 && wsSets[0].args.workspaceId === "ws-b" && wsSets[0].args.key === "aiLocalOnly" && wsSets[0].args.value === "1"
  && (await sent("ai_setting_set")).filter((c) => c.args.key === "aiLocalOnly").length === appSets, JSON.stringify(wsSets));
check("and only that row says local only", (await wsRow("ws-b").getAttribute("data-state")) === "localOnly" && (await wsRow("ws-a").getAttribute("data-state")) === "assistantsAllowed");
await wsRow("ws-b").locator('[data-field="ws-mcp-allowed"]').click();
await settle(page);
wsSets = (await sent("set_workspace_setting")).slice(beforeSets);
check("Let assistants use Corelens on a row writes that workspace's mcpAllowed",
  wsSets.length === 2 && wsSets[1].args.workspaceId === "ws-b" && wsSets[1].args.key === "mcpAllowed" && wsSets[1].args.value === "1", JSON.stringify(wsSets));
await wsRow("ws-a").locator('[data-field="ws-mcp-allowed"]').click();
await settle(page);
wsSets = (await sent("set_workspace_setting")).slice(beforeSets);
check("unticking it clears that workspace's value, another workspace's is untouched",
  wsSets.length === 3 && wsSets[2].args.workspaceId === "ws-a" && wsSets[2].args.key === "mcpAllowed" && wsSets[2].args.value === null
  && (await wsRow("ws-a").getAttribute("data-state")) === "assistantsOut" && (await wsRow("ws-b").locator('[data-field="ws-mcp-allowed"]').isChecked()), JSON.stringify(wsSets));
// What was set here is what a project of that workspace shows.
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
check("a project of Other Org shows the switches set on the start screen, and the top bar says local only",
  /This workspace: Other Org/.test(await wsBox.innerText()) && (await wsBox.locator('[data-field="ws-local-only"]').isChecked())
  && (await wsBox.locator('[data-hint="ws-local-only-note"]').getAttribute("data-by")) === "workspace" && (await wsBox.locator('[data-field="ws-mcp-allowed"]').isChecked())
  && (await signState()) === "localOnly", await signState());


await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
