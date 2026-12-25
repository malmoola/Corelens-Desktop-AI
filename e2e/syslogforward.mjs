// A project's Settings → Audit → Forward to your syslog server: off until
// turned on, nothing sent to Rust until asked; the transports with TLS first
// and the warnings for TCP and UDP; turning on sends the server, port,
// transport and CA certificate as typed; while on the form is locked, what
// waits and what was sent is shown, and a server that was not reached is
// said; turning off is one click; forwarding local only turned off reads as
// off with the reason. The stub answers as Rust does and records
// every message the page sends. Invented names and documentation addresses
// only.
import { chromium, settle, until, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const CA = "-----BEGIN CERTIFICATE-----\nMIIBexample\n-----END CERTIFICATE-----";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "fwd", name: "Example project", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, now }) => {
  window.__calls = [];
  window.__forward = { configured: false, enabled: false, host: "", port: 6514, transport: "tls", caPem: null, optedInMs: null, sentSeq: 0, headSeq: 12, pending: 0, lastSentMs: null, lastError: null, lastErrorMs: null, offReason: null };
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "set_open_project") return Promise.resolve();
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: false, listening: false, error: null, executable: "corelens-desktop-ai", setups: [] });
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve({ localOnly: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "audit_records") return Promise.resolve({ records: [], matching: 0, total: 0, kinds: [], devices: [] });
      // Rust refuses a project other than the one open, as here.
      if ((cmd === "forward_status" || cmd === "forward_set") && args?.projectId !== p.meta.id) return Promise.reject("That belongs to a project other than the one that is open.");
      if (cmd === "forward_status") return Promise.resolve(window.__forward);
      if (cmd === "forward_set") {
        const f = window.__forward;
        if (args.enabled) {
          if (!args.host) return Promise.reject("Name the syslog server: a host name or an address.");
          const transport = args.transport ?? "tls";
          const port = args.port ?? (transport === "tls" ? 6514 : 514);
          window.__forward = { ...f, configured: true, enabled: true, host: args.host, port, transport, caPem: args.caPem, optedInMs: now, sentSeq: 12, headSeq: 13, pending: 1, lastError: null, lastErrorMs: null, offReason: null };
        } else {
          window.__forward = { ...f, enabled: false, pending: 0 };
        }
        return Promise.resolve(window.__forward);
      }
      return Promise.resolve([]);
    },
  };
}, { p: project, now: NOW });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
// While forwarding is on the page reads the state again on a timer of its
// own: this waits for the next of those reads, and for the page to be done
// with its answer.
const nextRead = async () => {
  const before = (await sent("forward_status")).length;
  await until(async () => (await sent("forward_status")).length, (n) => n > before);
  await settle(page);
};

// ------------------------------------------------- the start screen has none
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "audit");
check("the start screen's Settings → Audit has no forwarding: it is set per project", (await page.locator('[data-region="audit-forward"]').count()) === 0);
check("and nothing about forwarding was asked", (await sent("forward_status")).length === 0);
await page.locator('[data-action="app-settings"]').click();
await settle(page);

// ------------------------------------------------- inside the project
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "audit");
const part = page.locator('[data-region="audit"] [data-region="audit-forward"]');
check("a project's Settings → Audit has forwarding", (await part.count()) === 1);
const words = await part.innerText();
check("it says it is off until turned on, and sends only what is written from then on",
  /Off until you turn it on/.test(words) && /Records written before you turn it on are not sent/.test(words), words.slice(0, 500));
check("it says what a record holds: what the ledger keeps, secrets removed, nothing added",
  /with secrets removed before it was written\. Nothing else is read or added/.test(words));
check("it says it carries on while read-only, as an export does", /carries on while the app is read-only/.test(words));
check("it is off, and says so", (await part.getAttribute("data-on")) === "false" && /Off: nothing is sent/.test(await part.locator('[data-hint="forward-state"]').innerText()));
check("only the state was asked; nothing was turned on", (await sent("forward_status")).length >= 1 && (await sent("forward_set")).length === 0);
check("Turn on waits for a server", await part.locator('[data-action="forward-on"]').isDisabled());

