// Discover as a mode — the crawl form in four steps (where to start,
// how to log in, what to read and keep, Advanced), the engine's own view (the
// old Collect tab) folded under Advanced, Ping sweep as Discover's second tab,
// and the Discover button at the end; which controls belong to which
// engine; and, with the Rust session engine allowed in Settings, the
// session engine for one run and the older SSH algorithms. Stubbed
// backend; nothing is sent to a network.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "discovermode", name: "Discover mode", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.panelOpen", "1");
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      // Which engine carries a collection's sessions: the sidecar, unless the run below asks for the Rust one.
      if (cmd === "app_info") return Promise.resolve({ version: "2.30.0", dataDir: "/nowhere", documentVersion: 1, sessionEngine: localStorage.getItem("harness.sessionEngine") ?? "sidecar" });
      // The Settings switch that lets the Rust session engine be used: off
      // unless the harness turns it on.
      if (cmd === "session_engine_switch") { const on = localStorage.getItem("harness.switch") === "on"; return Promise.resolve({ on, setting: on, variable: null }); }
      if (cmd === "start_collection") return Promise.resolve(`col-${next++}`);
      // One saved SSH login, and the vault open, only once the harness asks
      // for them: the jump server's own login is chosen from it.
      if (cmd === "vault_status" && localStorage.getItem("harness.jumpLogin") === "on") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "list_credentials" && localStorage.getItem("harness.jumpLogin") === "on") return Promise.resolve([{ id: "cred-ssh-jump", label: "Jump login", kind: "ssh", username: "jumper", detail: "", hasSecondSecret: false }]);
      if (cmd === "list_collection_runs" || cmd === "list_crawl_runs" || cmd === "list_credentials") return Promise.resolve([]);
      // The sweep's subnet list asks what a subnet holds; an array back is not an answer.
      if (cmd === "describe_subnet") return Promise.resolve({ network: "192.0.2.0", broadcast: "192.0.2.255", prefix: 24, hosts: 254 });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const step = (name) => page.locator(`.cv-step[data-step="${name}"]`);
const labelsIn = async (name) => (await step(name).locator("label > span, legend, .cv-subnets-label").allTextContents()).map((s) => s.trim());

// ------------------------------------------------------------- the mode

const discoverTabs = page.locator('.cv-tab-group[data-group="discover"] button[role="tab"]');
check("Discover's dock group is Discover devices and Ping sweep, in that order",
  JSON.stringify(await discoverTabs.allInnerTexts()) === JSON.stringify(["Discover devices", "Ping sweep"]), (await discoverTabs.allInnerTexts()).join(" | "));
check("and no Collect tab", (await page.locator('.cv-panel button[role="tab"]', { hasText: /^Collect$/ }).count()) === 0);
await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
await settle(page);
check("the rail's Discover opens Discover devices", (await st(() => window.__cvStore.getState().dockTab)) === "crawl");
const form = page.locator(".cv-discover");
check("with the form", (await form.count()) === 1);

// ------------------------------------------------------------- four steps

const heads = await form.locator(".cv-step-head").allInnerTexts();
check("the form is four numbered steps",
  JSON.stringify(heads.map((h) => h.replace(/\s+/g, " ").trim())) === JSON.stringify(["1 Where to start", "2 How to log in", "3 What to read and keep", "4 Advanced"]), heads.join(" | "));
const seeds = await labelsIn("seeds");
check("1 holds the seeds, how far, and what to log in to",
  ["Seed devices", "Hops", "Probe address", "Stay inside these subnets", "Log in to"].every((l) => seeds.includes(l)), seeds.join(", "));
check("and the From CSV and Fill from this project buttons",
  (await step("seeds").locator("label.cv-seed-csv").count()) === 1 && (await step("seeds").locator("button.cv-fill-from-project").count()) === 1);
