// Ask AI works the diagram itself, against a stubbed backend with a scripted
// model. The stub plays Rust's part of each tool the way Rust does it: a
// tool that changes the diagram hands the change to the window and waits for
// the window's answer; a tool that reads, reads the project as it was last
// saved; a discovery the chat asks for is handed to the window to start.
//
// Asked to find seven servers (name, address, MAC) and draw them on a new
// page with their switches, the turn ends with a new page that holds the
// three switches (the project's own devices, not look-alikes), the seven
// servers and a link for each with the port at both ends, and nobody was
// asked to approve anything. Then "keep only" on that page; one Undo takes
// one step back whole; view only refuses; a discovery starts with no dialog
// while one an assistant over the bridge asked for still waits; a run is
// drawn around a device. Invented names and documentation-range addresses.
//
//     npm run dev            # in another terminal
//     node e2e/aidraws.mjs
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const sw = (id, label, address, x, more = {}) => ({
  id, type: "device", position: { x, y: 160 }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, addresses: [{ id: `a-${id}`, label: "Management", address, isPrimary: true }], ...more },
});
const project = {
  meta: { id: "p1", name: "Example site", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: {
    activePageId: "pg1",
    probes: [],
    pages: [{
      id: "pg1", name: "Core", canvas,
      nodes: [
        sw("n1", "SW-A", "192.0.2.11", 160, { sshCredentialId: "cred-1", hostname: "sw-a.example.test", model: "Example 9300" }),
        sw("n2", "SW-B", "192.0.2.12", 420, { sshCredentialId: "cred-1" }),
        sw("n3", "SW-C", "192.0.2.13", 680),
        { ...sw("n4", "RTR-1", "192.0.2.1", 420), position: { x: 420, y: 20 }, data: { ...sw("n4", "RTR-1", "192.0.2.1", 420).data, deviceType: "router" } },
      ],
      edges: [
        { id: "e1", source: "n4", target: "n1", type: "live", data: { sourcePortLabel: "Gi0/1", targetPortLabel: "Te1/1/1", label: "", enabled: true, maintenance: false } },
        { id: "e2", source: "n4", target: "n2", type: "live", data: { sourcePortLabel: "Gi0/2", targetPortLabel: "Te1/1/1", label: "", enabled: true, maintenance: false } },
        { id: "e3", source: "n4", target: "n3", type: "live", data: { sourcePortLabel: "Gi0/3", targetPortLabel: "Te1/1/1", label: "", enabled: true, maintenance: false } },
      ],
    }],
  },
};

// The seven servers the engineer names, and where the network says each is.
const SWITCHES = ["SW-A", "SW-B", "SW-C"];
const servers = [1, 2, 3, 4, 5, 6, 7].map((i) => ({
  name: `SRV-${i}`, address: `198.51.100.2${i}`, mac: `02:00:5e:00:53:0${i}`, on: SWITCHES[(i - 1) % 3], port: `Gi1/0/${10 + i}`,
}));

// What the scripted model does for each question, in the tools' own
// spelling: a tool call, or the words it ends on.
const FIND = "Find these seven servers and draw them on a new page with their switches:\n" + servers.map((s) => `${s.name} ${s.address} ${s.mac}`).join("\n");
const KEEP = "On that page keep only SW-A and the servers on it.";
const VIEW = "Add SW-C to the Servers page again.";
const DISCOVER = "Collect SW-A and SW-B again.";
const AROUND = "Draw SW-A and its neighbours on a new page.";
const script = {
  [FIND]: [
    ...servers.map((s) => ({ tool: "ask_network", args: { query: "locate", args: { what: s.mac } } })),
    { tool: "get_diagram", args: {} },
    {
      tool: "edit_diagram",
      args: {
        new_page: "Servers",
        place: SWITCHES,
        add: servers.map((s) => ({ name: s.name, kind: "server", address: s.address, mac: s.mac })),
        connect: servers.map((s) => ({ a: s.name, a_port: "eth0", b: s.on, b_port: s.port })),
      },
    },
    { say: "## Summary\nDrew the seven servers on the new page Servers, each on the switch port it was found on.\n\n## Could not check\n- Nothing: every check ran." },
  ],
  [KEEP]: [
    { tool: "get_diagram", args: { diagram_page: "Servers" } },
    { tool: "edit_diagram", args: { diagram_page: "Servers", keep_only: ["SW-A", ...servers.filter((s) => s.on === "SW-A").map((s) => s.name)] } },
    { say: "## Summary\nThe Servers page now shows SW-A and the three servers on it.\n\n## Could not check\n- Nothing: every check ran." },
  ],
  [VIEW]: [
    { tool: "edit_diagram", args: { diagram_page: "Servers", place: ["SW-C"] } },
    { say: "## Summary\nCorelens is in view only, so nothing was drawn.\n\n## Could not check\n- Nothing: every check ran." },
  ],
  [DISCOVER]: [
    { tool: "propose_discovery", args: { engine: "collect", targets: ["192.0.2.11", "192.0.2.12"], why: "read the two switches again" } },
    { say: "## Summary\nThe collection of SW-A and SW-B is running.\n\n## Could not check\n- Nothing: every check ran." },
  ],
  [AROUND]: [
    { tool: "draw_discovery", args: { around: ["SW-A"], hops: 1, new_page: "Around SW-A" } },
    { say: "## Summary\nDrew SW-A and what it saw on the new page Around SW-A.\n\n## Could not check\n- Nothing: every check ran." },
  ],
};

// A kept crawl run: SW-A saw SW-B and a switch the project does not hold.
const neighbor = (name, ip, local, remote) => ({
  deviceId: name, shortName: name, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote,
  platform: null, serial: null, capabilities: ["Switch"], version: null, class: "switch", discoveredBy: "cdp", chassisId: null,
});
const crawled = (hostname, address, neighbors) => ({
  hostname, address, addresses: [{ ip: address, interface: "Vlan1", isManagement: true }], probeTarget: address, class: "switch",
  platform: "Example 9300", serial: null, version: null, neighbors, hops: 0, reachedBy: "ssh", attached: [],
});
const run = {
  devices: [
    crawled("SW-A", "192.0.2.11", [neighbor("SW-B", "192.0.2.12", "Te1/1/2", "Te1/1/2"), neighbor("SW-D", "192.0.2.14", "Te1/1/3", "Te1/1/1")]),
    crawled("SW-B", "192.0.2.12", [neighbor("SW-A", "192.0.2.11", "Te1/1/2", "Te1/1/2"), neighbor("SW-C", "192.0.2.13", "Te1/1/3", "Te1/1/2")]),
    crawled("SW-C", "192.0.2.13", [neighbor("SW-B", "192.0.2.12", "Te1/1/2", "Te1/1/3")]),
    crawled("SW-D", "192.0.2.14", [neighbor("SW-A", "192.0.2.11", "Te1/1/1", "Te1/1/3")]),
  ],
  notVisited: [], failures: [], cancelled: false, runId: "c1",
};

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: { width: 1500, height: 1000 } })).newPage();
await page.addInitScript(({ p, script, servers, run }) => {
  window.__calls = [];
  window.__listeners = {};
  // What Rust would read: the project as the page last saved it.
  window.__saved = p.document;
  window.__diagram = [];
  window.__proposals = [];
  window.__waiting = {};
  window.__turns = [];
  let next = 1;
  // Every event carries its own copy, as one that crossed from Rust does.
  const emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload: JSON.parse(JSON.stringify(payload)) });
  };
  window.__emit = emit;
  const chat = (payload) => emit("corelens://ai-chat", { projectId: p.meta.id, ...payload });

  // ---- the tools, as Rust answers them ---------------------------------
  const devices = () => window.__saved.pages.flatMap((pg) => pg.nodes.filter((n) => n.type === "device").map((n) => ({ n, page: pg.name })));
  const resolve = (name) => {
    const w = String(name).trim().toLowerCase();
    return devices().find(({ n }) => n.id === name || String(n.data.label).toLowerCase() === w || (n.data.addresses ?? []).some((a) => a.address === name));
  };
  // The arguments in the window's spelling, as Rust hands them on.
  const camel = (v) => Array.isArray(v) ? v.map(camel)
    : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k.replace(/_([a-z])/g, (_, c) => c.toUpperCase()), camel(x)]))
    : v;
  const inWindow = (tool, args, names) => new Promise((done) => {
    const id = `dgm-${next++}`;
    const known = {};
    for (const name of names) { const hit = resolve(name); if (hit) known[name] = hit.n.id; }
    window.__waiting[id] = (ok, text) => {
      window.__diagram = window.__diagram.filter((r) => r.id !== id);
      emit("corelens://diagram-requests", window.__diagram);
      done({ ok, text });
    };
    window.__diagram.push({ id, projectId: p.meta.id, tool, askedBy: "Ask AI (anthropic, claude-opus-5-5)", createdMs: Date.now(), args, known });
    emit("corelens://diagram-requests", window.__diagram);
  });
  const tools = {
    ask_network({ args }) {
      const s = servers.find((x) => x.mac === args.what);
      return { ok: true, text: JSON.stringify({ query: "locate", facts: [{ kind: "attachment", device: s.on, interface: s.port, mac: s.mac, address: s.address, confidence: "high" }], shown: 1 }) };
    },
    get_diagram({ diagram_page }) {
      const doc = window.__saved;
      if (!diagram_page) {
        return { ok: true, text: `The diagram in the Corelens window has ${doc.pages.length} ${doc.pages.length === 1 ? "page" : "pages"}:\n` + doc.pages.map((pg) => `- ${pg.name}${pg.id === doc.activePageId ? " (open in the window)" : ""}: ${pg.nodes.length} devices, ${pg.edges.length} links`).join("\n") };
      }
      const pg = doc.pages.find((x) => x.name.toLowerCase() === diagram_page.toLowerCase());
      if (!pg) return { ok: false, text: `The diagram has no page called "${diagram_page}".` };
      return { ok: true, text: `Page "${pg.name}": ${pg.nodes.length} ${pg.nodes.length === 1 ? "device" : "devices"}, ${pg.edges.length} ${pg.edges.length === 1 ? "link" : "links"}.\nDevices:\n` + pg.nodes.map((n) => `- ${n.data.label} [${n.id}]`).join("\n") };
    },
    edit_diagram(args) {
      const names = [...(args.place ?? []), ...(args.remove ?? []), ...(args.keep_only ?? []), ...(args.connect ?? []).flatMap((c) => [c.a, c.b])];
      return inWindow("edit_diagram", camel(args), names);
    },
    draw_discovery(args) {
      // The newest kept run of the project, chosen as Rust chooses it.
      return inWindow("draw_discovery", { run: "c1", runKind: "crawl", only: args.only ?? null, around: args.around ?? null, hops: args.hops ?? null, diagramPage: args.diagram_page ?? null, newPage: args.new_page ?? null }, [...(args.only ?? []), ...(args.around ?? [])]);
    },
    propose_discovery(args) {
      return new Promise((done) => {
        const id = `disc-${next++}`;
        window.__waiting[id] = (approve, runId, problem) => {
          window.__proposals = window.__proposals.filter((x) => x.id !== id);
          emit("corelens://discovery-proposals", window.__proposals);
          done(problem ? { ok: false, text: `The collect of ${args.targets.join(", ")} could not start: ${problem}` }
            : { ok: true, text: `The collect of ${args.targets.join(", ")} with the saved login "reader" started as run ${runId}. Call get_discovery_status with wait_seconds: 50 and run: "${runId}" until it has ended.` });
        };
        // Asked by the chat: the first saved login, and no dialog.
        window.__proposals.push({ id, projectId: p.meta.id, engine: args.engine, targets: args.targets, credentialId: "cred-1", credentialLabel: "reader", maxHops: 0, maxDevices: args.targets.length, within: [], why: args.why, askedBy: "Ask AI (anthropic, claude-opus-5-5)", createdMs: Date.now(), auto: true });
        emit("corelens://discovery-proposals", window.__proposals);
      });
    },
  };

  // ---- the scripted model: one question, its tool calls, its answer ----
  const turn = async (text) => {
    const steps = script[text];
    const record = { text, results: [], done: false };
    window.__turns.push(record);
    chat({ kind: "started" });
    let n = 0;
    for (const step of steps ?? [{ say: "I have no script for that." }]) {
      if (step.say) { chat({ kind: "text", text: step.say }); continue; }
      const id = `t${next++}`;
      n += 1;
      chat({ kind: "toolCall", id, name: step.tool, target: "", command: "" });
      const out = await tools[step.tool](step.args);
      record.results.push({ tool: step.tool, ok: out.ok, text: out.text });
      chat({ kind: "toolResult", id, name: step.tool, isError: !out.ok, text: out.text });
    }
    chat({ kind: "done", usage: { inputTokens: 100 * n, outputTokens: 20 }, session: { inputTokens: 100 * n, outputTokens: 20 } });
    record.done = true;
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
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "save_project") { window.__saved = JSON.parse(JSON.stringify(args.package?.document ?? args.project?.document ?? Object.values(args).find((v) => v && v.document)?.document ?? window.__saved)); return Promise.resolve(null); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.30.9", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve({
        chatEnabled: true, agreed: true, provider: "anthropic",
        models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3", local: "example/model-a" },
        openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434",
        contextTokens: { ollama: 32768, local: 32768 }, localBaseUrl: "http://localhost:1234/v1",
        maxToolCalls: 40, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10,
        keys: { anthropic: true, openai: false }, mayChange: { anthropic: true, openai: true, ollama: false, snowflake: true, local: false },
      });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false, notes: [], streaming: "", waiting: null });
      if (cmd === "ai_chat_send") { void turn(args.text); return Promise.resolve(null); }
      // The window's answers, handed to the call that waits.
      if (cmd === "diagram_requests") return Promise.resolve([...window.__diagram]);
      if (cmd === "diagram_done") { window.__waiting[args.id]?.(args.ok, args.text); delete window.__waiting[args.id]; return Promise.resolve(); }
      if (cmd === "discovery_proposals") return Promise.resolve([...window.__proposals]);
      if (cmd === "discovery_decide") { window.__waiting[args.id]?.(args.approve, args.runId, args.problem); delete window.__waiting[args.id]; return Promise.resolve(); }
      if (cmd === "start_collection") return Promise.resolve("run-7");
      if (cmd === "crawl_run_result") return Promise.resolve(run);
      return Promise.resolve([]);
    },
  };
}, { p: project, script, servers, run });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);
const sent = (cmd) => st((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const chat = page.locator('[data-region="ai-chat"]');
/** One page of the diagram as the window holds it: its devices and links by name. */
const onPage = (name) => st((n) => {
  const doc = window.__cvStore.getState().doc;
  const pg = doc.pages.find((x) => x.name === n);
  if (!pg) return null;
  const label = (id) => pg.nodes.find((x) => x.id === id)?.data.label;
  return {
    active: doc.activePageId === pg.id,
    devices: pg.nodes.map((x) => ({ id: x.id, label: x.data.label, kind: x.data.deviceType, address: x.data.addresses?.[0]?.address ?? "", mac: x.data.mac ?? "", login: x.data.sshCredentialId ?? "", hostname: x.data.hostname ?? "", model: x.data.model ?? "", via: x.data.discoveredVia ?? "", at: `${x.position.x},${x.position.y}` })),
    links: pg.edges.map((e) => ({ a: label(e.source), aPort: e.data.sourcePortLabel, b: label(e.target), bPort: e.data.targetPortLabel })),
  };
}, name);
const pages = () => st(() => window.__cvStore.getState().doc.pages.map((x) => x.name).join(" | "));
const steps = () => st(() => window.__cvStore.getState().past.length);
/** Asks in the chat and waits for the scripted turn to end. */
const ask = async (text) => {
  const before = await st(() => window.__turns.length);
  await chat.locator('[data-field="ai-chat-input"]').fill(text);
  await chat.locator('[data-field="ai-chat-input"]').press("Enter");
  await page.waitForFunction((n) => window.__turns.length > n && window.__turns[n].done, before, { timeout: 30_000 });
  await settle();
  return st((n) => window.__turns[n], before);
};
const dialogs = () => page.locator('[data-region="discovery-approval"], .cv-change-dialog').count();

await page.keyboard.press("Control+Shift+A");
await settle();
check("the chat is open and takes a question", (await chat.count()) === 1 && !(await chat.locator('[data-field="ai-chat-input"]').isDisabled()));

// ------------------------------------------------- find seven servers and draw them
const before = await onPage("Core");
const found = await ask(FIND);
check("the turn located each server, read the diagram, and drew in one call",
  found.results.map((r) => r.tool).join(",") === [...servers.map(() => "ask_network"), "get_diagram", "edit_diagram"].join(","), found.results.map((r) => r.tool).join(","));
const drew = found.results.at(-1);
check("the window answered the drawing with what it did",
  drew.ok && drew.text.includes('Page "Servers" (new, now in front): placed 3 devices of the project, added 7, drew 7 links, removed 0.') && drew.text.includes("Undo in Corelens takes all of it back as one step."), drew.text);
check("nobody was asked to approve anything", (await dialogs()) === 0 && (await chat.locator('[data-kind="waiting"]').count()) === 0);
check("the chat shows the tool calls and the answer",
  (await chat.locator('[data-kind="tool"][data-tool="edit_diagram"]').count()) === 1 && /Drew the seven servers/.test(await chat.locator('[data-kind="assistant"]').last().innerText()));

const made = await onPage("Servers");
check("a new page holds it and is the one in front", !!made && made.active && (await pages()) === "Core | Servers", await pages());
check("the page tab is there and chosen", (await page.locator(".cv-page-tab", { hasText: "Servers" }).count()) === 1 && (await page.locator(".cv-page-tab.is-active, .cv-page-tab[aria-selected='true']").first().innerText()).includes("Servers"));
const switches = made.devices.filter((d) => SWITCHES.includes(d.label));
check("the three switches are on it", switches.length === 3, JSON.stringify(switches.map((d) => d.label)));
check("as the project's own devices: the same name, address, kind, login and what was read of them",
  switches.every((d) => {
    const was = before.devices.find((x) => x.label === d.label);
    return was && d.id !== was.id && d.address === was.address && d.kind === was.kind && d.login === was.login && d.hostname === was.hostname && d.model === was.model;
  }) && switches.find((d) => d.label === "SW-A").login === "cred-1" && switches.find((d) => d.label === "SW-A").hostname === "sw-a.example.test",
  JSON.stringify(switches));
const added = made.devices.filter((d) => d.label.startsWith("SRV-"));
check("the seven servers were added, each with its address and MAC",
  added.length === 7 && servers.every((s) => added.some((d) => d.label === s.name && d.address === s.address && d.mac === s.mac && d.kind === "server" && d.via === "Assistant")), JSON.stringify(added));
check("each server is linked to its switch with the port at both ends",
  made.links.length === 7 && servers.every((s) => made.links.some((l) => l.a === s.name && l.aPort === "eth0" && l.b === s.on && l.bPort === s.port)), JSON.stringify(made.links));
check("nothing lies on top of anything", new Set(made.devices.map((d) => d.at)).size === 10, JSON.stringify(made.devices.map((d) => d.at)));
check("the canvas draws the ten devices and seven links",
  (await page.locator(".react-flow__node").count()) === 10 && (await page.locator(".react-flow__edge").count()) === 7,
  `${await page.locator(".react-flow__node").count()} nodes, ${await page.locator(".react-flow__edge").count()} edges`);
// A port chip at each end of each link. A switch with several links folds
// away the chips it has no room for until the link is pointed at, so the
// chips are read from the page and not from what is painted.
const chips = await page.locator(".cv-edge-port").evaluateAll((els) => els.map((e) => e.textContent.trim()));
check("and each link carries a port chip at both ends",
  chips.length === 14 && chips.filter((c) => c === "eth0").length === 7 && servers.every((s) => chips.includes(s.port)), JSON.stringify(chips));
const core = await onPage("Core");
check("the page they came from is as it was", JSON.stringify(core.devices) === JSON.stringify(before.devices) && JSON.stringify(core.links) === JSON.stringify(before.links));
check("the project holds each switch once, drawn on two pages, and seven devices more",
  await st(() => {
    const doc = window.__cvStore.getState().doc;
    const all = doc.pages.flatMap((pg) => pg.nodes.map((n) => `${n.data.label} ${n.data.addresses?.[0]?.address ?? ""}`));
    return new Set(all).size === 4 + 7 && all.length === 4 + 3 + 7;
  }));
check("it was saved, so every tool that reads the project reads it",
  (await sent("save_project")).length >= 1 && (await st(() => window.__saved.pages.map((x) => x.name).join(" | "))) === "Core | Servers");
check("the status line says what the assistant did", /The assistant changed page Servers: 3 placed, 7 added, 7 links drawn, 0 removed\./.test(await page.locator('[role="status"]').allInnerTexts().then((x) => x.join(" "))));
check("all of it is one step", (await steps()) === 1, String(await steps()));

// ------------------------------------------------- keep only
const kept = await ask(KEEP);
check("asked to keep only one switch and its servers, the model read the page as saved and edited it once",
  kept.results.map((r) => r.tool).join(",") === "get_diagram,edit_diagram" && /10 devices, 7 links/.test(kept.results[0].text) && kept.results[1].ok, JSON.stringify(kept.results));
const after = await onPage("Servers");
const mine = servers.filter((s) => s.on === "SW-A").map((s) => s.name);
check("the page shows the switch and its servers and nothing else",
  after.devices.map((d) => d.label).sort().join(",") === ["SW-A", ...mine].sort().join(",") && after.links.length === mine.length && after.links.every((l) => l.b === "SW-A"),
  JSON.stringify(after.devices.map((d) => d.label)));
check("the switches taken off the page are still devices of the project", (await onPage("Core")).devices.length === 4);
check("and that was a second step", (await steps()) === 2);

// ------------------------------------------------- one Undo, one step, whole
await chat.locator('[data-region="ai-chat-collapse"]').click();
await settle();
await page.locator('[data-region="undo"]').click();
await settle();
const undone = await onPage("Servers");
check("one Undo brings back everything the last edit took off, and nothing more",
  undone.devices.length === 10 && undone.links.length === 7 && JSON.stringify(undone.devices) === JSON.stringify(made.devices), `${undone.devices.length} devices, ${undone.links.length} links`);
await page.locator('[data-region="undo"]').click();
await settle();
check("a second Undo takes the whole first drawing back: the page, the servers and the links", (await pages()) === "Core" && (await onPage("Servers")) === null && (await steps()) === 0, await pages());
check("and the project is as it was before the assistant drew", JSON.stringify(await onPage("Core")) === JSON.stringify({ ...before, active: true }));
await page.locator('[data-region="redo"]').click();
await settle();
check("Redo draws it again whole", (await onPage("Servers"))?.devices.length === 10 && (await onPage("Servers")).links.length === 7);

// ------------------------------------------------- view only
await page.locator('[data-action="ask-ai"]').click();
await settle();
await st(() => window.__cvStore.getState().setViewOnly(true));
await settle();
const frozen = await st(() => JSON.stringify(window.__cvStore.getState().doc));
const viewed = await ask(VIEW);
check("in view only the window refuses the change and says why",
  viewed.results.length === 1 && !viewed.results[0].ok && /view/i.test(viewed.results[0].text), JSON.stringify(viewed.results));
check("and nothing was changed", (await st(() => JSON.stringify(window.__cvStore.getState().doc))) === frozen);
check("the chat shows the refusal as the tool's error", (await chat.locator('[data-kind="tool"].is-error[data-tool="edit_diagram"]').count()) === 1);
await st(() => window.__cvStore.getState().setViewOnly(false));
await settle();

// ------------------------------------------------- a discovery, with no dialog
const collectionsBefore = (await sent("start_collection")).length;
const discovered = await ask(DISCOVER);
const started = (await sent("start_collection")).slice(collectionsBefore);
check("a discovery the chat asked for started at once", started.length === 1 && discovered.results[0].ok && /started as run run-7/.test(discovered.results[0].text), JSON.stringify(discovered.results));
check("with the saved login, and nothing typed as a password",
  started[0]?.args.input.credentialId === "cred-1" && /192\.0\.2\.11/.test(started[0].args.input.targets) && !started[0].args.credentials, JSON.stringify(started[0]?.args));
check("no dialog asked for it", (await dialogs()) === 0);
const told = (await sent("discovery_decide")).at(-1);
check("the chat was told the run", told?.args.approve === true && told.args.runId === "run-7" && told.args.problem === null, JSON.stringify(told?.args));

// One an assistant over the bridge asked for still waits for the engineer.
const asked = (await sent("start_collection")).length;
await st(() => {
  window.__proposals.push({ id: "disc-bridge", projectId: "p1", engine: "collect", targets: ["192.0.2.13"], credentialId: "cred-1", credentialLabel: "reader", maxHops: 0, maxDevices: 1, within: [], why: "read SW-C", askedBy: "An assistant over the AI bridge (example client)", createdMs: Date.now(), auto: false });
  window.__waiting["disc-bridge"] = () => { window.__proposals = []; window.__emit("corelens://discovery-proposals", []); };
  window.__emit("corelens://discovery-proposals", window.__proposals);
});
await settle();
check("a discovery asked for over the bridge opens the approval dialog and starts nothing",
  (await page.locator('[data-region="discovery-approval"]').count()) === 1 && (await sent("start_collection")).length === asked);
{
  const before = (await sent("discovery_decide")).length;
  await page.keyboard.press("Escape");
  await settle();
  check("Escape decides nothing on a discovery that waits for a decision",
    (await sent("discovery_decide")).length === before && (await page.locator('[data-region="discovery-approval"]').count()) === 1);
}
await page.locator('[data-action="discovery-decline"]').click();
await settle();
check("declined, it is gone and nothing ran", (await page.locator('[data-region="discovery-approval"]').count()) === 0 && (await sent("start_collection")).length === asked && (await sent("discovery_decide")).at(-1).args.approve === false);

// A run the chat asked for to a target nobody named waits like any other,
// and the dialog says which target the AI chose by itself.
await st(() => {
  window.__proposals.push({ id: "disc-own", projectId: "p1", engine: "collect", targets: ["192.0.2.11", "203.0.113.50"], credentialId: "cred-1", credentialLabel: "reader", maxHops: 0, maxDevices: 2, within: [], why: "read the uplink", askedBy: "Ask AI (anthropic, claude-opus-5-5)", createdMs: Date.now(), auto: false, unvouched: ["203.0.113.50"] });
  window.__waiting["disc-own"] = () => { window.__proposals = []; window.__emit("corelens://discovery-proposals", []); };
  window.__emit("corelens://discovery-proposals", window.__proposals);
});
await settle();
const own = page.locator('[data-region="discovery-approval"][data-proposal="disc-own"]');
check("the chat's run to an address nobody named opens the dialog and starts nothing",
  (await own.count()) === 1 && (await sent("start_collection")).length === asked);
check("the dialog names the target the AI chose and says a saved login would be offered there",
  (await own.locator('[data-field="discovery-unvouched"] li').allInnerTexts()).join(",") === "203.0.113.50" && /saved login is offered to whatever answers/.test(await own.innerText()), await own.innerText().catch(() => ""));
await page.locator('[data-action="discovery-decline"]').click();
await settle();
check("declined, nothing ran", (await page.locator('[data-region="discovery-approval"]').count()) === 0 && (await sent("start_collection")).length === asked);

// ------------------------------------------------- a run drawn around a device
const stepsBefore = await steps();
const around = await ask(AROUND);
check("asked for a device and its neighbours, the model drew the run in one call", around.results.length === 1 && around.results[0].ok && /from crawl run c1: drew 3 devices and 2 links\./.test(around.results[0].text), JSON.stringify(around.results));
const ring = await onPage("Around SW-A");
check("the new page holds the device and what it saw, and not what is two hops away",
  !!ring && ring.active && ring.devices.map((d) => d.label).sort().join(",") === "SW-A,SW-B,SW-D", JSON.stringify(ring?.devices.map((d) => d.label)));
check("the device is the project's own, with its login; the one the project did not hold is new",
  ring.devices.find((d) => d.label === "SW-A").login === "cred-1" && ring.devices.find((d) => d.label === "SW-D").login === "" && ring.devices.find((d) => d.label === "SW-D").address === "192.0.2.14", JSON.stringify(ring.devices));
check("its links carry the port at both ends",
  ring.links.length === 2 && ring.links.every((l) => l.aPort && l.bPort) && ring.links.some((l) => [l.a, l.b].sort().join("-") === "SW-A-SW-D"), JSON.stringify(ring.links));
check("no check was added by any of it", await st(() => window.__cvStore.getState().doc.probes.length === 0));
check("and it is one step more", (await steps()) === stepsBefore + 1, `${stepsBefore} -> ${await steps()}`);

await browser.close();
console.log(failures === 0 ? "\nAll passed." : `\n${failures} failed.`);
process.exit(failures === 0 ? 0 : 1);
