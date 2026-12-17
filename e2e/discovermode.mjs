// Discover as a mode — the crawl form in four steps (where to start,
// how to log in, what to read and keep, Advanced), the engine's own view (the
// old Collect tab) folded under Advanced, Ping sweep as Discover's second tab,
// and the Discover button at the end; which controls belong to which
// engine; the older SSH algorithms, offered with the collector whichever
// session engine carries a session, and the tick that forbids them for
// devices not named; with the Rust session engine allowed in Settings, the
// session engine for one run; the collector's retries and pacing under
// Advanced, sent with a run and kept with the project; and the subnets a
// crawl stays inside, filled from the project without its public ranges.
// Stubbed backend; nothing is sent to a network.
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
// An edge firewall as a crawl draws it: a private inside, two public WAN
// ports and a link-local port, each a connected route.
const edgeFirewall = {
  id: "fw-edge", type: "device", position: { x: 120, y: 120 },
  data: {
    label: "edge-fw", deviceType: "firewall", tags: [],
    addresses: [{ id: "fw-edge-a", label: "Management", address: "10.20.0.1", isPrimary: true }],
    inventory: { routes: [
      { family: 4, protocol: "connected", prefix: "10.20.0.0/24", interface: "internal" },
      { family: 4, protocol: "connected", prefix: "203.0.113.0/24", interface: "wan1" },
      { family: 4, protocol: "connected", prefix: "198.51.100.0/22", interface: "wan2" },
      { family: 4, protocol: "connected", prefix: "169.254.1.0/24", interface: "ha" },
    ] },
  },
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
      // A scan remembered from before, where the harness asks for one.
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...(localStorage.getItem("harness.scanSubnets") ? { scanSubnets: localStorage.getItem("harness.scanSubnets") } : {}), ...(localStorage.getItem("harness.scanPace") ? { scanPace: localStorage.getItem("harness.scanPace") } : {}) });
      if (cmd === "app_info") return Promise.resolve({ version: "2.30.0", dataDir: "/nowhere", documentVersion: 1, sessionEngine: "sidecar" });
      // Each OS and the engine its sessions go through. As shipped every
      // catalog names the Rust session engine; the harness can put one OS
      // ("mixed") or every OS ("sidecar") on the Python sidecar instead.
      if (cmd === "session_engines") {
        const how = localStorage.getItem("harness.catalogEngines") ?? "rust";
        const row = (os, name, engine) => ({ os, vendor: "Example", name, catalog: engine, chosen: null, engine, rustSession: "unverified", environment: false });
        return Promise.resolve([
          row("example_os_a", "Example OS A", how === "sidecar" ? "sidecar" : "rust"),
          row("example_os_b", "Example OS B", how === "rust" ? "rust" : "sidecar"),
        ]);
      }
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
check("with the switch off and every OS on the Rust session engine, as shipped, the field for older SSH algorithms is offered", (await page.locator('[data-region="legacy-ssh"]').count()) === 1);
check("and a jump server, opened by the Rust session engine, the default, offered with the switch off and off until ticked", (await page.locator('[data-region="jump-server"]').count()) === 1 && !(await page.locator('[data-region="jump-server"] input[type="checkbox"]').isChecked()));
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
  // More at once than the sidecar takes: with every OS on the Rust session
  // engine nothing holds the run to the sidecar's limit, and the form says
  // nothing. (With an OS on the sidecar it does: further down.)
  await atOnce.locator("select").selectOption("16");
  await settle(page);
  const cap = step("options").locator('[data-region="at-once-cap"]');
  check("16 at once with every OS on the Rust session engine carries no note about the sidecar's limit", (await cap.count()) === 0, await cap.textContent().catch(() => ""));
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

  // The collector's retries and pacing, under Advanced: off by default,
  // sent with a run as set, and kept with the project.
  const pace = adv.locator('[data-region="collector-pace"]');
  const paceField = (name) => pace.locator(`[data-field="pace-${name}"]`);
  check("Advanced holds the collector's retries and pacing, four controls under one legend",
    (await pace.count()) === 1 && /Retries and pacing/.test(await pace.locator("legend").textContent()) && (await pace.locator("select").count()) === 4);
  check("each at what a run did before: no retry of a timeout, no gaps, no pause",
    (await paceField("session-retries").inputValue()) === "0" && (await paceField("login-gap").inputValue()) === "0" && (await paceField("jump-gap").inputValue()) === "0" && (await paceField("command-pause").inputValue()) === "0");
  check("with the collector chosen they carry no engine tag", (await pace.locator("[data-engine-tag]").count()) === 0);
  check("the retry's help says a refused login is never sent again with the same credential",
    /never sent again with the same credential/.test((await pace.locator('label:has([data-field="pace-session-retries"])').getAttribute("title")) ?? ""));
  check("the list of what only the collector uses names them", /Retries and pacing under Advanced/.test(await engineNote.locator('[data-engine-list="collector"]').textContent()));
  {
    const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
    await settle(page);
    await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
    await settle(page);
    const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    const plain = sent[sent.length - 1]?.args.input ?? {};
    check("left as they are, a run is sent none of them",
      sent.length === startsBefore + 1 && !("sessionRetries" in plain) && !("loginGapSecs" in plain) && !("jumpGapSecs" in plain) && !("commandPauseMs" in plain), JSON.stringify(plain));
    await st(() => window.__cvStore.getState().setDiscoverRun(null));
    await settle(page);
  }
  await paceField("session-retries").selectOption("2");
  await paceField("login-gap").selectOption("5");
  await paceField("jump-gap").selectOption("2");
  await paceField("command-pause").selectOption("250");
  await settle(page);
  check("the choices read as times", (await paceField("login-gap").locator("option:checked").textContent()) === "5 s" && (await paceField("command-pause").locator("option:checked").textContent()) === "250 ms");
  {
    await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
    await settle(page);
    const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    const set = sent[sent.length - 1]?.args.input ?? {};
    check("set, Discover sends the collector the retries, both gaps and the pause",
      set.sessionRetries === 2 && set.loginGapSecs === 5 && set.jumpGapSecs === 2 && set.commandPauseMs === 250 && set.atOnce === 4 && set.retries === 1, JSON.stringify(set));
    await st(() => window.__cvStore.getState().setDiscoverRun(null));
    await settle(page);
  }
  {
    const kept = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "scanPace").pop()?.args.value ?? null);
    const read = kept ? JSON.parse(kept) : {};
    check("and they are kept with the scan's settings, as numbers alone",
      read.sessionRetries === 2 && read.loginGapSecs === 5 && read.jumpGapSecs === 2 && read.commandPauseMs === 250 && read.concurrency === 4 && Object.values(read).every((v) => typeof v === "number"), String(kept));
  }
  {
    // The Collect form below sends them too.
    const collect = adv.locator('[data-region="collect"]');
    const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await collect.locator('[data-field="collect-targets"]').fill("192.0.2.20");
    await collect.locator("label", { hasText: /^Username/ }).locator("input").first().fill("reader");
    await settle(page);
    await collect.locator("button", { hasText: /^Start collection$/ }).click();
    await settle(page);
    const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection"));
    const fromCollect = sent[sent.length - 1]?.args.input ?? {};
    check("the Collect form's run carries the same retries and pacing",
      sent.length === startsBefore + 1 && fromCollect.targets === "192.0.2.20" && fromCollect.sessionRetries === 2 && fromCollect.loginGapSecs === 5 && fromCollect.jumpGapSecs === 2 && fromCollect.commandPauseMs === 250, JSON.stringify(fromCollect));
    await st(() => window.__cvStore.getState().setCollectionRun({ busy: false, live: [], finished: null }));
    await collect.locator('[data-field="collect-targets"]').fill("");
    await collect.locator("label", { hasText: /^Username/ }).locator("input").first().fill("");
    await settle(page);
  }
  for (const name of ["session-retries", "login-gap", "jump-gap", "command-pause"]) await paceField(name).selectOption("0");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("");
  await settle(page);
  check("put back, nothing of the pace is kept", await page.evaluate(() => { const w = window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "scanPace").pop(); return w !== undefined && (w.args.value === null || w.args.value === undefined); }));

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