const logins = await labelsIn("logins");
check("2 holds the login, the port and the transport",
  ["Username", "Password", "Enable", "Port", "Reach devices over"].every((l) => logins.includes(l)), logins.join(", "));
check("the second login, the rules and SNMP",
  (await step("logins").locator("details.cv-backup-creds").count()) === 1 && (await step("logins").locator(".cv-cred-rules").count()) === 1 && (await step("logins").locator("details.cv-snmp").count()) === 1);
check("and the push-factor tick", (await step("logins").locator("label.cv-check", { hasText: /Duo or another push factor/ }).count()) === 1);
const options = await labelsIn("options");
check("3 holds how hard to push and what else to read",
  ["At once", "Give up after", "Retries", "Also read from each device"].every((l) => options.includes(l)), options.join(", "));
check("and the diagnostic tick", (await step("options").locator("label.cv-support-capture").count()) === 1);
check("the Discover button comes after the steps, not inside one",
  (await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).count()) === 1 && (await form.locator(".cv-step .cv-discover-run").count()) === 0);
check("and is disabled until there is a seed and a login", await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).isDisabled());
check("with the sidecar carrying sessions, no field for older SSH algorithms", (await page.locator('[data-region="legacy-ssh"]').count()) === 0);
{
  const title = await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").getAttribute("title");
  check("the seed field's help says the collector works on as many devices at once as At once says, not one", /as many devices at once as At once says/.test(title) && !/one device at a time/.test(title), title);
}

// ------------------------------------------------------------- Advanced

const adv = page.locator("details.cv-discover-advanced");
check("Advanced starts folded", (await adv.evaluate((el) => el.open)) === false);
check("so the engine choice is out of sight", await page.locator('[data-field="discover-engine"]').isHidden());
await adv.locator("summary").click();
await settle(page);
check("unfolded, it offers the engine", await page.locator('[data-field="discover-engine"]').isVisible());
check("named as the discovery engine, apart from the session engine", /^Discovery engine$/.test((await page.locator("label", { has: page.locator('[data-field="discover-engine"]') }).locator("span").first().textContent()).trim()));
check("with the switch off, no session engine for the run is offered", (await page.locator('[data-field="run-session-engine"]').count()) === 0);
check("the collector by default", (await page.locator('[data-field="discover-engine"]').inputValue()) === "collector");
check("a dry run and the SNMP walks", (await adv.locator("button", { hasText: /^Dry run$/ }).count()) === 1 && (await adv.getByLabel("Open SNMP walk files").count()) === 1);
check("and the engine's own view — the old Collect tab", (await adv.locator('[data-region="collect"]').count()) === 1 && (await adv.locator('[data-region="collect-runs"]').count()) === 1);
check("which the store remembers as open", (await st(() => window.__cvStore.getState().discoverAdvanced)) === true);

// ------------------------------------------------------------- every control works with the engine chosen, or says why not

