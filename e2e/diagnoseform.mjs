// The Diagnose form in a 1600 by 1000 window, against a stubbed backend:
// nothing in it is wider than the panel, so its body never scrolls
// sideways, with long earlier diagnoses, kept patterns and the list of
// what will be asked open; the Depth choice is read whole; and the summary
// lines of a report are sentences. Invented names and documentation-range
// addresses only.
import { chromium, settle } from "./harness.mjs";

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
    nodes: [1, 2].map((n) => ({ id: `n${n}`, type: "device", position: { x: 260 * n, y: 220 }, data: { label: `SW${n}`, deviceType: "switch", site: "HQ", tags: [], addresses: [{ id: `a${n}`, label: "Management", address: `192.0.2.${10 + n}`, isPrimary: true }] } })),
    edges: [],
    probes: [],
    canvas: {},
  },
};

// Earlier runs as a real project has them: a long scope and a long cause.
const history = [
  { id: "d3", scope: "the whole project", startedMs: Date.now() - 3600000, source: "operator", critical: 3, warning: 0, topCause: "VLAN 30 is not allowed on DIST-1 TwentyFiveGigE1/0/5 (the trunk to ACC-3)", cancelled: false },
  { id: "d2", scope: "the path from 198.51.100.20 to 203.0.113.77 on port 8443", startedMs: Date.now() - 7200000, source: "operator", critical: 1, warning: 2, topCause: "MTU 9198 on DIST-1 Port-channel12 but 1500 on ACC-2 Port-channel1", cancelled: false },
  { id: "d1", scope: "SW1", startedMs: Date.now() - 86400000, source: "operator", critical: 0, warning: 1, topCause: null, cancelled: false },
];
const patterns = [
  { id: 7, cause: "VLAN missing on one end of a trunk", playbook: "no-ip-address@1", platform: "cisco_ios", savedMs: Date.now() - 86400000, sameProject: true, symptom: "the printers on the second floor of the east building get no address since Monday morning" },
  { id: 3, cause: "DHCP relay missing on a VLAN", playbook: "no-ip-address@1", platform: "", savedMs: Date.now() - 2 * 86400000, sameProject: false, symptom: null },
];
const preview = [{
  platform: "cisco_ios", title: "Cisco IOS and IOS XE",
  first: ["show version", "show interfaces status", "show interfaces switchport", "show interfaces trunk", "show etherchannel summary", "show spanning-tree root", "show ip interface brief", "show standby brief"],
  then: ["show logging | include %LINK-|%LINEPROTO-|%SPANTREE-|%PM-4-ERR_DISABLE|%EC-5-|%OSPF-5-ADJCHG|%BGP-5-ADJCHANGE", "show interfaces transceiver detail", "show power inline", "show ip arp"],
}];
const specialists = ["VPN", "Firewall policy and NAT", "VXLAN EVPN", "Routing (OSPF, BGP, EIGRP)", "Gateways and addressing", "Switching and spanning tree", "Wireless", "AAA and services", "Platform health, software and configuration"].map((title, i) => ({ id: `s${i}`, title, about: title }));

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p, history, patterns, preview, specialists }) => {
  window.__calls = [];
  window.__listeners = {};
  let next = 1;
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.32.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
      if (cmd === "ai_settings") return Promise.resolve({ chatEnabled: false, agreed: false, provider: "anthropic", models: { anthropic: "x", openai: "x", ollama: "x" }, keys: { anthropic: false, openai: false } });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "diagnose_specialists") return Promise.resolve(specialists);
      if (cmd === "diagnose_preview") return Promise.resolve(preview);
      if (cmd === "diagnose_patterns") return Promise.resolve(patterns);
      if (cmd === "diagnose_list") return Promise.resolve(history);
      return Promise.resolve([]);
    },
  };
}, { p: project, history, patterns, preview, specialists });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const panel = page.locator('[data-region="diagnose"]');
const body = panel.locator(".cv-diagnose-body");
// What reaches past the body's right edge, and by how much.
const sideways = () => body.evaluate((el) => {
  const edge = el.getBoundingClientRect().right;
  const over = [];
  for (const node of el.querySelectorAll("*")) {
    const r = node.getBoundingClientRect();
    if (r.width > 0 && r.right > edge + 1) over.push(`${node.tagName.toLowerCase()}${node.className ? `.${String(node.className).split(" ")[0]}` : ""} +${Math.round(r.right - edge)}`);
  }
  return { scroll: el.scrollWidth, client: el.clientWidth, over: over.slice(0, 6) };
});
const fits = async (name) => {
  const s = await sideways();
  check(name, s.scroll <= s.client && s.over.length === 0, JSON.stringify(s));
};

