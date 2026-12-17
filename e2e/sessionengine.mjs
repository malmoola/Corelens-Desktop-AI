// Settings → Session engines, always shown: the Rust session engine the
// default for every OS it drives, and an OS it does not drive yet on the
// Python sidecar with a note saying why; the switch "Let me use the Python
// sidecar", off by default, with every OS's choice disabled and the
// compare period still readable while it is off; on, nothing said about
// whether an OS's Rust session has met a device, a choice for one OS sent
// as that OS alone, the compare period per OS, its export and Clear behind
// a confirmation; several OSes ticked, or every OS, moved to the Python
// sidecar (after a question) or back to their default in one change. The
// stub stands in for the backend and records what the page sends.
// Invented names only.
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1796000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const OSES = [
  { os: "cisco_asa", vendor: "Cisco", name: "ASA / FTD" },
  { os: "cisco_ios", vendor: "Cisco", name: "IOS / IOS-XE" },
  { os: "fortios", vendor: "Fortinet", name: "FortiOS" },
  // An OS the Rust engine does not drive yet: its catalog names no engine.
  { os: "example_os", vendor: "Example", name: "Older OS", catalog: "sidecar" },
];
const PERIOD = [
  { os: "cisco_asa", runs: 2, cleanRuns: 1, mismatchedRuns: 1, failedRuns: 0, devices: 3, commands: 140, mismatches: 2, firstMs: NOW - 86400000 * 3, lastMs: NOW },
  { os: "cisco_ios", runs: 4, cleanRuns: 4, mismatchedRuns: 0, failedRuns: 0, devices: 12, commands: 900, mismatches: 0, firstMs: NOW - 86400000 * 5, lastMs: NOW },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1400, height: 1000 } });
await page.addInitScript(({ oses, period }) => {
  window.__calls = [];
  window.__chosen = {};
  window.__period = period;
  // The Settings switch, and the start-up variable where the harness sets one.
  window.__switch = false;
  const variable = localStorage.getItem("harness.variable");
  const switchState = () => ({ on: window.__switch || variable !== null, setting: window.__switch, variable });
  let next = 1;
  const rows = () => oses.map((o) => {
    const chosen = window.__chosen[o.os] ?? null;
    const catalog = o.catalog ?? "rust";
    const on = switchState().on;
    return { ...o, catalog, chosen, engine: variable === "rust" ? "rust" : on ? chosen ?? catalog : catalog, rustSession: "unverified", environment: variable === "rust" };
  });
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve([]);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      // No start-up variable unless the harness sets one.
      if (cmd === "app_info") return Promise.resolve({ version: "2.24.0", dataDir: "/nowhere", documentVersion: 1, sessionEngine: "sidecar", sessionEngines: variable !== null });
      if (cmd === "session_engine_switch") return Promise.resolve(switchState());
      if (cmd === "session_engine_switch_set") { window.__switch = args.on === true; return Promise.resolve(switchState()); }
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [], placement: {} });
      if (cmd === "session_engines") return Promise.resolve(rows());
      if (cmd === "session_engine_set") {
        if (args.engine) window.__chosen[args.os] = args.engine; else delete window.__chosen[args.os];
        return Promise.resolve(rows());
      }
      if (cmd === "session_engine_set_many") {
        for (const os of args.oses) { if (args.engine) window.__chosen[os] = args.engine; else delete window.__chosen[os]; }
        return Promise.resolve(rows());
      }
      if (cmd === "session_shadow_report") return Promise.resolve(window.__period);
      if (cmd === "session_shadow_export") return Promise.resolve(JSON.stringify({ kind: "corelens session shadows", period: window.__period, devices: [], mismatches: [] }));
      if (cmd === "session_shadow_clear") { const n = window.__period.reduce((a, l) => a + l.devices, 0); window.__period = []; return Promise.resolve(n); }
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t-shadow", path: `/tmp/${args.filename}` });
      if (cmd === "write_export_target" || cmd === "write_export") return Promise.resolve();
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: false, listening: false, error: null, executable: "corelens-desktop-ai", setups: [], allowedNotice: [] });
      if (cmd === "mcp_activity") return Promise.resolve([]);
      if (cmd === "ai_settings") return Promise.resolve({ localOnly: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "model-a", openai: "model-b", ollama: "model-c" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      return Promise.resolve([]);
    },
  };
}, { oses: OSES, period: PERIOD });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.waitForTimeout(500);
await page.locator('[data-action="app-settings"]').click();
await page.locator('.cv-settings-nav-item[data-section="engines"]').click();
await page.waitForTimeout(600);

