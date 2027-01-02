// The in-app AI chat and the approval of a configuration change, against a
// stubbed backend that records every message the page sends and lets the
// harness play Rust's events: the Ask AI button and its shortcut, the chat
// resized from its edges, its corner and the keyboard, filled to the window,
// the button dragged and kept inside a smaller window, a turn
// streamed with a tool call and a parsed table, Stop, a question about a
// device from the inspector, the approval dialog with a hard block (the
// name typed), a high-risk device with no hard block (the name typed too),
// a medium-risk one with a tick, approve, deny, a rollback planned after a failed verification,
// what Corelens sent to have the assistant carry on shown as a notice, the
// conversation and one answer exported as Markdown, and
// Settings → AI in its four parts with nothing sent to a provider while
// the chat is off. Invented names and documentation-range addresses only.
import { chromium, settle, openSettingsSection, answerAsk } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "p1", name: "Example project", createdAt: NOW, updatedAt: NOW },
  document: {
    nodes: [{ id: "n1", type: "device", position: { x: 260, y: 220 }, data: { label: "SW1", deviceType: "switch", tags: [], addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }] } }],
    edges: [],
    probes: [],
    canvas: {},
  },
};

// `agreed`: whether the person has agreed to questions going to the
// provider chosen; a chat that is on is one somebody agreed to, unless said.
const settings = (enabled, agreed = enabled) => ({
  chatEnabled: enabled,
  agreed,
  provider: "anthropic",
  models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3", local: "example/model-a" },
  openaiBaseUrl: "https://api.openai.com/v1",
  openaiStyle: "responses",
  ollamaBaseUrl: "http://localhost:11434",
  // Rust's default context length for both local providers.
  contextTokens: { ollama: 65536, local: 32768 },
  // Rust's default for the local AI server when none is set.
  localBaseUrl: "http://localhost:1234/v1",
  maxToolCalls: 15,
  toolOutputChars: 12000,
  chatRetentionDays: 90,
  auditRetentionDays: 90,
  proposalTimeoutMinutes: 10,
  // A chat that is on has its provider's key kept, unless said: Rust
  // refuses a question without one.
  keys: { anthropic: enabled, openai: false, snowflake: false, local: false },
  // Rust's defaults: diagnose only for a model on this computer.
  mayChange: { anthropic: true, openai: true, ollama: false, snowflake: true, local: false },
});

const target = (over) => ({
  seq: 0, device: "SW1", address: "192.0.2.10", platform: "ciscoIos", platformName: "Cisco IOS / IOS-XE",
  commands: ["interface Vlan10", " shutdown"], verifyCommands: ["show interfaces status"], verifyRatings: ["light"],
  assessment: { class: "high", hardBlocks: [{ command: "shutdown", risk: "This changes Vlan10, which carries 192.0.2.10 — the address Corelens and the engineer reach the device on." }], summary: "1 line can cut the device off or restart it; type the device's name to approve." },
  predicted: [{ mark: " ", text: "interface Vlan10" }, { mark: "+", text: " shutdown" }], predictedIsModel: true,
  rollbackPlan: "Snapshot copied to flash first; rollback with configure replace.", status: "pending", message: "", snapshot: "",
  actual: [], push: [], verification: [], rollback: [], confirmByMs: null, updatedMs: NOW,
  ...over,
});
const change = (id, over, targets) => ({
  id, projectId: "p1", kind: "change", source: "chat", proposer: "Corelens chat (anthropic, claude-opus-5-5)", reason: "test the dialog",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, status: "pending", decidedMs: null, decidedBy: "", note: "",
  targets: targets ?? [target({})], ...over,
});

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, s0 }) => {
  window.__calls = [];
  window.__settings = s0;
  window.__listeners = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      // Listeners kept by the id listen returns, so unlisten removes them
      // the way Tauri does.
      if (cmd === "plugin:event|listen") { const eid = next++; (window.__listeners[args.event] ??= []).push({ eid, handler: args.handler }); return Promise.resolve(eid); }
      if (cmd === "plugin:event|unlisten") { window.__listeners[args.event] = (window.__listeners[args.event] ?? []).filter((l) => l.eid !== args.eventId); return Promise.resolve(); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(args?.projectId ? { exportFolder: "/nowhere/exports" } : {}) });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve(window.__settings);
      if (cmd === "ai_setting_set") {
        // As Rust keeps it: turning the chat off or choosing another provider
        // leaves nothing agreed.
        if (args.key === "aiChatEnabled") window.__settings = { ...window.__settings, chatEnabled: args.value === "1", agreed: args.value === "1" ? window.__settings.agreed : false };
        // What is agreed to has to be what is chosen: the page says what its
        // question named, and an answer to a question that no longer names
        // what is chosen is refused.
        if (args.key === "aiChatAgreed") {
          const s = window.__settings;
          const chosen = s.provider === "openai" ? `openai ${s.openaiBaseUrl}` : s.provider === "ollama" ? `ollama ${s.ollamaBaseUrl}` : s.provider === "snowflake" ? `snowflake ${(s.snowflakeAccount ?? "").trim()}` : s.provider;
          if (args.value !== null && args.value !== chosen) return Promise.reject("The provider or its address changed while the question was open, so nothing was agreed. Turn the chat on again to be asked about what is chosen now.");
          window.__settings = { ...s, agreed: args.value !== null };
        }
        if (args.key === "aiProvider") window.__settings = { ...window.__settings, provider: args.value, agreed: false };
        // As Rust does: local only moves the chat to Ollama.
        if (args.key === "aiLocalOnly") window.__settings = { ...window.__settings, localOnly: args.value === "1", ...(args.value === "1" ? { provider: "ollama", agreed: false } : {}) };
        if (args.key.startsWith("aiMayChange.")) window.__settings = { ...window.__settings, mayChange: { ...window.__settings.mayChange, [args.key.slice(12)]: args.value === "1" } };
        if (args.key.startsWith("aiContext.")) window.__settings = { ...window.__settings, contextTokens: { ...window.__settings.contextTokens, [args.key.slice(10)]: args.value === null ? 32768 : Number(args.value) } };
        if (args.key.startsWith("aiModel.")) window.__settings = { ...window.__settings, models: { ...window.__settings.models, [args.key.slice(8)]: args.value } };
        if (args.key === "aiAnthropicWorkspace") window.__settings = { ...window.__settings, anthropicWorkspace: args.value };
        if (args.key === "aiSnowflakeAccount") window.__settings = { ...window.__settings, snowflakeAccount: args.value };
        // Keeping a setting takes a moment in the app; `__slow` makes it
        // take that long here. The answer is the settings as this write
        // left them.
        const kept = window.__settings;
        return window.__slow ? new Promise((done) => setTimeout(() => done(kept), window.__slow)) : Promise.resolve(kept);
      }
      if (cmd === "ai_test_connection") return window.__testRefused ? Promise.reject(window.__testRefused) : Promise.resolve("Connected: the provider answered.");
      // As Rust answers it: what a chat with the whole tool list needs, and,
      // asked to read, what LM Studio says its model is loaded with.
      if (cmd === "ai_context_check") {
        const s = window.__settings;
        const setting = s.contextTokens?.[args.provider] ?? (args.provider === "ollama" ? 65536 : 32768);
        const loaded = args.read && args.provider === "local" ? 4096 : null;
        const needed = 24000;
        const model = s.models[args.provider] ?? "";
        const fix = (loaded ?? setting) >= needed ? "" : args.provider === "ollama"
          ? "Raise Context length (tokens) for Ollama in Settings → AI → AI providers, to 65536 or more, or clear this conversation and ask again."
          : `Reload the model with a larger context, for example lms load ${model} --context-length 65536, or clear this conversation and ask again.`;
        return Promise.resolve({ setting, loaded, max: loaded ? 131072 : null, needed, model, fix });
      }
      if (cmd === "ai_models" && args.provider === "ollama") return Promise.resolve([{ id: "qwen3", label: "8.2B", tools: true, cloud: false }, { id: "gpt-oss:120b-cloud", label: "", tools: true, cloud: true }]);
      if (cmd === "ai_key_import") { window.__settings = { ...window.__settings, keys: { ...window.__settings.keys, [args.provider]: true } }; return Promise.resolve(window.__settings); }
      // As Rust answers it: the kept messages, what ended or interrupted a
      // turn (notes), and of a turn still running the reply so far.
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: window.__history ?? [], session: { inputTokens: 0, outputTokens: 0 }, running: false, notes: [], streaming: "", waiting: null, ...(window.__historyMore ?? {}) });
      // As Rust refuses a question while another is being answered.
      if (cmd === "ai_chat_send" && window.__refuseSend) return Promise.reject(window.__refuseSend);
      // As Rust does: no question goes to a provider whose key is not kept.
      if (cmd === "ai_chat_send" && window.__settings.provider === "anthropic" && !window.__settings.keys.anthropic) return Promise.reject("No Anthropic API key is kept yet: copy one and press Paste key from the clipboard under Settings → AI → AI providers.");
      // As Rust answers a Stop with no turn to stop.
      if (cmd === "ai_chat_stop" && window.__nothingToStop) return Promise.resolve(false);
      if (cmd === "ai_chat_send" || cmd === "ai_chat_resume" || cmd === "ai_chat_stop" || cmd === "change_decide") return Promise.resolve(cmd === "ai_chat_stop" ? true : null);
      if (cmd === "change_plan_rollback") return Promise.resolve(window.__rolledBack);
      if (cmd === "change_read_back") return Promise.resolve(window.__readBack);
      if (cmd === "change_export") return Promise.resolve("# Configuration changes\n");
      if (cmd === "ai_chat_clear") return Promise.resolve(0);
      // As Rust builds it: the conversation from what is kept, or the one answer given.
      if (cmd === "ai_chat_export") return Promise.resolve(args.answer === null ? "# Assistant conversation: Example project\n\n## Question 1\n" : `# Assistant answer: Example project\n\n${args.answer}\n`);
      if (cmd === "cite_resolve") {
        if (args.handle.endsWith("/0123456789ab")) return Promise.resolve({ state: "found", cite: { run: "col-1", runSource: "live", device: "dev-sw1", table: "arp", command: "show ip arp", seq: 3, at: 1756000000003, atKind: "reply", handle: args.handle }, row: { _device: "dev-sw1", address: "192.0.2.50", interface: "Vlan10" }, raw: { state: "kept", text: "Internet  192.0.2.50  0  0200.0000.0050  ARPA  Vlan10" }, derivedFrom: [] });
        return Promise.resolve({ state: "changed", handle: args.handle });
      }
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [["corelens.log", 2048]], totalBytes: 2048, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "app_log_verbose") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: args.on ? Date.now() + 86400000 : 0 });
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: "/nowhere/x" });
      if (cmd === "save_export") return Promise.resolve();
      if (cmd === "diagnose_get") return window.__diagReport ? Promise.resolve(window.__diagReport) : Promise.reject("no such diagnosis");
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
  };
}, { p: project, s0: settings(false) });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const emit = (event, payload) => page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]);
const chat = page.locator('[data-region="ai-chat"]');

// ------------------------------------------------- the button and the shortcut
check("an Ask AI button sits over the workspace", (await page.locator('[data-action="ask-ai"]').count()) === 1);
check("the chat is closed until asked for", (await chat.count()) === 0);
await page.keyboard.press("Control+Shift+A");
await settle(page);
check("Ctrl+Shift+A opens it", (await chat.count()) === 1);
check("the chat says, always in view, that its answers can be wrong and are to be checked", (await chat.locator('[data-hint="ai-chat-caution"]').isVisible()) && /AI answers can be wrong\. Check them before you act on them\./.test(await chat.locator('[data-hint="ai-chat-caution"]').innerText()));
{
  // Off, a question can be written and waits; only Send is off. Its letters
  // are the box's: at a disabled box they were the diagram's shortcuts.
  await page.evaluate(() => { const s = window.__cvStore.getState(); const n = s.doc.pages[0].nodes[0]; s.onNodesChange([{ type: "select", id: n.id, selected: true }]); });
  const box = chat.locator('[data-field="ai-chat-input"]');
  const before = await page.evaluate(() => JSON.stringify([window.__cvStore.getState().doc.pages[0].nodes.length, window.__calls.length]));
  await box.click();
  await page.keyboard.type("why is it down? v h");
  await page.keyboard.press("Enter");
  await settle(page);
  check("with the chat off it says so, takes a question and sends nothing", (await chat.locator('[data-hint="ai-chat-off"]').count()) === 1 && (await box.inputValue()) === "why is it down? v h" && (await chat.locator('[data-action="ai-chat-send"]').isDisabled()) && (await sent("ai_chat_send")).length === 0, await box.inputValue());
  // Pressed beside the box, on the chat itself.
  await chat.locator('[data-hint="ai-chat-off"]').click();
  await page.keyboard.press("?");
  await page.keyboard.press("Delete");
  await settle(page);
  check("a key pressed in the chat never acts on the diagram", (await page.locator('[role="dialog"]', { hasText: "Keyboard" }).count()) === 0 && (await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.length)) === JSON.parse(before)[0], before);
  // Left with the project, closed any way, and in the box when it is opened.
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  if ((await chat.count()) === 0) { await page.evaluate(() => window.__cvStore.getState().setAiChatOpen(true)); await settle(page); }
  check("the project closed and opened again has the question still in the box", (await box.inputValue()) === "why is it down? v h", await box.inputValue());
  await box.fill("");
  await page.evaluate(() => window.__cvStore.setState({ aiChatContext: null }));
  await settle(page);
  check("cleared, it is kept no more", (await page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith("corelens.question.")).length)) === 0);
}
await page.keyboard.press("Control+Shift+A");
await settle(page);
check("and closes it again, to the button", (await chat.count()) === 0 && (await page.locator('[data-action="ask-ai"]').count()) === 1);
check("nothing was sent to a provider while off", (await sent("ai_chat_send")).length === 0 && (await sent("ai_models")).length === 0 && (await sent("ai_test_connection")).length === 0);