{
  const engine = page.locator('[data-field="discover-engine"]');
  const chip = (label) => step("seeds").locator(".cv-chip", { hasText: new RegExp(`^${label}$`) });
  for (const which of ["collector", "classic"]) {
    await engine.selectOption(which);
    await settle(page);
    const before = await chip("Servers").getAttribute("aria-pressed");
    await chip("Servers").click();
    await settle(page);
    check(`${which}: a "Log in to" chip toggles when pressed`, (await chip("Servers").getAttribute("aria-pressed")) !== before && !(await chip("Servers").isDisabled()), `${before} → ${await chip("Servers").getAttribute("aria-pressed")}`);
    await chip("Servers").click();
    const everything = step("seeds").locator('[data-region="follow-anywhere"] input');
    const note = () => step("seeds").locator('[data-region="follow-anywhere-note"]').textContent();
    check(`${which}: Discover everything sits under the subnets, off by default`, (await everything.count()) === 1 && !(await everything.isChecked()) && !(await everything.isDisabled()) && /no boundary|outside/.test(await note()), await note());
    await everything.check();
    await settle(page);
    check(`${which}: ticked, the note says neighbours are followed wherever they are`, (await everything.isChecked()) && /wherever they are/.test(await note()), await note());
    await everything.uncheck();
    await step("logins").locator("select.cv-input", { has: page.locator('option[value="sshThenTelnet"]') }).selectOption("sshThenTelnet");
    await settle(page);
    check(`${which}: Reach devices over takes a choice, and the telnet warning follows`, (await step("logins").locator("select.cv-input", { has: page.locator('option[value="sshThenTelnet"]') }).inputValue()) === "sshThenTelnet" && (await step("logins").locator(".cv-transport-warning").count()) === 1);
    await step("logins").locator("select.cv-input", { has: page.locator('option[value="sshThenTelnet"]') }).selectOption("ssh");
    const backup = step("logins").locator("details.cv-backup-creds");
    if (!(await backup.evaluate((d) => d.open))) await backup.locator("summary").click();
    await backup.locator("input").first().fill("second-reader");
    check(`${which}: the second login takes a username`, (await backup.locator("input").first().inputValue()) === "second-reader" && !(await backup.locator("input").first().isDisabled()));
    await backup.locator("input").first().fill("");
  }
  await engine.selectOption("collector");
  await settle(page);
  const push = step("logins").locator("label.cv-check", { hasText: /Duo or another push factor/ });
  // The collector honours the tick: one login at a time across its slots.
  check("with the collector the push-factor tick is the person's own to set, off by default and with no note while off", !(await push.locator("input").isChecked()) && !(await push.locator("input").isDisabled()) && (await push.locator('[data-region="push-note"]').count()) === 0);
  await push.locator("input").check();
  await settle(page);
  const pushNote = await push.locator('[data-region="push-note"]').textContent().catch(() => "");
  check("ticked, the note says the collector logs in one device at a time, waits 90 seconds, and that a device can ask more than once", (await push.locator("input").isChecked()) && /one device at a time/.test(pushNote) && /90 seconds/.test(pushNote) && /more than one approval/.test(pushNote) && !/classic crawler/.test(pushNote), pushNote);
  const optionsNote = await step("options").locator('[data-region="options-classic-note"]').textContent();
  check("the note beside the options names only Also read from each device as the classic crawler's", /Also read from each device/.test(optionsNote) && /classic crawler/.test(optionsNote) && !/At once|Give up after|Retries|four devices at once/.test(optionsNote), optionsNote);
  const engineNote = page.locator('[data-region="discover-engine-note"]');
  const lists = async () => engineNote.locator("[data-engine-list]").evaluateAll((els) => els.map((e) => [e.dataset.engineList, e.getAttribute("aria-current")]));
  check("Advanced lists what both engines use, what only the collector uses and what only the classic crawler uses, the collector's marked", JSON.stringify(await lists()) === JSON.stringify([["both", null], ["collector", "true"], ["classic", null]]), JSON.stringify(await lists()));
  const both = await engineNote.locator('[data-engine-list="both"]').textContent();
  const classicOnly = await engineNote.locator('[data-engine-list="classic"]').textContent();
  check("the push-factor tick, At once, Give up after and Retries are listed for both engines, not the classic crawler alone", /push-factor tick/.test(both) && /At once, Give up after and Retries/.test(both) && !/push-factor tick|At once/.test(classicOnly), `${both} | ${classicOnly}`);
  check("and none of it says the collector works one device at a time or four at once", (await engineNote.count()) === 1 && !/one device at a time|four devices at once/.test(await engineNote.textContent()));
  check("ranges among the seeds and the dry run are listed for both engines, not the classic crawler alone", /Ranges among the seeds/.test(both) && /Dry run/.test(both) && !/Ranges among the seeds|Dry run/.test(classicOnly), `${both} | ${classicOnly}`);
  check("and the plan preview, which logs in, for the collector", /Preview the plan/.test(await engineNote.locator('[data-engine-list="collector"]').textContent()));
  const atOnce = step("options").locator("label", { hasText: "At once" });
  check("with the collector, At once, Give up after and Retries carry no classic tag and can be set", (await atOnce.locator("[data-engine-tag]").count()) === 0 && (await step("options").locator("label", { hasText: /^(At once|Give up after|Retries)/ }).locator("[data-engine-tag]").count()) === 0 && !(await atOnce.locator("select").isDisabled()));
  check("Also read from each device still carries the classic crawler's tag", (await step("options").locator('fieldset.cv-crawl-details > [data-engine-tag="classic"]').count()) === 1);
  // More at once than the sidecar takes: the run is held to it, and the form says so.
  await atOnce.locator("select").selectOption("16");
  await settle(page);
  const cap = step("options").locator('[data-region="at-once-cap"]');
  check("16 at once with the collector says it takes at most 8 while an OS goes through the sidecar", (await cap.count()) === 1 && /at most 8/.test(await cap.textContent()), await cap.textContent().catch(() => ""));
  await atOnce.locator("select").selectOption("2");
  await step("options").locator("label", { hasText: "Give up after" }).locator("select").selectOption("120");
  await step("options").locator("label", { hasText: "Retries" }).locator("select").selectOption("2");
  await settle(page);
  check("and says nothing at 2", (await cap.count()) === 0);
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
  const paced = sent[sent.length - 1]?.args.input ?? null;
  check("Discover sends the collector the push factor, At once, Give up after and Retries", sent.length === startsBefore + 1 && paced?.secondFactor === true && paced?.atOnce === 2 && paced?.perHostTimeoutSecs === 120 && paced?.retries === 2, JSON.stringify(paced));
  // The stub sends no events: the run is let go, and the form put back as it was.
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await push.locator("input").uncheck();
  await atOnce.locator("select").selectOption("4");
  await step("options").locator("label", { hasText: "Give up after" }).locator("select").selectOption("300");
  await step("options").locator("label", { hasText: "Retries" }).locator("select").selectOption("1");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("");
  await settle(page);
  await engine.selectOption("classic");
  await settle(page);
  check("with the classic crawler the push-factor tick is the operator's own", !(await push.locator("input").isDisabled()) && (await push.locator("input").isChecked()) === false);
  check("with the classic crawler the 16-at-once note is not shown", (await step("options").locator('[data-region="at-once-cap"]').count()) === 0);
  check("the engine note is still there, the classic crawler's list marked", JSON.stringify(await lists()) === JSON.stringify([["both", null], ["collector", null], ["classic", "true"]]), JSON.stringify(await lists()));
  check("and no classic tag shows where it applies", (await step("options").locator('[data-engine-tag]').count()) === 0);
  await engine.selectOption("collector");
  await settle(page);
}

