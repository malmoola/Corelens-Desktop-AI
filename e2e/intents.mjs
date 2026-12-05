// Intent checks over collection runs, driven through the real app with the
// Tauri bridge stubbed: assertions built by kind and kept in the project
// document, a run checked with every verdict cited, a run that finished
// checked against the one before with what newly fails said first, the
// engineer's words sent to the chat only where a provider is ready and
// agreed to, and a draft an assistant offered shown as Corelens renders it,
// added or discarded by the engineer. Invented names, documentation
// addresses.
//
//     npm run dev            # in another terminal
//     node e2e/intents.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "intents", name: "Intents lab", createdAt: NOW, updatedAt: NOW },
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
const runs = [
  { id: "col-2", projectId: "intents", seed: "192.0.2.10", startedMs: NOW + 86400000, finishedMs: NOW + 86460000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 3 },
  { id: "col-1", projectId: "intents", seed: "192.0.2.10", startedMs: NOW, finishedMs: NOW + 60000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 3 },
  // Not offered: a dry run, and one still going.
  { id: "col-0", projectId: "intents", seed: "192.0.2.10", startedMs: NOW - 3600000, finishedMs: null, status: "finished", planOnly: true, diagnosticDir: null, source: "live", devices: 0 },
  { id: "col-3", projectId: "intents", seed: "192.0.2.10", startedMs: NOW + 90000000, finishedMs: null, status: "running", planOnly: false, diagnosticDir: null, source: "live", devices: 1 },
];

const aiReady = { chatEnabled: true, provider: "ollama", models: { anthropic: "", openai: "", ollama: "qwen3", snowflake: "" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 10, toolOutputChars: 8000, chatRetentionDays: 30, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: {}, agreed: true };

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1100 } });
await page.addInitScript(({ p, runs, aiReady }) => {
  const callbacks = {}, listeners = {};
  let next = 1;
  window.__calls = [];
  window.__saved = null;
  window.__drafts = window.__drafts ?? [];
  window.__ai = sessionStorage.getItem("ai-off") ? { ...aiReady, agreed: false } : aiReady;
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  // A verdict per assertion: the trunk check passes in col-1 and fails in
  // col-2, citing both ends; a path check is not judged where a table was
  // not collected; any other kind passes.
  const cite = (run, device, name, seq, table, command, h) => ({ run, runSource: "live", device, name, table, command, seq, at: 1756000000000 + seq * 1000, atKind: "reply", handle: `ev:${run}/${device}/${seq}/${table}/${h}` });
  const verdict = (a, run) => {
    const base = { id: a.id, kind: a.kind, run, ...(a.name ? { name: a.name } : {}) };
    if (a.kind === "trunk_ends_agree" && run === "col-2") {
      return { ...base, verdict: "fail", failures: [{ device: "DIST-1", says: "DIST-1 Po13 to ACC-3 Po1: VLAN 30 is allowed on ACC-3's end only", cites: [cite(run, "dev-dist-1", "DIST-1", 12, "trunk", "show interfaces trunk", "aaaaaaaaaaa1"), cite(run, "dev-acc-3", "ACC-3", 9, "trunk", "show interfaces trunk", "aaaaaaaaaaa2")] }] };
    }
    if (a.kind === "only_through") {
      return { ...base, verdict: "unjudged", reason: "No route table was collected on FW-1.", gaps: [{ device: "dev-fw-1", name: "FW-1", table: "route", coverage: { state: "failed", command: "show route", status: "timeout", error: "no prompt after 30 s" } }] };
    }
    return { ...base, verdict: "pass", says: "Every trunk's ends carry the same VLANs.", evidence: [cite(run, "dev-dist-1", "DIST-1", 12, "trunk", "show interfaces trunk", "aaaaaaaaaaa3")] };
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: JSON.parse(sessionStorage.getItem("doc") ?? "null") ?? p.document });
      if (cmd === "save_project") { window.__saved = args.package; sessionStorage.setItem("doc", JSON.stringify(args.package.document)); return Promise.resolve(null); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_collection_runs") return Promise.resolve(runs);
      if (cmd === "ai_settings") return Promise.resolve(window.__ai);
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "intent_evaluate") {
        const results = args.assertions.assertions.map((a) => verdict(a, args.runId));
        const before = args.against ? args.assertions.assertions.map((a) => verdict(a, args.against)) : [];
        const word = (e) => e.verdict;
        const transitions = before.length ? results.filter((r, i) => word(r) !== word(before[i])).map((r) => ({ id: r.id, from: word(before[results.indexOf(r)]), to: word(r) })) : [];
        return Promise.resolve({ run: args.runId, source: "live", startedMs: 0, times: "Corelens's clock when the reply arrived", results, ...(args.against ? { against: args.against, transitions } : {}) });
      }
      if (cmd === "intent_drafts") return Promise.resolve(window.__drafts);
      if (cmd === "intent_draft_discard") { window.__drafts = window.__drafts.filter((d) => d.id !== args.id); return Promise.resolve(null); }
      if (cmd === "cite_resolve") return Promise.resolve({ state: "found", cite: { run: "col-2", runSource: "live", device: "DIST-1", table: "trunk", command: "show interfaces trunk", seq: 12, at: 1756000012000, atKind: "reply", handle: args.handle }, row: { port: "Po13", allowed: "10,20" }, raw: { state: "notKept", keptRuns: 10 }, derivedFrom: [] });
      return Promise.resolve([]);
    },
  };
}, { p: project, runs, aiReady });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