// ------------------------------------------------- a window that grows, a button that moves
{
  const near = (a, b, d = 2) => Math.abs(a - b) <= d;
  const kept = (key) => page.evaluate((k) => localStorage.getItem(k), key);
  const drag = async (from, to) => {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 8 });
    await page.mouse.up();
    await settle(page);
  };
  await page.locator('[data-action="ask-ai"]').click();
  await settle(page);
  const b0 = await chat.boundingBox();
  const left = await chat.locator('[data-region="ai-chat-edge-left"]').boundingBox();
  await drag({ x: left.x + 2, y: left.y + left.height / 2 }, { x: left.x + 2 - 200, y: left.y + left.height / 2 });
  const b1 = await chat.boundingBox();
  check("dragging the chat's left edge widens it, its right side staying put",
    near(b1.width, b0.width + 200) && near(b1.x + b1.width, b0.x + b0.width) && near(b1.height, b0.height), JSON.stringify([b0, b1]));
  const grip = chat.locator('[data-region="ai-chat-grip"]');
  const g = await grip.boundingBox();
  await drag({ x: g.x + 4, y: g.y + 4 }, { x: g.x + 4 - 40, y: g.y + 4 - 100 });
  const b2 = await chat.boundingBox();
  check("the top-left corner resizes both ways", near(b2.width, b1.width + 40) && near(b2.height, b1.height + 100), JSON.stringify([b1, b2]));
  check("and the size is remembered", JSON.stringify(JSON.parse((await kept("corelens.ai.chatSize")) ?? "null")) === JSON.stringify({ w: Math.round(b2.width), h: Math.round(b2.height) }), String(await kept("corelens.ai.chatSize")));
  await grip.focus();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowLeft");
  await settle(page);
  const b3 = await chat.boundingBox();
  check("the corner is reached from the keyboard, and the arrow keys resize the chat", near(b3.height, b2.height + 24) && near(b3.width, b2.width + 24), JSON.stringify([b2, b3]));
  const max = chat.locator('[data-region="ai-chat-maximise"]');
  await max.click();
  await settle(page);
  const full = await chat.boundingBox();
  check("Fill the window makes the chat as large as the window allows, and says it is on",
    full.width > 1400 && full.height > 900 && (await max.getAttribute("aria-pressed")) === "true" && (await chat.locator('[data-region="ai-chat-grip"]').count()) === 0, JSON.stringify(full));
  await max.click();
  await settle(page);
  const back = await chat.boundingBox();
  check("and pressed again it goes back to the size it had", near(back.width, b3.width) && near(back.height, b3.height), JSON.stringify([b3, back]));
  await chat.locator('[data-region="ai-chat-collapse"]').click();
  await settle(page);
  await page.locator('[data-action="ask-ai"]').click();
  await settle(page);
  const again = await chat.boundingBox();
  check("closed and opened again, it keeps its size", near(again.width, b3.width) && near(again.height, b3.height), JSON.stringify(again));
  await chat.locator('[data-region="ai-chat-collapse"]').click();
  await settle(page);

  const button = page.locator('[data-action="ask-ai"]');
  const s0 = await button.boundingBox();
  await drag({ x: s0.x + s0.width / 2, y: s0.y + s0.height / 2 }, { x: 300, y: 200 });
  const s1 = await button.boundingBox();
  check("the Ask AI button is dragged to where it is dropped", near(s1.x + s1.width / 2, 300) && near(s1.y + s1.height / 2, 200), JSON.stringify(s1));
  check("a drag does not open the chat", (await chat.count()) === 0);
  check("and the place is remembered", (await kept("corelens.ai.buttonAt")) === JSON.stringify({ x: Math.round(s1.x), y: Math.round(s1.y) }), String(await kept("corelens.ai.buttonAt")));
  await button.click();
  await settle(page);
  check("a click where it now is still opens the chat", (await chat.count()) === 1);
  await chat.locator('[data-region="ai-chat-collapse"]').click();
  await settle(page);
  await button.focus();
  await page.keyboard.press("Enter");
  await settle(page);
  check("and so does Enter on the button", (await chat.count()) === 1);
  await page.keyboard.press("Control+Shift+A");
  await settle(page);
  const s2 = await button.boundingBox();
  await drag({ x: s2.x + s2.width / 2, y: s2.y + s2.height / 2 }, { x: 1480, y: 980 });
  await page.setViewportSize({ width: 800, height: 560 });
  await settle(page);
  const s3 = await button.boundingBox();
  check("a window made smaller brings the button back inside it",
    s3.x >= 0 && s3.y >= 0 && s3.x + s3.width <= 800 && s3.y + s3.height <= 560, JSON.stringify(s3));
  await page.setViewportSize({ width: 1500, height: 1000 });
  await settle(page);
  const s4 = await button.boundingBox();
  check("and it stays in reach when the window grows again", s4.x + s4.width <= 1500 && s4.y + s4.height <= 1000 && s4.x > 1000, JSON.stringify(s4));
}

// ------------------------------------------------- nothing is sent before the person agreed
// The chat is on and nobody was asked: an install from before the question
// existed, or a provider chosen since.
const ask = page.locator('[data-region="ask"]');
await page.evaluate((s) => { window.__settings = s; }, settings(true, false));
await page.locator('[data-action="ask-ai"]').click();
await settle(page);
await chat.locator('[data-field="ai-chat-input"]').fill("Is SW1 healthy?");
await chat.locator('[data-field="ai-chat-input"]').press("Enter");
await settle(page);
check("a question on a chat nobody agreed to is asked about first, naming the provider",
  (await ask.count()) === 1 && /^Send to Anthropic\?/.test(await ask.innerText()) && /Nothing goes to Ritaj LLC/.test(await ask.innerText()), (await ask.count()) ? (await ask.innerText()).slice(0, 200) : "no question");
check("and nothing has gone to Rust for a provider yet", (await sent("ai_chat_send")).length === 0);
await ask.locator('[data-action="ask-no"]').click();
await settle(page);
check("Cancel sends nothing and agrees to nothing", (await sent("ai_chat_send")).length === 0 && !(await sent("ai_setting_set")).some((c) => c.args.key === "aiChatAgreed"));
check("and the question is still in the box", (await chat.locator('[data-field="ai-chat-input"]').inputValue()) === "Is SW1 healthy?");

// ------------------------------------------------- a turn
await chat.locator('[data-field="ai-chat-input"]').press("Enter");
await settle(page);
await ask.locator('[data-action="ask-yes"]').click();
await settle(page);
{
  const order = await page.evaluate(() => window.__calls.map((c) => (c.cmd === "ai_setting_set" ? `set:${c.args.key}` : c.cmd)).filter((c) => c === "set:aiChatAgreed" || c === "ai_chat_send"));
  check("Agree and send keeps the agreement, then sends", JSON.stringify(order) === '["set:aiChatAgreed","ai_chat_send"]', JSON.stringify(order));
}
const asks = await sent("ai_chat_send");
check("Enter sends the question to Rust, with no context", asks.length === 1 && asks[0].args.text === "Is SW1 healthy?" && asks[0].args.context === null, JSON.stringify(asks));
await emit("corelens://ai-chat", { projectId: "p1", kind: "started" });
await emit("corelens://ai-chat", { projectId: "p1", kind: "text", text: "Checking the ARP " });
await emit("corelens://ai-chat", { projectId: "p1", kind: "text", text: "table." });
await emit("corelens://ai-chat", { projectId: "p1", kind: "toolCall", id: "t1", name: "run_show_command", target: "SW1", command: "show ip arp" });
await settle(page);
check("Stop is offered while a turn runs", (await chat.locator('[data-action="ai-chat-stop"]').count()) === 1);
await emit("corelens://ai-chat", { projectId: "p1", kind: "toolResult", id: "t1", name: "run_show_command", isError: false, text: "SW1 (192.0.2.10) · Cisco IOS / IOS-XE · `show ip arp`\nParsed with cisco_ios_show_ip_arp.textfsm (1 row):\n{\"ADDRESS\":\"192.0.2.1\",\"INTERFACE\":\"Vlan10\"}\nOutput (2 lines):\n..." });
await emit("corelens://ai-chat", { projectId: "p1", kind: "text", text: "SW1 looks healthy." });
await emit("corelens://ai-chat", { projectId: "p1", kind: "done", usage: { inputTokens: 1200, outputTokens: 80, cacheReadTokens: 1000, costMicros: 7200 }, session: { inputTokens: 1200, outputTokens: 80, cacheReadTokens: 1000, costMicros: null } });
await settle(page);
const body = await chat.locator('[data-region="ai-chat-body"]').innerText();
check("the answer streams in, in order", /Is SW1 healthy\?[\s\S]*Checking the ARP table\.[\s\S]*run_show_command[\s\S]*SW1 looks healthy\./.test(body), body.slice(0, 400));
check("and the caution is still in view beside an answer", await chat.locator('[data-hint="ai-chat-caution"]').isVisible());
const tool = chat.locator('[data-kind="tool"][data-tool="run_show_command"]');
check("the tool call names its target and command", /on SW1.*show ip arp/s.test(await tool.locator("summary").innerText()));
await tool.locator("summary").click();
check("and the rows a template parsed show as a table", (await tool.locator("table td", { hasText: "192.0.2.1" }).count()) === 1 && (await tool.locator("th", { hasText: "INTERFACE" }).count()) === 1);
check("tokens are counted for the answer and the conversation, with the cache and the cost where known", /this answer 1\.2k in, 80 out, 1\.0k from cache, \$0\.0072.*conversation 1\.2k in, 80 out, 1\.0k from cache, price not known/s.test(await chat.locator('[data-hint="ai-chat-tokens"]').innerText()), await chat.locator('[data-hint="ai-chat-tokens"]').innerText());

// ------------------------------------------------- a diagnosis the chat ran, on the map
{
  await page.evaluate((now) => {
    window.__diagReport = {
      id: "d7c0ffee", scope: { kind: "devices", devices: ["SW1"] }, depth: "quick", symptom: null, startedMs: now, finishedMs: now, cancelled: false,
      summary: [], devices: [{ name: "SW1", address: "192.0.2.10", platform: "cisco_ios", reached: true, error: null, commandsRun: 3, commandsFailed: 0 }],
      causes: [], passed: [], notChecked: [], plan: [], diff: null, path: null, playbooks: [],
      findings: [{ id: "x.cpu|sw1", check: "x.cpu", title: "CPU high", layer: "health", severity: "warning", device: "SW1", says: "SW1 CPU at 97%", fields: {}, evidence: ["CPU utilization for five seconds: 97%"] }],
    };
  }, NOW);
  await emit("corelens://ai-chat", { projectId: "p1", kind: "started" });
  await emit("corelens://ai-chat", { projectId: "p1", kind: "toolCall", id: "t9", name: "run_diagnostic", target: "", command: "devices" });
  await emit("corelens://ai-chat", { projectId: "p1", kind: "toolResult", id: "t9", name: "run_diagnostic", isError: false, text: "# Diagnosis — Example project\n\nSW1 · 2026-01-01 10:00 · run d7c0ffee\n\n## Summary\n" });
  await emit("corelens://ai-chat", { projectId: "p1", kind: "done", usage: { inputTokens: 10, outputTokens: 5 }, session: { inputTokens: 10, outputTokens: 5 } });
  await settle(page);
  const show = chat.locator('[data-tool="run_diagnostic"] [data-action="ai-chat-show-diagnosis"]');
  check("a run_diagnostic result offers Show on map", (await show.count()) === 1);
  await show.click();
  await settle(page);
  const ov = page.locator('[data-region="diagnosis-overlay"][data-run="d7c0ffee"]');
  check("and Show on map draws that run on the diagram", (await sent("diagnose_get")).at(-1)?.args.runId === "d7c0ffee" && (await ov.locator('.cv-diag-device.is-warning[data-node="n1"]').count()) === 1);
  await show.click();
  await settle(page);
  check("pressed again, it takes it off", (await ov.count()) === 0);
}

