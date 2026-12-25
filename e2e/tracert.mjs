// The Tracert tab — a traceroute run now, from this machine or by a
// device, its hops named by the crawled device that answered, and a page
// drawn from it the way Path-Trace draws a calculated path, and the hops
// saved as CSV, a reverse name never starting a formula. And Traceroute on a
// device's right-click menu, which opens this tab with the device's checked
// address and runs from this machine. Stubbed backend.
// Invented names and documentation addresses.
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "tracert", name: "Tracert", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  // One drawn device with a main check, for its menu's Traceroute.
  document: {
    nodes: [{ id: "srv", type: "device", position: { x: 300, y: 260 }, width: 76, height: 76,
      data: { label: "SRV", deviceType: "server", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } }],
    edges: [],
    probes: [{ id: "pr1", projectId: "tracert", objectKind: "node", objectId: "srv", name: "Ping", kind: "icmp", target: "203.0.113.20", intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, enabled: true, maintenance: false, isPrimary: true }],
    canvas: {},
  },
};
const crawl = {
  devices: [
    { hostname: "EDGE", address: "192.0.2.1", addresses: [{ ip: "192.0.2.1", interface: "Gi0/0", isManagement: true }], probeTarget: "192.0.2.1", class: "router", hops: 0, reachedBy: "ssh", neighbors: [], attached: [], routes: [] },
    { hostname: "CORE", address: "192.0.2.2", addresses: [{ ip: "192.0.2.2", interface: "Gi0/1", isManagement: true }], probeTarget: "192.0.2.2", class: "router", hops: 1, reachedBy: "ssh", neighbors: [], attached: [], routes: [] },
  ],
  failures: [], notVisited: [], cancelled: false,
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p, c }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__calls = [];
  // Events to the page, as the backend emits them.
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      // The newest run is a collection run's, which reached its devices on port 2222.
      if (cmd === "list_crawl_runs") return Promise.resolve([{ id: "topo-col-1", takenAt: 1756000000000, seed: "192.0.2.1", devices: 2 }]);
      if (cmd === "list_collection_runs") return Promise.resolve([
        { id: "col-1", projectId: p.meta.id, seed: "192.0.2.1", startedMs: 1756000000000, finishedMs: 1756000009000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 2, failed: 0, scope: { targets: "192.0.2.1", port: 2222, maxHops: 2, maxDevices: 50, subnets: [] } },
      ]);
      if (cmd === "unlock_vault") { window.__vaultLocked = false; return Promise.resolve(); }
      if (cmd === "remember_vault_key") { window.__kept = true; return Promise.resolve(); }
      if (cmd === "forget_vault_key") { window.__kept = false; return Promise.resolve(); }
      // As the backend refuses a kept login while the vault is shut.
      if (cmd === "traceroute_from_device" && window.__vaultLocked) return Promise.reject("The vault is locked — unlock it before using a saved credential.");
      if (cmd === "crawl_run_result") return Promise.resolve(c);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t1", path: `/nowhere/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve();
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: !window.__vaultLocked, credentials: 1, minimumPassphrase: 12, keptInKeychain: !!window.__kept });
      if (cmd === "list_credentials") return Promise.resolve([{ id: "cred-ssh", label: "reader", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false }]);
      // A target nothing answers at, whose trace waits until it is let go.
      if (cmd === "traceroute_now" && ["203.0.113.200", "www.example.net"].includes(args.target)) return new Promise((resolve) => { window.__finishHere = resolve; });
      if (cmd === "traceroute_now") return Promise.resolve({ target: args.target, complete: true, hops: [
        { hop: 1, probes: [{ host: "192.0.2.1", rtt_ms: 1.2 }, { host: "192.0.2.1", rtt_ms: 1.0 }] },
        { hop: 2, probes: [{ host: null, rtt_ms: null }] },
        { hop: 3, probes: [{ host: "198.51.100.7", rtt_ms: 5 }] },
        // A reverse name a resolver handed back that a spreadsheet would run.
        ...(args.target === "203.0.113.9" ? [{ hop: 4, probes: [{ host: "=evil.example (203.0.113.9)", rtt_ms: 7 }] }] : []),
      ] });
      // A slow device — its answer waits until the page is told to give it.
      if (cmd === "traceroute_from_device" && args.target === "198.51.100.99") return new Promise((resolve) => { window.__finishTrace = resolve; });
      if (cmd === "traceroute_from_device") return Promise.resolve({ platform: "Cisco IOS / IOS-XE", command: `traceroute ${args.target}`, complete: true, elapsedMs: 900, hops: [
        { ttl: 1, address: "192.0.2.2", rttsMs: [2, 2] },
        { ttl: 2, address: "198.51.100.7", rttsMs: [6] },
      ] });
      return Promise.resolve([]);
    },
  };
}, { p: project, c: crawl });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Tracert" }).click();
await settle(page);