// No start-up variable and the switch off, the default: the section is
// there, its switch off, every OS on its default engine with its choice
// disabled: the Rust engine, or the sidecar for the OS it does not drive.
const section = page.locator('[data-region="session-engines"]');
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const engineSwitch = section.locator('input[data-field="session-engine-switch"]');
const list = section.locator('[data-region="session-engine-list"] tbody tr');
await list.first().waitFor();
check("without any start-up variable, Settings has a Session engines section, in its nav", (await section.count()) === 1 && (await page.locator('.cv-settings-nav', { hasText: "Session engines" }).count()) === 1 && (await page.locator('.cv-settings-nav-item', { hasText: "Audit" }).count()) === 1);
check("its first control is the switch that allows the Python sidecar, off", (await engineSwitch.count()) === 1 && !(await engineSwitch.isChecked()) && !(await engineSwitch.isDisabled()) && /Let me use the Python sidecar/.test(await section.locator("label.cv-check").first().innerText()));
check("under it, the hint that the Rust session engine is the default", /The Rust session engine is the default for every OS it drives/.test(await section.innerText()));
const shown = () => section.locator('select[data-field="session-engine"]').evaluateAll((els) => els.map((e) => `${e.value}${e.disabled ? "" : " enabled"}`));
check("off, every OS is listed on the Rust engine, but the one it does not drive, with its choice disabled, and a note says why", (await list.count()) === 4 && JSON.stringify(await shown()) === JSON.stringify(["rust", "rust", "rust", "sidecar"]) && (await section.locator('[data-hint="engines-off"]').count()) === 1, JSON.stringify(await shown()));
const older = section.locator('[data-region="session-engine-list"] tr[data-os="example_os"]');
check("the OS the Rust engine does not drive says why it is on the Python sidecar, and no other OS does", /does not drive this OS yet, so it uses the Python sidecar/.test(await older.innerText()) && (await section.locator('[data-hint="engine-not-driven"]').count()) === 1 && /Python sidecar \(default\)/.test(await older.locator("select").innerText()));
check("off, the compare period is still shown with its export and Clear", (await section.locator('[data-region="compare-period"] tbody tr').count()) === 2 && !(await section.locator('[data-action="session-shadow-export"]').isDisabled()) && !(await section.locator('[data-action="session-shadow-clear"]').isDisabled()));
check("nothing is turned on or chosen by being shown", (await sent("session_engine_switch_set")).length === 0 && (await sent("session_engine_set")).length === 0);

// Turned on by a click.
await engineSwitch.check();
await page.waitForFunction(() => !document.querySelector('[data-hint="engines-off"]') && [...document.querySelectorAll('select[data-field="session-engine"]')].every((e) => !e.disabled));
const turned = await sent("session_engine_switch_set");
check("the click turns the switch on, once", turned.length === 1 && turned[0].args.on === true, JSON.stringify(turned));
check("on, the section says so, and each OS can be chosen", (await section.getAttribute("data-switch")) === "on" && (await engineSwitch.isChecked()));

check("every OS is listed", (await list.count()) === 4);
const engines = await section.locator('select[data-field="session-engine"]').evaluateAll((els) => els.map((e) => e.value));
check("every OS the Rust engine drives is on it to begin with", JSON.stringify(engines) === JSON.stringify(["rust", "rust", "rust", "sidecar"]), JSON.stringify(engines));
check("no OS is marked as having met a real device or not", (await section.locator("td[data-verification]").count()) === 0 && !/unverified|met a real device/i.test(await section.innerText()));
check("nothing is chosen by being shown", (await sent("session_engine_set")).length === 0);

// Choosing the Python sidecar for one OS.
await section.locator('[data-region="session-engine-list"] tr[data-os="cisco_asa"] select').selectOption("sidecar");
await page.waitForTimeout(300);
const chose = await sent("session_engine_set");
check("choosing the Python sidecar for the ASA sends that OS alone", chose.length === 1 && chose[0].args.os === "cisco_asa" && chose[0].args.engine === "sidecar", JSON.stringify(chose));
const asa = section.locator('[data-region="session-engine-list"] tr[data-os="cisco_asa"]');
check("and the ASA row shows the sidecar, with no note under it", (await asa.getAttribute("data-engine")) === "sidecar" && (await asa.locator('[data-hint="engine-not-driven"]').count()) === 0);
check("the other OSes stay as they were", (await section.locator('tr[data-engine="rust"]').count()) === 2 && (await section.locator('tr[data-engine="sidecar"]').count()) === 2);
await asa.locator("select").selectOption("rust");
await page.waitForTimeout(300);
const back = (await sent("session_engine_set")).pop();
check("going back to the Rust engine forgets the choice (the default)", back.args.os === "cisco_asa" && back.args.engine === null, JSON.stringify(back));

