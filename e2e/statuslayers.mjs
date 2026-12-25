// The marks that show a device's status are painted where the device is,
// never set apart in a layer of their own. An element whose transform or
// opacity is animated gets a layer while the animation runs, and an engine
// then gives layers to what is drawn over it; on a page of devices that was
// most of the diagram, kept in memory as pictures. What is held: with
// devices that have missed a check, and with every device's mark just
// shown, no layer is there for an animation, the layers do not grow with
// the number of devices marked, and the marks still move.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/statuslayers.mjs
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const ID = "sl";
const DEVICES = 24;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const nodes = Array.from({ length: DEVICES }, (_, i) => ({
  id: `d${i}`, type: "device", position: { x: 80 + (i % 6) * 190, y: 80 + Math.floor(i / 6) * 170 }, width: 76, height: 76,
  data: { label: `SW-${i + 1}`, deviceType: "access-switch", tags: [], addresses: [{ id: `d${i}-a`, label: "mgmt", address: `192.0.2.${i + 1}`, isPrimary: true }], locked: false, maintenance: false, showDetails: false },
}));
const probes = nodes.map((n, i) => ({ id: `p-${n.id}`, projectId: ID, objectKind: "node", objectId: n.id, name: "ICMP", kind: "icmp", target: `192.0.2.${i + 1}`,
  intervalSeconds: 30, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, enabled: true, maintenance: false, isPrimary: true }));
const meta = { id: ID, name: "Status marks", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false };
const project = { meta, document_version: 1, document: { nodes, edges: [], probes, canvas: {} } };

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1500, height: 950 } });
const page = await context.newPage();
await page.addInitScript(({ project }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  const say = (event, payload) => { for (const l of listeners[event] ?? []) callbacks[l.handler]?.({ event, id: l.eventId, payload }); };
  // One result for a device's check, as the engine reports it.
  window.__result = (probeId, answered) => say("corelens://engine", { kind: "sample", session_id: "s", status: "healthy",
    result: { probe_id: probeId, rtt_ms: answered ? 2 : null, summary: answered ? "reply" : "no reply", timestamp_ms: Date.now(), outcome: answered ? "success" : "timeout" } });
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") { const eventId = next++; (listeners[args.event] ??= []).push({ eventId, handler: args.handler }); return Promise.resolve(eventId); }
      if (cmd === "list_projects") return Promise.resolve([project.meta]);
      if (cmd === "load_project") return Promise.resolve(project);
      if (cmd === "get_open_project") return Promise.resolve({ project: null });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "start_validation") return Promise.resolve({ session_id: "s", project_id: project.meta.id, state: "running", probe_count: project.document.probes.length });
      if (cmd === "stop_validation") return Promise.resolve({ session_id: null, project_id: null, state: "stopped", probe_count: 0 });
      return Promise.resolve([]);
    },
  };
}, { project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

/** The layers the page is drawn in, by why each is one. */
const cdp = await context.newCDPSession(page);
let layers = [];
cdp.on("LayerTree.layerTreeDidChange", (e) => { if (e.layers) layers = e.layers; });
const layerCount = async () => {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const drawn = layers.filter((l) => l.drawsContent);
  let animated = 0;
  for (const l of drawn) {
    const why = (await cdp.send("LayerTree.compositingReasons", { layerId: l.layerId }).catch(() => ({ compositingReasonIds: [] }))).compositingReasonIds ?? [];
    if (why.some((w) => /Animation/i.test(w))) animated++;
  }
  return { drawn: drawn.length, animated };
};
/** The animations running on the diagram, and which of them change what
 *  gives an element a layer of its own. */
const animations = () => page.evaluate(() => {
  const layered = ["transform", "opacity", "filter", "translate", "scale", "rotate"];
  const on = document.getAnimations().filter((a) => a.effect?.target?.closest?.(".react-flow"));
  return {
    names: [...new Set(on.map((a) => a.animationName))].sort(),
    running: on.length,
    layered: on.filter((a) => a.effect.getKeyframes().some((k) => layered.some((p) => p in k))).map((a) => a.animationName),
  };
});

await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(`[data-project="${ID}"] .cv-project-open`).click();
await page.waitForFunction((n) => document.querySelectorAll(".react-flow__node").length === n, DEVICES);
await settle(page);
await cdp.send("LayerTree.enable");
await page.evaluate(() => window.__cvStore.getState().startValidation());
await until(() => page.evaluate(() => window.__cvStore.getState().session.state), (s) => s === "running");
await settle(page);
const quiet = await layerCount();
check("before any result, no layer is there for an animation", quiet.animated === 0, JSON.stringify(quiet));

// Every device answers: every mark is shown at once, the most there can be.
let most = { drawn: 0, animated: 0, layered: [], seen: 0 };
const watch = async (ms) => {
  const until_ = Date.now() + ms;
  while (Date.now() < until_) {
    const [l, a] = [await layerCount(), await animations()];
    most = { drawn: Math.max(most.drawn, l.drawn), animated: Math.max(most.animated, l.animated), layered: [...new Set([...most.layered, ...a.layered])], seen: Math.max(most.seen, a.running) };
  }
};
await page.evaluate((ids) => { for (const id of ids) window.__result(id, true); }, probes.map((p) => p.id));
await watch(700);
check("every device's mark is shown", (await page.locator(".cv-status-pulse").count()) >= DEVICES);
check("and each acknowledges its change by moving", most.seen >= DEVICES, JSON.stringify(most));
check("none by an animation that sets it apart in a layer", most.layered.length === 0 && most.animated === 0, JSON.stringify(most));
check(`the page is drawn in no more layers for ${DEVICES} marks shown than for none`, most.drawn <= quiet.drawn, `${quiet.drawn} before, ${most.drawn} at most while they showed`);

// Half the devices miss a check: each gets the ring that goes on for as
// long as the device goes on missing them.
most = { drawn: 0, animated: 0, layered: [], seen: 0 };
const missing = probes.filter((_, i) => i % 2 === 0).map((p) => p.id);
await page.evaluate((ids) => { for (const id of ids) window.__result(id, false); }, missing);
await until(() => page.locator(".cv-glyph-node.is-failing").count(), (n) => n === missing.length);
await watch(1600);
const ring = await animations();
check(`${missing.length} devices are drawn as having missed a check`, (await page.locator(".cv-glyph-node.is-failing").count()) === missing.length);
check("each with its ring going", ring.names.includes("cv-missed") && ring.running >= missing.length, JSON.stringify(ring));
check("none by an animation that sets it apart in a layer", most.layered.length === 0 && most.animated === 0, JSON.stringify(most));
check(`the page is drawn in no more layers for ${missing.length} rings than for none`, most.drawn <= quiet.drawn, `${quiet.drawn} before, ${most.drawn} at most with the rings going`);

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall status layer checks passed");
