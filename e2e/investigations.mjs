// Investigations against a stubbed backend that records what the page
// sends and lets the harness play Rust's events: a proposal opens the
// approval dialog with who is asking, the complaint, every device in scope
// and the budget; Approve and Deny (with a note) send the decision; a
// proposal that lapses closes the dialog; one waiting when the window opens
// is shown at once. In Settings → AI the live session is started for the
// devices ticked and 60 minutes, its countdown shows in the top bar and
// ticks down, Stop ends it, and a session that runs out goes by itself. An
// open investigation is closed from the list. Each investigation in the
// list says what it used: commands of its budget, the chat's tokens and
// cost (partly known where an answer has no price), and for one an
// assistant over the bridge worked on that its own provider bills it; a total counts each
// answer once. Changes the window did not cause — commands counted, an
// investigation closed by an assistant, a live session started or stopped
// elsewhere — arrive as events and the window follows them. An
// investigation's incident report is saved for the customer or the
// engineer, and a summary a model wrote goes in only once ticked as read.
// Invented names and documentation-range addresses only.
import { chromium, settle, until, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, address) => ({ id, type: "device", position: { x, y: 220 }, data: { label, deviceType: "switch", site: "HQ", tags: [], addresses: [{ id: `a${id}`, label: "Management", address, isPrimary: true }] } });
const project = {
  meta: { id: "p1", name: "Example project", createdAt: NOW, updatedAt: NOW },
  document: {
    nodes: [device("n1", "SW1", 200, "192.0.2.10"), device("n2", "SW2", 500, "192.0.2.11"), device("n3", "R1", 800, "192.0.2.1")],
    edges: [],
    probes: [],
    canvas: {},
  },
};

const proposal = (id, over = {}) => ({
  id, projectId: "p1", proposer: "An assistant over the AI bridge (example client)", source: "mcp",
  symptom: "phones on the second floor get no IP", devices: ["SW1", "SW2", "R1"], budget: 40, used: 0, state: "proposed",
  createdMs: Date.now(), deadlineMs: Date.now() + 600000, decidedMs: null, lastUsedMs: Date.now(), note: "", live: null, ...over,
});

const browser = await chromium.launch();