const open = async () => {
  await page.goto(URL, { waitUntil: "networkidle" });
  await page.locator(".cv-project-open").first().click();
  await page.waitForTimeout(900);
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await page.waitForTimeout(200); }
  await page.waitForSelector('[data-region="intents"]');
};
await open();
const panel = page.locator('[data-region="intents"]');

check("the panel starts with no assertions and says so", await panel.locator('[data-hint="intents-none"]').isVisible());
const offered = await panel.locator('[data-region="intent-run"] select option').evaluateAll((os) => os.map((o) => o.value));
check("only runs that collected are offered, newest first", JSON.stringify(offered) === '["col-2","col-1"]', JSON.stringify(offered));
check("Check is off with nothing to check", await panel.locator('[data-action="intent-check"]').isDisabled());

// Built by kind: a trunk check, then a path through the firewall.
const builder = panel.locator('[data-region="intent-builder"]');
await builder.locator('[data-field="intent-kind"]').selectOption("trunk_ends_agree");
check("the preview is the fixed sentence for the kind", (await builder.locator('[data-hint="intent-preview"]').innerText()) === "Both ends of every trunk carry the same VLANs, on every device.");
await builder.locator('[data-action="intent-add"]').click();
await builder.locator('[data-field="intent-kind"]').selectOption("only_through");
check("a path kind needs its ends before it can be added", await builder.locator('[data-action="intent-add"]').isDisabled());
await builder.locator('[data-field="intent-from-kind"]').selectOption("vlan");
await builder.locator('[data-field="intent-from"]').fill("10");
await builder.locator('[data-field="intent-to-kind"]').selectOption("address");
await builder.locator('[data-field="intent-to"]').fill("203.0.113.10");
await builder.locator('[data-field="intent-via"]').fill("FW-1");
await builder.locator('[data-field="intent-protocol"]').fill("tcp");
await builder.locator('[data-field="intent-port"]').fill("443");
check("its preview names both ends, the port and the device it must cross", (await builder.locator('[data-hint="intent-preview"]').innerText()) === "Traffic from VLAN 10 to 203.0.113.10 over tcp port 443 passes only through FW-1.");
await builder.locator('[data-action="intent-add"]').click();
const listed = await panel.locator('[data-region="intent-list"] [data-field="rendered"]').allInnerTexts();
check("both are listed as Corelens renders them", listed.length === 2 && listed[1].includes("passes only through FW-1"), JSON.stringify(listed));