const panel = page.locator('[data-region="tracert"]');
const field = (label) => panel.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input, select").first();
const rows = () => panel.locator('[data-region="tracert-hops"] tbody tr');

check("the tab is there and offers this machine and the run's devices as the source",
  JSON.stringify(await field("From").locator("option").allInnerTexts()) === JSON.stringify(["This machine", "EDGE", "CORE"]),
  JSON.stringify(await field("From").locator("option").allInnerTexts()));

// ------------------------------------------------- from this machine
await field("To").fill("198.51.100.7");
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
check("a trace from this machine asks the backend and lists every hop, silent ones included",
  (await rows().count()) === 3 && (await page.evaluate(() => window.__calls.some((c) => c.cmd === "traceroute_now" && c.args.target === "198.51.100.7"))),
  String(await rows().count()));

// ------------------------------------------------- saved as CSV
await panel.locator('[data-action="tracert-csv"]').click();
await settle(page);
{
  const target = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "pick_export_target").at(-1)?.args);
  const written = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args);
  const csv = written ? Buffer.from(written.contentsB64, "base64").toString("utf8") : "";
  const lines = csv.split("\r\n");
  check("the hops save as CSV through the save dialog, named for the target",
    target?.filename === "tracert-tracert-198-51-100-7.csv" && written?.token === "t1", JSON.stringify(target));
  check("a row a router, the device it belongs to, silent hops as silent",
    lines[0] === "Hop,Address,RTT ms,Device,Changed" && /^1,192\.0\.2\.1,1\.2 1,EDGE,$/.test(lines[1] ?? "") && lines[2] === "2,*,*,,", csv);
  check("and it says where it went", /Saved to \/nowhere\/tracert-tracert-198-51-100-7\.csv/.test(await panel.textContent()));
}
// The trace outlives the tab. Away to another tab and back, the hops are still there.
await page.locator(".cv-panel .cv-tabs button", { hasText: "Path check" }).click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Tracert" }).click();
await settle(page);
check("a finished trace is still shown after a tab change", (await rows().count()) === 3 && /Run from this machine/.test(await panel.textContent()), String(await rows().count()));
const first = (await rows().nth(0).allInnerTexts()).join(" ");
check("a hop that answered from a crawled device is named by it", /192\.0\.2\.1/.test(first) && /EDGE/.test(first), first);
check("and the second run says the path is the same",
  /First trace to this target/.test(await panel.textContent()));

check("a trace that got there says the target answered, and at which hop",
  /198\.51\.100\.7 answered, at hop 3\./.test(await panel.locator('[data-hint="tracert-verdict"]').textContent().catch(() => "")));