const options = await part.locator('[data-field="forward-transport"] option').allInnerTexts();
check("TLS is first and chosen, the others say they are not encrypted",
  options[0] === "TLS (certificate checked)" && /not encrypted/.test(options[1]) && /no delivery check/.test(options[2])
  && (await part.locator('[data-field="forward-transport"]').inputValue()) === "tls", JSON.stringify(options));
check("over TLS the port's placeholder is 6514 and a CA certificate may be pasted",
  (await part.locator('[data-field="forward-port"]').getAttribute("placeholder")) === "6514" && (await part.locator('[data-field="forward-ca"]').count()) === 1);
check("and the page says the certificate and name are always checked", /always checked/.test(await part.innerText()));

await part.locator('[data-field="forward-transport"]').selectOption("udp");
await settle(page);
const plain = await part.locator('[data-hint="forward-plain"]').innerText();
check("UDP warns it is unencrypted and loses what is sent while the server is down",
  /unencrypted/.test(plain) && /a record sent while the server is down is lost/.test(plain) && (await part.locator('[data-field="forward-ca"]').count()) === 0, plain);
await part.locator('[data-field="forward-transport"]').selectOption("tcp");
await settle(page);
check("TCP warns it is unencrypted, without the UDP warning",
  /unencrypted/.test(await part.locator('[data-hint="forward-plain"]').innerText()) && !/is lost/.test(await part.locator('[data-hint="forward-plain"]').innerText()));
check("over TCP the page says a reset connection is sent again and a record may arrive twice",
  /sent again/.test(await part.locator('[data-hint="forward-delivery"]').innerText()) && /twice/.test(await part.locator('[data-hint="forward-delivery"]').innerText()));
await part.locator('[data-field="forward-transport"]').selectOption("tls");

// ------------------------------------------------- turning it on
await part.locator('[data-field="forward-host"]').fill(" syslog.example.net ");
await part.locator('[data-field="forward-port"]').fill("6514x");
check("the port takes digits only", (await part.locator('[data-field="forward-port"]').inputValue()) === "6514");
await part.locator('[data-field="forward-ca"]').fill(CA);
await part.locator('[data-action="forward-on"]').click();
await settle(page);
let set = await sent("forward_set");
check("Turn on sends the server, port, transport and CA certificate once",
  set.length === 1 && set[0].args.enabled === true && set[0].args.host === "syslog.example.net" && set[0].args.port === 6514 && set[0].args.transport === "tls" && set[0].args.caPem === CA,
  JSON.stringify(set));
check("each read and each setting names the project the page belongs to",
  [...set, ...(await sent("forward_status"))].every((c) => c.args?.projectId === "fwd"), JSON.stringify(set));
check("it is on, naming where it sends", (await part.getAttribute("data-on")) === "true"
  && /On: sending to syslog\.example\.net:6514 over TLS \(certificate checked\)\./.test(await part.locator('[data-hint="forward-state"]').innerText()));
check("what waits is counted", /1 record is waiting to be sent\./.test(await part.locator('[data-hint="forward-queue"]').innerText()));
check("the form is locked while it is on, and says why",
  (await part.locator('[data-field="forward-host"]').isDisabled()) && (await part.locator('[data-field="forward-transport"]').isDisabled())
  && (await part.locator('[data-field="forward-ca"]').isDisabled()) && /Turn forwarding off to change the server/.test(await part.innerText()));