// ------------------------------------------------------------- older SSH algorithms, with the collector, whichever session engine

const reopen = async () => {
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Discover$/ }).click();
  await settle(page);
};
const openDiscover = async () => {
  await reopen();
  if (!(await page.locator("details.cv-discover-advanced").evaluate((el) => el.open))) await page.locator("details.cv-discover-advanced summary").click();
  await settle(page);
};
const lastStart = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args.input ?? null);

// As shipped: the switch off, no start-up variable, every OS's catalog
// naming the Rust session engine.
await openDiscover();
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  check("as shipped, a field names the devices offered the older SSH algorithms",
    (await legacy.count()) === 1 && /Offer the older SSH algorithms at once to these devices/.test(await legacy.textContent()), await legacy.textContent().catch(() => ""));
  const said = (await legacy.textContent().catch(() => "")) ?? "";
  check("empty by default", (await legacy.locator("input").inputValue()) === "");
  check("it says a device that agrees on nothing newer is connected to again with the older ones, and that its log says so",
    /agrees on none of the newer SSH algorithms is connected to again with the older ones, and its log says so/.test(said), said);
  check("and that an address named is offered them at once, saving the first refused connection",
    /An address named here is offered the older ones at once, which saves that first refused connection/.test(said), said);
  check("it no longer says the older ones are never chosen without the list", !/never picks them by itself/.test(said) && !/only to the addresses named here/.test(said), said);
  check("it no longer says the list is one engine's alone", (await legacy.locator('[data-hint="legacy-ssh-switch"]').count()) === 0 && !/Only the Rust session engine reads/.test(said) && /Both session engines do the same/.test(said), said);
  check("and says the tick below can forbid the second connection", /unless the tick below forbids it/.test(said), said);
  const forbid = page.locator('[data-region="forbid-older-ssh"]');
  check("beside it, a tick forbids a second connection with the older algorithms, off by default",
    (await forbid.count()) === 1 && /Never connect a second time with the older SSH algorithms/.test(await forbid.textContent()) && !(await forbid.locator("input").isChecked()), await forbid.textContent().catch(() => ""));
  check("its title says what it does, and that a device named is still offered them",
    /is not connected to a second time with the older ones/.test((await forbid.getAttribute("title")) ?? "") && /still offered them at once/.test((await forbid.getAttribute("title")) ?? ""), (await forbid.getAttribute("title")) ?? "");
  await legacy.locator("input").fill("192.0.2.12, 192.0.2.13");
  check("it takes addresses", (await legacy.locator("input").inputValue()) === "192.0.2.12, 192.0.2.13");
  await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").fill("192.0.2.10");
  await step("logins").locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await step("logins").locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const after = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  const input = await lastStart();
  check("with the switch off, Discover sends the addresses named, and no run engine or jump server",
    after === before + 1 && JSON.stringify(input?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]) && !("sessionEngineOverride" in (input ?? {})) && !("jumpServer" in (input ?? {})), JSON.stringify(input));
  check("and, the tick left alone, that the second connection is not forbidden", input?.forbidOlderSsh === false, JSON.stringify(input?.forbidOlderSsh));
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await settle(page);
  await forbid.locator("input").check();
  await settle(page);
  check("ticked, it is kept with the scan's settings", await page.evaluate(() => window.__calls.some((c) => c.cmd === "set_setting" && c.args.key === "scanForbidOlderSsh" && c.args.value === "true")));
  const again = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await form.locator(".cv-discover-run button", { hasText: /^Discover$/ }).click();
  await settle(page);
  const forbidden = await lastStart();
  check("and Discover sends it with the run, the addresses named still named",
    (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === again + 1 && forbidden?.forbidOlderSsh === true && JSON.stringify(forbidden?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]), JSON.stringify(forbidden));
  await st(() => window.__cvStore.getState().setDiscoverRun(null));
  await settle(page);
  // The Collect form under Advanced collects with the same engines, so the
  // tick and the addresses hold for its runs too.
  {
    const collect = page.locator('[data-region="collect"]');
    await collect.locator('[data-field="collect-targets"]').fill("192.0.2.20");
    await collect.locator("label", { hasText: "Username" }).locator("input").fill("reader");
    await collect.getByRole("button", { name: "Preview plan" }).click();
    await settle(page);
    const fromCollect = await lastStart();
    check("the Collect form's runs carry the tick and the addresses as well", fromCollect?.planOnly === true && fromCollect?.forbidOlderSsh === true && JSON.stringify(fromCollect?.legacySshHosts) === JSON.stringify(["192.0.2.12", "192.0.2.13"]), JSON.stringify(fromCollect));
    await st(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
    await settle(page);
  }
  await forbid.locator("input").uncheck();
  await settle(page);
  check("unticked, nothing of it is kept", await page.evaluate(() => { const w = window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "scanForbidOlderSsh").pop(); return w !== undefined && (w.args.value === null || w.args.value === undefined); }));
  await page.locator('[data-field="discover-engine"]').selectOption("classic");
  await settle(page);
  check("and neither is shown for the classic crawler", (await page.locator('[data-region="legacy-ssh"]').count()) === 0 && (await page.locator('[data-region="forbid-older-ssh"]').count()) === 0);
  await page.locator('[data-field="discover-engine"]').selectOption("collector");
  await settle(page);
}