// ------------------------------------------------- from here to a target that never answers
{
  const answered = await rows().count();
  await field("To").fill("203.0.113.200");
  await panel.locator("button", { hasText: "Run tracert" }).click();
  await settle(page);
  check("a new trace takes the last one's hops off the screen", answered > 0 && (await rows().count()) === 0, String(await rows().count()));
  await page.evaluate(() => window.__cvStore.getState().setJobs([{ id: 77, kind: "trace-here", state: "running", phase: "Tracing to 203.0.113.200", done: 0, total: null, startedMs: Date.now() }]));
  await settle(page);
  const stopHere = panel.locator('[data-action="tracert-stop"]');
  check("a trace from this machine has a Stop, as a device's has", (await stopHere.count()) === 1 && !(await stopHere.isDisabled()));
  await stopHere.click();
  await settle(page);
  check("which ends it by its job", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "job_cancel").at(-1)?.args?.id)) === 77);
  await page.evaluate(() => { window.__cvStore.getState().setJobs([]); window.__finishHere({ target: "203.0.113.200", complete: false, stopped: true, address: "203.0.113.200", hops: [{ hop: 1, probes: [{ host: "192.0.2.1", rtt_ms: 1 }] }] }); });
  await settle(page);
  check("stopped, it keeps the hop it had and says it was stopped, not that the target is silent",
    (await rows().count()) === 1 && /Stopped\./.test(await panel.textContent()) && (await panel.locator('[data-hint="tracert-verdict"]').count()) === 0, (await panel.textContent()).slice(0, 300));
  await panel.locator("button", { hasText: "Run tracert" }).click();
  await settle(page);
  await page.evaluate(() => window.__finishHere({ target: "203.0.113.200", complete: true, hops: [{ hop: 1, probes: [{ host: "192.0.2.1", rtt_ms: 1 }] }, ...Array.from({ length: 29 }, (_, i) => ({ hop: i + 2, probes: [{ host: null, rtt_ms: null }] }))] }));
  await settle(page);
  const verdict = (await panel.locator('[data-hint="tracert-verdict"]').textContent().catch(() => "")) ?? "";
  check("a target that never answered is said to be silent, with the last hop that did answer",
    /203\.0\.113\.200 did not answer\. The last answer came from EDGE \(192\.0\.2\.1\), at hop 1; the 29 hops after it were silent\./.test(verdict), verdict);

  check("hops the stopped trace before it never came to are not a change of the path",
    !/The path changed/.test(await panel.textContent()) && (await panel.locator("tr.cv-tr-changed").count()) === 0
      && /The last trace was cut short after hop 1/.test(await panel.textContent()), (await panel.textContent()).slice(0, 600));

  // Stopped while nothing had answered: there is no hop below to vouch for.
  await field("To").fill("203.0.113.200");
  await panel.locator("button", { hasText: "Run tracert" }).click();
  await settle(page);
  await page.evaluate(() => window.__finishHere({ target: "203.0.113.200", complete: false, stopped: true, address: "203.0.113.200", hops: Array.from({ length: 11 }, (_, i) => ({ hop: i + 1, probes: [{ host: null, rtt_ms: null }] })) }));
  await settle(page);
  const silentStop = (await panel.locator('[data-hint="tracert-cut"]').textContent().catch(() => "")) ?? "";
  check("stopped with no hop answering, it says that and not that the hops below are real", /^Stopped\. No hop had answered by then/.test(silentStop) && !/are real/.test(silentStop), silentStop);

  // To a name, ended from the job strip after three routers: the last of
  // them is not the name, and it was stopped, not out of time.
  const verdictNow = async () => (await panel.locator('[data-hint="tracert-verdict"]').textContent({ timeout: 500 }).catch(() => "")) ?? "";
  const routers = ["192.0.2.1", "192.0.2.5", "198.51.100.7"].map((host, i) => ({ hop: i + 1, probes: [{ host, rtt_ms: 2 }] }));
  await field("To").fill("www.example.net");
  await panel.locator("button", { hasText: "Run tracert" }).click();
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().setJobs([{ id: 78, kind: "trace-here", state: "running", phase: "Tracing to www.example.net", done: 0, total: null, startedMs: Date.now() }]));
  await settle(page);
  await page.locator('.cv-job[data-kind="trace-here"] button', { hasText: /Cancel/ }).first().click();
  await settle(page);
  check("the job strip's Cancel ends a trace from this machine", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "job_cancel").at(-1)?.args?.id)) === 78);
  await page.evaluate((hops) => { window.__cvStore.getState().setJobs([]); window.__finishHere({ target: "www.example.net", complete: false, stopped: true, address: "203.0.113.80", hops }); }, routers);
  await settle(page);
  check("ended there it says it was stopped, not cut at its time limit", (await rows().count()) === 3 && /Stopped\./.test(await panel.textContent()) && !/time limit/.test(await panel.textContent()), (await panel.textContent()).slice(-400));
  check("and never that the name answered, where the last hop was a router on the way", (await verdictNow()) === "", await verdictNow());
  for (const [address, want, what] of [
    ["198.51.100.7", /www\.example\.net answered, at hop 3\./, "a name answered where the address it stands for did"],
    ["203.0.113.80", /www\.example\.net did not answer\. The last answer came from CORE|www\.example\.net did not answer\. The last answer came from 198\.51\.100\.7/, "and did not where another device's answer ended the trace"],
    [null, /The last answer came from .*198\.51\.100\.7.*, at hop 3\. Which address www\.example\.net stands for is not known/, "with no address known, only the last answer is told"],
  ]) {
    await panel.locator("button", { hasText: "Run tracert" }).click();
    await settle(page);
    await page.evaluate(([hops, address]) => window.__finishHere({ target: "www.example.net", complete: true, stopped: false, address, hops }), [routers, address]);
    await settle(page);
    check(what, want.test(await verdictNow()), await verdictNow());
  }
  await field("To").fill("198.51.100.7");
  await panel.locator("button", { hasText: "Run tracert" }).click();
  await settle(page);
}