// The compare period.
const periodRows = section.locator('[data-region="compare-period"] tbody tr');
check("the compare period has a line per OS", (await periodRows.count()) === 2);
const asaLine = await section.locator('[data-region="compare-period"] tr[data-os="cisco_asa"] td').allInnerTexts();
check("each line counts runs with no difference, with one, and ended early", JSON.stringify(asaLine.slice(0, 7)) === JSON.stringify(["cisco_asa", "2", "1", "1", "0", "3", "140"]), JSON.stringify(asaLine));
check("a line with a difference stands out", (await section.locator('[data-region="compare-period"] tr[data-os="cisco_asa"]').getAttribute("class")) === "is-warning" && (await section.locator('[data-region="compare-period"] tr[data-os="cisco_ios"]').getAttribute("class")) === "");

await section.locator('[data-action="session-shadow-export"]').click();
await page.waitForTimeout(400);
check("Export asks the backend for the comparisons and offers a file", (await sent("session_shadow_export")).length === 1 && (await page.evaluate(() => window.__calls.some((c) => c.cmd === "pick_export_target" && /^session-comparisons-.*\.json$/.test(c.args.filename)))), JSON.stringify((await sent("pick_export_target"))));

await section.locator('[data-action="session-shadow-clear"]').click();
await page.waitForTimeout(200);
check("Clear asks first, and clears nothing yet", (await section.locator('[data-region="session-shadow-clear-confirm"]').count()) === 1 && (await sent("session_shadow_clear")).length === 0);
await section.getByRole("button", { name: "Keep them" }).click();
await page.waitForTimeout(200);
check("Keep them changes nothing", (await sent("session_shadow_clear")).length === 0 && (await periodRows.count()) === 2);
await section.locator('[data-action="session-shadow-clear"]').click();
await section.locator('[data-action="session-shadow-clear-yes"]').click();
await page.waitForTimeout(400);
check("Clear them empties the compare period and says how many", (await sent("session_shadow_clear")).length === 1 && (await section.locator('[data-hint="period-none"]').count()) === 1 && /15 devices’ comparisons cleared/.test(await section.locator('[data-hint="session-shadow-note"]').innerText()));
check("and with nothing kept, Export and Clear are not offered", await section.locator('[data-action="session-shadow-export"]').isDisabled() && await section.locator('[data-action="session-shadow-clear"]').isDisabled());

// Turned off again: every OS back on its default engine, the choice
// disabled, and the choice kept.
await section.locator('[data-region="session-engine-list"] tr[data-os="cisco_ios"] select').selectOption("sidecar");
await page.locator('[data-region="session-engine-list"] tr[data-os="cisco_ios"][data-engine="sidecar"]').waitFor();
await engineSwitch.uncheck();
await section.locator('[data-hint="engines-off"]').waitFor();
await page.waitForFunction(() => [...document.querySelectorAll('select[data-field="session-engine"]')].every((e) => e.disabled) && document.querySelector('tr[data-os="cisco_ios"] select')?.value === "rust");
check("turned off, the click is sent as off and every OS is shown on its default again", (await sent("session_engine_switch_set")).pop()?.args.on === false && !(await engineSwitch.isChecked()) && JSON.stringify(await shown()) === JSON.stringify(["rust", "rust", "rust", "sidecar"]), JSON.stringify(await shown()));
check("and the choice made is kept, not forgotten", await page.evaluate(() => window.__chosen.cisco_ios === "sidecar"));

// Several OSes at once. Off, nothing can be ticked or changed in bulk.
const bulkBar = section.locator('[data-region="session-engine-bulk"]');
const ticks = section.locator('input[data-field="session-engine-tick"]');
const tickAll = section.locator('input[data-field="session-engine-tick-all"]');
check("off, no OS can be ticked and no bulk change is offered", (await ticks.count()) === 4 && (await ticks.evaluateAll((els) => els.every((e) => e.disabled))) && (await tickAll.isDisabled())
  && (await bulkBar.locator('[data-action="engine-bulk-sidecar"]').isDisabled()) && (await bulkBar.locator('[data-action="engine-bulk-default"]').isDisabled()));