// One OS on the Python sidecar, the switch still off: the field stays,
// since both engines read it; the sidecar's limit on how many at once
// applies again.
await st(() => localStorage.setItem("harness.catalogEngines", "mixed"));
await openDiscover();
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  check("with one OS on the sidecar the field is still offered", (await legacy.count()) === 1);
  check("and says nothing of one engine reading the list alone", (await legacy.locator('[data-hint="legacy-ssh-switch"]').count()) === 0 && !/Only the Rust session engine/.test((await legacy.textContent()) ?? ""));
  const atOnce = step("options").locator("label", { hasText: "At once" });
  await atOnce.locator("select").selectOption("16");
  await settle(page);
  const cap = step("options").locator('[data-region="at-once-cap"]');
  check("16 at once with the collector says it takes at most 8 while an OS goes through the sidecar", (await cap.count()) === 1 && /at most 8/.test(await cap.textContent()), await cap.textContent().catch(() => ""));
  await atOnce.locator("select").selectOption("4");
  await settle(page);
}

// No OS on the Rust engine and the switch off: the Python sidecar reads
// the list and the tick as the Rust engine does, so both are still offered.
await st(() => localStorage.setItem("harness.catalogEngines", "sidecar"));
await openDiscover();
check("with every OS on the Python sidecar and the switch off, the field and the tick for older SSH algorithms are offered all the same",
  (await page.locator('[data-region="legacy-ssh"]').count()) === 1 && (await page.locator('[data-region="forbid-older-ssh"]').count()) === 1);