// ------------------------------------------------- a page from it
const pagesBefore = await page.evaluate(() => window.__cvStore.getState().doc.pages.length);
await panel.locator("button", { hasText: "Create application path page" }).click();
await settle(page);
const pages = await page.evaluate(() => window.__cvStore.getState().doc.pages.map((p) => ({ name: p.name, nodes: p.nodes.length, edges: p.edges.length })));
const made = pages[pages.length - 1];
check("Create application path page draws the measured hops on a page of their own",
  pages.length === pagesBefore + 1 && /Tracert 198\.51\.100\.7/.test(made.name) && made.nodes === 5 && made.edges === 4,
  JSON.stringify(made));
const labels = await page.evaluate(() => window.__cvStore.getState().doc.pages.at(-1).nodes.map((n) => n.data.label));
check("with the source, each hop by its device or address, the silent hop as silent, and the destination",
  JSON.stringify(labels) === JSON.stringify(["This machine", "EDGE", "* (hop 2)", "198.51.100.7", "198.51.100.7"]), JSON.stringify(labels));

// ------------------------------------------------- from a device
await page.locator(".cv-panel .cv-tabs button", { hasText: "Tracert" }).click();
await settle(page);
// With the vault locked, the login cannot be chosen: the form says so
// where the login is chosen and opens the vault there.
await page.evaluate(() => { window.__vaultLocked = true; window.__cvStore.getState().bumpVault(); });
await settle(page);
await field("From").selectOption({ label: "EDGE" });
await settle(page);
const unlock = panel.locator('[data-action="unlock-vault"]');
check("a locked vault is offered to be opened beside the login it keeps", (await unlock.count()) === 1 && (await panel.locator("select").nth(1).isDisabled()), String(await unlock.count()));
// Run with the vault shut is refused, in the backend's own words.
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
check("a trace with the vault locked says that it is", /The vault is locked/.test(await panel.locator(".cv-problem").allInnerTexts().then((a) => a.join(" "))));
await unlock.click();
// This computer does not keep the vault's key, and opening the vault once
// is no reason for it to begin.
const byItself = panel.getByLabel("Open the vault by itself on this computer");
check("the tick to open the vault by itself starts off where this computer does not keep the key", (await byItself.count()) === 1 && !(await byItself.isChecked()));
await panel.locator('input[type="password"]').fill("an-example-passphrase");
await panel.locator('input[type="password"]').press("Enter");
await settle(page);
check("and once it is open the login can be chosen there", (await unlock.count()) === 0 && !(await panel.locator("select").nth(1).isDisabled())
  && (await page.evaluate(() => window.__calls.some((c) => c.cmd === "unlock_vault" && c.args.passphrase === "an-example-passphrase"))));
