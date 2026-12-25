// The migration assistant, driven through the real app with the Tauri
// bridge stubbed: a firewall picked from a collection run, a target and a
// zone map given, and the translation shown in three tabs, the text, what
// did not map and the differences in Corelens's model, each item citing the
// rows it rests on. The text is only copied or exported, every view says it
// is untested on a device, and nothing offers to propose or send it.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/migrate.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "migrate", name: "Migration lab", createdAt: NOW, updatedAt: NOW },
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
const runs = [
  { id: "col-2", projectId: "migrate", seed: "192.0.2.1", startedMs: NOW + 86400000, finishedMs: NOW + 86460000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
  { id: "col-1", projectId: "migrate", seed: "192.0.2.1", startedMs: NOW, finishedMs: NOW + 60000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2 },
  // Not offered: a dry run.
  { id: "col-0", projectId: "migrate", seed: "192.0.2.1", startedMs: NOW - 3600000, finishedMs: null, status: "finished", planOnly: true, diagnosticDir: null, source: "live", devices: 0 },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1100 } });
await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
await page.addInitScript(({ p, runs }) => {
  const callbacks = {};
  let next = 1;
  window.__calls = [];
  const cite = (seq, table, command, h) => ({ handle: `ev:col-2/dev-fw-1/${seq}/${table}/${h}`, device: "FW-1", table, command, at: 1756086400000 + seq * 1000, when: "2025-08-25 01:00:00 UTC" });
  const flow = (port) => ({ from: "inside", to: "outside", src: "10.50.10.0", dst: "198.51.100.0", protocol: 6, port });
  const UNTESTED = "Untested on a device: Corelens wrote this text from a collection run and never sent it anywhere. Review it before using it.";
  const STATEMENT = "Equivalent in Corelens's model, not proven on a device.";
  const migration = (args) => {
    const text = ["config firewall policy", "    edit 1", '        set name "inside_access_in-1"', '        set srcintf "port2"', '        set dstintf "port1"', "    next", "end", ""].join("\n");
    const markdown = `# Migration of FW-1 to FortiOS\n\n${UNTESTED}\n\n${STATEMENT}\n\n## Citations\n\n| Handle | Device | Command |\n|---|---|---|\n| ev:col-2/dev-fw-1/3/fw_policy/aaaaaaaaaaa1 | FW-1 | show running-config access-list |\n`;
    return {
      run: { id: args.runId, source: "live", times: "Corelens's clock when each reply arrived" },
      device: args.device, name: "FW-1", vendor: "cisco_asa", target: args.target, targetLabel: "FortiOS", map: args.map,
      untested: UNTESTED, statement: STATEMENT, text,
      notMapped: [
        { subject: "inside_access_in line 7", code: "zone_unmapped", reason: "Zone dmz is not in the map.", cites: [cite(9, "fw_policy", "show running-config access-list", "aaaaaaaaaaa2")] },
        { subject: "object-group LEGACY", code: "unsupported", reason: "A nested group of services is not written.", cites: [] },
      ],
      assumptions: [{ text: "The ASA's implicit deny is FortiOS's own.", cites: [] }],
      equivalence: {
        statement: STATEMENT, cap: 400, compared: 400, capped: true, notAllCompared: ["inside_access_in line 2"], notSampled: [], equal: 390,
        differences: [443, 8443].map((port) => ({ flow: flow(port), source: { verdict: "allow", rule: "inside_access_in (2)", reason: "matched" }, target: { verdict: "deny", rule: null, reason: "no policy matched" }, sourceRule: "inside_access_in line 2", cites: [cite(3, "fw_policy", "show running-config access-list", "aaaaaaaaaaa1")] })),
        byRule: [{ rule: "inside_access_in line 2", flows: [flow(443), flow(8443)], cites: [cite(3, "fw_policy", "show running-config access-list", "aaaaaaaaaaa1")] }],
        undetermined: 8, unjudged: [],
        shadowed: [{ rule: "inside_access_in line 16", kind: "shadowed", by: ["inside_access_in line 14"], reason: "Every flow it matches is decided earlier, so it never decides.", cites: [] }],
        nat: [{ subject: "NAT section 2 rule 1", outcome: "carried", detail: "172.20.50.10 published as 198.51.100.12", cites: [] }],
        unread: [], limits: ["At most 400 flow classes are compared.", "NAT is compared on the policy sets only."],
      },
      withheld: [], markdown,
    };
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_collection_runs") return Promise.resolve(runs);
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false });
      if (cmd === "migrate_sources") {
        if (args.runId === "col-1") return Promise.resolve([]);
        return Promise.resolve([
          { device: "dev-fw-1", name: "FW-1", vendor: "cisco_asa", os: "cisco_asa", zones: ["dmz", "inside", "outside"], rules: 14, targets: ["fortios", "panos", "srx"] },
          { device: "dev-pa-1", name: "PA-1", vendor: "paloalto_panos", os: "paloalto_panos", zones: ["trust", "untrust"], rules: 11, targets: ["asa", "fortios", "srx"] },
        ]);
      }
      if (cmd === "migrate_translate") return Promise.resolve(migration(args));
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${args.filename}`, path: `/exports/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project, runs });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
const adv = page.locator("details.cv-discover-advanced");
if (!(await adv.evaluate((el) => el.open))) { await adv.locator("summary").click(); await settle(page); }
await page.waitForSelector('[data-region="migrate"]');
await page.locator('[data-action="migrate-open"]').click();
const dialog = page.locator('[data-region="migrate-dialog"]');
await dialog.waitFor();