// ------------------------------------------------------------- the session engine for one run

// The Settings switch on, every OS still on the sidecar: the field for
// older SSH algorithms is offered as before and its addresses sent.
await st(() => localStorage.setItem("harness.switch", "on"));
await openDiscover();
{
  const legacy = page.locator('[data-region="legacy-ssh"]');
  check("with the switch on in Settings, the field for older SSH algorithms is offered though no OS is on the Rust engine yet", (await legacy.count()) === 1, String(await legacy.count()));
  if (await legacy.count()) await legacy.locator("input").fill("192.0.2.12 192.0.2.13");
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
    // The jump server: offered whatever the switch, off until ticked, its
    // login a saved one of its own.
    const jumpRegion = page.locator('[data-region="jump-server"]');
    check("with the switch on, a jump server is still offered, off by default", (await jumpRegion.count()) === 1 && !(await jumpRegion.locator('input[type="checkbox"]').isChecked()));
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
check("with the switch off again and no OS on the Rust engine, no run engine; the older SSH field stays", (await page.locator('[data-field="run-session-engine"]').count()) === 0 && (await page.locator('[data-region="legacy-ssh"]').count()) === 1);
check("and the jump server still offered", (await page.locator('[data-region="jump-server"]').count()) === 1);
await st(() => localStorage.removeItem("harness.catalogEngines"));

// ------------------------------------------------------------- the pace a project kept

// A project whose runs were paced opens with that pace, at once, Give up
// after and Retries included.
await st(() => localStorage.setItem("harness.scanPace", JSON.stringify({ concurrency: 8, perHostTimeoutSecs: 600, retries: 3, sessionRetries: 1, loginGapSecs: 10, jumpGapSecs: 5, commandPauseMs: 500 })));
await openDiscover();
{
  const pace = page.locator('[data-region="collector-pace"]');
  const value = (name) => pace.locator(`[data-field="pace-${name}"]`).inputValue();
  check("a kept pace comes back in Advanced",
    (await value("session-retries")) === "1" && (await value("login-gap")) === "10" && (await value("jump-gap")) === "5" && (await value("command-pause")) === "500",
    JSON.stringify([await value("session-retries"), await value("login-gap"), await value("jump-gap"), await value("command-pause")]));
  check("and in the run's options above",
    (await step("options").locator("label", { hasText: "At once" }).locator("select").inputValue()) === "8"
    && (await step("options").locator("label", { hasText: "Give up after" }).locator("select").inputValue()) === "600"
    && (await step("options").locator("label", { hasText: "Retries" }).locator("select").inputValue()) === "3");
}
await st(() => localStorage.removeItem("harness.scanPace"));

// ------------------------------------------------------------- the subnets a crawl stays inside, and the public ranges among them

// A range remembered from an earlier scan is kept as it was, public or
// not, and its row says what listing it does.
await st(() => localStorage.setItem("harness.scanSubnets", "10.20.0.0/24,203.0.113.0/24"));
await reopen();
{
  const rows = step("seeds").locator(".cv-subnets .cv-subnet-row");
  const values = () => rows.locator("input.cv-input").evaluateAll((els) => els.map((e) => e.value));
  const noteOf = async (i) => ((await rows.nth(i).locator('[data-note="subnet"]').count()) ? (await rows.nth(i).locator('[data-note="subnet"]').textContent()) : null);
  check("a remembered scan's subnets are all restored, the public one included", JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24", "203.0.113.0/24"]), JSON.stringify(await values()));
  check("the private row carries no note", (await noteOf(0)) === null, String(await noteOf(0)));
  check("the public row says a neighbour there is logged in to only because it is listed, and a scan's answer is not", /Public range: a neighbour here is logged in to only because it is listed\. An address that only answered a scan of it is not/.test((await noteOf(1)) ?? ""), String(await noteOf(1)));
  check("and is not marked as a mistake", (await rows.nth(1).locator(".cv-subnet-problem").count()) === 0 && (await rows.nth(1).locator("input.is-bad").count()) === 0);
}
await st(() => localStorage.removeItem("harness.scanSubnets"));
await reopen();
{
  // The project gains an edge firewall with a private inside and public WAN ports.
  await st((node) => window.__cvStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, i) => (i === 0 ? { ...p, nodes: [...p.nodes, node] } : p)) } })), edgeFirewall);
  await settle(page);
  const rows = step("seeds").locator(".cv-subnets .cv-subnet-row");
  const values = () => rows.locator("input.cv-input").evaluateAll((els) => els.map((e) => e.value).filter(Boolean));
  await step("seeds").locator("button.cv-fill-from-project").click();
  await settle(page);
  check("Fill from this project puts the firewall in the seeds", /10\.20\.0\.1/.test(await step("seeds").locator("label", { hasText: "Seed devices" }).locator("input").inputValue()));
  check("and only its private subnet in the limits", JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24"]), JSON.stringify(await values()));
  const status = (await st(() => window.__cvStore.getState().statusMessage)) ?? "";
  check("it says how many public ranges it left out, which, and that one can be typed",
    /Left out 2 public ranges \(198\.51\.100\.0\/22, 203\.0\.113\.0\/24\)/.test(status) && /type one under Stay inside these subnets/.test(status), status);
  check("with no note under a private row", (await step("seeds").locator('.cv-subnets [data-note="subnet"]').count()) === 0);
  // One typed by hand stays, valid, with the note.
  await step("seeds").locator(".cv-subnets button", { hasText: /^Add subnet$/ }).click();
  await rows.last().locator("input.cv-input").fill("203.0.113.0/24");
  await settle(page);
  check("a public range typed by hand is kept", JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24", "203.0.113.0/24"]), JSON.stringify(await values()));
  check("valid, and saying devices there are logged in to only because it is listed",
    (await rows.last().locator(".cv-subnet-problem").count()) === 0 && /only because it is listed/.test(await rows.last().locator('[data-note="subnet"]').textContent().catch(() => "")));
  await step("seeds").locator("button.cv-fill-from-project").click();
  await settle(page);
  const again = (await st(() => window.__cvStore.getState().statusMessage)) ?? "";
  check("filling again leaves it there and reports only the range still left out",
    JSON.stringify(await values()) === JSON.stringify(["10.20.0.0/24", "203.0.113.0/24"]) && /Left out 1 public range \(198\.51\.100\.0\/22\)/.test(again), again);
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall discover-mode checks passed");