check("an ordinary unlock leaves the key off this computer", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "remember_vault_key").length)) === 0);
check("and what said the vault was locked is gone once it is open", await until(() => panel.locator(".cv-problem").count(), (n) => n === 0) === 0, (await panel.locator(".cv-problem").allInnerTexts()).join(" "));
// Where the key is kept, the tick says so, and taking it off lets go of it.
{
  const lockAgain = async () => {
    await page.evaluate(() => { window.__vaultLocked = true; window.__cvStore.getState().bumpVault(); });
    await settle(page);
    await unlock.click();
  };
  await page.evaluate(() => { window.__kept = true; });
  await lockAgain();
  check("it starts on where this computer keeps the key", await byItself.isChecked());
  await byItself.click();
  await panel.locator('input[type="password"]').fill("an-example-passphrase");
  await panel.locator("button", { hasText: /^Unlock and / }).click();
  await settle(page);
  check("and taken off there, the kept key goes", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "forget_vault_key").length)) === 1 && !(await page.evaluate(() => window.__kept)));
  await lockAgain();
  check("so the next unlock starts with it off", !(await byItself.isChecked()));
  await byItself.click();
  await panel.locator('input[type="password"]').fill("an-example-passphrase");
  await panel.locator("button", { hasText: /^Unlock and / }).click();
  await settle(page);
  check("and ticked there the key is kept", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "remember_vault_key").length)) === 1);
}
check("the project's one login is the one offered", (await panel.locator("select").nth(1).inputValue()) === "cred-ssh", await panel.locator("select").nth(1).inputValue());
// None chosen, a trace is refused; the refusal goes when a login is chosen.
await panel.locator("select").nth(1).selectOption("");
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
check("with none chosen it says to choose one", /Choose a saved SSH credential for EDGE/.test(await panel.textContent()));
await panel.locator("select").nth(1).selectOption("cred-ssh");
await settle(page);
check("which goes as soon as one is", !/Choose a saved SSH credential/.test(await panel.textContent()));
const portField = panel.locator('[data-field="tracert-port"]');
check("the device's port is the one its last run reached it on, unless one is typed", (await portField.count()) === 1 && (await portField.getAttribute("placeholder")) === "2222", String(await portField.getAttribute("placeholder")));
await panel.locator("select").nth(1).selectOption("cred-ssh");
check("the chosen login says the project's other saved logins are tried after it",
  /every other saved login of this project is tried/.test((await panel.locator('[data-hint="others-tried"]').allInnerTexts()).join(" ")));
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
const asked = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "traceroute_from_device").at(-1)?.args);
check("a trace from a device runs on the device, by its address and the port its run used, with the chosen login",
  asked?.device === "192.0.2.1" && asked?.port === 2222 && asked?.credentialId === "cred-ssh" && asked?.target === "198.51.100.7" && (await rows().count()) === 2,
  JSON.stringify(asked) + " rows=" + (await rows().count()));
// Left and come back to, the tab is as it was: its source with its hops.
await page.locator(".cv-panel .cv-tabs button", { hasText: "Path check" }).click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Tracert" }).click();
await settle(page);
check("the source is still the device whose hops are shown", (await field("From").inputValue()) === "EDGE" && (await rows().count()) === 2, `${await field("From").inputValue()}, ${await rows().count()} row(s)`);
check("and says what ran", /ran `traceroute 198\.51\.100\.7`/.test(await panel.textContent()));
check("naming the hop that answered from CORE", /CORE/.test((await rows().nth(0).allInnerTexts()).join(" ")));
await panel.locator('[data-field="tracert-port"]').fill("2200");
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
check("a port typed is the one dialled", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "traceroute_from_device").at(-1)?.args?.port)) === 2200);
await panel.locator('[data-field="tracert-port"]').fill("");

// ------------------------------------------------- a slow device
await panel.locator(".cv-field", { has: page.locator('span:text-is("To")') }).locator("input").fill("198.51.100.99");
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
// The count goes up on the clock, once a second: wait for it to have.
// The button is the trace's Stop while it runs, counting the seconds.
const counting = await until(() => panel.locator('[data-action="tracert-stop"]').textContent(), (t) => /Stop \([1-9] s\)/.test(t));
check("while a device traces, the button is its Stop and counts the seconds", /Stop \([1-9] s\)/.test(counting ?? ""), counting);
check("and no second trace can be started meanwhile", (await panel.locator("button", { hasText: "Run tracert" }).count()) === 0);
check("and says a device's trace can take minutes", (await panel.locator('[data-region="tracert-live"]').count()) === 1);
await page.evaluate(() => window.__cvEmit("corelens://tracert", { device: "192.0.2.1", target: "198.51.100.99", elapsedMs: 4000, hops: [
  { ttl: 1, address: "192.0.2.2", rttsMs: [2] },
  { ttl: 2, address: "203.0.113.1", rttsMs: [11] },
] }));
await settle(page);
check("the hops appear as the device prints them", (await rows().count()) === 2, "rows=" + (await rows().count()));
await page.evaluate(() => window.__finishTrace({ platform: "Cisco IOS / IOS-XE", command: "traceroute 198.51.100.99", complete: false, elapsedMs: 180000, hops: [
  { ttl: 1, address: "192.0.2.2", rttsMs: [2] },
  { ttl: 2, address: "203.0.113.1", rttsMs: [11] },
  { ttl: 3, address: null, rttsMs: [] },
] }));
await settle(page);
check("a trace stopped at the limit keeps its hops and says it was cut short",
  (await rows().count()) === 3 && /Cut short/.test(await panel.textContent()) && (await panel.locator('[data-region="tracert-live"]').count()) === 0,
  "rows=" + (await rows().count()));