const offered = await dialog.locator('[data-field="migrate-run"] option').evaluateAll((os) => os.map((o) => o.value));
check("only runs that collected are offered, newest first", JSON.stringify(offered) === '["col-2","col-1"]', JSON.stringify(offered));
const named = await dialog.locator('[data-field="migrate-run"] option').allInnerTexts();
check("each by when it began and what it was pointed at, not by its id", named.every((n) => /collected live from 192\.0\.2\./.test(n) && !/col-\d/.test(n)) && new Set(named).size === named.length, JSON.stringify(named));
await dialog.locator('[data-field="migrate-source"]').waitFor();
const sources = await dialog.locator('[data-field="migrate-source"] option').allInnerTexts();
check("the run's firewalls are offered with vendor and rule count", sources.length === 2 && sources[0].includes("FW-1") && sources[0].includes("14 rules"), JSON.stringify(sources));
const targets = await dialog.locator('[data-field="migrate-target"] option').evaluateAll((os) => os.map((o) => `${o.value}:${o.textContent}`));
check("an ASA is offered as FortiOS, PAN-OS and Juniper SRX, never as itself", JSON.stringify(targets) === '["fortios:FortiOS","panos:PAN-OS","srx:Juniper SRX"]', JSON.stringify(targets));
check("for FortiOS the map gives each zone an interface", (await dialog.locator('[data-region="migrate-map"] th').nth(1).innerText()) === "Target interface");
const zones = await dialog.locator('[data-field="migrate-map"]').evaluateAll((is) => is.map((i) => i.dataset.zone));
check("the zone map lists the source's zones", JSON.stringify(zones) === '["dmz","inside","outside"]', JSON.stringify(zones));
check("nothing is translated with an empty map", await dialog.locator('[data-action="migrate-translate"]').isDisabled());
await dialog.locator('[data-field="migrate-map"][data-zone="inside"]').fill("port2");
await dialog.locator('[data-field="migrate-map"][data-zone="outside"]').fill(" port1 ");
await dialog.locator('[data-action="migrate-translate"]').click();
await dialog.locator('[data-region="migrate-result"]').waitFor();
const asked = (await calls("migrate_translate"))[0]?.args;
check("the translation is asked with the run, firewall, target and the zones given, trimmed", asked?.projectId === "migrate" && asked.runId === "col-2" && asked.device === "dev-fw-1" && asked.target === "fortios" && JSON.stringify(asked.map) === '{"inside":"port2","outside":"port1"}', JSON.stringify(asked));

// The text tab.
check("the result says it is untested on a device", (await dialog.locator('[data-hint="migrate-untested"]').innerText()).startsWith("Untested on a device"));
check("and that equivalence is in Corelens's model only", (await dialog.locator('[data-hint="migrate-statement"]').innerText()) === "Equivalent in Corelens's model, not proven on a device.");
check("the translated text is shown", (await dialog.locator('[data-region="migrate-text"]').innerText()).includes('set srcintf "port2"'));
const tabs = await dialog.locator('[role="tab"]').allInnerTexts();
check("three tabs: text, did not map, differences", JSON.stringify(tabs) === '["Translated text","Did not map (2)","Differences (2)"]', JSON.stringify(tabs));
const buttons = (await dialog.locator("button").allInnerTexts()).map((b) => b.toLowerCase());
check("nothing offers to propose, apply or send the text", !buttons.some((b) => /propose|apply|push|send|deploy/.test(b)), JSON.stringify(buttons));
// The approval cards read their two waiting lists when a project opens; those
// two reads, by name, are the only calls here that may mention a proposal.
const LISTS = ["discovery_proposals", "meraki_live_proposals"];
const acted = (await page.evaluate(() => window.__calls.map((c) => c.cmd))).filter((c) => !LISTS.includes(c) && /propos|approve|apply|collect_start|live|run_show/.test(c));
check("no proposal or device call was made", acted.length === 0, JSON.stringify(acted));