// ------------------------------------------------------------- the dry run under the collector

{
  const dry = adv.locator('button[data-region="dry-run"]');
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("");
  await settle(page);
  check("with no seed the dry run waits for one", await dry.isDisabled());
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10, 198.51.100.0/29, 10.0.0.0/8");
  await settle(page);
  check("under the collector, the dry run can be pressed", !(await dry.isDisabled()));
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await dry.click();
  await settle(page);
  const panel = page.locator('section.cv-dry-run[data-engine="collector"]');
  check("it describes the collector's run", (await panel.count()) === 1, String(await page.locator("section.cv-dry-run").count()));
  const items = await panel.locator("li[data-kind]").evaluateAll((els) => els.map((e) => [e.dataset.kind, e.textContent]));
  check("the address with its logins, the typed one first", items[0]?.[0] === "address" && /would be dialled with no login given/.test(items[0][1]), JSON.stringify(items[0]));
  check("the range swept whole on the login port", items[1]?.[0] === "range" && /all 6 addresses would be checked on the login port first/.test(items[1][1]), JSON.stringify(items[1]));
  check("a range larger than a /20 refused, as the collector refuses the run", items[2]?.[0] === "invalid" && /larger than a \/20/.test(items[2][1]) && /refuses the run/.test(items[2][1]), JSON.stringify(items[2]));
  check("no command list: each device's catalog names its commands", (await panel.locator(".cv-dry-run-commands").count()) === 0 && /catalog/.test(await panel.locator('[data-region="dry-run-commands-note"]').textContent()));
  check("and its pace", /4 at once/.test(await panel.textContent()));
  check("nothing was sent for the dry run", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsBefore);
  const preview = panel.locator('button[data-region="preview-plan"]');
  check("the preview that logs in is offered apart, and waits for a login", (await preview.count()) === 1 && (await preview.isDisabled()) && /Logs in to each seed/.test(await panel.textContent()));
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  // A ticked subnet's Scan box: a real run sweeps it and logs in to what answers; a preview does not.
  await page.locator('input[aria-label="Stay inside these subnets 1"]').fill("192.0.2.0/24");
  await settle(page);
  await page.locator('input[aria-label="Scan 192.0.2.0/24"]').check();
  await settle(page);
  await preview.click();
  await settle(page);
  const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
  const input = sent[sent.length - 1]?.args.input ?? null;
  check("Preview the plan starts a collection that only plans", sent.length === startsBefore + 1 && input?.planOnly === true && input?.targets === "192.0.2.10, 198.51.100.0/29, 10.0.0.0/8", JSON.stringify(input));
  check("and logs in to the seeds alone: a ticked subnet is not swept for it", !(input?.scanSubnets?.length), JSON.stringify(input?.scanSubnets));
  check("which the run in the store knows is a preview", (await st(() => window.__cvStore.getState().discoverRun?.planOnly)) === true);
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await page.locator('input[aria-label="Scan 192.0.2.0/24"]').uncheck();
  await page.locator('input[aria-label="Stay inside these subnets 1"]').fill("");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("");
  await settle(page);
}