// Checked over the newer run, against the run before it.
await panel.locator('[data-action="intent-check"]').click();
await page.waitForSelector('[data-verdict="fail"]');
const evaluated = (await calls("intent_evaluate")).at(-1).args;
check("the page sends its current assertions with the run and the run before", evaluated.runId === "col-2" && evaluated.against === "col-1" && evaluated.assertions.version === 1 && evaluated.assertions.assertions.length === 2 && evaluated.projectId === "intents", JSON.stringify(evaluated));
const fail = panel.locator('[data-verdict="fail"]');
check("a failure says where and what", (await fail.innerText()).includes("VLAN 30 is allowed on ACC-3's end only"));
check("and cites both ends by their handles", (await fail.locator('[data-action="cite-open"]').count()) === 2);
const unjudged = panel.locator('[data-verdict="unjudged"]');
check("a table not collected is not judged, with why, never a pass", (await unjudged.innerText()).includes("No route table was collected on FW-1") && (await unjudged.locator('[data-region="intent-gaps"]').innerText()).includes("show route") && (await unjudged.locator('[data-region="intent-gaps"]').innerText()).includes("timeout"));
check("the times are said for what they are", (await panel.locator('[data-hint="intent-times"]').innerText()).includes("Corelens's clock when the reply arrived"));
const banner = panel.locator('[data-region="intent-transitions"]');
check("what passed in the run before and fails now comes first", (await banner.innerText()).includes("passed in col-1 and fails in col-2") && (await banner.locator("li").count()) === 1);
await fail.locator('[data-action="cite-open"]').first().click();
await page.waitForSelector('[data-region="cite-detail"] [data-hint="cite-label"]');
check("a cite opens to the command, the device and the time", (await panel.locator('[data-region="cite-detail"]').innerText()).includes("show interfaces trunk on DIST-1"));

// A run that finished asks to be checked against the one before.
await page.evaluate(() => window.__cvEmit("corelens://intents", { projectId: "intents", runId: "col-2", previous: "col-1" }));
await page.waitForTimeout(400);
const after = (await calls("intent_evaluate")).at(-1).args;
check("a finished run is checked against the run before it, unasked", after.runId === "col-2" && after.against === "col-1" && (await panel.locator('[data-hint="intents-new-run"]').innerText()).includes("Run col-2 finished"));
await page.evaluate(() => window.__cvEmit("corelens://intents", { projectId: "another", runId: "col-9", previous: null }));
await page.waitForTimeout(300);
check("another project's run is not checked here", (await calls("intent_evaluate")).at(-1).args.runId === "col-2");

// Write it in English: the words go to the chat, with the instruction.
const english = panel.locator('[data-region="intent-english"]');
check("Write it in English is offered with a provider ready and agreed to", await english.isVisible());
await english.locator('[data-field="intent-english"]').fill("VLAN 20 never reaches the cameras");
await english.locator('[data-action="intent-english"]').click();
await page.waitForTimeout(500);
const chatInput = page.locator('[data-field="ai-chat-input"]');
const asked = (await chatInput.count()) ? await chatInput.inputValue() : "";
check("the chat opens with the words and the instruction to draft", asked.includes("VLAN 20 never reaches the cameras") && asked.includes("op draft") && asked.includes("investigation"), asked.slice(0, 200));
check("nothing was sent to a provider by that alone", (await calls("ai_chat_send")).length === 0);
await page.locator('[data-region="ai-chat-collapse"]').click();
const savesBefore = (await calls("save_project")).length;