// Did not map.
await dialog.locator('[data-tab="not-mapped"]').click();
const gaps = dialog.locator('[data-region="migrate-not-mapped"] li');
check("each item that did not map says why, with its code", (await gaps.count()) === 2 && (await gaps.first().innerText()).includes("Zone dmz is not in the map.") && (await gaps.first().getAttribute("data-code")) === "zone_unmapped");
check("and cites its row", (await gaps.first().locator('[data-handle="ev:col-2/dev-fw-1/9/fw_policy/aaaaaaaaaaa2"]').count()) === 1);

// Differences.
await dialog.locator('[data-tab="differences"]').click();
const diffs = dialog.locator('[data-region="migrate-differences"]');
check("the comparison states its cap and that it was reached", (await diffs.locator('[data-hint="migrate-compared"]').innerText()).includes("of at most 400") && (await diffs.locator('[data-hint="migrate-compared"]').innerText()).includes("cap was reached"));
const rule = diffs.locator('[data-region="migrate-rule"][data-rule="inside_access_in line 2"]');
check("differences are grouped under the source rule, with its row", (await rule.locator("li").count()) === 2 && (await rule.locator('[data-handle="ev:col-2/dev-fw-1/3/fw_policy/aaaaaaaaaaa1"]').count()) === 1);
check("each names its flow and both decisions", (await rule.locator("li").first().innerText()).includes("tcp/443 from 10.50.10.0 (inside) to 198.51.100.0 (outside): source allow by inside_access_in (2), translation deny"), await rule.locator("li").first().innerText());
check("shadowed source rules are listed", (await diffs.locator('[data-region="migrate-shadowed"]').innerText()).includes("inside_access_in line 16"));
check("what the comparison does not cover is listed", (await diffs.locator('[data-region="migrate-limits"] li').count()) === 2);

// Copy and export only.
await dialog.locator('[data-action="migrate-copy"]').click();
await settle(page);
const clip = await page.evaluate(() => navigator.clipboard.readText());
check("Copy puts the text on the clipboard and says it is untested", clip.includes('set dstintf "port1"') && (await dialog.locator('[data-hint="migrate-note"]').innerText()).includes("untested on a device"));
await dialog.locator('[data-action="migrate-export-report"]').click();
await settle(page);
const picked = (await calls("pick_export_target")).map((c) => c.args.filename);
const written = await calls("save_export");
const md = written.length ? await page.evaluate((b) => new TextDecoder().decode(Uint8Array.from(atob(b), (c) => c.charCodeAt(0))), written[0].args.contentsB64) : "";
check("the report exports as Markdown with its citations and the untested label", picked[0] === "fw-1-to-fortios-migration.md" && md.includes("## Citations") && md.includes("ev:col-2/dev-fw-1/3/fw_policy/aaaaaaaaaaa1") && md.includes("Untested on a device"), JSON.stringify(picked));
await dialog.locator('[data-action="migrate-export-text"]').click();
await settle(page);
check("the text exports on its own", (await calls("pick_export_target")).map((c) => c.args.filename)[1] === "fw-1-to-fortios.txt");

// A zone-based target: the map gives zones, and the translation is asked for it.
await dialog.locator('[data-field="migrate-target"]').selectOption("srx");
check("choosing an SRX clears the result", (await dialog.locator('[data-region="migrate-result"]').count()) === 0);
check("for an SRX the map gives each zone a target zone", (await dialog.locator('[data-region="migrate-map"] th').nth(1).innerText()) === "Target zone" && (await dialog.locator('[data-region="migrate-map"] .cv-help').innerText()).startsWith("The zone each source zone becomes"));
check("and its fields are named for zones", (await dialog.locator('[data-field="migrate-map"][data-zone="inside"]').getAttribute("aria-label")) === "Target zone: inside");
await dialog.locator('[data-field="migrate-map"][data-zone="inside"]').fill("trust");
await dialog.locator('[data-action="migrate-translate"]').click();
await dialog.locator('[data-region="migrate-result"]').waitFor();
const srx = (await calls("migrate_translate")).at(-1)?.args;
check("the SRX translation is asked with its target and zones", srx?.target === "srx" && JSON.stringify(srx.map) === '{"inside":"trust","outside":"port1"}', JSON.stringify(srx));
check("nothing offers to propose, apply or send the SRX text", !(await dialog.locator("button").allInnerTexts()).map((b) => b.toLowerCase()).some((b) => /propose|apply|push|send|deploy/.test(b)));

// A run with no firewall.
await dialog.locator('[data-field="migrate-run"]').selectOption("col-1");
await dialog.locator('[data-hint="migrate-no-sources"]').waitFor();
check("a run with no translatable firewall says so and clears the result", (await dialog.locator('[data-region="migrate-result"]').count()) === 0);

await page.keyboard.press("Escape");
await settle(page);
check("Escape closes the dialog", (await page.locator('[data-region="migrate-dialog"]').count()) === 0);

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