// ------------------------------------------------- a slow device, stopped
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
await page.evaluate(() => window.__cvStore.getState().setJobs([{ id: 90, kind: "traceroute", state: "running", phase: "Tracing to 198.51.100.99", done: 0, total: null, startedMs: Date.now() }]));
await settle(page);
await panel.locator('[data-action="tracert-stop"]').click();
await settle(page);
check("Stop cancels the device's trace by its job",
  (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "job_cancel").at(-1)?.args?.id)) === 90);
await page.evaluate(() => window.__cvStore.getState().setJobs([]));
await page.evaluate(() => window.__finishTrace({ platform: "Cisco IOS / IOS-XE", command: "traceroute 198.51.100.99", complete: false, stopped: true, elapsedMs: 3000, hops: [
  { ttl: 1, address: "192.0.2.2", rttsMs: [2] },
] }));
await settle(page);
check("a trace ended by Stop keeps its hops and says it was stopped, not that it ran out of time",
  (await rows().count()) === 1 && /Stopped\. The hops below are real/.test(await panel.textContent()) && !/Cut short/.test(await panel.textContent()),
  (await panel.locator('[data-hint="tracert-cut"]').textContent().catch(() => "none")));

// ------------------------------------------------- a hostile reverse name
await field("From").selectOption({ label: "This machine" });
await panel.locator(".cv-field", { has: page.locator('span:text-is("To")') }).locator("input").fill("203.0.113.9");
await panel.locator("button", { hasText: "Run tracert" }).click();
await settle(page);
await panel.locator('[data-action="tracert-csv"]').click();
await settle(page);
{
  const written = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args);
  const lines = (written ? Buffer.from(written.contentsB64, "base64").toString("utf8") : "").split("\r\n");
  check("a reverse name that would be a formula is written as text", lines[4]?.startsWith("4,'=evil.example (203.0.113.9),"), lines.join(" | "));
}