async function open(seed) {
  const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
  await page.addInitScript(({ p, seed }) => {
    window.__calls = [];
    window.__listeners = {};
    window.__inv = seed;
    window.__held = [];
    let next = 1;
    const view = () => {
      // As Rust does: a live session that has run out is ended when read.
      if (window.__inv.live && Date.now() >= window.__inv.live.untilMs) window.__inv.live = null;
      return JSON.parse(JSON.stringify(window.__inv));
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") { const eid = next++; (window.__listeners[args.event] ??= []).push({ eid, handler: args.handler }); return Promise.resolve(eid); }
        if (cmd === "plugin:event|unlisten") { window.__listeners[args.event] = (window.__listeners[args.event] ?? []).filter((l) => l.eid !== args.eventId); return Promise.resolve(); }
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "save_project") return Promise.resolve();
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
        if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
        if (cmd === "mcp_status") return Promise.resolve({ enabled: true, listening: true, error: null, executable: "x", setups: [] });
        if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: true, agreed: true, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "x", ollama: "x" }, keys: { anthropic: true, openai: false } });
        if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
        if (cmd === "library_status") return Promise.resolve({ folders: { library: null, project: null }, documents: [] });
        // Held back while the harness says so, to see what an event alone does.
        if (cmd === "investigation_list") return window.__holdList ? new Promise((resolve) => window.__held.push(() => resolve(view()))) : Promise.resolve(view());
        if (cmd === "investigation_decide") {
          const i = window.__inv.items.find((x) => x.id === args.id);
          if (!i || !window.__inv.waiting.includes(args.id)) return Promise.reject("That investigation is no longer waiting for a decision.");
          window.__inv.waiting = window.__inv.waiting.filter((x) => x !== args.id);
          return Promise.resolve(view());
        }
        if (cmd === "investigation_close") {
          const i = window.__inv.items.find((x) => x.id === args.id);
          if (i && (i.state === "approved" || i.state === "proposed")) i.state = "closed";
          return Promise.resolve(view());
        }
        if (cmd === "live_session_start") {
          const ms = window.__shortLive ? 2500 : args.minutes * 60000;
          window.__inv.live = { projectId: "p1", devices: args.devices, startedMs: Date.now(), untilMs: Date.now() + ms };
          return Promise.resolve(view());
        }
        if (cmd === "live_session_stop") { window.__inv.live = null; return Promise.resolve(view()); }
        if (cmd === "incident_report") return Promise.resolve([37, 80, 68, 70]);
        if (cmd === "incident_summary") return Promise.resolve({ investigationId: args.investigationId, model: "Anthropic claude-opus-5-5", sentences: ["SW1 was asked show vlan brief at 2025-08-24 01:46:40 UTC [ev:incident/1/0123456789ab]."], dropped: 1, withheldFacts: 0 });
        if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/reports/${args.filename}` });
        if (cmd === "save_export") return Promise.resolve();
        return Promise.resolve([]);
      },
    };
    window.__emit = (event, payload) => {
      for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
    };
  }, { p: project, seed });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  return page;
}

const page = await open({ items: [], live: null, waiting: [] });
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const dialog = page.locator('[data-region="investigation-approval"]');
const EVENT = "corelens://investigations-changed";
// Rust records a change, then says so: the stub's list holds it before
// the event arrives, as the database does.
const propose = (inv, what = inv.state) => page.evaluate(({ i, what, EVENT }) => {
  window.__inv.items = [i, ...window.__inv.items.filter((x) => x.id !== i.id)];
  if (i.state === "proposed") window.__inv.waiting = [...window.__inv.waiting.filter((x) => x !== i.id), i.id];
  else window.__inv.waiting = window.__inv.waiting.filter((x) => x !== i.id);
  window.__emit(EVENT, { what, projectId: "p1", investigation: i, live: null });
}, { i: inv, what, EVENT });
const chatCost = (over = {}) => ({ answers: 3, priced: 3, inputTokens: 12345, outputTokens: 678, cacheReadTokens: 10000, cacheWriteTokens: 1000, costMicros: 23400, known: "known", shared: 0, ...over });

// ------------------------------------------------- the approval dialog
check("no dialog while nothing is proposed", (await dialog.count()) === 0);
check("no live session in the top bar while none is on", (await page.locator('[data-region="live-session"]').count()) === 0);
await propose(proposal("i1"));
await settle(page);
check("a proposal opens the dialog", (await dialog.count()) === 1 && (await dialog.getAttribute("data-investigation")) === "i1");
check("it says who is asking", (await dialog.locator('[data-field="investigation-proposer"]').innerText()) === "An assistant over the AI bridge (example client)");
check("it shows the complaint", (await dialog.locator('[data-field="investigation-symptom"]').innerText()) === "phones on the second floor get no IP");
{
  const listed = await dialog.locator('[data-field="investigation-devices"] li').allInnerTexts();
  check("it lists every device in scope", JSON.stringify(listed) === JSON.stringify(["SW1", "SW2", "R1"]), listed.join(", "));
}
check("it shows the command budget", (await dialog.locator('[data-field="investigation-budget"]').innerText()) === "40 commands");
check("it says it is read-only", /Read-only/.test(await dialog.locator('[data-hint="investigation-readonly"]').innerText()));
check("and that scope and budget cannot grow without a new approval", /Neither the devices nor the budget can grow without a new approval/.test(await dialog.locator('[data-hint="investigation-fixed"]').innerText()));
{
  const before = await dialog.locator('[data-hint="investigation-deadline"]').innerText();
  check("it shows its deadline", /^Counts as denied in (10:00|09:5\d)$/.test(before), before);
  // It goes down on the clock: wait for the next reading.
  const after = await until(() => dialog.locator('[data-hint="investigation-deadline"]').innerText(), (t) => t !== before);
  check("and the deadline counts down", before !== after, `${before} → ${after}`);
}
await dialog.locator('[data-action="investigation-approve"]').click();
await settle(page);
{
  const d = (await sent("investigation_decide")).at(-1)?.args;
  check("Approve sends the decision for that investigation", d?.id === "i1" && d.approve === true && d.note === null, JSON.stringify(d));
}
check("and the dialog closes once decided", (await dialog.count()) === 0);
await propose(proposal("i1", { state: "approved", decidedMs: Date.now() }));
await settle(page);
check("the approved event does not open it again", (await dialog.count()) === 0);

await propose(proposal("i2", { symptom: "slow file transfers", devices: ["SW2"], budget: 5 }));
await settle(page);
check("the next proposal opens the dialog with its own devices and budget",
  (await dialog.getAttribute("data-investigation")) === "i2" && (await dialog.locator('[data-field="investigation-devices"] li').count()) === 1 && (await dialog.locator('[data-field="investigation-budget"]').innerText()) === "5 commands");
{
  const before = (await sent("investigation_decide")).length;
  await page.keyboard.press("Escape");
  await settle(page);
  check("Escape decides nothing on an investigation that waits for a decision",
    (await sent("investigation_decide")).length === before && (await dialog.getAttribute("data-investigation")) === "i2");
}
await dialog.locator('[data-field="investigation-note"]').fill("not during the change window");
await dialog.locator('[data-action="investigation-deny"]').click();
await settle(page);
{
  const d = (await sent("investigation_decide")).at(-1)?.args;
  check("Deny sends the refusal with its note", d?.id === "i2" && d.approve === false && d.note === "not during the change window", JSON.stringify(d));
}
check("and the dialog closes", (await dialog.count()) === 0);
await propose(proposal("i2", { symptom: "slow file transfers", devices: ["SW2"], budget: 5, state: "denied", note: "not during the change window" }));

await propose(proposal("i3", { devices: ["R1"] }));
await settle(page);
check("a third proposal opens the dialog", (await dialog.getAttribute("data-investigation")) === "i3");
const decidedBefore = (await sent("investigation_decide")).length;
await propose(proposal("i3", { devices: ["R1"], state: "timedOut", decidedMs: Date.now() }));
await settle(page);
check("a proposal that lapsed closes the dialog by itself", (await dialog.count()) === 0);
check("without a decision sent for it", (await sent("investigation_decide")).length === decidedBefore);
check("an investigation event reads the list again", (await sent("investigation_list")).length >= 4, String((await sent("investigation_list")).length));

// What each has used, as Rust reports it with the list.
await page.evaluate((c) => {
  window.__inv.summaries = {
    i1: { id: "i1", used: 0, budget: 40, chat: c.i1, external: false },
    i2: { id: "i2", used: 0, budget: 5, chat: null, external: true },
    i3: { id: "i3", used: 0, budget: 40, chat: c.i3, external: false },
  };
  window.__inv.chatTotal = c.total;
}, {
  i1: chatCost({ shared: 1 }),
  i3: chatCost({ answers: 2, priced: 1, inputTokens: 500, outputTokens: 50, cacheReadTokens: 0, cacheWriteTokens: 0, costMicros: 400, known: "partly" }),
  total: chatCost({ answers: 4, priced: 3, inputTokens: 12845, outputTokens: 728, costMicros: 23800, known: "partly" }),
});

// ------------------------------------------------- Settings → AI: the live session
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "aiproject");
const setup = page.locator('[data-region="live-session-setup"]');
check("a project's Settings → AI has the live session", (await setup.count()) === 1 && /Live session/.test(await setup.locator("h3").innerText()));
{
  const boxes = setup.locator('[data-field="live-session-device"]');
  const values = await boxes.evaluateAll((els) => els.map((e) => [e.value, e.checked]));
  check("it offers every device of the project, none ticked", JSON.stringify(values) === JSON.stringify([["SW1", false], ["SW2", false], ["R1", false]]), JSON.stringify(values));
}
check("its time is 60 minutes unless changed", (await setup.locator('[data-field="live-session-minutes"]').inputValue()) === "60");
check("and it is off: Start waits for a device", await setup.locator('[data-action="live-session-start"]').isDisabled());
await setup.locator('[data-field="live-session-device"][value="SW1"]').check();
await setup.locator('[data-field="live-session-device"][value="SW2"]').check();
await setup.locator('[data-field="live-session-minutes"]').fill("481");
check("more than 480 minutes is refused before Start", await setup.locator('[data-action="live-session-start"]').isDisabled() && (await setup.locator('[data-hint="live-session-minutes-bad"]').count()) === 1);
await setup.locator('[data-field="live-session-minutes"]').fill("60");
check("nothing is started until Start is pressed", (await sent("live_session_start")).length === 0);
await setup.locator('[data-action="live-session-start"]').click();
await settle(page);
{
  const s = (await sent("live_session_start")).at(-1)?.args;
  check("Start sends the devices ticked and 60 minutes", JSON.stringify(s) === JSON.stringify({ devices: ["SW1", "SW2"], minutes: 60 }), JSON.stringify(s));
}
const sign = page.locator('[data-region="live-session"]');
{
  check("the top bar shows the live session while it is on", (await sign.count()) === 1);
  const since = Date.now();
  const first = await sign.locator('[data-hint="live-session-left"]').innerText();
  check("with the time left", /^Live session · (60:00|59:5\d) left$/.test(first), first);
  const secs = (s) => { const m = /(\d+):(\d+)/.exec(s); return m ? Number(m[1]) * 60 + Number(m[2]) : NaN; };
  // It goes down on the clock: wait for a later reading. Each second shown
  // gone is a second that passed: no more went than the time it took, and
  // one more for where in its second the first reading fell.
  const later = await until(() => sign.locator('[data-hint="live-session-left"]').innerText(), (t) => secs(t) < secs(first));
  const took = Math.ceil((Date.now() - since) / 1000);
  check("and it counts down each second", secs(later) < secs(first) && secs(first) - secs(later) <= took + 1, `${first} → ${later} in ${took} s`);
  check("Settings says it is on, for which devices", /SW1, SW2/.test(await setup.locator('[data-hint="live-session-until"]').innerText()));
}

// ------------------------------------------------- the investigations listed, closing one
{
  const rows = setup.locator('[data-region="investigations-list"] li');
  check("every investigation of the project is listed", (await rows.count()) === 3, String(await rows.count()));
  const open1 = setup.locator('[data-investigation="i1"]');
  check("an open one shows its state, devices and what it used", /open · SW1, SW2, R1 · 0 of 40 commands used/.test(await open1.innerText()), await open1.innerText());
  check("only an open one can be closed", (await setup.locator('[data-action="investigation-close"]').count()) === 1 && (await open1.locator('[data-action="investigation-close"]').count()) === 1);
  check("a denied one says so", /denied/.test(await setup.locator('[data-investigation="i2"]').innerText()));
  await open1.locator('[data-action="investigation-close"]').click();
  await settle(page);
  const c = (await sent("investigation_close")).at(-1)?.args;
  check("Close sends investigation_close for it", c?.id === "i1", JSON.stringify(c));
  check("and the list shows it closed", (await setup.locator('[data-investigation="i1"]').getAttribute("data-state")) === "closed" && (await setup.locator('[data-action="investigation-close"]').count()) === 0);
}

// ------------------------------------------------- the incident report
{
  const report = page.locator('[data-region="incident-report"]');
  check("a closed investigation offers its report, a denied one does not",
    (await setup.locator('[data-investigation="i1"] [data-action="investigation-report"]').count()) === 1 && (await setup.locator('[data-investigation="i2"] [data-action="investigation-report"]').count()) === 0);
  await setup.locator('[data-investigation="i1"] [data-action="investigation-report"]').click();
  await settle(page);
  check("Report opens the dialog for that investigation", (await report.count()) === 1 && (await report.getAttribute("data-investigation")) === "i1");
  const audiences = await report.locator('[data-field="incident-audience"] input').evaluateAll((els) => els.map((e) => [e.value, e.checked]));
  check("it asks who the report is for, the customer unless changed", JSON.stringify(audiences) === JSON.stringify([["customer", true], ["engineer", false]]), JSON.stringify(audiences));
  check("and says what the customer's version leaves out", /no line of any reply or configuration, no internal id and no address/.test(await report.innerText()));
  check("nothing is asked of a model until asked", (await sent("incident_summary")).length === 0);
  await report.locator('[data-action="incident-export"]').click();
  await settle(page);
  {
    const r = (await sent("incident_report")).at(-1)?.args;
    check("Save asks for the customer's PDF without a summary", JSON.stringify(r) === JSON.stringify({ investigationId: "i1", audience: "customer", format: "pdf", summary: null, read: false }), JSON.stringify(r));
    const saved = (await sent("pick_export_target")).at(-1)?.args;
    check("and saves it under the project's name", saved?.filename === "example-project-incident-customer.pdf", JSON.stringify(saved));
    check("and says where", /Saved to \/reports\/example-project-incident-customer\.pdf/.test(await report.locator('[data-hint="incident-saved"]').innerText()));
  }
  await report.locator('[data-field="incident-audience"] input[value="engineer"]').check();
  await report.locator('[data-field="incident-format"]').selectOption("md");
  await report.locator('[data-action="incident-summary-ask"]').click();
  await settle(page);
  check("a summary is asked for this investigation only when the engineer asks", JSON.stringify((await sent("incident_summary")).at(-1)?.args) === JSON.stringify({ investigationId: "i1" }));
  check("it is shown under its label, with what was left out",
    (await report.locator('[data-hint="incident-summary-label"]').innerText()) === "Written by Anthropic claude-opus-5-5; every sentence cites evidence; read before sending." && /1 sentence the model wrote was left out/.test(await report.innerText()));
  check("unread, the report cannot be saved", await report.locator('[data-action="incident-export"]').isDisabled() && (await report.locator('[data-hint="incident-summary-unread"]').count()) === 1);
  const before = (await sent("incident_report")).length;
  await report.locator('[data-field="incident-summary-read"]').check();
  await report.locator('[data-action="incident-export"]').click();
  await settle(page);
  {
    const r = (await sent("incident_report")).at(-1)?.args;
    check("ticked as read, the engineer's Markdown is asked with the summary and read",
      (await sent("incident_report")).length === before + 1 && r?.audience === "engineer" && r?.format === "md" && r?.read === true && r?.summary?.investigationId === "i1" && r?.summary?.sentences?.length === 1, JSON.stringify(r));
  }
  await report.locator('[data-action="incident-summary-remove"]').click();
  check("a summary left out needs no tick", !(await report.locator('[data-action="incident-export"]').isDisabled()) && (await report.locator('[data-field="incident-summary-read"]').count()) === 0);
  await report.locator('[data-action="incident-cancel"]').click();
  check("Cancel closes it", (await report.count()) === 0);
}

// ------------------------------------------------- what each investigation used
{
  const cost = (id) => setup.locator(`[data-investigation="${id}"] [data-hint="investigation-cost"]`);
  const text1 = (await cost("i1").count()) ? await cost("i1").innerText() : "";
  check("the chat's answers, tokens, cache and cost are shown per investigation",
    text1.startsWith("In the chat: 3 answers, 12.3k tokens in (10.0k read from the cache, 1.0k written to it), 678 out \u00b7 $0.02") && (await cost("i1").getAttribute("data-known")) === "known", text1);
  check("with how many of its answers another investigation shares",
    /1 answer also worked on another investigation and is counted in full in each/.test(await setup.locator('[data-investigation="i1"] [data-hint="investigation-shared"]').innerText()));
  const text3 = (await cost("i3").count()) ? await cost("i3").innerText() : "";
  check("a cost with an unpriced answer gives only the known part and says how many are not",
    text3 === "In the chat: 2 answers, 500 tokens in, 50 out \u00b7 at least $0.0004; 1 answer has no known price" && (await cost("i3").getAttribute("data-known")) === "partly", text3);
  check("one an assistant over the bridge worked on says its own provider bills it and Corelens cannot see its tokens",
    (await cost("i2").count()) === 0 && (await setup.locator('[data-investigation="i2"] [data-hint="investigation-external"]').innerText()) === "An assistant over the AI bridge worked on it: that assistant\u2019s own provider bills its tokens, which Corelens cannot see.");
  check("and one only the chat worked on does not", (await setup.locator('[data-investigation="i3"] [data-hint="investigation-external"]').count()) === 0);
  const total = await setup.locator('[data-hint="investigations-chat-total"]').innerText();
  check("the total over all of them counts each answer once and is partly known", total === "In the chat, all of them together (an answer that worked on several counted once): 4 answers, 12.8k tokens in (10.0k read from the cache, 1.0k written to it), 728 out \u00b7 at least $0.02; 1 answer has no known price", total);
}

// ------------------------------------------------- changes the window did not cause
{
  const before = { list: (await sent("investigation_list")).length, close: (await sent("investigation_close")).length, decide: (await sent("investigation_decide")).length };
  await propose(proposal("i4", { state: "approved", source: "chat", proposer: "The chat in Corelens (anthropic, claude-opus-5-5)", devices: ["SW1"], budget: 10, decidedMs: Date.now() }));
  await settle(page);
  const row = setup.locator('[data-investigation="i4"]');
  check("an investigation approved elsewhere appears in the list, open", (await row.getAttribute("data-state")) === "approved" && (await row.locator('[data-action="investigation-close"]').count()) === 1);
  // Rust counts two commands and two chat answers against it, and says so.
  await page.evaluate((c) => {
    const i = window.__inv.items.find((x) => x.id === "i4");
    i.used = 2;
    window.__inv.summaries.i4 = { id: "i4", used: 2, budget: 10, chat: c, external: false };
    window.__emit("corelens://investigations-changed", { what: "used", projectId: "p1", investigation: i, live: null });
  }, chatCost({ answers: 2, priced: 2, inputTokens: 3010, outputTokens: 25, cacheReadTokens: 0, cacheWriteTokens: 0, costMicros: 12500 }));
  await settle(page);
  check("commands counted elsewhere show at once", /2 of 10 commands used/.test(await row.locator('[data-hint="investigation-used"]').innerText()));
  check("and the chat's answers and cost with them", (await row.locator('[data-hint="investigation-cost"]').innerText()) === "In the chat: 2 answers, 3.0k tokens in, 25 out \u00b7 $0.01");
  // The assistant closes it.
  await page.evaluate(() => {
    const i = window.__inv.items.find((x) => x.id === "i4");
    i.state = "closed";
    window.__emit("corelens://investigations-changed", { what: "closed", projectId: "p1", investigation: { ...i }, live: null });
  });
  await settle(page);
  check("closed by an assistant, the list shows it closed", (await row.getAttribute("data-state")) === "closed" && (await row.locator('[data-action="investigation-close"]').count()) === 0);
  // The clock expires an investigation of another project: nothing here
  // moves. The list read the event starts is held back until the check is
  // made, so what is shown is what the event itself did.
  const rows = await setup.locator('[data-region="investigations-list"] li').count();
  await page.evaluate(() => { window.__holdList = true; });
  await page.evaluate(() => window.__emit("corelens://investigations-changed", { what: "expired", projectId: "p-other", investigation: { id: "i-elsewhere", projectId: "p-other", proposer: "x", source: "mcp", symptom: "x", devices: ["X1"], budget: 1, used: 0, state: "expired", createdMs: Date.now(), deadlineMs: Date.now(), decidedMs: null, lastUsedMs: Date.now(), note: "", live: null }, live: null }));
  await settle(page);
  check("the list read that event started is still held back", (await page.evaluate(() => window.__held.length)) === 1);
  check("another project's change is not listed here", (await setup.locator('[data-region="investigations-list"] li').count()) === rows && (await setup.locator('[data-investigation="i-elsewhere"]').count()) === 0);
  await page.evaluate(() => { window.__holdList = false; for (const done of window.__held.splice(0)) done(); });
  await settle(page);
  const after = { list: (await sent("investigation_list")).length, close: (await sent("investigation_close")).length, decide: (await sent("investigation_decide")).length };
  check("each event read the list again", after.list >= before.list + 4, `${before.list} → ${after.list}`);
  check("and the window sent no command of its own for them", after.close === before.close && after.decide === before.decide);
}

// ------------------------------------------------- Stop, and a session that runs out
await sign.locator('[data-action="live-session-stop"]').click();
await settle(page);
check("Stop in the top bar sends live_session_stop", (await sent("live_session_stop")).length === 1);
check("and the countdown goes", (await sign.count()) === 0);
check("Settings offers Start again", (await setup.locator('[data-action="live-session-start"]').count()) === 1);

await page.evaluate(() => { window.__shortLive = true; });
await setup.locator('[data-field="live-session-device"][value="R1"]').check();
await setup.locator('[data-field="live-session-minutes"]').fill("1");
await setup.locator('[data-action="live-session-start"]').click();
await settle(page);
check("a session can be started for one minute", (await sent("live_session_start")).at(-1)?.args.minutes === 1 && (await sign.count()) === 1);
const listsBefore = (await sent("investigation_list")).length;
// The session runs out on the page's clock: wait until it has.
await until(() => sign.count(), (n) => n === 0);
await settle(page);
check("when its time runs out the list is read again", (await sent("investigation_list")).length > listsBefore);
check("and the countdown goes by itself", (await sign.count()) === 0);

// A live session started and stopped elsewhere (the dock's window, or Rust's
// clock): the top bar and Settings follow the event.
{
  const starts = (await sent("live_session_start")).length;
  const stops = (await sent("live_session_stop")).length;
  await page.evaluate(() => {
    window.__inv.live = { projectId: "p1", devices: ["SW2"], startedMs: Date.now(), untilMs: Date.now() + 30 * 60000 };
    window.__emit("corelens://investigations-changed", { what: "liveStarted", projectId: "p1", investigation: null, live: window.__inv.live });
  });
  await settle(page);
  check("a live session started elsewhere shows its countdown", (await sign.count()) === 1 && /^Live session · (30:00|29:5\d) left$/.test(await sign.locator('[data-hint="live-session-left"]').innerText()));
  check("and Settings says it is on, for its devices", /SW2/.test(await setup.locator('[data-hint="live-session-until"]').innerText()));
  await page.evaluate(() => {
    const was = window.__inv.live;
    window.__inv.live = null;
    window.__emit("corelens://investigations-changed", { what: "liveStopped", projectId: "p1", investigation: null, live: was });
  });
  await settle(page);
  check("stopped elsewhere, the countdown goes", (await sign.count()) === 0 && (await setup.locator('[data-action="live-session-start"]').count()) === 1);
  check("without the window starting or stopping anything", (await sent("live_session_start")).length === starts && (await sent("live_session_stop")).length === stops);
}
await page.close();

// ------------------------------------------------- waiting when the window opens
{
  const waiting = proposal("i9", { devices: ["SW1"], budget: 12, createdMs: Date.now() - 60000 });
  const p2 = await open({ items: [waiting], live: null, waiting: ["i9"] });
  const d2 = p2.locator('[data-region="investigation-approval"]');
  check("a proposal already waiting when the window opens is shown", (await d2.count()) === 1 && (await d2.getAttribute("data-investigation")) === "i9" && (await d2.locator('[data-field="investigation-budget"]').innerText()) === "12 commands");
  await p2.close();
  const p3 = await open({ items: [{ ...waiting, id: "i8" }], live: null, waiting: [] });
  check("one proposed but no longer waited on is not", (await p3.locator('[data-region="investigation-approval"]').count()) === 0);
  await p3.close();
}

await browser.close();
console.log(failures ? `\n${failures} failure(s)` : "\nall checks passed");
process.exit(failures ? 1 : 0);