// ------------------------------------------------- evidence handles and the check's marks
{
  const handle = "ev:col-1/dev-sw1/3/arp/0123456789ab";
  const invented = "ev:col-1/dev-sw1/3/arp/ffffffffffff";
  await emit("corelens://ai-chat", { projectId: "p1", kind: "started" });
  await emit("corelens://ai-chat", { projectId: "p1", kind: "text", text: `SW1 learned 192.0.2.50 on Vlan10 [${handle}].\nThe entry was learned on Gi1/0/9 [${handle}].\nThe spare port is listed too [${invented}].\nThe gateway answers at 192.0.2.1.` });
  await settle(page);
  const chips = chat.locator('[data-action="cite-open"]');
  check("an answer's evidence handles show as chips, the table by the name a person reads, the words around them kept", (await chips.count()) === 3 && (await chips.first().innerText()).trim() === "ARP · dev-sw1" && /SW1 learned 192\.0\.2\.50 on Vlan10/.test(await chat.locator('[data-kind="assistant"]').last().innerText()), `${await chips.count()}`);
  check("no marks while the answer streams", (await chat.locator('[data-kind="grounding"]').count()) === 0);
  await chips.first().click();
  await settle(page);
  const asked = (await sent("cite_resolve")).at(-1);
  const detail = chat.locator('[data-region="cite-detail"]');
  check("a chip opens where the fact came from", asked?.args.handle === handle && asked?.args.projectId === "p1" && /show ip arp on dev-sw1, reply at .*Corelens’s clock/.test(await detail.locator('[data-hint="cite-label"]').innerText()) && /0200\.0000\.0050  ARPA/.test(await detail.locator('[data-field="cite-raw"]').innerText()), JSON.stringify(asked));
  await chips.nth(2).click();
  await settle(page);
  check("a handle whose fact is gone says the evidence changed", /Evidence changed since it was cited/.test(await detail.innerText()));
  await emit("corelens://ai-chat", { projectId: "p1", kind: "grounding", invented: [invented], uncitedSentences: ["The gateway answers at 192.0.2.1."], mismatched: [{ sentence: `The entry was learned on Gi1/0/9 [${handle}].`, handles: [handle], missing: ["Gi1/0/9"] }] });
  await emit("corelens://ai-chat", { projectId: "p1", kind: "done", usage: { inputTokens: 10, outputTokens: 5 }, session: { inputTokens: 1210, outputTokens: 85 } });
  await settle(page);
  const marks = chat.locator('[data-kind="grounding"]');
  const line = marks.locator('[data-field="grounding-line"]');
  check("when the turn ends the check is one line under the answer, closed",
    (await marks.count()) === 1 && (await marks.evaluate((d) => d.open)) === false && /^Evidence check: 1 citation no tool returned, 1 statement naming something not in this conversation’s results, 1 statement its cited row does not hold\. Open for the details\.$/.test((await line.innerText()).trim()) && !(await marks.locator('[data-mark="invented"]').isVisible()),
    (await marks.count()) ? await line.innerText() : "no marks");
  const answerBox = await chat.locator('[data-kind="assistant"]').last().boundingBox();
  const lineBox = await marks.boundingBox();
  check("closed, the check is shorter than the answer it is about", !!answerBox && !!lineBox && lineBox.height < answerBox.height, `${lineBox?.height} against ${answerBox?.height}`);
  await line.click();
  await settle(page);
  check("when the line is opened its three marks are shown, one of each",
    (await marks.evaluate((d) => d.open)) === true && (await marks.locator('[data-mark="invented"]').isVisible()) && /1 citation no tool returned[\s\S]*ffffffffffff/.test(await marks.locator('[data-mark="invented"]').innerText()) && /192\.0\.2\.1\./.test(await marks.locator('[data-mark="uncited"]').innerText()) && /not in the cited row: Gi1\/0\/9/.test(await marks.locator('[data-mark="mismatched"]').innerText()) && /cannot prove/.test(await marks.innerText()),
    (await marks.count()) ? await marks.innerText() : "no marks");
}

// A conversation opened again shows the marks it kept with its answer.
{
  const at = (id, message, grounding) => ({ id, atMs: id, provider: "anthropic", model: "claude-opus-5-5", usage: { inputTokens: 0, outputTokens: 0 }, message, ...(grounding ? { grounding } : {}) });
  await page.evaluate((rows) => { window.__history = rows; }, [
    at(1, { role: "user", text: "Which port is spare?" }),
    at(2, { role: "assistant", text: "The spare port is Gi1/0/24.", provider: "anthropic", calls: [] }, { invented: ["ev:col-1/dev-sw1/3/arp/ffffffffffff"], uncitedSentences: ["The gateway answers at 192.0.2.1."], mismatched: [] }),
  ]);
  await page.keyboard.press("Control+Shift+A");
  await settle(page);
  await page.keyboard.press("Control+Shift+A");
  await settle(page);
  const kept = chat.locator('[data-kind="grounding"]');
  if ((await kept.count()) === 1) await kept.locator('[data-field="grounding-line"]').click();
  await settle(page);
  check("a conversation opened again shows the marks kept with its answer",
    (await kept.count()) === 1 && /ffffffffffff/.test(await kept.locator('[data-mark="invented"]').innerText()) && /192\.0\.2\.1\./.test(await kept.locator('[data-mark="uncited"]').innerText()),
    (await kept.count()) ? await kept.innerText() : "no marks");
  await page.evaluate(() => { delete window.__history; });
}

// ------------------------------------------------- one job in one answer, exported as Markdown
{
  const at = (id, message) => ({ id, atMs: id, provider: "anthropic", model: "claude-opus-5-5", usage: { inputTokens: 0, outputTokens: 0 }, message });
  const answer = "## Summary\nSW1 and SW2 answer.\n\n## SW1\n**Checked:** show version\n**Found:** it answers.\n**Do:** nothing.\n\n## Could not check\n- SW3: no login saved. Next: save one for the project.";
  await page.evaluate((rows) => { window.__history = rows; }, [
    at(1, { role: "user", text: "Diagnose SW1, SW2 and SW3." }),
    at(2, { role: "assistant", text: "SW1 answers. Next I will check SW2.", provider: "anthropic", calls: [] }),
    at(3, { role: "user", text: "[Corelens: carry on] You described a next step, or offered one, without taking it." }),
    at(4, { role: "assistant", text: answer, provider: "anthropic", calls: [] }),
  ]);
  await page.keyboard.press("Control+Shift+A");
  await settle(page);
  await page.keyboard.press("Control+Shift+A");
  await settle(page);
  const users = chat.locator('[data-kind="user"]');
  const notices = chat.locator('[data-kind="notice"]');
  check("what Corelens sent to have the assistant carry on shows as a notice, not as a question",
    (await users.count()) === 1 && /Corelens asked the assistant to carry on/.test(await notices.last().innerText()) && !/carry on\]/.test(await chat.locator('[data-region="ai-chat-body"]').innerText()),
    `${await users.count()} questions`);
  const last = chat.locator('[data-kind="assistant"]').last();
  check("the answer keeps its sections and its one Could not check list",
    /## Summary[\s\S]*## SW1[\s\S]*\*\*Checked:\*\*[\s\S]*## Could not check\n- SW3: no login saved\. Next:/.test(await last.innerText()));
  const whole = chat.locator('[data-region="ai-chat-export"]');
  check("Export as Markdown sits in the chat's header", (await whole.count()) === 1 && !(await whole.isDisabled()) && /Export the conversation as Markdown/.test((await whole.getAttribute("title")) ?? ""));
  await whole.click();
  await settle(page);
  const b64 = (x) => Buffer.from(x ?? "", "base64").toString("utf8");
  check("it asks Rust for the conversation and saves it through the save dialog as Markdown",
    (await sent("ai_chat_export")).at(-1)?.args.answer === null && /-ai-conversation-[\d-]{17}\.md$/.test((await sent("pick_export_target")).at(-1)?.args.filename ?? "") && b64((await sent("save_export")).at(-1)?.args.contentsB64).startsWith("# Assistant conversation: Example project"),
    JSON.stringify((await sent("pick_export_target")).at(-1)));
  check("in the project's export folder, and says where", (await sent("pick_export_target")).at(-1)?.args.folder === "/nowhere/exports" && /Saved to \/nowhere\/x/.test(await chat.locator('[data-hint="saved-to"]').innerText()), JSON.stringify((await sent("pick_export_target")).at(-1)));
  const one = last.locator('[data-region="ai-chat-export-answer"]');
  check("each answer has its own Export as Markdown", (await one.count()) === 1 && /Export this answer as Markdown/.test((await one.getAttribute("title")) ?? ""));
  await one.click();
  await settle(page);
  check("which saves that answer, its sections whole",
    (await sent("ai_chat_export")).at(-1)?.args.answer === answer && /-ai-answer-\d{4}-\d\d-\d\d-\d{6}\.md$/.test((await sent("pick_export_target")).at(-1)?.args.filename ?? "") && b64((await sent("save_export")).at(-1)?.args.contentsB64).includes("## Could not check\n- SW3"),
    JSON.stringify((await sent("ai_chat_export")).at(-1)));
  await emit("corelens://ai-chat", { projectId: "p1", kind: "started" });
  await settle(page);
  check("the conversation is not exported while a turn runs", await whole.isDisabled());
  await emit("corelens://ai-chat", { projectId: "p1", kind: "done", usage: { inputTokens: 1, outputTokens: 1 }, session: { inputTokens: 1, outputTokens: 1 } });
  await settle(page);
  await page.evaluate(() => { delete window.__history; });
}

// ------------------------------------------------- a new conversation
{
  const fresh = chat.locator('[data-region="ai-chat-new"]');
  const confirm = chat.locator('[data-region="ai-chat-new-confirm"]');
  await emit("corelens://ai-chat", { projectId: "p1", kind: "started" });
  await settle(page);
  check("New conversation sits in the chat's header, and waits while a turn runs", (await fresh.count()) === 1 && (await fresh.isDisabled()));
  await emit("corelens://ai-chat", { projectId: "p1", kind: "done", usage: { inputTokens: 1, outputTokens: 1 }, session: { inputTokens: 1, outputTokens: 1 } });
  await settle(page);
  const before = (await sent("ai_chat_clear")).length;
  await fresh.click();
  await settle(page);
  check("it asks first, in one line", (await confirm.count()) === 1 && /Start a new conversation\?/.test(await confirm.innerText()), (await confirm.count()) ? await confirm.innerText() : "no question");
  await confirm.locator('[data-action="ai-chat-new-no"]').click();
  await settle(page);
  check("keeping this one clears nothing", (await confirm.count()) === 0 && (await sent("ai_chat_clear")).length === before && (await chat.locator('[data-kind="assistant"]').count()) > 0);
  await fresh.click();
  await confirm.locator('[data-action="ai-chat-new-yes"]').click();
  await settle(page);
  const cleared = await sent("ai_chat_clear");
  check("Start new clears this project's conversation only, and the chat starts empty",
    cleared.length === before + 1 && cleared.at(-1)?.args.allProjects === false && (await chat.locator('[data-kind="assistant"]').count()) === 0 && /Ask about the project open in Corelens/.test(await chat.locator('[data-region="ai-chat-body"]').innerText()) && /conversation 0 in, 0 out/.test(await chat.locator('[data-hint="ai-chat-tokens"]').innerText()),
    JSON.stringify(cleared));
  check("and with nothing in it there is nothing to start again", await fresh.isDisabled());
}

await emit("corelens://ai-chat", { projectId: "p1", kind: "started" });
await settle(page);
await chat.locator('[data-action="ai-chat-stop"]').click();
await settle(page);
check("Stop asks Rust to end the turn", (await sent("ai_chat_stop")).length === 1);
// The turn has stopped when Rust says so, which is later than the press
// while an approved change is being carried out.
check("the turn runs, with its Stop button, until Rust says it stopped", (await chat.locator('[data-action="ai-chat-stop"]').count()) === 1 && (await chat.locator('[data-action="ai-chat-send"]').count()) === 0);
await emit("corelens://ai-chat", { projectId: "p1", kind: "stopping", message: "A change is being carried out. This stops as soon as it has finished." });
await settle(page);
check("a stop that waits for a change says so and leaves Stop where it is",
  /This stops as soon as it has finished/.test(await chat.locator('[data-region="ai-chat-body"]').innerText()) && (await chat.locator('[data-action="ai-chat-stop"]').count()) === 1);