await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
check("the form is shown with its earlier diagnoses and kept patterns", (await panel.locator('[data-action="diagnose-open-report"]').count()) === 3 && (await panel.locator("[data-pattern]").count()) === 2);
await fits("the form does not scroll sideways");
{
  // The choice is read whole: what the control shows of the chosen depth is
  // not cut, and what the depth does is said in words that wrap.
  const depth = panel.locator('[data-field="diagnose-depth"]');
  const cut = await depth.evaluate((el) => {
    const shown = el.options[el.selectedIndex].textContent;
    const probe = document.createElement("span");
    probe.style.cssText = `position:absolute;visibility:hidden;white-space:nowrap;font:${getComputedStyle(el).font}`;
    probe.textContent = shown;
    document.body.appendChild(probe);
    const cs = getComputedStyle(el);
    const room = el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
    const need = probe.getBoundingClientRect().width;
    probe.remove();
    return { shown, need: Math.round(need), room: Math.round(room) };
  });
  check("the chosen depth is not cut by its control", cut.need <= cut.room, JSON.stringify(cut));
  // What is said beside the control, or nothing where nothing is.
  const said = async () => (await panel.locator('[data-hint="diagnose-depth-about"]').allInnerTexts()).join(" ");
  check("what the chosen depth does is said beside it", /quick checks first, then only the checks the complaint needs/.test(await said()), (await said()) || "nothing");
  {
    // On the name's own line at the panel's width, so the form is no taller for it.
    const line = await panel.locator(".cv-diagnose-depth").evaluate((el) => ({ height: Math.round(el.getBoundingClientRect().height), one: Math.round(parseFloat(getComputedStyle(el).lineHeight) || 0), cut: el.scrollWidth > el.clientWidth }));
    check("in whole, on the line of the name", !line.cut && line.height <= line.one * 1.5, JSON.stringify(line));
  }
  for (const [value, words] of [["quick", /the quick checks only/], ["full", /logs, optics, PoE, ARP/], ["auto", /quick checks first/]]) {
    await depth.selectOption(value);
    await settle(page);
    check(`and follows the choice: ${value}`, words.test(await said()), (await said()) || "nothing");
  }
}
await panel.locator('[data-region="diagnose-preview"] > summary').click();
await settle(page);
await panel.locator('[data-region="diagnose-preview"] details > summary').first().click();
await settle(page);
await fits("nor with what will be asked open, a long command among it");
await panel.locator('[data-field="diagnose-scope-path"]').check();
await settle(page);
await fits("nor with the path's fields shown");
await panel.locator("[data-pattern='7'] [data-action='diagnose-pattern-delete']").click();
await settle(page);
await fits("nor while a pattern's deletion is asked");
{
  // The panel stays clear of the rail: the rail's buttons can be pressed
  // while the form is open.
  const rail = await page.locator('[data-region="nav"]').boundingBox();
  const box = await panel.boundingBox();
  check("the panel does not lie over the left rail", !!rail && rail.width > 0 && box.x >= rail.x + rail.width, JSON.stringify({ rail, panel: box }));
  const item = page.locator('[data-region="nav"] .cv-nav-item').first();
  const at = await item.boundingBox();
  const hit = await page.evaluate(([x, y]) => !!document.elementFromPoint(x, y)?.closest('[data-region="nav"]'), [at.x + at.width / 2, at.y + at.height / 2]);
  check("and a screen on the rail can be pressed while the form is open", hit);
  await page.setViewportSize({ width: 900, height: 700 });
  await settle(page);
  const small = await panel.boundingBox();
  check("in a small window the panel still ends inside it", small.x + small.width <= 900, JSON.stringify(small));
  await fits("and does not scroll sideways there");
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
