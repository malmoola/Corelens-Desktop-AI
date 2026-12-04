// The terminal copilot, against a stubbed backend: Explain selection,
// Explain screen and Suggest next ask the chat about lines of the session
// in front, by their numbers only; the suggestions come back as chips, a
// read-only one copying one clean line, a configuration one with no copy
// action, an unjudged one copying with a caution. Nothing is ever sent to
// the session by any of it. Invented names and documentation-range
// addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/copilot.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "cop", name: "Copilot", createdAt: NOW, updatedAt: NOW },
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Core",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      edges: [],
      nodes: [{ id: "n1", type: "device", position: { x: 260, y: 160 }, width: 76, height: 76,
        data: { label: "SW1", deviceType: "core-switch", tags: [], hostname: "SW1", sshCredentialId: "cred-1", vendor: "Cisco", osVersion: "IOS-XE",
          addresses: [{ id: "a1", label: "Mgmt", address: "192.0.2.10", isPrimary: true }] } }] }],
  },
};

const settings = {
  chatEnabled: true, agreed: true, provider: "anthropic",
  models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" },
  openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434",
  maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10,
  keys: { anthropic: true, openai: false },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p, s }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__calls = [];
  window.__copied = [];
  Object.defineProperty(navigator, "clipboard", { value: { writeText: (x) => { window.__copied.push(x); return Promise.resolve(); } }, configurable: true });
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__emit = (event, payload) => {
    for (const l of listeners[event] ?? []) callbacks[l.handler]?.({ event, id: l.eventId, payload });
  };
  window.__fromDevice = (id, text) => window.__emit("corelens://ssh", { kind: "data", id, bytes: btoa(text) });
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { const eventId = next++; (listeners[args.event] ??= []).push({ eventId, handler: args.handler }); return Promise.resolve(eventId); }
      if (cmd === "plugin:event|unlisten") { listeners[args.event] = (listeners[args.event] ?? []).filter((l) => l.eventId !== args.eventId); return Promise.resolve(); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: true });
      if (cmd === "list_credentials") return Promise.resolve([{ id: "cred-1", label: "Lab", kind: "ssh", username: "ops", detail: "", hasSecondSecret: false }]);
      if (cmd === "ssh_open") return Promise.resolve("ssh-1");
      if (cmd === "ssh_sessions") return Promise.resolve([]);
      if (cmd === "ssh_send") return Promise.resolve();
      if (cmd === "terminal_excerpt") {
        return Promise.resolve({ sessionId: args.id, deviceId: "n1", device: "SW1", identity: "as opened by the engineer", address: "192.0.2.10",
          platform: "Cisco · IOS-XE", platformSource: "the project inventory", fromLine: 1, toLine: 3, firstAt: 1756000000000, lastAt: 1756000000000,
          header: "Terminal output from SW1", text: "SW1#show ip interface brief", withheld: null, truncated: false, warnings: [] });
      }
      if (cmd === "ai_settings") return Promise.resolve(s);
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "ai_chat_send") return Promise.resolve(null);
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      return Promise.resolve([]);
    },
  };
}, { p: project, s: settings });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(900);

const calls = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);

// A session to SW1, as the canvas opens one.
const n = page.locator(".react-flow__node", { hasText: "SW1" }).first();
await n.click({ button: "right" });
await page.waitForTimeout(300);
let item = page.locator(".cv-context-menu button, .cv-menu button", { hasText: "SSH to this device" });
if (!(await item.count())) {
  for (const group of await page.locator(".cv-menu > button.has-submenu").all()) {
    await group.hover();
    await page.waitForTimeout(60);
    if (await item.count()) break;
  }
}
await item.first().click();
await page.waitForTimeout(900);
check("a session opens", (await calls("ssh_open")).length === 1);
await page.evaluate(() => window.__fromDevice("ssh-1", "SW1#show ip interface brief\r\nInterface              IP-Address      OK? Method Status                Protocol\r\nVlan10                 192.0.2.10      YES manual up                    up\r\nSW1#"));
await page.waitForTimeout(600);

const bar = page.locator('[data-region="ssh-copilot"]');
check("the terminal has Explain selection, Explain screen and Suggest next",
  (await bar.locator('[data-action="copilot-explain-selection"]').count()) === 1 &&
  (await bar.locator('[data-action="copilot-explain-screen"]').count()) === 1 &&
  (await bar.locator('[data-action="copilot-suggest-next"]').count()) === 1);

// Nothing selected: said so, nothing asked.
await bar.locator('[data-action="copilot-explain-selection"]').click();
await page.waitForTimeout(300);
check("Explain selection with nothing selected says so and asks nothing",
  (await calls("ai_chat_send")).length === 0 && /Select some lines/.test(await page.locator(".cv-ssh").first().innerText()));