await engineSwitch.check();
await page.waitForFunction(() => [...document.querySelectorAll('input[data-field="session-engine-tick"]')].every((e) => !e.disabled));
check("on, the bar says it changes every OS until some are ticked", /Change every OS:/.test(await bulkBar.innerText()));
await section.locator('tr[data-os="cisco_asa"] input[data-field="session-engine-tick"]').check();
await section.locator('tr[data-os="fortios"] input[data-field="session-engine-tick"]').check();
check("two ticked: the bar counts them, and the box for every OS shows some ticked", /Change the 2 ticked OSes:/.test(await bulkBar.innerText()) && (await tickAll.evaluate((e) => e.indeterminate && !e.checked)));
const manyBefore = (await sent("session_engine_set_many")).length;
const oneBefore = (await sent("session_engine_set")).length;
await bulkBar.locator('[data-action="engine-bulk-sidecar"]').click();
const confirmRust = section.locator('[data-region="engine-bulk-confirm"]');
await confirmRust.waitFor();
check("to the Python sidecar asks first and sends nothing yet", /Put 2 OSes on the Python sidecar\?/.test(await confirmRust.innerText()) && !/met a real device/.test(await confirmRust.innerText()) && (await sent("session_engine_set_many")).length === manyBefore);
check("while it asks, the ticks are held", (await ticks.evaluateAll((els) => els.every((e) => e.disabled))) && (await tickAll.isDisabled()));
await confirmRust.getByRole("button", { name: "Leave them as they are" }).click();
await page.waitForTimeout(200);
check("Leave them as they are changes nothing and keeps the ticks", (await confirmRust.count()) === 0 && (await sent("session_engine_set_many")).length === manyBefore && (await ticks.evaluateAll((els) => els.filter((e) => e.checked).length)) === 2);
await bulkBar.locator('[data-action="engine-bulk-sidecar"]').click();
await section.locator('[data-action="engine-bulk-yes"]').click();
await section.locator('[data-hint="engine-bulk-note"]').waitFor();
const many = (await sent("session_engine_set_many")).slice(manyBefore);
check("confirmed, the two ticked OSes are sent in one change, to the Python sidecar", many.length === 1 && JSON.stringify(many[0].args.oses) === JSON.stringify(["cisco_asa", "fortios"]) && many[0].args.engine === "sidecar" && (await sent("session_engine_set")).length === oneBefore, JSON.stringify(many));
check("the list shows them on it, the other OSes as they were, and says how many changed", (await page.evaluate(() => JSON.stringify(window.__chosen))) === JSON.stringify({ cisco_ios: "sidecar", cisco_asa: "sidecar", fortios: "sidecar" })
  && /2 OSes changed/.test(await section.locator('[data-hint="engine-bulk-note"]').innerText()) && (await section.locator('tr[data-engine="sidecar"]').count()) === 4);
check("and the ticks are cleared", (await ticks.evaluateAll((els) => els.every((e) => !e.checked))) && /Change every OS:/.test(await bulkBar.innerText()));
await bulkBar.locator('[data-action="engine-bulk-default"]').click();
await page.waitForFunction(() => /3 OSes changed/.test(document.querySelector('[data-hint="engine-bulk-note"]')?.textContent ?? ""));
const back3 = (await sent("session_engine_set_many")).pop();
check("back to the default, with nothing ticked, sends every OS with a choice, at once and without asking", JSON.stringify(back3.args.oses) === JSON.stringify(["cisco_asa", "cisco_ios", "fortios"]) && back3.args.engine === null && (await page.evaluate(() => Object.keys(window.__chosen).length)) === 0, JSON.stringify(back3));
const before3 = (await sent("session_engine_set_many")).length;
await bulkBar.locator('[data-action="engine-bulk-default"]').click();
await page.waitForFunction(() => /Nothing to change/.test(document.querySelector('[data-hint="engine-bulk-note"]')?.textContent ?? ""));
check("again, nothing is sent and the note says there was nothing to change", (await sent("session_engine_set_many")).length === before3);
await tickAll.check();
check("the box for every OS ticks every OS", (await ticks.evaluateAll((els) => els.every((e) => e.checked))) && /Change the 4 ticked OSes:/.test(await bulkBar.innerText()));
await tickAll.uncheck();
check("and unticks them", await ticks.evaluateAll((els) => els.every((e) => !e.checked)));
await engineSwitch.uncheck();
await section.locator('[data-hint="engines-off"]').waitFor();

// Started with CORELENS_SESSION_ENGINE=rust: the switch shows on, says
// the start-up variable set it, and cannot be turned off here.
await page.evaluate(() => localStorage.setItem("harness.variable", "rust"));
await page.reload({ waitUntil: "networkidle" });
await page.locator('[data-action="app-settings"]').click();
await page.locator('.cv-settings-nav-item[data-section="engines"]').click();
await section.locator('[data-hint="engine-switch-variable"]').waitFor();
check("set by the start-up variable, the switch shows on and says so", (await engineSwitch.isChecked()) && (await engineSwitch.isDisabled()) && /CORELENS_SESSION_ENGINE=rust/.test(await section.locator('[data-hint="engine-switch-variable"]').innerText()));
check("and every OS is on the Rust engine", (await section.locator('[data-hint="engines-environment"]').count()) === 1 && (await section.locator('tr[data-engine="rust"]').count()) === 4);
check("with the variable on rust, nothing can be ticked or changed in bulk", (await section.locator('input[data-field="session-engine-tick"]').evaluateAll((els) => els.every((e) => e.disabled))) && (await section.locator('[data-action="engine-bulk-sidecar"]').isDisabled()) && (await section.locator('[data-action="engine-bulk-default"]').isDisabled()));
await page.evaluate(() => localStorage.removeItem("harness.variable"));

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