// ------------------------------------------------- from a device's menu
// Traceroute on a device is this tab's trace: the tab opens with the
// address the device's main check watches, and the trace runs from this
// machine. Nothing is drawn over the diagram.
{
  const traced = (target) => page.evaluate((t) => window.__calls.filter((c) => c.cmd === "traceroute_now" && c.args.target === t).length, target);
  const fromDevice = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "traceroute_from_device").length);
  const item = () => page.locator(".cv-menu button", { hasText: "Traceroute" });
  const openMenu = async () => {
    // The whole sheet in view, so the device is under the pointer wherever
    // the view was left.
    await page.locator('[data-region="fit-view"]').click();
    await settle(page);
    await page.locator('.react-flow__node[data-id="srv"]').click({ button: "right" });
    await settle(page);
  };
  const choose = async () => {
    await openMenu();
    await item().click();
    await settle(page);
  };
  // Back on the page the device is drawn on, with another tab in front.
  await page.evaluate(() => { const s = window.__cvStore.getState(); s.setActivePage(s.doc.pages[0].id); });
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Path check" }).click();
  await settle(page);
  await openMenu();
  check("the device's menu offers Traceroute", (await item().count()) === 1, JSON.stringify(await page.locator(".cv-menu button").allInnerTexts()));
  await item().click();
  await settle(page);
  check("Traceroute on a device opens the Tracert tab", (await page.evaluate(() => window.__cvStore.getState().dockTab)) === "tracert" && (await panel.count()) === 1);
  check("with the address its main check watches as the destination", (await field("To").inputValue()) === "203.0.113.20", await field("To").inputValue());
  check("and runs the trace from this machine", (await traced("203.0.113.20")) === 1 && (await rows().count()) === 3 && /Run from this machine/.test(await panel.textContent()),
    `${await traced("203.0.113.20")} call(s), ${await rows().count()} row(s)`);
  check("the request is taken once", (await page.evaluate(() => window.__cvStore.getState().tracertRequest)) === null);
  check("the destination typed for the path tools is left as it was",
    (await page.evaluate(() => window.__cvStore.getState().pathQuestion.to)) === "203.0.113.9",
    await page.evaluate(() => window.__cvStore.getState().pathQuestion.to));
  check("nothing is drawn over the diagram for it", (await page.locator(".cv-help-scrim, .cv-tr-card").count()) === 0);

  // With a device chosen under From, the menu's trace is still from here.
  const before = await fromDevice();
  await field("From").selectOption({ label: "EDGE" });
  await settle(page);
  await choose();
  check("asked again with a device chosen under From, it still runs from this machine",
    (await traced("203.0.113.20")) === 2 && (await fromDevice()) === before && (await field("From").inputValue()) === "machine",
    `${await traced("203.0.113.20")} call(s) from here, ${(await fromDevice()) - before} from a device, From=${await field("From").inputValue()}`);
  check("and says the path is the same as the last trace to it", /Same path as the last trace to this target/.test(await panel.textContent()));

  // Asked for while a device's trace is still running: that trace is left
  // alone, the line under the form says the next one waits, and it runs
  // once the first has ended.
  await field("From").selectOption({ label: "EDGE" });
  await panel.locator("select").nth(1).selectOption("cred-ssh");
  await field("To").fill("198.51.100.99");
  await panel.locator("button", { hasText: "Run tracert" }).click();
  await settle(page);
  const hereBefore = await traced("203.0.113.20");
  await choose();
  check("asked while a trace runs, no second trace starts",
    (await traced("203.0.113.20")) === hereBefore && (await panel.locator('[data-region="tracert-live"]').count()) === 1,
    `${(await traced("203.0.113.20")) - hereBefore} new call(s)`);
  check("the running trace's From and To are left as they are",
    (await field("From").inputValue()) === "EDGE" && (await field("To").inputValue()) === "198.51.100.99",
    `From=${await field("From").inputValue()} To=${await field("To").inputValue()}`);
  check("and the line under the form says the trace to the device waits for it",
    /The trace to 203\.0\.113\.20 from this machine starts when it ends/.test(await panel.locator('[data-region="tracert-queued"]').textContent().catch(() => "")));
  check("the request is kept until then", (await page.evaluate(() => window.__cvStore.getState().tracertRequest)) === "203.0.113.20");

  // The device's trace is a job: in the job strip with its Cancel, and the
  // Tracert button's Stop ends it by the same id.
  await page.evaluate(() => window.__cvStore.getState().setJobs([{ id: 91, kind: "traceroute", state: "running", phase: "Tracing to 198.51.100.99", done: 1, total: null, startedMs: Date.now() - 4000 }]));
  await settle(page);
  check("the job strip lists the device's trace", (await page.locator('.cv-job[data-kind="traceroute"]').count()) === 1,
    await page.locator(".cv-job").allInnerTexts().then((x) => x.join(" | ")).catch(() => "none"));
  const stopButton = panel.locator('[data-action="tracert-stop"]');
  check("the Stop is offered once the job is known", (await stopButton.count()) === 1 && !(await stopButton.isDisabled()));
  await stopButton.click();
  await settle(page);
  check("pressed, it cancels that job",
    (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "job_cancel").at(-1)?.args?.id)) === 91,
    JSON.stringify(await page.evaluate(() => window.__calls.filter((c) => c.cmd === "job_cancel").map((c) => c.args))));
  await page.evaluate(() => window.__cvStore.getState().setJobs([]));
  // The device's trace, stopped, comes back with what it had printed.
  await page.evaluate(() => window.__finishTrace({ platform: "Cisco IOS / IOS-XE", command: "traceroute 198.51.100.99", complete: false, stopped: true, elapsedMs: 4000, hops: [
    { ttl: 1, address: "192.0.2.2", rttsMs: [2] },
  ] }));
  await settle(page);

  check("when the first trace ends, the waiting one runs from this machine",
    (await traced("203.0.113.20")) === hereBefore + 1 && (await field("From").inputValue()) === "machine" && (await field("To").inputValue()) === "203.0.113.20"
      && (await page.evaluate(() => window.__cvStore.getState().tracertRequest)) === null && (await panel.locator('[data-region="tracert-queued"]').count()) === 0,
    `${(await traced("203.0.113.20")) - hereBefore} call(s), From=${await field("From").inputValue()} To=${await field("To").inputValue()}`);

  // Presenting hides the dock the trace would run in, so the menu does
  // not offer it then.
  await page.locator('[data-region="fit-view"]').click();
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().setPresenting(true));
  await settle(page);
  await page.locator('.react-flow__node[data-id="srv"]').click({ button: "right" });
  await settle(page);
  check("while presenting, the device's menu offers no Traceroute",
    (await page.locator(".cv-menu").count()) === 1 && (await item().count()) === 0,
    JSON.stringify(await page.locator(".cv-menu button").allInnerTexts()));
  await page.keyboard.press("Escape");
  await page.evaluate(() => window.__cvStore.getState().setPresenting(false));
  await settle(page);
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