await emit("corelens://ai-chat", { projectId: "p1", kind: "stopped" });
await settle(page);
check("stopped, it says so and takes the next question",
  /Stopped\./.test(await chat.locator('[data-kind="notice"]').last().innerText()) && (await chat.locator('[data-action="ai-chat-stop"]').count()) === 0 && (await chat.locator('[data-action="ai-chat-send"]').count()) === 1);

// ------------------------------------------------- asking about a device
await page.locator(".react-flow__node", { hasText: "SW1" }).first().click();
await settle(page);
await page.locator('[data-action="ask-ai-device"]').click();
await settle(page);
check("the inspector's Ask AI puts the device in front of the question", /About: device SW1 \(192\.0\.2\.10\)/.test(await chat.locator('[data-field="ai-chat-context"]').innerText().catch(() => "")));
await chat.locator('[data-field="ai-chat-input"]').fill("Why is it slow?");
await chat.locator('[data-action="ai-chat-send"]').click();
await settle(page);
const second = (await sent("ai_chat_send")).at(-1);
check("and the context goes with it", second?.args.context === "device SW1 (192.0.2.10)", JSON.stringify(second));

// ------------------------------------------------- a proposal with a hard block
await emit("corelens://ai-chat", { projectId: "p1", kind: "toolCall", id: "t2", name: "propose_config_change", target: "SW1", command: "interface Vlan10 /  shutdown" });
await settle(page);
check("the chat shows the proposal waiting, with Open approval", (await chat.locator('[data-hint="ai-chat-awaiting"]').count()) === 1 && (await chat.locator('[data-action="ai-chat-open-approval"]').count()) === 1);
// A question is open when the proposal arrives: the approval is drawn under
// it, and the keyboard stays with the question until it is answered.
await page.evaluate(() => { void import("/src/lib/ask.ts").then((m) => { void m.confirmInApp("A made-up question, open before the proposal arrives", { yes: "Yes", no: "No" }); }); });
await settle(page);
await emit("corelens://change", change("c0ffee01", {}));
await settle(page);
{
  const both = (await page.locator('[data-region="ask"]').count()) === 1 && (await page.locator('[data-region="change-approval"]').count()) === 1;
  const walked = await walkKeyboard(page, '[data-region="ask"]');
  check("a proposal that arrives under an open question does not take the keyboard from it", both && stayedInside(walked), `${both} ${JSON.stringify(walked)}`);
  await page.locator('[data-region="ask"] [data-action="ask-no"]').click();
  await settle(page);
}
const dialog = page.locator('[data-region="change-approval"]');
const approvalKeys = async (what) => {
  const walked = await walkKeyboard(page, '[data-region="change-approval"]');
  check(what, stayedInside(walked), JSON.stringify(walked));
};
check("a proposal opens the approval dialog by itself", (await dialog.count()) === 1 && (await dialog.getAttribute("data-change")) === "c0ffee01");
await approvalKeys("Tab and Shift+Tab stay inside the approval dialog while it is open");
const text = await dialog.innerText();
check("it shows the reason, who asked, the commands and the diff", /test the dialog/.test(text) && /Corelens chat \(anthropic, claude-opus-5-5\)/.test(text) && /interface Vlan10\n shutdown/.test(await dialog.locator('[data-field="change-commands"]').innerText()) && /\+ shutdown/.test(await dialog.locator('[data-field="change-diff"]').innerText()));
check("each verify command is listed with how heavy it is", /show interfaces status\s*Light read/.test(await dialog.locator('[data-region="change-verify"]').innerText()) && (await dialog.locator('[data-hint="verify-rating"].is-light').count()) === 1, await dialog.locator('[data-region="change-verify"]').innerText().catch(() => ""));
check("the risk, and the hard block in plain words", /High risk/.test(text) && /carries 192\.0\.2\.10/.test(await dialog.locator('[data-region="change-hard-block"]').innerText()));
check("and a countdown to the deadline", /Counts as denied in \d+ s/.test(await dialog.locator('[data-hint="change-deadline"]').innerText()));
check("nothing says a secret was taken out of lines that held none", (await dialog.locator('[data-hint="change-touches-secret"]').count()) === 0);
check("the change's id is shown, for get_change_status", /Change c0ffee01, proposed by/.test(await dialog.locator('[data-hint="change-from"]').innerText()));
const approve = dialog.locator('[data-action="change-approve"]');
await dialog.locator('[data-field="change-tick"]').check();
check("ticked but not typed, Approve does nothing", await approve.isDisabled());
await dialog.locator('[data-field="change-typed"]').fill("sw1");
check("the wrong name does not unlock it", await approve.isDisabled());
await dialog.locator('[data-field="change-typed"]').fill("SW1");
check("the exact name does", !(await approve.isDisabled()));
await approve.click();
await settle(page);
const decided = await sent("change_decide");
check("approving sends the device and the typed name to Rust", decided.length === 1 && JSON.stringify(decided[0].args.approve) === "[0]" && decided[0].args.typed[0] === "SW1", JSON.stringify(decided));

// Rust reports the push, a failed verification, and the rollback.
const failed = change("c0ffee01", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "verifyFailed", message: "Verification failed. The change is still on the device; Plan rollback proposes putting it back.", verification: [{ command: "show interfaces status", ok: false, output: "% Invalid input" }] })]);
// Plan rollback asks Rust for a rollback proposal, which is shown for approval like any other.
await page.evaluate((c) => { window.__rolledBack = { ...c, id: "c0ffee0b", kind: "rollback", source: "operator", proposer: "the engineer (Plan rollback on change c0ffee01)", status: "pending", decidedMs: null, decidedBy: "", note: "", parent: { id: "c0ffee01", seq: 0 }, deadlineMs: Date.now() + 600000, targets: c.targets.map((t) => ({ ...t, status: "pending", message: "", verification: [], mechanism: "deviceCopy", preview: "show archive config differences flash:corelens-c0ffee01.cfg system:running-config", commands: ["configure replace flash:corelens-c0ffee01.cfg force"], assessment: { class: "high", hardBlocks: [], summary: "Restores a whole configuration the device kept before the change." }, alsoUndoes: [{ mark: "-", text: "ip domain name other-admin.example" }] })) }; }, failed);
await emit("corelens://change", failed);
await settle(page);
check("after the decision the dialog follows the change", /verification failed/.test(await dialog.innerText()) && (await dialog.locator('[data-action="change-plan-rollback"]').count()) === 1 && /Plan rollback/.test(await dialog.locator('[data-action="change-plan-rollback"]').innerText()));
await dialog.locator('[data-action="change-plan-rollback"]').click();
await settle(page);
check("Plan rollback asks Rust for a proposal", JSON.stringify((await sent("change_plan_rollback")).map((c) => [c.args.id, c.args.seq])) === '[["c0ffee01",0]]' && (await sent("change_rollback")).length === 0);
check("and the rollback it proposes is opened, naming one way, its preview and what else it would undo", (await dialog.getAttribute("data-change")) === "c0ffee0b" && /Approve a rollback\?/.test(await dialog.innerText()) && (await dialog.locator('[data-hint="change-mechanism"][data-mechanism="deviceCopy"]').count()) === 1 && /show archive config differences/.test(await dialog.locator('[data-hint="change-preview"]').innerText().catch(() => "")) && /other-admin/.test(await dialog.locator('[data-region="change-also-undoes"]').innerText().catch(() => "")), await dialog.innerText().catch(() => ""));
check("nothing is ticked on a rollback, and its restore needs the name typed", !(await dialog.locator('[data-field="change-tick"]').isChecked()) && (await dialog.locator('[data-field="change-typed"]').count()) === 1);
// Escape decides nothing on a proposal that waits for a decision: a key
// meant for something else must not deny what has not been read.
{
  const before = (await sent("change_decide")).length;
  await dialog.locator("h2").first().click();
  await page.keyboard.press("Escape");
  await settle(page);
  check("Escape on a waiting proposal decides nothing and leaves it open",
    (await sent("change_decide")).length === before && (await dialog.getAttribute("data-change")) === "c0ffee0b" && (await dialog.locator('[data-action="change-deny"]').count()) === 1,
    JSON.stringify((await sent("change_decide")).length - before));
}
await dialog.locator('[data-action="change-deny"]').click();
await settle(page);
await emit("corelens://change", { ...(await page.evaluate(() => window.__rolledBack)), status: "denied", decidedMs: Date.now(), decidedBy: "operator" });
await settle(page);
await dialog.locator('[data-action="change-close"]').click();
await settle(page);
check("Close puts the dialog away", (await dialog.count()) === 0);

// ------------------------------------------------- a device waiting on its own timer
await emit("corelens://change", change("c0ffee05", {}, [target({})]));
await settle(page);
const waiting = change("c0ffee05", { status: "failed", decidedMs: Date.now(), decidedBy: "operator" }, [target({ status: "deviceRollingBack", message: "Not read: the vault in Corelens is locked. Nothing was sent to the device." })]);
await page.evaluate((c) => { window.__readBack = { ...c, targets: c.targets.map((t) => ({ ...t, status: "rolledBack", message: "Rolled back by the device: its confirm timer ran out.", readBack: [{ command: "show archive config rollback timer", output: "%No Rollback Confirmed Change pending" }] })) }; }, waiting);
await emit("corelens://change", waiting);
await settle(page);
check("a device waiting on its own timer offers Read it now beside Plan rollback", (await dialog.locator('[data-action="change-read-back"]').count()) === 1 && (await dialog.locator('[data-action="change-plan-rollback"]').count()) === 1);
await dialog.locator('[data-action="change-read-back"]').click();
await settle(page);
check("Read it now asks Rust to read that device", JSON.stringify((await sent("change_read_back")).map((c) => [c.args.id, c.args.seq])) === '[["c0ffee05",0]]');
check("and the reads are listed, with Read it now gone once the device is read", /Read back after the timer \(1 read\)/.test(await dialog.innerText()) && (await dialog.locator('[data-action="change-read-back"]').count()) === 0, await dialog.innerText().catch(() => ""));
await dialog.locator('[data-action="change-close"]').click();
await settle(page);