// Explain screen: the session and the lines it holds on screen.
await bar.locator('[data-action="copilot-explain-screen"]').click();
await page.waitForTimeout(800);
let sent = await calls("ai_chat_send");
check("Explain screen asks the chat with the session and two line numbers",
  sent.length === 1 && JSON.stringify(sent[0].attachment) === JSON.stringify({ sessionId: "ssh-1", fromLine: 1, toLine: 3 }) && sent[0].text === "Explain what the terminal shows.",
  JSON.stringify(sent));
check("and no text of the terminal goes with it", !JSON.stringify(sent[0] ?? {}).includes("Vlan10") && sent[0]?.context === null, JSON.stringify(sent[0]));
check("the chat shows the question and what it is about",
  /Explain what the terminal shows\./.test(await page.locator('[data-region="ai-chat-body"]').innerText()) &&
  /SW1, lines 1–3/.test(await page.locator('[data-region="ai-chat-body"]').innerText()));

// Explain selection: the rows dragged over, as line numbers.
const rows = page.locator(".cv-ssh-screen:not([hidden]) .xterm-rows > div");
const r1 = await rows.nth(1).boundingBox();
const r2 = await rows.nth(2).boundingBox();
await page.mouse.move(r1.x + 2, r1.y + r1.height / 2);
await page.mouse.down();
await page.mouse.move(r2.x + 200, r2.y + r2.height / 2, { steps: 6 });
await page.mouse.up();
await page.waitForTimeout(200);
await bar.locator('[data-action="copilot-explain-selection"]').click();
await page.waitForTimeout(800);
sent = await calls("ai_chat_send");
check("Explain selection asks about the lines selected, by their numbers",
  sent.length === 2 && JSON.stringify(sent[1].attachment) === JSON.stringify({ sessionId: "ssh-1", fromLine: 2, toLine: 3 }) && sent[1].text === "Explain these lines from the terminal.",
  JSON.stringify(sent[1]));

await bar.locator('[data-action="copilot-suggest-next"]').click();
await page.waitForTimeout(800);
sent = await calls("ai_chat_send");
check("Suggest next asks what to type next about what the terminal shows",
  sent.length === 3 && sent[2].attachment?.sessionId === "ssh-1" && /what should I check next/.test(sent[2].text), JSON.stringify(sent[2]));

// The answer's suggestions, as Rust classifies them. The read-only one
// carries a line ending and controls, which the copy must not.
await page.evaluate(() => window.__emit("corelens://ai-chat", { projectId: "cop", kind: "suggestions", device: "SW1", items: [
  { command: "show ip route\r\n\u001b[A\u0003", class: "readOnly", reason: "Only reads." },
  { command: "conf t", class: "configuration", reason: "`configure` configures or changes the device." },
  { command: "foo", class: "unknown", reason: "first word is not a read verb" },
  { command: "show clock\nreload", class: "refused", reason: "It is more than one line." },
] }));
await page.waitForTimeout(400);
const chips = page.locator('[data-kind="suggestions"]');
check("the suggestions are shown as chips with their class", (await chips.locator("[data-suggestion]").count()) === 4 &&
  /Read-only/.test(await chips.innerText()) && /Configuration/.test(await chips.innerText()) && /Not checked/.test(await chips.innerText()));

await chips.locator('[data-suggestion="readOnly"] [data-action="copilot-copy"]').click();
await page.waitForTimeout(200);
const copied = await page.evaluate(() => window.__copied.at(-1));
check("a read-only chip copies its first line only", copied === "show ip route", JSON.stringify(copied));
// eslint-disable-next-line no-control-regex
check("with no control character and no newline", typeof copied === "string" && !/[\u0000-\u001f\u007f-\u009f]/.test(copied), JSON.stringify(copied));
check("a configuration chip has no copy action", (await chips.locator('[data-suggestion="configuration"] [data-action="copilot-copy"]').count()) === 0 &&
  /not copied from here/.test(await chips.locator('[data-suggestion="configuration"]').innerText()));
check("a refused chip has no copy action", (await chips.locator('[data-suggestion="refused"] [data-action="copilot-copy"]').count()) === 0);
const unknown = chips.locator('[data-suggestion="unknown"]');
check("an unjudged chip copies, with a caution", (await unknown.locator('[data-action="copilot-copy"]').count()) === 1 && (await unknown.locator('[data-hint="suggestion-caution"]').count()) === 1);
await unknown.locator('[data-action="copilot-copy"]').click();
await page.waitForTimeout(200);
check("and copies its one line", (await page.evaluate(() => window.__copied.at(-1))) === "foo");

check("nothing was ever sent to the session", (await calls("ssh_send")).length === 0, JSON.stringify(await calls("ssh_send")));

await browser.close();
console.log(failures ? `${failures} check(s) failed` : "all checks passed");
process.exit(failures ? 1 : 0);
