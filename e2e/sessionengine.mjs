// Settings → Session engines, always shown: the switch "Let me use the
// Rust session engine", off by default, with every OS's choice disabled
// and the compare period still readable while it is off; on, every OS on
// the Python sidecar until chosen otherwise, the Rust engine's session marked unverified (never as having
// met a device), a choice for one OS sent as that OS alone, the compare
// period per OS, its export and Clear behind a confirmation. The stub
// stands in for the backend and records what the page sends. Invented
// names only.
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
    const on = switchState().on;
    return { ...o, catalog: "sidecar", chosen, engine: variable === "rust" ? "rust" : on ? chosen ?? "sidecar" : "sidecar", rustSession: "unverified", environment: variable === "rust" };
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
// there, its switch off, every OS on the sidecar with its choice disabled.
const section = page.locator('[data-region="session-engines"]');
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const engineSwitch = section.locator('input[data-field="session-engine-switch"]');
const list = section.locator('[data-region="session-engine-list"] tbody tr');
await list.first().waitFor();
check("without any start-up variable, Settings has a Session engines section, in its nav", (await section.count()) === 1 && (await page.locator('.cv-settings-nav', { hasText: "Session engines" }).count()) === 1 && (await page.locator('.cv-settings-nav-item', { hasText: "Audit" }).count()) === 1);
check("its first control is the switch, off", (await engineSwitch.count()) === 1 && !(await engineSwitch.isChecked()) && !(await engineSwitch.isDisabled()) && /Let me use the Rust session engine/.test(await section.locator("label.cv-check").first().innerText()));
check("under it, the hint that the Python sidecar carries every session unless chosen otherwise", /the Python sidecar, which every OS uses unless you choose otherwise/.test(await section.innerText()));
check("off, every OS is listed on the sidecar with its choice disabled, and a note says why", (await list.count()) === 3 && (await section.locator('select[data-field="session-engine"]').evaluateAll((els) => els.every((e) => e.disabled && e.value === "sidecar"))) && (await section.locator('[data-hint="engines-off"]').count()) === 1);
check("off, the compare period is still shown with its export and Clear", (await section.locator('[data-region="compare-period"] tbody tr').count()) === 2 && !(await section.locator('[data-action="session-shadow-export"]').isDisabled()) && !(await section.locator('[data-action="session-shadow-clear"]').isDisabled()));
check("nothing is turned on or chosen by being shown", (await sent("session_engine_switch_set")).length === 0 && (await sent("session_engine_set")).length === 0);

// Turned on by a click.
await engineSwitch.check();
await page.waitForFunction(() => !document.querySelector('[data-hint="engines-off"]') && [...document.querySelectorAll('select[data-field="session-engine"]')].every((e) => !e.disabled));
const turned = await sent("session_engine_switch_set");
check("the click turns the switch on, once", turned.length === 1 && turned[0].args.on === true, JSON.stringify(turned));
check("on, the section says so, and each OS can be chosen", (await section.getAttribute("data-switch")) === "on" && (await engineSwitch.isChecked()));

check("every OS is listed", (await list.count()) === 3);
const engines = await section.locator('select[data-field="session-engine"]').evaluateAll((els) => els.map((e) => e.value));
check("every OS is on the Python sidecar to begin with", engines.length === 3 && engines.every((v) => v === "sidecar"), JSON.stringify(engines));
const verification = await section.locator("td[data-verification]").evaluateAll((els) => els.map((e) => [e.dataset.verification, e.textContent]));
check("the Rust engine's session is shown unverified for every OS, never as having met a device", verification.every(([v, text]) => v === "unverified" && /Unverified/.test(text) && !/Met a real device/.test(text)), JSON.stringify(verification));
check("nothing is chosen by being shown", (await sent("session_engine_set")).length === 0);

// Choosing the Rust engine for one OS.
await section.locator('[data-region="session-engine-list"] tr[data-os="cisco_asa"] select').selectOption("rust");
await page.waitForTimeout(300);
const chose = await sent("session_engine_set");
check("choosing the Rust engine for the ASA sends that OS alone", chose.length === 1 && chose[0].args.os === "cisco_asa" && chose[0].args.engine === "rust", JSON.stringify(chose));
const asa = section.locator('[data-region="session-engine-list"] tr[data-os="cisco_asa"]');
check("and the ASA row says its Rust session has not met a real device", (await asa.getAttribute("data-engine")) === "rust" && /has not logged in to a real Cisco ASA \/ FTD yet/.test(await asa.locator('[data-hint="engine-unverified"]').innerText()) && (await asa.locator("td[data-verification]").getAttribute("data-verification")) === "unverified");
check("the other OSes stay on the sidecar", (await section.locator('tr[data-engine="sidecar"]').count()) === 2);
await asa.locator("select").selectOption("sidecar");
await page.waitForTimeout(300);
const back = (await sent("session_engine_set")).pop();
check("going back to the sidecar forgets the choice (the catalog's own)", back.args.os === "cisco_asa" && back.args.engine === null, JSON.stringify(back));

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

// Turned off again: every OS back on the sidecar, the choice disabled,
// and the choice kept.
await section.locator('[data-region="session-engine-list"] tr[data-os="cisco_ios"] select').selectOption("rust");
await page.locator('[data-region="session-engine-list"] tr[data-os="cisco_ios"][data-engine="rust"]').waitFor();
await engineSwitch.uncheck();
await section.locator('[data-hint="engines-off"]').waitFor();
await page.waitForFunction(() => [...document.querySelectorAll('select[data-field="session-engine"]')].every((e) => e.disabled && e.value === "sidecar"));
check("turned off, the click is sent as off and every OS is shown on the sidecar again", (await sent("session_engine_switch_set")).pop()?.args.on === false && !(await engineSwitch.isChecked()));
check("and the choice made is kept, not forgotten", await page.evaluate(() => window.__chosen.cisco_ios === "rust"));

// Started with CORELENS_SESSION_ENGINE=rust: the switch shows on, says
// the start-up variable set it, and cannot be turned off here.
await page.evaluate(() => localStorage.setItem("harness.variable", "rust"));
await page.reload({ waitUntil: "networkidle" });
await page.locator('[data-action="app-settings"]').click();
await page.locator('.cv-settings-nav-item[data-section="engines"]').click();
await section.locator('[data-hint="engine-switch-variable"]').waitFor();
check("set by the start-up variable, the switch shows on and says so", (await engineSwitch.isChecked()) && (await engineSwitch.isDisabled()) && /CORELENS_SESSION_ENGINE=rust/.test(await section.locator('[data-hint="engine-switch-variable"]').innerText()));
check("and every OS is on the Rust engine", (await section.locator('[data-hint="engines-environment"]').count()) === 1 && (await section.locator('tr[data-engine="rust"]').count()) === 3);
await page.evaluate(() => localStorage.removeItem("harness.variable"));

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