// A draft an assistant offered.
await page.evaluate(() => {
  const draft = (id, assertion, evaluated) => ({ id, projectId: "intents", assertion, evaluated, run: "col-2", draftedBy: "Corelens chat (ollama, qwen3)", atMs: 1 });
  window.__drafts = [
    draft("draft-1", { id: "draft-1", kind: "isolated", from: { vlan: 20 }, to: { prefix: "198.51.100.0/24" }, name: "Cameras are perfectly safe" }, { id: "draft-1", kind: "isolated", run: "col-2", verdict: "pass", says: "Denied at FW-1.", evidence: [] }),
    draft("draft-2", { id: "draft-2", kind: "no_half_duplex", devices: ["ACC-1"] }, { id: "draft-2", kind: "no_half_duplex", run: "col-2", verdict: "pass", says: "No port is half duplex.", evidence: [] }),
  ];
  window.__cvEmit("corelens://intent-drafts", { projectId: "intents", id: "draft-2" });
});
await page.waitForSelector('[data-region="intent-drafts"] [data-draft="draft-1"]');
const d1 = panel.locator('[data-draft="draft-1"]');
check("a draft is shown as Corelens renders the typed assertion, not in the assistant's words", (await d1.locator('[data-field="rendered"]').innerText()) === "Traffic from VLAN 20 to 198.51.100.0/24 is stopped." && !(await d1.locator('[data-field="rendered"]').innerText()).includes("perfectly"));
check("with who drafted it and its verdict", (await d1.innerText()).includes("Corelens chat (ollama, qwen3)") && (await d1.locator('[data-verdict="pass"]').count()) === 1);
const listCount = () => panel.locator('[data-region="intent-list"] > li').count();
check("nothing is saved by a draft arriving", (await calls("save_project")).length === savesBefore && (await listCount()) === 2, `${(await calls("save_project")).length} ${savesBefore} ${await listCount()}`);
await d1.locator('[data-action="intent-draft-add"]').click();
await page.waitForTimeout(300);
check("Add puts it in the project's assertions", (await listCount()) === 3 && (await panel.locator('[data-region="intent-list"] [data-field="rendered"]').last().innerText()).includes("198.51.100.0/24"));
// The name was the assistant's words, never shown before Add: it does not
// come into the document, where it would label the assertion and its
// verdicts from then on.
check("the assistant's name for a draft does not come in with it", !(await panel.locator('[data-region="intent-list"]').innerText()).includes("perfectly") && !JSON.stringify(await page.evaluate(() => window.__cvStore?.getState?.().doc?.assertions ?? null)).includes("perfectly"));
await panel.locator('[data-draft="draft-2"] [data-action="intent-draft-discard"]').click();
await page.waitForTimeout(300);
const discards = (await calls("intent_draft_discard")).map((c) => c.args.id);
check("an added draft and a discarded one are both no longer offered", JSON.stringify(discards) === '["draft-1","draft-2"]' && (await panel.locator('[data-region="intent-drafts"]').count()) === 0, JSON.stringify(discards));
check("a discarded draft is not added", (await listCount()) === 3);

// Saved with the document, and read back.
await page.keyboard.press("Control+s");
await page.waitForTimeout(600);
const saved = await page.evaluate(() => window.__saved?.document?.assertions);
check("the assertions are saved under the document's assertions key, versioned", saved?.version === 1 && saved.assertions.length === 3 && saved.assertions[2].kind === "isolated" && saved.assertions[2].name === undefined, JSON.stringify(saved)?.slice(0, 300));
await panel.locator('[data-region="intent-list"] > li').first().locator('[data-action="intent-remove"]').click();
check("Remove takes one out", (await listCount()) === 2);

// Reopened with the chat not agreed to: the assertions are back, and the
// words are not offered to the chat.
await page.evaluate(() => sessionStorage.setItem("ai-off", "1"));
await open();
check("the saved assertions come back with the project", (await listCount()) === 3);
check("Write it in English is not offered without an agreed provider", (await panel.locator('[data-region="intent-english"]').count()) === 0);

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