// What used to open the Collect tab opens Discover devices with Advanced unfolded.
await adv.locator("summary").click();
await settle(page);
check("folded again", (await adv.evaluate((el) => el.open)) === false);
await page.locator('.cv-panel button[role="tab"]', { hasText: "Ping sweep" }).click();
await settle(page);
check("Ping sweep is Discover's second tab", (await st(() => window.__cvStore.getState().dockTab)) === "discover" && (await page.locator(".cv-discover-form").count()) > 0);
await st(() => window.__cvStore.getState().requestPanelTab("collect"));
await settle(page);
check("asking for Collect lands on Discover devices", (await st(() => window.__cvStore.getState().dockTab)) === "crawl");
check("with Advanced unfolded", (await adv.evaluate((el) => el.open)) === true && (await adv.locator('[data-region="collect"]').count()) === 1);
check("and the rail still says Discover", (await page.locator(".cv-nav-item.is-current").innerText()) === "Discover");

// The tall dock and the folded state hold across the dock's other tabs.
await page.locator('.cv-panel button[role="tab"]', { hasText: "Monitored objects" }).click();
await settle(page);
await page.locator('.cv-panel button[role="tab"]', { hasText: "Discover devices" }).click();
await settle(page);
check("Advanced stays as it was left across a tab change", (await adv.evaluate((el) => el.open)) === true);

// ------------------------------------------------------------- older SSH algorithms, with the Rust session engine