// ------------------------------------------------- high risk with no hard block
{
  const route = target({ assessment: { class: "high", hardBlocks: [], summary: "Can stop traffic: interfaces, routing, access lists or spanning tree; type the device's name to approve." }, commands: ["ip route 198.51.100.0 255.255.255.0 192.0.2.1"], predicted: [{ mark: "+", text: "ip route 198.51.100.0 255.255.255.0 192.0.2.1" }] });
  await emit("corelens://change", change("c0ffee06", {}, [route]));
  await settle(page);
  const high = dialog.locator('[data-region="change-high-risk"]');
  check("a high-risk device with no hard block says it can stop traffic, and is not ticked for you", (await high.count()) === 1 && /can stop traffic/.test(await high.innerText()) && (await dialog.locator('[data-region="change-hard-block"]').count()) === 0 && !(await dialog.locator('[data-field="change-tick"]').isChecked()));
  const go = dialog.locator('[data-action="change-approve"]');
  await dialog.locator('[data-field="change-tick"]').check();
  check("ticked but not typed, a high-risk device cannot be approved", await go.isDisabled());
  await dialog.locator('[data-field="change-typed"]').fill("sw1");
  check("nor with the wrong name", await go.isDisabled());
  await dialog.locator('[data-field="change-typed"]').fill("SW1");
  check("the exact name unlocks it", !(await go.isDisabled()));
  await go.click();
  await settle(page);
  const last = (await sent("change_decide")).at(-1);
  check("and the typed name goes to Rust with it", last?.args.id === "c0ffee06" && JSON.stringify(last.args.approve) === "[0]" && last.args.typed[0] === "SW1", JSON.stringify(last));
  await emit("corelens://change", change("c0ffee06", { status: "done", decidedMs: Date.now(), decidedBy: "operator" }, [{ ...route, status: "verified" }]));
  await settle(page);
  await dialog.locator('[data-action="change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- a medium-risk device approves with a tick
{
  await emit("corelens://change", change("c0ffee07", {}, [target({ assessment: { class: "medium", hardBlocks: [], summary: "Changes how ports or features behave." }, commands: ["interface Gi1/0/24", " switchport access vlan 20"] })]));
  await settle(page);
  const go = dialog.locator('[data-action="change-approve"]');
  check("a medium-risk device asks for no name, and a dialog that opened by itself ticks nothing for you", (await dialog.locator('[data-field="change-typed"]').count()) === 0 && !(await dialog.locator('[data-field="change-tick"]').isChecked()) && (await go.isDisabled()));
  await dialog.locator('[data-field="change-tick"]').check();
  check("its tick alone approves it", !(await go.isDisabled()));
  await emit("corelens://change", change("c0ffee07", { status: "withdrawn", decidedMs: Date.now() }, [target({ status: "denied", assessment: { class: "medium", hardBlocks: [], summary: "" } })]));
  await settle(page);
  await dialog.locator('[data-action="change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- a command that acts on the device
{
  const reload = { commands: ["reload in 5"], predicted: [], verifyCommands: [], verifyRatings: [], rollbackPlan: "None: a command that was sent cannot be taken back.", assessment: { class: "high", hardBlocks: [{ command: "reload in 5", risk: "restarts the device" }], summary: "Restarts the device." } };
  await emit("corelens://change", change("c0ffee08", { kind: "command" }, [target(reload)]));
  await settle(page);
  const go = dialog.locator('[data-action="change-approve"]');
  check("a device command asks to send it, shows it exactly, and shows no configuration diff",
    /Send these commands to the device\?/.test(await dialog.locator('[data-hint="change-title"]').innerText()) && (await dialog.locator('[data-field="change-commands"]').innerText()).trim() === "reload in 5" && (await dialog.locator('[data-field="change-diff"]').count()) === 0 && /cannot be taken back/.test(await dialog.innerText()));
  await dialog.locator('[data-field="change-tick"]').check();
  check("one that restarts the device needs its name typed", await go.isDisabled());
  await dialog.locator('[data-field="change-typed"]').fill("SW1");
  await go.click();
  await settle(page);
  const last = (await sent("change_decide")).at(-1);
  check("approved, it goes to Rust with the name", last?.args.id === "c0ffee08" && last.args.typed[0] === "SW1", JSON.stringify(last));
  await emit("corelens://change", change("c0ffee08", { kind: "command", status: "done", decidedMs: Date.now(), decidedBy: "operator" }, [target({ ...reload, status: "commandSent", push: [{ command: "reload in 5", output: "Reload scheduled in 5 minutes" }] })]));
  await settle(page);
  check("and what the device printed is shown, with no rollback offered", /Reload scheduled in 5 minutes/.test(await dialog.locator('[data-region="change-sent"]').innerText()) && (await dialog.locator('[data-action="change-plan-rollback"]').count()) === 0);
  await dialog.locator('[data-action="change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- a denial
await emit("corelens://change", change("c0ffee02", {}, [target({ assessment: { class: "low", hardBlocks: [], summary: "Labels and descriptions only." }, commands: ["interface Gi1/0/24", " description LAB-PORT", "snmp-server community <removed-by-corelens> RO"], touchesSecret: true })]));
await settle(page);
check("lines a secret was taken out of say so under them", /took a password, key or community string out of these lines/.test(await page.locator('[data-region="change-approval"] [data-hint="change-touches-secret"]').innerText().catch(() => "")));
await page.locator('[data-region="change-approval"] [data-action="change-deny"]').click();
await settle(page);
const denied = (await sent("change_decide")).at(-1);
check("Deny sends no device", denied?.args.id === "c0ffee02" && denied.args.approve.length === 0, JSON.stringify(denied));
await emit("corelens://change", change("c0ffee02", { status: "denied", decidedMs: Date.now(), decidedBy: "operator", note: "Denied by the engineer." }, [target({ status: "denied", assessment: { class: "low", hardBlocks: [], summary: "" } })]));
await settle(page);
check("and the dialog then says it was denied", /denied/.test(await page.locator('[data-region="change-approval"] [data-hint="change-status"]').innerText()));
await page.locator('[data-region="change-approval"] [data-action="change-close"]').click();
await settle(page);

// ------------------------------------------------- the chat on and no key kept
{
  await page.evaluate((s) => { window.__settings = { ...s, keys: { anthropic: false, openai: false } }; }, settings(true));
  await page.evaluate(() => window.__cvStore.getState().setAiChatOpen(false));
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().askAi(null));
  await settle(page);
  const body = chat.locator('[data-region="ai-chat-body"]');
  const note = body.locator('[data-hint="ai-chat-no-key"]');
  const said = (await note.allInnerTexts()).join(" ");
  check("with no key kept for the provider chosen, the chat says so where it says it is off", /No Anthropic API key is kept yet/.test(said), said || "nothing in the conversation's place");
  check("naming the button that takes one by its own name", /Paste key from the clipboard/.test(said), said);
  check("with the same button to Settings → AI under it", (await body.locator('[data-action="open-app-settings"][data-section="ai"]').count()) === 1);
  const input = chat.locator('[data-field="ai-chat-input"]');
  const sends = (await sent("ai_chat_send")).length;
  const go = chat.locator('[data-action="ai-chat-send"]');
  await input.fill("Which trunk is missing VLAN 30?");
  await settle(page);
  check("Send is off while no key is kept, and says why beside it", (await go.isDisabled()) && /until a key is kept/.test((await chat.locator('[data-hint="ai-chat-send-why"]').allInnerTexts()).join(" ")), (await chat.locator('[data-hint="ai-chat-send-why"]').allInnerTexts()).join(" ") || "no reason");
  await input.press("Enter");
  await settle(page);
  check("Enter sends nothing either, and the question stays in the box",
    (await sent("ai_chat_send")).length === sends && (await input.inputValue()) === "Which trunk is missing VLAN 30?" && (await body.locator('[data-kind="user"]', { hasText: "Which trunk is missing VLAN 30?" }).count()) === 0, await input.inputValue());
  const times = await chat.evaluate((el) => [...el.querySelectorAll("p")].filter((p) => /API key is kept yet/.test(p.textContent ?? "")).length);
  check("the panel says it once, not again as what went wrong", times === 1 && (await chat.locator('[data-hint="ai-chat-problem"]').count()) === 0, String(times));
  if (await note.count()) {
    const [n, b] = [await note.boundingBox(), await body.boundingBox()];
    check("standing in from the panel's edge as the conversation does", n.x - b.x >= 8 && b.x + b.width - (n.x + n.width) >= 8, JSON.stringify({ note: n, body: b }));
    check("and in view when the question was refused", n.y >= b.y - 1 && n.y + n.height <= b.y + b.height + 1, JSON.stringify({ note: n, body: b }));
  }
  // A keychain that could not be read says nothing about a key: the
  // question goes, and what Rust answers is shown.
  await page.evaluate((s) => { window.__settings = { ...s, keys: { openai: false } }; }, settings(true));
  await page.evaluate(() => window.__cvStore.getState().setAiChatOpen(false));
  await settle(page);
  await page.evaluate(() => { window.__refuseSend = "The system keychain could not be read: fixture"; window.__cvStore.getState().askAi(null); });
  await settle(page);
  check("where the keychain could not be read, no key is said to be missing", (await note.count()) === 0);
  await input.fill("Which trunk is missing VLAN 30?");
  await input.press("Enter");
  await settle(page);
  check("the question goes to Rust, and its refusal is said as what went wrong",
    (await sent("ai_chat_send")).length === sends + 1 && /keychain could not be read/.test((await chat.locator('[data-hint="ai-chat-problem"]').allInnerTexts()).join(" ")) && (await input.inputValue()) === "Which trunk is missing VLAN 30?");
  await page.evaluate(() => { window.__refuseSend = null; });
  await input.fill("");
}

// ------------------------------------------------- Settings → AI
await page.evaluate((s) => { window.__settings = s; }, settings(false));
// Inside the project, its own: the change record and its chat.
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
const mine = page.locator('[data-region="ai-project"]');
for (const region of ["ai-documents", "ai-mcp-activity", "ai-changes", "ai-project-chat"]) {
  check(`a project's Settings → AI in this project has its ${region} part`, (await mine.locator(`[data-region="${region}"]`).count()) === 1);
}
check("and none of the application's AI settings", (await page.locator('[data-region="ai"]').count()) === 0 && (await page.locator('[data-region="ai-providers"]').count()) === 0);
{
  const before = (await sent("ai_chat_clear")).length;
  await mine.locator('[data-action="ai-chat-clear"]').click();
  const asked = await answerAsk(page, false);
  check("Clear this project's chat asks first", /Delete this project.s AI chat\?/.test(asked ?? "") && (await sent("ai_chat_clear")).length === before, asked ?? "no question");
}
await mine.locator('[data-action="ai-chat-clear"]').click();
await answerAsk(page, true);
check("clearing this project's chat asks for this project only", (await sent("ai_chat_clear")).at(-1)?.args.allProjects === false, JSON.stringify(await sent("ai_chat_clear")));

// On the start screen, the application's. The way there from inside the
// project is the button under "AI chat is off": the project is saved and
// closed, and Settings opens at AI.
{
  await page.evaluate(() => window.__cvStore.getState().setAiChatOpen(false));
  await settle(page);
  // A question another panel wrote into the box, as Ask AI to explain does.
  const written = "Explain diagnosis d1 of SW1: what would confirm its cause?";
  await page.evaluate((q) => window.__cvStore.getState().askAi("SW1", q), written);
  await settle(page);
  {
    const head = (await chat.locator(".cv-ai-chat-head").innerText()).replace(/\s+/g, " ");
    check("with the chat off the header names no provider, no model and no usage of a conversation that used nothing", !/anthropic|claude-|conversation \d/.test(head), head);
    check("the question written for the chat is in its box", (await chat.locator('[data-field="ai-chat-input"]').inputValue()) === written);
    const leaves = (await chat.locator('[data-hint="ai-chat-settings-leaves"]').allInnerTexts()).join(" ");
    check("what the button does is said in words beside it, not only in a tooltip", /saved and closed/.test(leaves) && /kept/.test(leaves), leaves || "nothing");
  }
  const open = chat.locator('[data-action="open-app-settings"]');
  check("with the chat off, a button under the message leads to Settings → AI and says the project is saved and closed first",
    (await chat.locator('[data-hint="ai-chat-off"]').count()) === 1 && (await open.count()) === 1 && (await open.innerText()).trim() === "Open Settings → AI"
      && /Saves and closes this project, then opens Settings on the start screen at AI\./.test((await open.getAttribute("title").catch(() => "")) ?? ""),
    await open.innerText().catch(() => "absent"));
  await open.click().catch(() => undefined);
  await settle(page);
  const at = await page.evaluate(() => { const s = window.__cvStore.getState(); return { open: s.meta !== null, appSettings: s.appSettings }; });
  check("pressing it closes the project and opens the start screen's Settings at AI",
    at.open === false && at.appSettings === "ai" && (await page.locator('.cv-settings-nav-item[data-section="ai"][aria-selected="true"]').count()) === 1, JSON.stringify(at));
  // Back in the project, the question is where it was left.
  await page.evaluate(() => { const st = window.__cvStore.getState(); if (st.meta) return st.closeProject(); st.setAppSettings(null); return undefined; });
  await settle(page);
  await page.locator(".cv-project-open").first().click({ timeout: 5000 }).catch(() => undefined);
  await settle(page);
  check("the project opened again has its chat open with the question still in the box, about the same thing",
    (await chat.count()) === 1 && (await chat.locator('[data-field="ai-chat-input"]').inputValue().catch(() => "")) === written
      && (await page.evaluate(() => window.__cvStore.getState().aiChatContext)) === "SW1",
    (await chat.count()) ? await chat.locator('[data-field="ai-chat-input"]').inputValue() : "the chat is closed");
  check("and the way back to the chat is taken once", (await page.evaluate(() => window.__cvStore.getState().aiChatReturn)) === null);

  // About a device with nothing written yet, and no key kept: the device
  // comes back, and the button leads to the part that takes a key.
  await page.evaluate((s) => { window.__settings = { ...s, keys: { anthropic: false, openai: false } }; window.__cvStore.getState().setAiChatOpen(false); }, settings(true));
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().askAi("SW1", ""));
  await settle(page);
  await chat.locator('[data-action="open-app-settings"]').click().catch(() => undefined);
  await settle(page);
  const keyPart = await page.evaluate(() => {
    const el = document.querySelector('[data-region="ai-providers"]');
    const button = [...(el?.querySelectorAll("button") ?? [])].find((b) => /Paste key/.test(b.textContent ?? ""));
    const r = el?.getBoundingClientRect();
    const b = button?.getBoundingClientRect();
    return { top: r ? Math.round(r.top) : null, paste: b ? Math.round(b.bottom) : null, h: innerHeight };
  });
  check("with no key kept, Settings opens with AI providers and its Paste key button in sight", keyPart.top !== null && keyPart.top >= 0 && keyPart.top < keyPart.h / 2 && keyPart.paste !== null && keyPart.paste <= keyPart.h, JSON.stringify(keyPart));
  await page.evaluate(() => window.__cvStore.getState().setAppSettings(null));
  await settle(page);
  await page.locator(".cv-project-open").first().click({ timeout: 5000 }).catch(() => undefined);
  await settle(page);
  check("the device asked about comes back too, with nothing written in the box", (await chat.locator('[data-field="ai-chat-context"]').count()) === 1 && /SW1/.test(await chat.locator('[data-field="ai-chat-context"]').innerText()));
  await page.evaluate((s) => { window.__settings = s; window.__cvStore.setState({ aiChatContext: null }); }, settings(false));
}
// Whatever the button did, the checks below start from the same place.
if (await page.evaluate(() => window.__cvStore.getState().meta !== null)) {
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
}
if ((await page.locator('[data-region="settings-application"]').count()) === 0) {
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
}
await openSettingsSection(page, "ai");
const ai = page.locator('[data-region="ai"]');
for (const region of ["ai-chat-settings", "ai-providers", "ai-documents", "ai-mcp", "ai-retention"]) {
  check(`the start screen's Settings → AI has its ${region} part`, (await ai.locator(`[data-region="${region}"]`).count()) === 1);
}
{
  // Clear all chats removes every project's conversations: one click used
  // to do it with no question asked.
  const before = (await sent("ai_chat_clear")).length;
  await ai.locator('[data-action="ai-chat-clear-all"]').click();
  const asked = await answerAsk(page, false);
  check("Clear all chats asks first, saying every project's chat goes", /AI chat of every project\?/.test(asked ?? "") && (await sent("ai_chat_clear")).length === before, asked ?? "no question");
  check("and keeping them clears nothing and says nothing was cleared", (await ai.locator('[data-region="ai-retention"] [role="status"]').count()) === 0);
  await ai.locator('[data-action="ai-chat-clear-all"]').click();
  await answerAsk(page, true);
  check("yes clears every project's", (await sent("ai_chat_clear")).at(-1)?.args.allProjects === true && (await sent("ai_chat_clear")).length === before + 1);
}
check("and no project's record", (await page.locator('[data-region="ai-changes"]').count()) === 0 && (await page.locator('[data-region="ai-project"]').count()) === 0);
check("the chat is off by default and says nothing is sent", !(await ai.locator('[data-field="ai-chat-enabled"]').isChecked()) && /makes no request to any AI provider/.test(await ai.locator('[data-hint="ai-chat-off-note"]').innerText()));
{
  const rule = ai.locator('[data-region="ai-chat-settings"] [data-region="ai-chat-rule"]');
  const said = (await rule.count()) ? await rule.innerText() : "";
  check("Settings says in plain words what Ask AI does without asking and what waits for you",
    /What Ask AI does without asking, and what waits for you/.test(said)
      && /Without asking: it reads the project and what was collected, runs read-only commands and diagnoses on your devices/.test(await rule.locator('[data-rule="reads"]').innerText())
      && /Only with your approval: anything that changes a device or a controller\. Before a single line is sent you are shown the exact lines, and nothing goes until you approve them\./.test(await rule.locator('[data-rule="changes"]').innerText())
      && /With your approval too: .*\(reload, clear, debug, delete, killing a process\)/.test(await rule.locator('[data-rule="never"]').innerText())
      && /An assistant connected through the AI bridge is still asked for an investigation you approve/.test(await rule.locator('[data-rule="kept"]').innerText()),
    said);
}
check("Test connection waits for the chat to be on", await ai.locator('[data-action="ai-test-connection"]').isDisabled());
await ai.locator('[data-action="ai-key-import-anthropic"]').click();
await settle(page);
check("Paste key asks Rust to read the clipboard, and no key crosses the page", JSON.stringify((await sent("ai_key_import")).map((c) => c.args)) === '[{"provider":"anthropic"}]' && /A key is kept/.test(await ai.locator('[data-hint="ai-key-anthropic"]').innerText()));
check("no model list was asked for while the chat is off", (await sent("ai_models")).length === 0);
// The model is a list that offers every model while one is chosen.
const offered = async (field) => ai.locator(`[data-field="${field}"] option`).evaluateAll((os) => os.map((o) => o.value));
const chatModels = await offered("ai-chat-model");
check("with a model chosen, the chat's model list still offers the others",
  chatModels.includes("claude-opus-5-5") && chatModels.includes("claude-sonnet-5-5") && chatModels.includes("claude-haiku-5-5"), JSON.stringify(chatModels));
await ai.locator('[data-field="ai-chat-model"]').selectOption("claude-sonnet-5-5");
await settle(page);
// The model is chosen in one place. The provider's card has no list of its
// own: it says which model the provider has and where that is chosen.
const cardModel = (p) => ai.locator(`[data-provider="${p}"] [data-hint="ai-model-${p}"]`);
check("choosing one keeps it, and the provider's card names the same model",
  (await sent("ai_setting_set")).some((c) => c.args.key === "aiModel.anthropic" && c.args.value === "claude-sonnet-5-5")
  && /^Model: claude-sonnet-5-5\. It is chosen under AI chat in Corelens above, beside Provider\./.test(await cardModel("anthropic").innerText()), await cardModel("anthropic").innerText());
check("Settings has one model list, the chat's: the card has none",
  (await ai.locator('[data-field="ai-chat-model"]').count()) === 1 && (await ai.locator('[data-field^="ai-model-"]').count()) === 0
  && (await ai.locator('[data-region="ai-providers"] select').evaluateAll((els) => els.map((el) => el.getAttribute("data-field")))).join() === "ai-provider-shown");
await ai.locator('[data-field="ai-chat-model"]').selectOption({ label: "Another model ID…" });
await settle(page);
await ai.locator('[data-field="ai-chat-model"]').fill("claude-custom-fixture");
await ai.locator('[data-field="ai-chat-model"]').press("Enter");
await settle(page);
check("a model ID can still be typed by hand, and is then in the list and on the card",
  (await sent("ai_setting_set")).some((c) => c.args.key === "aiModel.anthropic" && c.args.value === "claude-custom-fixture")
  && (await offered("ai-chat-model")).includes("claude-custom-fixture")
  && /^Model: claude-custom-fixture\./.test(await cardModel("anthropic").innerText()));
check("still no model list asked of a provider", (await sent("ai_models")).length === 0);

// One provider at a time, from a dropdown that opens on the chat's.
const shownProviders = () => ai.locator('[data-region="ai-providers"] [data-provider]').evaluateAll((els) => els.map((e) => e.getAttribute("data-provider")));
check("the providers show one at a time, the chat's first", JSON.stringify(await shownProviders()) === '["anthropic"]', JSON.stringify(await shownProviders()));
// A keychain that cannot be read says nothing of whether a key is kept.
{
  const before = await page.evaluate(() => window.__settings);
  await page.evaluate(() => { window.__settings = { ...window.__settings, keys: { openai: false } }; });
  const again = async () => {
    await page.evaluate(() => window.__cvStore.getState().setAppSettings(null));
    await settle(page);
    await page.evaluate(() => window.__cvStore.getState().setAppSettings("ai"));
    await settle(page);
  };
  await again();
  const said = await ai.locator('[data-hint="ai-key-anthropic"]').innerText();
  check("with a keychain that cannot be read, no key is said to be missing", /could not be read/.test(said) && !/No key yet/.test(said) && !/A key is kept/.test(said), said);
  check("in the list of providers as well", (await ai.locator('[data-field="ai-provider-shown"] option').allInnerTexts())[0] === "Anthropic · keychain not read" && (await ai.locator('[data-field="ai-provider-shown"] option').allInnerTexts())[1] === "OpenAI · no key yet", JSON.stringify(await ai.locator('[data-field="ai-provider-shown"] option').allInnerTexts()));
  await page.evaluate((s) => { window.__settings = s; }, before);
  await again();
}
// A key scoped to the whole organization names a workspace.
{
  const field = ai.locator('[data-provider="anthropic"] [data-field="ai-anthropic-workspace"]');
  check("Anthropic has a Workspace ID field, empty until one is typed", (await field.count()) === 1 && (await field.inputValue()) === "");
  await field.fill("wrkspc_01FIXTUREfixture");
  await field.blur();
  await settle(page);
  check("the workspace is kept as a setting, beside the key and not in it",
    (await sent("ai_setting_set")).some((c) => c.args.key === "aiAnthropicWorkspace" && c.args.value === "wrkspc_01FIXTUREfixture"));
  check("and the field says where to find one", /platform\.claude\.com\/settings\/workspaces/.test(await ai.locator('[data-provider="anthropic"]').innerText()));
}
check("each one in the dropdown says whether a key is kept",
  JSON.stringify(await ai.locator('[data-field="ai-provider-shown"] option').allInnerTexts()) === JSON.stringify(["Anthropic · key kept", "OpenAI · no key yet", "Ollama · on this computer", "Snowflake Cortex · no key yet", "Local AI server (OpenAI-compatible) · on this computer"]),
  JSON.stringify(await ai.locator('[data-field="ai-provider-shown"] option').allInnerTexts()));
await ai.locator('[data-field="ai-provider-shown"]').selectOption("snowflake");
await settle(page);
check("choosing another shows only that one", JSON.stringify(await shownProviders()) === '["snowflake"]');
check("and leaves the chat's provider alone", !(await sent("ai_setting_set")).some((c) => c.args.key === "aiProvider"));
{
  await ai.locator('[data-field="ai-local-only"]').click();
  await settle(page);
  const disabled = await ai.locator('[data-field="ai-provider"] option').evaluateAll((os) => os.filter((o) => o.disabled).map((o) => o.value));
  check("local only moves the chat to Ollama, says so, and offers no other provider",
    (await sent("ai_setting_set")).some((c) => c.args.key === "aiLocalOnly" && c.args.value === "1")
    && (await ai.locator('[data-field="ai-provider"]').inputValue()) === "ollama"
    && JSON.stringify(disabled.sort()) === '["anthropic","openai","snowflake"]'
    && /the AI bridge is off/.test(await ai.locator('[data-hint="ai-local-only-note"]').innerText()), JSON.stringify(disabled));
  await ai.locator('[data-field="ai-local-only"]').click();
  await settle(page);
  await ai.locator('[data-field="ai-provider"]').selectOption("anthropic");
  await settle(page);
  check("turned off, every provider can be chosen again", (await ai.locator('[data-hint="ai-local-only-note"]').count()) === 0 && (await ai.locator('[data-field="ai-provider"]').inputValue()) === "anthropic");
}

// Snowflake Cortex: an account, a token through the clipboard, its models.
const sf = ai.locator('[data-provider="snowflake"]');
check("Snowflake Cortex is a provider, with its own card", (await sf.count()) === 1 && (await ai.locator('[data-field="ai-provider"] option[value="snowflake"]').count()) === 1);
await sf.locator('[data-field="ai-snowflake-account"]').fill("myorg-myaccount");
await sf.locator('[data-field="ai-snowflake-account"]').blur();
await settle(page);
check("the account is kept", (await sent("ai_setting_set")).some((c) => c.args.key === "aiSnowflakeAccount" && c.args.value === "myorg-myaccount"));
await sf.locator('[data-action="ai-key-import-snowflake"]').click();
await settle(page);
check("its access token comes from the clipboard through Rust, never the page", (await sent("ai_key_import")).some((c) => c.args.provider === "snowflake") && /A key is kept/.test(await ai.locator('[data-hint="ai-key-snowflake"]').innerText()));
check("its card asks for no plan library: the account, the token and the models only", (await sf.locator('[data-field="ai-snowflake-library"]').count()) === 0 && !/plan library/i.test(await sf.innerText()));
// Not the chat's provider yet: its card says so, and its models are offered
// once it is chosen beside the chat's Provider (asked nothing while off).
check("the card of a provider that is not the chat's says its model is chosen once it is",
  /^Model: none chosen yet\. To change it, choose this provider under AI chat in Corelens above/.test(await cardModel("snowflake").innerText()), await cardModel("snowflake").innerText());
await ai.locator('[data-field="ai-provider"]').selectOption("snowflake");
await settle(page);
check("chosen for the chat, its model list offers Cortex's Claude models", (await offered("ai-chat-model")).includes("claude-sonnet-5-5") && (await ask.count()) === 0);
await ai.locator('[data-field="ai-provider"]').selectOption("anthropic");
await settle(page);

// Whether each provider's AI may propose changes: diagnose only on this computer until chosen.
{
  const may = (p) => ai.locator(`[data-provider="${p}"] [data-field="ai-may-change-${p}"]`);
  const badge = (p) => ai.locator(`[data-provider="${p}"] [data-hint="ai-diagnose-only-${p}"]`);
  check("a cloud provider may propose changes, and its card says nothing more", (await may("snowflake").isChecked()) && (await badge("snowflake").count()) === 0);
  await ai.locator('[data-field="ai-provider-shown"]').selectOption("ollama");
  await settle(page);
  check("Ollama is diagnose only until the person chooses, and its card says so",
    !(await may("ollama").isChecked()) && (await badge("ollama").innerText()).trim() === "Diagnose only"
    && /This AI may propose changes/.test(await ai.locator('[data-provider="ollama"]').innerText()));
  await may("ollama").click();
  await settle(page);
  check("ticked, the choice goes to Rust for that provider and the card no longer says diagnose only",
    (await sent("ai_setting_set")).some((c) => c.args.key === "aiMayChange.ollama" && c.args.value === "1") && (await badge("ollama").count()) === 0);
  await may("ollama").click();
  await settle(page);
  check("unticked, it is kept as a choice, not cleared to the default",
    (await sent("ai_setting_set")).some((c) => c.args.key === "aiMayChange.ollama" && c.args.value === "0") && (await badge("ollama").count()) === 1);
  // The context length Ollama is asked to run with: 65536 until changed,
  // and a warning, with the fix, when it is below what a chat needs.
  {
    const field = ai.locator('[data-provider="ollama"] [data-field="ai-context-ollama"]');
    const short = ai.locator('[data-provider="ollama"] [data-hint="ai-context-short-ollama"]');
    check("Ollama's card has a context length, 65536 until changed, and no warning at that",
      (await field.inputValue()) === "65536" && (await short.count()) === 0 && /Context length \(tokens\)/.test(await ai.locator('[data-provider="ollama"]').innerText()));
    await field.fill("8192");
    await field.blur();
    await settle(page);
    check("a smaller one is kept as the setting",
      (await sent("ai_setting_set")).some((c) => c.args.key === "aiContext.ollama" && c.args.value === "8192"));
    check("and the card warns that a chat with the whole tool list needs more, saying how to fix it",
      (await short.count()) === 1 && /needs about 24000 tokens\. Raise Context length \(tokens\) for Ollama/.test(await short.innerText()), (await short.count()) ? await short.innerText() : "no warning");
    check("nothing was read from a server to say so", !(await sent("ai_context_check")).some((c) => c.args.read));
    await field.fill("65536");
    await field.blur();
    await settle(page);
    check("set back, the warning goes", (await short.count()) === 0);
  }
  await ai.locator('[data-field="ai-provider-shown"]').selectOption("snowflake");
  await settle(page);
}

await ai.locator('[data-field="ai-verbose-logging"]').check();
await settle(page);
check("verbose logging is a toggle that says when it ends", (await sent("app_log_verbose")).at(-1)?.args.on === true && /On until/.test(await ai.locator('[data-region="ai-retention"]').innerText()));
check("the log's size is shown", /The log holds 0\.0 MB of at most 50 MB/.test(await ai.locator('[data-hint="ai-log-size"]').innerText()));

// ------------------------------------------------- turning the chat on asks first
const settingsSet = async () => (await sent("ai_setting_set")).map((c) => `${c.args.key}=${c.args.value}`);
{
  const before = (await settingsSet()).length;
  await ai.locator('[data-field="ai-chat-enabled"]').click();
  await settle(page);
  check("turning the chat on asks where questions may go, by the provider's name",
    (await ask.count()) === 1 && /^Send to Anthropic\?/.test(await ask.innerText()) && /removed first/.test(await ask.innerText()), (await ask.count()) ? (await ask.innerText()).slice(0, 200) : "no question");
  check("and nothing is turned on while it is asked", (await settingsSet()).length === before && !(await ai.locator('[data-field="ai-chat-enabled"]').isChecked()));
  // The keyboard stays in the question while it is open: Tab and Shift+Tab
  // go round its two buttons and never reach a field behind it.
  {
    const where = () => page.evaluate(() => {
      const at = document.activeElement;
      return at?.closest('[data-region="ask"]') ? (at.getAttribute("data-action") ?? "inside") : `outside:${at?.getAttribute("data-field") ?? at?.tagName ?? "nothing"}`;
    });
    const walked = [await where()];
    for (const key of ["Tab", "Tab", "Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab", "Shift+Tab"]) {
      await page.keyboard.press(key);
      walked.push(await where());
    }
    check("the question opens on the button that does not go ahead", walked[0] === "ask-no", walked[0]);
    check("Tab and Shift+Tab go round the question's buttons and never leave it",
      JSON.stringify(walked) === JSON.stringify(["ask-no", "ask-yes", "ask-no", "ask-yes", "ask-no", "ask-yes", "ask-no", "ask-yes"]), JSON.stringify(walked));
    // And a focus put behind it some other way is brought back.
    await page.evaluate(() => document.querySelector('[data-field="ai-ollama-base"], [data-field="ai-provider"]')?.focus());
    await settle(page);
    check("a focus that lands behind the question is brought back into it", (await where()).startsWith("ask-"), await where());
    // Left where it was found, on the button that does not go ahead.
    await page.evaluate(() => document.querySelector('[data-region="ask"] [data-action="ask-no"]')?.focus());
  }
  await ask.locator('[data-action="ask-no"]').click();
  await settle(page);
  check("Cancel leaves the chat off", (await settingsSet()).length === before && !(await ai.locator('[data-field="ai-chat-enabled"]').isChecked()));
  // What is chosen changes behind the open question (an address typed just
  // before the switch was pressed is saved a moment later): the answer is
  // to a question that no longer names it, and agrees to nothing.
  await ai.locator('[data-field="ai-chat-enabled"]').click();
  await settle(page);
  await page.evaluate(() => { window.__settings = { ...window.__settings, provider: "ollama" }; });
  await ask.locator('[data-action="ask-yes"]').click();
  await settle(page);
  check("an answer to a question that no longer names what is chosen agrees to nothing and turns nothing on",
    !(await settingsSet()).slice(before).some((c) => c.startsWith("aiChatEnabled")) && !(await ai.locator('[data-field="ai-chat-enabled"]').isChecked())
    && /nothing was agreed/.test(await ai.locator('[data-region="ai-chat-settings"] [role="alert"]').innerText().catch(() => "")),
    JSON.stringify((await settingsSet()).slice(before)));
  await page.evaluate(() => { window.__settings = { ...window.__settings, provider: "anthropic", agreed: false }; });
  const again = (await settingsSet()).length;
  await ai.locator('[data-field="ai-chat-enabled"]').click();
  await settle(page);
  await ask.locator('[data-action="ask-yes"]').click();
  await settle(page);
  const after = (await settingsSet()).slice(again);
  check("Agree says what the question named, and the chat is turned on once that is kept", JSON.stringify(after) === '["aiChatAgreed=anthropic","aiChatEnabled=1"]' && (await ai.locator('[data-field="ai-chat-enabled"]').isChecked()), JSON.stringify(after));
}
// Keeping a setting takes a moment: the tick shows what was asked for at
// once, says it is being kept, and a second click meanwhile changes nothing.
{
  const box = ai.locator('[data-field="ai-chat-enabled"]');
  const sign = ai.locator('[data-hint="ai-chat-saving"]');
  await page.evaluate(() => { window.__slow = 1200; });
  const before = (await settingsSet()).length;
  await box.click();
  await page.waitForTimeout(200);
  check("turning the chat off shows at once, marked as being kept", !(await box.isChecked()) && (await box.getAttribute("aria-busy")) === "true" && (await sign.count()) === 1,
    JSON.stringify({ checked: await box.isChecked(), busy: await box.getAttribute("aria-busy"), sign: await sign.count() }));
  await page.waitForTimeout(1600);
  await settle(page);
  await box.click();
  await settle(page);
  await ask.locator('[data-action="ask-yes"]').click({ timeout: 5000 }).catch(() => undefined);
  await page.waitForTimeout(200);
  check("once agreed to, the tick is there at once with a sign that it is being kept", (await box.isChecked()) && (await box.getAttribute("aria-busy")) === "true" && /Saving/.test((await sign.allInnerTexts()).join(" ")),
    JSON.stringify({ checked: await box.isChecked(), busy: await box.getAttribute("aria-busy"), sign: await sign.allInnerTexts() }));
  // A second click while the two settings are on their way.
  await box.click({ force: true, timeout: 5000 }).catch(() => undefined);
  await page.waitForTimeout(200);
  check("a second click while it is being kept asks nothing and changes nothing", (await ask.count()) === 0 && (await box.isChecked()), JSON.stringify({ asked: await ask.count(), checked: await box.isChecked() }));
  await page.waitForTimeout(3200);
  await settle(page);
  if (await ask.count()) await ask.locator('[data-action="ask-no"]').click();
  const after = (await settingsSet()).slice(before);
  check("and the chat ends on, turned on once", JSON.stringify(after) === '["aiChatEnabled=null","aiChatAgreed=anthropic","aiChatEnabled=1"]' && (await box.isChecked()) && (await box.getAttribute("aria-busy")) !== "true" && (await sign.count()) === 0,
    JSON.stringify({ after, checked: await box.isChecked() }));
  // The page's other ticks the same way.
  const personal = ai.locator('[data-field^="ai-may-change-"]').first();
  const was = await personal.isChecked();
  await personal.click();
  await page.waitForTimeout(200);
  check("another tick on the page also shows at once while it is kept", (await personal.isChecked()) === !was && (await personal.getAttribute("aria-busy")) === "true",
    JSON.stringify({ was, checked: await personal.isChecked(), busy: await personal.getAttribute("aria-busy") }));
  await page.waitForTimeout(1500);
  await settle(page);
  check("and stays as asked once kept", (await personal.isChecked()) === !was && (await personal.getAttribute("aria-busy")) !== "true");
  await page.evaluate(() => { window.__slow = 0; });
  await personal.click();
  await settle(page);
}
// Test connection: a button of the fields' height, and what it found said once.
{
  const button = ai.locator('[data-action="ai-test-connection"]');
  const [b, f] = [await button.boundingBox(), await ai.locator('[data-field="ai-provider"]').boundingBox()];
  check("Test connection is as tall as the fields beside it and on their line", Math.abs(b.height - f.height) <= 2 && Math.abs(b.y - f.y) <= 2, JSON.stringify({ button: b, field: f }));
  await page.evaluate(() => { window.__testRefused = "No Anthropic API key is kept yet: copy one and press Paste key from the clipboard under Settings → AI → AI providers."; });
  await button.click();
  await settle(page);
  const times = await ai.evaluate((el) => [...el.querySelectorAll("p")].filter((p) => /No Anthropic API key is kept yet/.test(p.textContent ?? "")).length);
  check("what a refused test says is on the page once, beside the button", times === 1 && /No Anthropic API key is kept yet/.test((await ai.locator('[data-region="ai-chat-settings"] [role="alert"]').allInnerTexts()).join(" ")), String(times));
  await page.evaluate(() => { window.__testRefused = null; });
  await button.click();
  await settle(page);
  check("a test that passes says so and the refusal is gone", /Connected/.test((await ai.locator('[data-hint="ai-test-result"]').allInnerTexts()).join(" ")) && (await ai.locator('[role="alert"]').count()) === 0);
}
// Another provider while it is on: asked again, by its name.
{
  const before = (await settingsSet()).length;
  await ai.locator('[data-field="ai-provider"]').selectOption("openai");
  await settle(page);
  check("choosing another provider while the chat is on asks again, naming it", (await ask.count()) === 1 && /^Send to OpenAI\?/.test(await ask.innerText()), (await ask.count()) ? (await ask.innerText()).slice(0, 120) : "no question");
  await ask.locator('[data-action="ask-no"]').click();
  await settle(page);
  check("Cancel keeps the provider that was agreed to", (await settingsSet()).length === before && (await ai.locator('[data-field="ai-provider"]').inputValue()) === "anthropic");
  await ai.locator('[data-field="ai-provider"]').selectOption("ollama");
  await settle(page);
  check("Ollama at its usual address is said to be this computer", /^Send to Ollama on this computer \(http:\/\/localhost:11434\)\?/.test(await ask.innerText()), (await ask.innerText()).slice(0, 120));
  await ask.locator('[data-action="ask-yes"]').click();
  await settle(page);
  const after = (await settingsSet()).slice(before);
  check("Agree and switch chooses it and keeps the agreement to it", JSON.stringify(after) === '["aiProvider=ollama","aiChatAgreed=ollama http://localhost:11434"]' && (await ai.locator('[data-field="ai-provider"]').inputValue()) === "ollama", JSON.stringify(after));
}
// With the chat on: Ollama's cloud models are marked in its model list, and
// a local AI server's loaded context is read when Refresh models is pressed.
{
  await ai.locator('[data-field="ai-provider-shown"]').selectOption("ollama");
  await settle(page);
  await ai.locator('[data-action="ai-models-ollama"]').click();
  await settle(page);
  // The models the card's Refresh models fetched are the ones the chat's
  // Model offers: Ollama is the chat's provider here.
  const labels = await ai.locator('[data-field="ai-chat-model"] option').allInnerTexts();
  check("an Ollama cloud model is listed as running in Ollama's cloud, a local one is not",
    labels.some((l) => l.startsWith("gpt-oss:120b-cloud") && /runs in Ollama’s cloud/.test(l)) && labels.some((l) => l.startsWith("qwen3") && !/cloud/.test(l)), JSON.stringify(labels));
  await ai.locator('[data-field="ai-chat-model"]').selectOption("gpt-oss:120b-cloud");
  await settle(page);
  check("chosen, the card says its questions leave this computer through Ollama",
    /runs in Ollama’s cloud: questions to it leave this computer/.test(await ai.locator('[data-provider="ollama"] [data-hint="ai-cloud-model"]').innerText()));
  await ai.locator('[data-field="ai-chat-model"]').selectOption("qwen3");
  await settle(page);
  await ai.locator('[data-field="ai-provider-shown"]').selectOption("local");
  await settle(page);
  const local = ai.locator('[data-provider="local"]');
  check("the local AI server's card has a context length and says it is set when the model is loaded",
    (await local.locator('[data-field="ai-context-local"]').inputValue()) === "32768" && /given its context when the model is loaded/.test(await local.innerText())
    && (await local.locator('[data-hint="ai-context-loaded-local"]').count()) === 0);
  await local.locator('[data-action="ai-models-local"]').click();
  await settle(page);
  check("Refresh models asks the server what the model is loaded with, once", (await sent("ai_context_check")).filter((c) => c.args.read && c.args.provider === "local").length === 1);
  check("and the card says it",
    /Loaded with 4096 tokens of context \(the model can hold up to 131072\)/.test(await local.locator('[data-hint="ai-context-loaded-local"]').innerText()));
  check("with the warning and the command that reloads it larger",
    /needs about 24000 tokens\. Reload the model with a larger context, for example lms load example\/model-a --context-length 65536/.test(await local.locator('[data-hint="ai-context-short-local"]').innerText()));
}
// Turning it off asks nothing, and neither does a provider chosen while off.
{
  const before = (await settingsSet()).length;
  await ai.locator('[data-field="ai-chat-enabled"]').click();
  await settle(page);
  check("turning the chat off asks nothing", (await ask.count()) === 0 && JSON.stringify((await settingsSet()).slice(before)) === '["aiChatEnabled=null"]', JSON.stringify((await settingsSet()).slice(before)));
  await ai.locator('[data-field="ai-provider"]').selectOption("anthropic");
  await settle(page);
  check("a provider chosen while the chat is off asks nothing: nothing is sent yet", (await ask.count()) === 0 && (await settingsSet()).at(-1) === "aiProvider=anthropic");
}

// ------------------------------------------------- a turn is not lost
// What ended a turn is kept and shown again; an answer under way is whole
// after the chat was closed and opened; one question is sent once.
{
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.evaluate((s) => { window.__settings = s; }, settings(true));
  if (await page.locator(".cv-project-open").count()) await page.locator(".cv-project-open").first().click();
  await settle(page);
  const body = chat.locator('[data-region="ai-chat-body"]');
  const input = chat.locator('[data-field="ai-chat-input"]');
  const button = page.locator('[data-action="ask-ai"]');
  const toggle = async () => { await page.keyboard.press("Control+Shift+A"); await settle(page); };
  const ev = (e) => emit("corelens://ai-chat", { projectId: "p1", ...e });
  const row = (id, message) => ({ id, atMs: 1756000000000 + id, provider: "anthropic", model: "claude-opus-5-5", usage: { inputTokens: 0, outputTokens: 0 }, message });

  // The reason a turn ended, from what Rust keeps.
  await page.evaluate(([rows, more]) => { window.__history = rows; window.__historyMore = more; }, [
    [row(1, { role: "user", text: "Check every access switch" }), row(2, { role: "assistant", text: "Checking the first one.", provider: "anthropic", calls: [] })],
    { notes: [{ id: 3, atMs: 1756000000003, kind: "error", text: "Could not reach the provider: the connection was reset" }] },
  ]);
  if (await chat.count()) await toggle();
  await toggle();
  check("the reason a turn ended is shown with the conversation", /Could not reach the provider: the connection was reset/.test(await body.locator('[data-kind="notice"].is-error').innerText().catch(() => "")), await body.innerText());
  await toggle();
  await toggle();
  check("and is still there after the chat was closed and opened", (await body.locator('[data-kind="notice"].is-error').count()) === 1 && (await body.locator('[data-kind="assistant"]').count()) === 1, await body.innerText());
  const carryOn = chat.locator('[data-action="ai-chat-carry-on"]');
  check("where a turn ended on an error, Carry on is offered", (await carryOn.count()) === 1 && (await carryOn.innerText()) === "Carry on");
  if (await carryOn.count()) await carryOn.click();
  await settle(page);
  check("Carry on asks Rust to go on from where it stopped, and asks no question again", (await sent("ai_chat_resume")).length === 1 && (await sent("ai_chat_send")).length === 0);

  // An answer under way, the chat closed and opened in the middle of it.
  await ev({ kind: "started" });
  await ev({ kind: "waiting", message: "The provider is busy. Trying again in 4 seconds (attempt 2 of 7).", discard: false, forYou: false });
  await settle(page);
  check("a turn that waits for the provider says so, once", (await body.locator('[data-kind="waiting"]').count()) === 1 && /Trying again in 4 seconds/.test(await body.locator('[data-kind="waiting"]').innerText()) && (await carryOn.count()) === 0);
  await ev({ kind: "text", text: "SW1 is the access switch in rack 4, " });
  await settle(page);
  check("and the line goes when the answer comes", (await body.locator('[data-kind="waiting"]').count()) === 0);
  await page.evaluate(() => { window.__historyMore = { ...window.__historyMore, running: true }; });
  await toggle();
  check("closed during an answer, the button says it is working", (await button.getAttribute("data-mark")) === "working" && /Working/.test(await button.innerText()), await button.innerText());
  await ev({ kind: "text", text: "uplinked to CORE1." });
  await toggle();
  check("opened again, the answer is whole: what came before and while it was closed",
    /SW1 is the access switch in rack 4, uplinked to CORE1\./.test(await body.locator('[data-kind="assistant"]').last().innerText()), await body.innerText());
  check("and the turn still runs, with its Stop button", (await chat.locator('[data-action="ai-chat-stop"]').count()) === 1);

  // The button of a closed chat says how the answer stands.
  await toggle();
  await ev({ kind: "toolCall", id: "p9", name: "propose_investigation", target: "", command: "" });
  await ev({ kind: "waiting", message: "Waiting for your decision in the approval window.", discard: false, forYou: true });
  await settle(page);
  check("closed, the button says the answer waits for the engineer", (await button.getAttribute("data-mark")) === "waiting" && /Waiting for you/.test(await button.innerText()), await button.innerText());
  await ev({ kind: "toolResult", id: "p9", name: "propose_investigation", isError: false, text: "Approved." });
  await ev({ kind: "text", text: "Done." });
  await ev({ kind: "done", usage: { inputTokens: 1, outputTokens: 1 }, session: { inputTokens: 1, outputTokens: 1 } });
  await page.evaluate(() => { window.__historyMore = { ...window.__historyMore, running: false, notes: [] }; });
  await settle(page);
  check("and that it has been answered", (await button.getAttribute("data-mark")) === "done" && /Answered/.test(await button.innerText()), await button.innerText());
  await toggle();
  await toggle();
  check("read, the button says nothing more", (await button.getAttribute("data-mark")) === "idle" && (await button.innerText()).trim() === "Ask AI", await button.innerText());
  await ev({ kind: "started" });
  await ev({ kind: "error", message: "Could not reach the provider: timed out" });
  await settle(page);
  check("an answer that failed while the chat was closed is marked on the button", (await button.getAttribute("data-mark")) === "failed" && /Stopped with an error/.test(await button.innerText()), await button.innerText());
  await toggle();

  // One question is sent once, however fast Enter is pressed.
  const before = (await sent("ai_chat_send")).length;
  await input.fill("Is CORE1 healthy?");
  await input.evaluate((el) => {
    for (let i = 0; i < 2; i += 1) el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  });
  await settle(page);
  check("Enter pressed twice sends the question once", (await sent("ai_chat_send")).length === before + 1 && (await body.locator('[data-kind="user"]', { hasText: "Is CORE1 healthy?" }).count()) === 1, String((await sent("ai_chat_send")).length - before));
  await ev({ kind: "started" });
  await ev({ kind: "text", text: "Yes." });
  await ev({ kind: "done", usage: { inputTokens: 1, outputTokens: 1 }, session: { inputTokens: 2, outputTokens: 2 } });
  await settle(page);

  // A question Rust refuses was not asked.
  await page.evaluate(() => { window.__refuseSend = "A question is still being answered. Stop it first."; });
  await input.fill("And the firewall?");
  await input.press("Enter");
  await settle(page);
  check("a refused question is said to be refused", /A question is still being answered/.test(await chat.locator('[data-hint="ai-chat-problem"]').innerText().catch(() => "")));
  {
    const [said, panel] = [await chat.locator('[data-hint="ai-chat-problem"]').boundingBox(), await chat.boundingBox()];
    const inset = await chat.locator('[data-hint="ai-chat-problem"]').evaluate((el) => parseFloat(getComputedStyle(el).paddingLeft));
    check("standing in from the panel's edge, not flush against it", said.x - panel.x + inset >= 8, JSON.stringify({ said, panel, inset }));
  }
  check("it goes back in the box, and is not drawn as asked", (await input.inputValue()) === "And the firewall?" && (await body.locator('[data-kind="user"]', { hasText: "And the firewall?" }).count()) === 0, await input.inputValue());
  // One Corelens wrote is still said to be so after a refusal and after the
  // panel was closed, and one typed in its place is the engineer's.
  await page.evaluate(() => window.__cvStore.getState().askAi("SW1", "Explain what changed on SW1."));
  await settle(page);
  const draftedOf = async () => (await sent("ai_chat_send")).at(-1).args.drafted;
  await input.press("Enter");
  await settle(page);
  const firstTry = await draftedOf();
  await toggle();
  await toggle();
  await input.press("Enter");
  await settle(page);
  check("a question Corelens wrote is sent as one again after a refusal and a close", firstTry === true && (await input.inputValue()) === "Explain what changed on SW1." && (await draftedOf()) === true, JSON.stringify([firstTry, await draftedOf(), await input.inputValue()]));
  await input.fill("");
  await input.fill("And the firewall?");
  await input.press("Enter");
  await settle(page);
  check("one typed after it was cleared is not", (await draftedOf()) === false);
  await page.evaluate(() => { window.__refuseSend = null; window.__cvStore.setState({ aiChatContext: null }); });
  await input.fill("");

  // Stop where Rust has no turn: the panel takes its word.
  await ev({ kind: "started" });
  await settle(page);
  await page.evaluate(() => { window.__nothingToStop = true; });
  if (await chat.locator('[data-action="ai-chat-stop"]').count()) await chat.locator('[data-action="ai-chat-stop"]').click();
  await settle(page);
  check("Stop with no turn left to stop gives the question box back", (await chat.locator('[data-action="ai-chat-stop"]').count()) === 0 && (await chat.locator('[data-action="ai-chat-send"]').count()) === 1);
  await page.evaluate(() => { window.__nothingToStop = false; });

  // Reading back while an answer is written.
  await ev({ kind: "started" });
  for (let i = 0; i < 40; i += 1) await ev({ kind: "text", text: `Line ${i} of a long answer about the access layer.\n\n` });
  await settle(page);
  const where = () => body.evaluate((el) => ({ top: el.scrollTop, end: el.scrollHeight - el.clientHeight }));
  const a = await where();
  check("a long answer is followed to its end as it is written", a.end > 200 && a.end - a.top <= 2, JSON.stringify(a));
  await body.evaluate((el) => { el.scrollTop = 0; });
  await settle(page);
  await ev({ kind: "text", text: "One more line while the engineer reads the start.\n\n" });
  await settle(page);
  const b = await where();
  check("scrolled up to read, the conversation stays where it was put", b.top === 0 && b.end > a.end, JSON.stringify(b));
  await body.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await settle(page);
  await ev({ kind: "text", text: "And another once they are back at the end.\n\n" });
  await settle(page);
  const c = await where();
  check("back at the end, it is followed again", c.end > b.end && c.end - c.top <= 2, JSON.stringify(c));
  await ev({ kind: "done", usage: { inputTokens: 1, outputTokens: 1 }, session: { inputTokens: 3, outputTokens: 3 } });
  await settle(page);
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
