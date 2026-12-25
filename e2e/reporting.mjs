// Reporting, driven through the real app with the Tauri bridge stubbed
// (Phase 6): the PDF report and its templates.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/reporting.mjs
import { chromium, settle } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, address) => ({
  id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true, serial: `S-${id}`,
    addresses: [{ id: `${id}-a`, label: "Management", address, isPrimary: true }] },
});
const project = {
  meta: { id: "reporting", name: "Report lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [{ id: "pr1", projectId: "reporting", objectKind: "node", objectId: "a", name: "Ping", kind: "icmp", target: "192.0.2.10", intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, enabled: true, maintenance: false, isPrimary: true }],
    pages: [{ id: "p1", name: "Core", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      nodes: [dev("a", "CORE-SW1", 0, "192.0.2.10"), dev("b", "ACCESS-SW1", 300, "192.0.2.11")],
      edges: [{ id: "ab", source: "a", target: "b", type: "live", data: { sourcePortLabel: "Gi1/0/1", targetPortLabel: "Gi0/1", label: "", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } }] }],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
await page.addInitScript(({ p }) => {
  const callbacks = {};
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "Example Co", site: "HQ", ticket: "CHG-1", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", backupChecks: JSON.stringify([
        { id: "k1", name: "No flaps", command: "show log", expect: "notContains", pattern: "flap", ignoreCase: true, block: "", severity: "critical", roles: [] },
        { id: "k2", name: "Default route", command: "show ip route", expect: "contains", pattern: "0.0.0.0/0", ignoreCase: false, block: "", severity: "warning", roles: [] },
      ]) });
      // Two backup runs, a pair to compare before and after the change.
      if (cmd === "list_backup_runs") return Promise.resolve([
        { stamp: "20260901-110000", devices: 2, kinds: ["running", "show-commands"], previous: "20260901-090000" },
        { stamp: "20260901-090000", devices: 2, kinds: ["running", "show-commands"], previous: null },
      ]);
      // What Rust answers when asked masked: the secret already replaced.
      if (cmd === "compare_backup_runs") return Promise.resolve([
        { device: "CORE-SW1", kind: "running", before: "b.txt", after: "a.txt", changed: 1, parts: [{
          name: "running", status: "changed", added: 1, removed: 1, lines: [], truncated: false, approximate: false,
          hunks: [{ path: ["interface Vlan20"], oldStart: 30, oldLines: 3, newStart: 30, newLines: 3, skippedBefore: 29, lines: [
            { kind: "same", value: "interface Vlan20", old: 30, new: 30 },
            { kind: "removed", value: " shutdown", old: 31, new: null },
            { kind: "added", value: " no shutdown", old: null, new: 31 },
            { kind: "same", value: " standby 1 authentication <removed>", old: 32, new: 32 },
          ] }] }] },
        { device: "ACCESS-SW1", kind: "running", before: "b.txt", after: "a.txt", changed: 0, parts: [{
          name: "running", status: "same", added: 0, removed: 0, lines: [], hunks: [], truncated: false, approximate: false }] },
      ]);
      if (cmd === "run_backup_checks") return Promise.resolve([
        { device: "CORE-SW1", checkId: "k1", verdict: "fail", severity: "critical", block: null, line: 7, evidence: "%LINK-3-UPDOWN: Gi1/0/1 flap", why: "found where it must not be" },
        { device: "CORE-SW1", checkId: "k2", verdict: "pass", severity: "warning", block: null, line: 2, evidence: "S* 0.0.0.0/0 [1/0] via 192.0.2.1", why: "found" },
      ]);
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "list_sessions") return Promise.resolve([
        { id: "s1", startedAt: 1756000000000, stoppedAt: 1756003600000, samples: 700, transitions: 0 },
        { id: "s2", startedAt: 1756100000000, stoppedAt: 1756103600000, samples: 720, transitions: 3 },
      ]);
      if (cmd === "session_summary") return Promise.resolve(args.sessionId === "s1"
        ? [{ probeId: "pr1", samples: 700, healthy: 700, warning: 0, down: 0, avgRttMs: 3, p95RttMs: 5 }]
        : [{ probeId: "pr1", samples: 720, healthy: 648, warning: 0, down: 72, avgRttMs: 30, p95RttMs: 80 }]);
      // What was recorded of the one check in the later session: up, down for
      // six minutes of its hour, and up again. Checks are not running now.
      if (cmd === "list_events") {
        const change = (id, at, from, to, message) => ({ id, project_id: "reporting", session_id: "s2", timestamp_ms: 1756100000000 + at * 1000,
          object_type: "node", object_id: "a", object_name: "CORE-SW1", event_type: "transition", previous_status: from, current_status: to,
          probe_type: "icmp", target: "192.0.2.10", rtt_ms: null, message });
        return Promise.resolve([
          change("e3", 960, "down", "healthy", "Reply in 4 ms"),
          change("e2", 600, "healthy", "down", "No reply to 3 in a row"),
          change("e1", 0, "unknown", "healthy", "Reply in 2 ms"),
        ]);
      }
      // Three crawls, newest first. The newest was cut off with one device
      // read; the two before it ran to their end and differ in one firmware.
      if (cmd === "list_crawl_runs") return Promise.resolve([
        { id: "c3", takenAt: 1756300000000, seed: "192.0.2.10", devices: 1, status: "aborted" },
        { id: "c2", takenAt: 1756200000000, seed: "192.0.2.10", devices: 5, status: "complete" },
        { id: "c1", takenAt: 1756100000000, seed: "192.0.2.10", devices: 5, status: "complete" },
      ]);
      if (cmd === "crawl_run_result") {
        const found = (i, version) => ({ hostname: `LAB-SW${i}`, address: `192.0.2.${20 + i}`, addresses: [], probeTarget: `192.0.2.${20 + i}`, class: "switch",
          platform: null, serial: null, version, neighbors: [], hops: 0, reachedBy: "ssh", attached: [] });
        const five = (firmware) => [1, 2, 3, 4, 5].map((i) => found(i, i === 3 ? firmware : "17.9.4"));
        return Promise.resolve({ devices: args.id === "c3" ? [found(1, "17.9.4")] : five(args.id === "c2" ? "17.9.5" : "17.9.4"), failures: [] });
      }
      if (cmd === "diagram_pdf_pages") return Promise.resolve([37, 80, 68, 70]);
      if (cmd === "plugin:dialog|save") return Promise.resolve(`/tmp/${args.options?.defaultPath ?? "out"}`);
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: args.folder ? `${args.folder}/${args.filename}` : `/tmp/${args.filename}` });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: args.folder ?? "/tmp/picked" });
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
await menu.locator("summary").click();
await menu.locator("button", { hasText: "Report as PDF…" }).click();
await settle(page);
const dialog = page.getByRole("dialog", { name: "PDF report" });
check("the report dialog opens on its templates", (await dialog.count()) === 1 && (await dialog.getByRole("radio").count()) === 5);
{
  const walked = await walkKeyboard(page, ".cv-report-dialog");
  check("Tab and Shift+Tab stay inside the report dialog while it is open", stayedInside(walked), JSON.stringify(walked));
}
// Escape leaves it wherever the focus is: in WebKit a click on a radio or a
// button leaves the focus on nothing, and the key was heard on the dialog.
await page.evaluate(() => document.activeElement?.blur());
await page.keyboard.press("Escape");
await settle(page);
check("Escape closes the report dialog wherever the focus is", (await dialog.count()) === 0);
if (!(await menu.evaluate((d) => d.open))) await menu.locator("summary").click();
await menu.locator("button", { hasText: "Report as PDF…" }).click();
await settle(page);
check("a template chooses its sections", (await dialog.getByLabel("Device inventory").isChecked()) && !(await dialog.getByLabel("Changes").isChecked()));
await dialog.getByLabel(/Post-change verification/).check();
check("choosing another changes them", (await dialog.getByLabel("Changes").isChecked()) && !(await dialog.getByLabel("Device inventory").isChecked()));
await dialog.getByLabel("Port inventory").check();
{
  const pair = dialog.locator('[data-region="report-pair"]');
  check("the verification report offers a pair of backup runs, the newest two by default",
    (await pair.locator("select").nth(0).inputValue()) === "20260901-090000" && (await pair.locator("select").nth(1).inputValue()) === "20260901-110000");
  // The older run follows none that holds a device of it: nothing is
  // chosen to compare it with, and the dialog says why.
  await pair.locator("select").nth(1).selectOption("20260901-090000");
  await settle(page);
  check("a run no earlier one shares a device with is offered no run before it",
    (await pair.locator("select").nth(0).inputValue()) === "" && (await pair.locator('[data-region="report-pair-none"]').count()) === 1);
  await pair.locator("select").nth(1).selectOption("20260901-110000");
  await settle(page);
}
await dialog.getByRole("button", { name: "Make the PDF" }).click();
await settle(page);
const svgs = (await calls("diagram_pdf_pages")).at(-1)?.args.svgs ?? [];
const all = svgs.join("\n");
check("the report is made as pages of one PDF", svgs.length >= 5 && svgs.every((s) => s.includes('width="595" height="842"')), `${svgs.length} pages`);
check("with the template's title page", all.includes("POST-CHANGE VERIFICATION") && all.includes("Report lab"));
check("the section added by hand", all.includes("Port inventory"));
check("and not the one the template left out", !svgs.slice(1).some((s) => s.includes(">Device inventory<")));
check("the drawing on its own page", svgs.some((s) => s.includes("Diagram — Core") && s.includes("CORE-SW1")));
check("and what changed between the last two sessions", all.includes("Validation sessions") && /CORE-SW1 — Ping/.test(all));
// Checks are stopped. The results are what was recorded of the last run of
// them, and say so: every row read "Not checked, Not run" once checks stopped.
const resultsPage = svgs.find((s) => s.includes(">Results<") && s.includes("Last result")) ?? "";
check("the results are read from what was recorded, with checks stopped",
  resultsPage.includes("90.00%") && resultsPage.includes("Reply in 4 ms") && !resultsPage.includes("Not run"),
  resultsPage.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").slice(0, 400));
check("and say what they are of", /Availability is over the last run of checks, 2025-08-2\d/.test(resultsPage) && /not running when the report was made/.test(resultsPage.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ")));
// The newest crawl was cut off after one device. Compared with the whole
// crawl before it, the other four were reported "Device gone", in a report
// made to hand over.
const changesPage = svgs.filter((s) => s.includes(">Changes<") && s.includes(">Validation sessions<")).join("\n").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
check("the crawls compared are the last two that ran to their end", /Firmware changed/.test(changesPage) && !/Device gone/.test(changesPage), changesPage.slice(0, 500));
check("and the report says which, and that a later one was left out", /5 devices/.test(changesPage) && /1 later crawl .*(stopped|cut off)/.test(changesPage), changesPage.slice(0, 500));
// The before-and-after of the chosen pair, and the checks on its after run,
// both asked for masked.
{
  const compared = (await calls("compare_backup_runs")).at(-1)?.args ?? {};
  check("the chosen pair is compared, masked", compared.before === "20260901-090000" && compared.after === "20260901-110000" && compared.masked === true, JSON.stringify(compared));
  const checked = (await calls("run_backup_checks")).at(-1)?.args ?? {};
  check("the checks run on the after run, masked", checked.stamp === "20260901-110000" && checked.masked === true && checked.checks?.length === 2, JSON.stringify(checked));
  const flat = (s) => s.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
  const ba = flat(svgs.filter((s) => s.includes(">Before and after (backups)<")).join("\n"));
  check("the report has the before-and-after as a section", ba.includes("Before: 2026-09-01 09:00:00 (run 20260901-090000)") && ba.includes("CORE-SW1 · running config: +1 −1"), ba.slice(0, 600));
  check("with each change under its section and both line numbers", ba.includes("interface Vlan20 -30,3 +30,3") && ba.includes("31 - shutdown") && ba.includes("31 + no shutdown") && ba.includes("29 unchanged lines"), ba.slice(0, 900));
  check("and the unchanged device counted", ba.includes("1 device is the same in both runs: ACCESS-SW1."));
  const ck = flat(svgs.filter((s) => s.includes(">Checks (backups)<")).join("\n"));
  check("and the checks as a section, failures first", ck.includes("1 passed, 1 failed, 0 not answered.") && ck.indexOf("No flaps") < ck.indexOf("Default route") && ck.includes("line 7: %LINK-3-UPDOWN: Gi1/0/1 flap"), ck.slice(0, 600));
}
// The page names the file; where it goes is Rust's answer to the
// picker, and the write spends the token the picker returned.
const picked = (await calls("pick_export_target")).at(-1)?.args ?? {};
const written = (await calls("save_export")).at(-1)?.args ?? {};
check("saved under the template's name", /^report-lab-verification-report\.pdf$/.test(picked.filename ?? ""), JSON.stringify(picked));
check("and written to the location the picker gave, by its token", typeof written.token === "string" && written.token.startsWith("t-") && !("path" in written), JSON.stringify(written));
check("and the dialog closes", (await dialog.count()) === 0);

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