// What was sent, and a server that did not answer, as the worker reports them.
await page.evaluate(({ now }) => { window.__forward = { ...window.__forward, sentSeq: 14, headSeq: 16, pending: 2, lastSentMs: now, lastError: "The TLS connection to syslog.example.net:6514 failed: invalid peer certificate: UnknownIssuer", lastErrorMs: now }; }, { now: NOW });
await nextRead();
check("while on, the state is read again on its own", (await sent("forward_status")).length >= 2);
check("records waiting and the last sent are shown", /2 records are waiting to be sent\. Last sent at /.test(await part.locator('[data-hint="forward-queue"]').innerText()));
const err = await part.locator('[data-hint="forward-error"]').innerText().catch(() => "");
check("a server not reached is said, with why, and that the records wait", /Not reached at .+: The TLS connection .+UnknownIssuer Corelens keeps trying; the records wait in the ledger\./.test(err), err);

// ------------------------------------------------- turning it off
await part.locator('[data-action="forward-off"]').click();
await settle(page);
set = await sent("forward_set");
check("Turn off sends one message, off, with nothing else", set.length === 2 && set[1].args.enabled === false && set[1].args.host === null, JSON.stringify(set.at(-1)));
check("it is off again, the server kept in the form",
  (await part.getAttribute("data-on")) === "false" && (await part.locator('[data-field="forward-host"]').inputValue()) === "syslog.example.net" && !(await part.locator('[data-field="forward-host"]').isDisabled()));
check("it says turning off stops the next record", /Turning it off stops the next record at once/.test(await part.innerText()));
check("it says local only turns it off and nothing written meanwhile is ever sent",
  /turns forwarding off as soon as it comes on\. Nothing written while it is on is ever sent/.test(await part.locator('[data-hint="forward-local-only"]').innerText()));
check("turned off by hand, no local-only reason is shown", (await part.locator('[data-hint="forward-local-only-off"]').count()) === 0);

// Local only turned it off: the page reads it as off, and says why.
await part.locator('[data-action="forward-on"]').click();
await settle(page);
check("on again", (await part.getAttribute("data-on")) === "true");
await page.evaluate(({ now }) => { window.__forward = { ...window.__forward, enabled: false, pending: 0, lastError: "Local only was turned on for this project's workspace or this computer, so forwarding was turned off.", lastErrorMs: now, offReason: "localOnly" }; }, { now: NOW });
await nextRead();
const why = await part.locator('[data-hint="forward-local-only-off"]').innerText().catch(() => "");
check("forwarding local only turned off reads as off, with the reason and that nothing meanwhile is sent",
  (await part.getAttribute("data-on")) === "false" && /Off: nothing is sent/.test(await part.locator('[data-hint="forward-state"]').innerText())
  && /Local only was turned on .+ so forwarding was turned off\. Nothing written while local only is on is ever sent/.test(why), why);

// What Rust refuses is said.
await page.evaluate(() => { window.__calls = []; });
await part.locator('[data-field="forward-host"]').fill("x");
await page.evaluate(() => {
  const real = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = (cmd, args) => cmd === "forward_set" ? Promise.reject("The syslog server is a host name or an address alone, without a scheme, a path or a port.") : real(cmd, args);
});
await part.locator('[data-action="forward-on"]').click();
await settle(page);
check("a server Rust refuses is said, and forwarding stays off",
  /a host name or an address alone/.test(await part.locator('[role="alert"]').innerText().catch(() => "")) && (await part.getAttribute("data-on")) === "false");
{
  const near = await part.evaluate((el) => {
    const said = el.querySelector('[role="alert"]')?.getBoundingClientRect();
    const button = el.querySelector('[data-action="forward-on"]').getBoundingClientRect();
    const help = getComputedStyle(el.querySelector('[data-hint="forward-state"]')).color;
    return said ? { below: Math.round(said.top - button.bottom), colour: getComputedStyle(el.querySelector('[role="alert"]')).color !== help } : null;
  });
  check("right under the button pressed, in the colour of a refusal", !!near && near.below >= 0 && near.below < 30 && near.colour, JSON.stringify(near));
  await part.locator('[data-field="forward-host"]').fill("syslog.example.net");
  check("and goes when the server is typed again", (await part.locator('[role="alert"]').count()) === 0);
}

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