await st(() => localStorage.setItem("harness.sessionEngine", "rust"));
await page.reload({ waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(700);
await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
await page.waitForTimeout(400);
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  check("with the Rust session engine, a field names the devices the older SSH algorithms are allowed for",
    (await legacy.count()) === 1 && /Older SSH algorithms for these devices only/.test(await legacy.textContent()), await legacy.textContent().catch(() => ""));
  check("empty by default, and saying it is never chosen by itself",
    (await legacy.locator("input").inputValue()) === "" && /never picks them by itself/.test(await legacy.textContent()));
  await legacy.locator("input").fill("192.0.2.12, 192.0.2.13");
  check("it takes addresses", (await legacy.locator("input").inputValue()) === "192.0.2.12, 192.0.2.13");
  if (!(await page.locator("details.cv-discover-advanced").evaluate((el) => el.open))) await page.locator("details.cv-discover-advanced summary").click();
  await page.locator('[data-field="discover-engine"]').selectOption("classic");
  await page.waitForTimeout(200);
  check("and is not shown for the classic crawler", (await page.locator('[data-region="legacy-ssh"]').count()) === 0);
  await page.locator('[data-field="discover-engine"]').selectOption("collector");
  await st(() => localStorage.removeItem("harness.sessionEngine"));
}

// ------------------------------------------------------------- the session engine for one run

// The Settings switch on, app_info still saying the sidecar (no start-up
// variable): Settings can put an OS on the Rust engine, so the field for
// older SSH algorithms is offered and its addresses sent.
await st(() => localStorage.setItem("harness.switch", "on"));
const openDiscover = async () => {
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
  await settle(page);
  if (!(await page.locator("details.cv-discover-advanced").evaluate((el) => el.open))) await page.locator("details.cv-discover-advanced summary").click();
  await settle(page);
};
await openDiscover();
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  check("with the switch on in Settings, the field for older SSH algorithms is offered though no start-up variable is set", (await legacy.count()) === 1, String(await legacy.count()));
  if (await legacy.count()) {
    check("and says only OSes on the Rust engine use it", /Rust session engine/.test(await legacy.locator('[data-hint="legacy-ssh-switch"]').textContent().catch(() => "")));
    await legacy.locator("input").fill("192.0.2.12 192.0.2.13");
  }
  const runEngine = page.locator('[data-field="run-session-engine"]');
  check("with the switch on, Advanced offers the session engine for this run", (await runEngine.count()) === 1 && (await runEngine.isVisible()));
  if (await runEngine.count()) {
    check("as in Settings by default, of three choices", (await runEngine.inputValue()) === "settings" && JSON.stringify(await runEngine.locator("option").evaluateAll((os) => os.map((o) => o.value))) === JSON.stringify(["settings", "rust", "sidecar"]));
    const hint = () => page.locator('[data-region="run-session-engine"] [data-hint="run-session-engine-hint"]').textContent();
    check("with a hint for what As in Settings means", /Settings/.test(await hint()), await hint());
    await page.locator('[data-field="discover-engine"]').selectOption("classic");
    await settle(page);
    check("with the classic crawler chosen it stays, for the Collect form below, tagged as the collector's", (await runEngine.count()) === 1 && (await page.locator('[data-region="run-session-engine"] [data-engine-tag="collector"]').count()) === 1);
    await page.locator('[data-field="discover-engine"]').selectOption("collector");
    await settle(page);
    check("and the tag goes under the collector", (await page.locator('[data-region="run-session-engine"] [data-engine-tag]').count()) === 0);
    const collect = page.locator('[data-region="collect"]');
    const lastStart = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args.input ?? null);
    await collect.locator('[data-field="collect-targets"]').fill("192.0.2.20");
    await collect.locator("label", { hasText: "Username" }).locator("input").fill("reader");
    await collect.getByRole("button", { name: "Preview plan" }).click();
    await settle(page);
    let input = await lastStart();
    check("As in Settings, the Collect form's preview sends no run engine", input !== null && input.planOnly === true && !("sessionEngineOverride" in input), JSON.stringify(input));
    await st(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
    await runEngine.selectOption("rust");
    await settle(page);
    check("the Rust engine for every device says the first identification goes through it too, and that it is not kept", /first identification/.test(await hint()) && /Not kept/.test(await hint()), await hint());
    await collect.getByRole("button", { name: "Preview plan" }).click();
    await settle(page);
    input = await lastStart();
    check("the Collect form's preview sends the same run engine", input?.planOnly === true && input?.sessionEngineOverride === "rust", JSON.stringify(input));
    await st(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
    await runEngine.selectOption("sidecar");
    await settle(page);
    check("the Python sidecar for every device says so", /Python sidecar/.test(await hint()) && /Not kept/.test(await hint()), await hint());
    await runEngine.selectOption("rust");
    await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
    await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
    await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
    await settle(page);
    // The jump server: offered with the switch on, off until ticked, its
    // login a saved one of its own.
    const jumpRegion = page.locator('[data-region="jump-server"]');
    check("with the switch on, a jump server is offered, off by default", (await jumpRegion.count()) === 1 && !(await jumpRegion.locator('input[type="checkbox"]').isChecked()));
    await st(() => localStorage.setItem("harness.jumpLogin", "on"));
    await jumpRegion.locator('input[type="checkbox"]').check();
    await settle(page);
    const discoverButton = form.locator(".cv-discover-run button", { hasText: /^Discover$/ });
    check("ticked with no address and no login, Discover waits and says what is missing", (await discoverButton.isDisabled()) && (await jumpRegion.locator('[data-hint="jump-incomplete"]').count()) === 1);
    await jumpRegion.locator("label", { hasText: /^Jump server/ }).locator("input").fill("192.0.2.5");
    await jumpRegion.locator("label", { hasText: "Devices reached through it" }).locator("input").fill("198.51.100.0/24");
    await settle(page);
    check("with an address but still no login of its own, Discover still waits", await discoverButton.isDisabled());
    check("it says nothing is typed on it and each device's own key is checked", /Nothing is typed on the jump server/.test(await jumpRegion.textContent()) && /own host key is checked/.test(await jumpRegion.textContent()));
    check("its login is chosen from the saved logins, apart from the devices'", (await jumpRegion.locator("select").count()) === 1);
    await jumpRegion.locator("select").selectOption("cred-ssh-jump");
    await settle(page);
    check("with its login chosen, Discover can start and the hint is gone", !(await discoverButton.isDisabled()) && (await jumpRegion.locator('[data-hint="jump-incomplete"]').count()) === 0);
    const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
    await settle(page);
    const starts = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    input = starts[starts.length - 1]?.args.input ?? null;
    check("Discover sends the run engine with its collection", starts.length === before + 1 && input?.planOnly === false && input?.sessionEngineOverride === "rust", JSON.stringify(input));
    check("and the jump server: its address, port and reach, its login by id only", input?.jumpServer?.host === "192.0.2.5" && input?.jumpServer?.port === 22 && input?.jumpServer?.reach === "198.51.100.0/24" && input?.jumpServer?.credentialId === "cred-ssh-jump" && !("password" in (input?.jumpServer ?? {})), JSON.stringify(input?.jumpServer));
    check("and the addresses allowed the older SSH algorithms", JSON.stringify(input?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]), JSON.stringify(input?.legacySshHosts));
    check("the run engine is not saved with the scan settings", await page.evaluate(() => !window.__calls.some((c) => c.cmd === "set_setting" && /^(rust|sidecar)$/.test(String(c.args.value)))));
  }
}
await openDiscover();
check("opened again, the session engine for the run is back to as in Settings", (await page.locator('[data-field="run-session-engine"]').inputValue().catch(() => "")) === "settings");
await st(() => { localStorage.removeItem("harness.switch"); localStorage.removeItem("harness.jumpLogin"); });
await openDiscover();
check("with the switch off again, no run engine and no older SSH field", (await page.locator('[data-field="run-session-engine"]').count()) === 0 && (await page.locator('[data-region="legacy-ssh"]').count()) === 0);
check("and no jump server", (await page.locator('[data-region="jump-server"]').count()) === 0);

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall discover-mode checks passed");
