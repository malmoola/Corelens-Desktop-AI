// Fields wide enough for what they hold, and buttons of one height on one
// line, on the screens where they were cut or cramped: Settings → Audit's
// filters and key field, a project's FMC and ISE form, the AI test and the
// Meraki key's Paste, and Help's header. Measured in the window at the size
// a person uses it. Invented names only.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1766600000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "fit", name: "Example fit", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {}, credentialDefaults: { ssh: "cred-ssh" } },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p, now }) => {
  window.__calls = [];
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  const ai = {
    localOnly: false, chatEnabled: true, agreed: true, provider: "ollama",
    models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3", local: "example/model-a" },
    openaiBaseUrl: "https://example-resource.openai.azure.com/openai/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434",
    contextTokens: { ollama: 32768, local: 32768 }, localBaseUrl: "http://localhost:1234/v1",
    maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10,
    keys: { anthropic: false, openai: false }, mayChange: { anthropic: true, openai: true, ollama: false, snowflake: true, local: false },
  };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "save_project") return Promise.resolve();
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "app_info") return Promise.resolve({ version: "2.32.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve(ai);
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: false, listening: false, error: null, executable: "corelens-desktop-ai", setups: [] });
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "audit_records") return Promise.resolve({ records: [], matching: 0, total: 0, kinds: ["signing_key"], devices: [] });
      if (cmd === "meraki_app_key") return Promise.resolve({ set: !!window.__merakiKey, label: "Meraki Dashboard API key", movedFrom: null });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, allCredentials: 1, unownedCredentials: 0, managerConnections: 0, merakiKey: false, minimumPassphrase: 12, keptInKeychain: false });
      if (cmd === "set_open_project") { window.__open = args.projectId ?? null; return Promise.resolve(); }
      if (cmd === "list_credentials") return Promise.resolve(!window.__open ? [] : [{ id: "cred-ssh", label: "This project (SSH)", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false, forWorkspace: false }]);
      if (cmd === "list_credential_use") return Promise.resolve([{ credentialId: "cred-ssh", label: "This project (SSH)", purpose: "Credential test", target: "192.0.2.10", firstMs: now, lastMs: now, uses: 1 }]);
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }], placement: {} });
      if (cmd === "forward_status") return Promise.resolve({ configured: false, enabled: false, host: "", port: 6514, transport: "tls", caPem: null, optedInMs: null, sentSeq: 0, headSeq: 0, pending: 0, lastSentMs: null, lastError: null, lastErrorMs: null, offReason: null });
      return Promise.resolve([]);
    },
  };
}, { p: project, now: NOW });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

/** A picture of the screen at a step, when SHOTS names a folder for them. */
const shot = async (name) => { if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }); };
const rem = await page.evaluate(() => parseFloat(getComputedStyle(document.documentElement).fontSize));
const box = (locator) => locator.evaluate((el) => { const r = el.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; });
/** Whether the field's placeholder, or its value, is drawn whole. */
const holdsItsText = (locator) => locator.evaluate((el) => {
  const s = getComputedStyle(el);
  const c = document.createElement("canvas").getContext("2d");
  c.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
  const text = el.value || el.placeholder || "";
  const room = el.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight);
  return { fits: c.measureText(text).width <= room + 1, text: c.measureText(text).width, room };
});
/** A button whose words are on one line, and that is no taller than a
 *  button: its text box is one line high, and the button at most its own
 *  least height or that one line with its padding. */
const oneLine = (locator) => locator.evaluate((el) => {
  const s = getComputedStyle(el);
  const range = document.createRange();
  range.selectNodeContents(el);
  const lines = new Set([...range.getClientRects()].filter((r) => r.width > 0).map((r) => Math.round(r.top))).size;
  const pad = parseFloat(s.paddingTop) + parseFloat(s.paddingBottom) + parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth);
  const line = parseFloat(s.lineHeight) || parseFloat(s.fontSize) * 1.3;
  const tallest = Math.max(parseFloat(s.minHeight) || 0, line + pad) + 1;
  return lines <= 1 && el.getBoundingClientRect().height <= tallest;
});

/** Every one-line field in the section shown holds its example or its value
 *  whole, and every button beside a field is one line high. What is asked of
 *  each section, so the next field added is held to it as well. */
const sweep = async (where, section) => {
  const seen = await page.locator(".cv-settings-main").evaluate((root) => {
    const cut = [], tall = [];
    const pen = document.createElement("canvas").getContext("2d");
    const showing = (el) => el.getClientRects().length > 0;
    let fields = 0;
    for (const el of root.querySelectorAll("input.cv-input")) {
      if (!showing(el) || ["datetime-local", "number", "password"].includes(el.type)) continue;
      fields++;
      const s = getComputedStyle(el);
      pen.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
      const text = el.value || el.placeholder || "";
      const room = el.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight);
      if (pen.measureText(text).width > room + 1) cut.push(`${text} (${Math.round(pen.measureText(text).width)} in ${Math.round(room)})`);
    }
    for (const el of root.querySelectorAll("button.cv-btn")) {
      if (!showing(el) || ![...el.parentElement.children].some((c) => c.classList.contains("cv-field") && showing(c))) continue;
      const s = getComputedStyle(el);
      const line = parseFloat(s.lineHeight) || parseFloat(s.fontSize) * 1.3;
      const tallest = Math.max(parseFloat(s.minHeight) || 0, line + parseFloat(s.paddingTop) + parseFloat(s.paddingBottom) + parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth)) + 1;
      if (el.getBoundingClientRect().height > tallest) tall.push(`${el.innerText} ${Math.round(el.getBoundingClientRect().height)} px`);
    }
    return { cut, tall, fields };
  });
  check(`${where}, ${section}: every field holds its example or its value whole`, seen.cut.length === 0, seen.cut.join("; "));
  check(`${where}, ${section}: a button beside a field is a button's height`, seen.tall.length === 0, seen.tall.join("; "));
  return seen;
};

// ------------------------------------------------- Settings → Audit
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "audit");
{
  const filters = page.locator('[data-region="audit-filters"]');
  const device = await box(filters.locator('[data-field="audit-device"]'));
  const from = await box(filters.locator('[data-field="audit-from"]'));
  const to = await box(filters.locator('[data-field="audit-to"]'));
  check("the Device field holds its placeholder", (await holdsItsText(filters.locator('[data-field="audit-device"]'))).fits, JSON.stringify(await holdsItsText(filters.locator('[data-field="audit-device"]'))));
  check("From and To are wide enough for a date and a time", from.width >= 13 * rem && to.width >= 13 * rem, JSON.stringify({ from: from.width, to: to.width, rem }));
  check("and sit side by side, To not alone on a line", Math.abs(from.top - to.top) < 2, JSON.stringify({ from, to }));
  check("the Device field is not cut to a sliver", device.width >= 12 * rem, String(device.width));
  const key = page.locator('[data-region="audit"] [data-field="ledger-key"]');
  await shot("audit");
  check("the key fingerprints field holds its placeholder", (await holdsItsText(key)).fits, JSON.stringify(await holdsItsText(key)));
}

// ------------------------------------------------- Settings → AI, Meraki API key
await openSettingsSection(page, "ai");
{
  const test = page.locator('[data-action="ai-test-connection"]');
  await test.scrollIntoViewIfNeeded();
  await shot("ai");
  check("Test connection is a button's height, not stretched beside the fields", await oneLine(test), JSON.stringify(await box(test)));
  // An address is longer than a name: a provider's base URL is read whole.
  for (const provider of ["openai", "ollama", "local"]) {
    await page.locator('[data-field="ai-provider-shown"]').selectOption(provider);
    await settle(page);
    const url = page.locator(`[data-field="ai-${provider}-base"]`);
    await url.scrollIntoViewIfNeeded({ timeout: 5000 });
    const held = await holdsItsText(url);
    const around = await url.evaluate((el) => ({ field: Math.round(el.parentElement.getBoundingClientRect().width), row: Math.round(el.parentElement.parentElement.getBoundingClientRect().width) }));
    check(`the base URL is read whole in its field (${provider})`, held.fits, JSON.stringify({ ...held, ...around }));
    if (provider === "openai") {
      await shot("ai-url");
      const style = await box(page.locator('[data-field="ai-openai-style"]'));
      const base = await box(url);
      check("with the API style whole, beside it or under it", style.width >= 10 * rem && (style.left >= base.right || style.top >= base.bottom), JSON.stringify({ base, style }));
    }
  }
}
await openSettingsSection(page, "merakikey");
{
  const paste = page.locator('[data-action="meraki-key-paste"]');
  const field = await box(page.locator('[data-region="meraki-key"] .cv-input').first());
  const button = await box(paste);
  await shot("merakikey");
  check("Paste key is a button's height", await oneLine(paste), JSON.stringify(button));
  check("and stands beside its field, not across the page", button.left - field.right < 2 * rem, JSON.stringify({ field, button }));
}

// Once a key is set there are two buttons beside its Name.
await page.evaluate(() => { window.__merakiKey = true; });
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator('[data-action="app-settings"]').click();
await settle(page);
for (const id of await page.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => el.dataset.section))) {
  await openSettingsSection(page, id);
  await shot(`app-${id}`);
  await sweep("Application", id);
}
await openSettingsSection(page, "merakikey");
{
  const row = page.locator('[data-region="meraki-key"] .cv-row');
  const tops = await row.locator("button").evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
  check("with a key set, Replace and Remove stand together beside the Name", tops.length === 2 && tops[0] === tops[1], JSON.stringify(tops));
}

// ------------------------------------------------- a project's FMC and ISE form
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-card .cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "managers");
await page.locator('[data-action="managers-add"]').click();
await settle(page);
{
  const form = page.locator('[data-region="managers-form"]');
  const inputs = form.locator("input.cv-input");
  const widths = await inputs.evaluateAll((els) => els.map((el) => el.getBoundingClientRect().width));
  check("Name, Address, User and Password are wide enough for a name or an address", widths.length === 4 && widths.every((w) => w >= 13 * rem), JSON.stringify({ widths, rem }));
  const save = await box(form.locator('[data-action="managers-save"]'));
  const cancel = await box(form.locator("button", { hasText: "Cancel" }));
  await shot("managers");
  check("Save and Cancel stand apart, on one line", cancel.left - save.right >= 0.3 * rem && Math.abs(save.top - cancel.top) < 2, JSON.stringify({ save, cancel }));
}

// ------------------------------------------------- every other page of a project's
for (const id of await page.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => el.dataset.section))) {
  await openSettingsSection(page, id);
  if (id === "credentials") {
    await page.locator(".cv-credential-use summary").click();
    await settle(page);
  }
  await shot(`project-${id}`);
  await sweep("Project", id);
}
await openSettingsSection(page, "credentials");
{
  const buttons = page.locator('.cv-credential-use button');
  const heights = await buttons.evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().height)));
  const field = await box(page.locator('[data-field="use-log-credential"]'));
  const last = await box(buttons.first());
  check("the use log's buttons stand level with its field", heights.length === 3 && Math.abs(last.bottom - field.bottom) < 3, JSON.stringify({ heights, field, last }));
}
{
  const [replace, remove] = await page.locator(".cv-vault-table").first().locator("td .cv-btn").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON()));
  check("a saved login's Replace and Delete stand side by side", Math.abs(replace.top - remove.top) < 2 && remove.left > replace.right, JSON.stringify([replace, remove]));
}
await openSettingsSection(page, "logins");
{
  const at = page.locator(".cv-cred-test-at input");
  const test = page.locator('.cv-cred-override button[title]', { hasText: /^Test it$/ });
  check("Test it stands beside the address it is tried against", Math.abs((await box(at)).bottom - (await box(test)).bottom) < 4 && (await box(test)).left > (await box(at)).right, JSON.stringify({ at: await box(at), test: await box(test) }));
}
await openSettingsSection(page, "audit");
{
  // Three fields and nothing between them but a form's own spacing.
  const form = page.locator('[data-region="audit-forward"]');
  await form.scrollIntoViewIfNeeded();
  await shot("project-forward");
  const at = [];
  for (const f of ["forward-host", "forward-transport", "forward-port"]) at.push(await box(form.locator(`[data-field="${f}"]`)));
  const [host, transport, port] = at;
  check("the syslog form's Server, Transport and Port are close together", port.bottom - host.top < 11 * rem, JSON.stringify(at));
  check("Transport and Port side by side", Math.abs(transport.top - port.top) < 2 && port.left > transport.right, JSON.stringify(at));
}

// ------------------------------------------------- Help's header
await page.locator('[data-region="help"]').first().click();
await settle(page);
{
  const buttons = page.locator(".cv-helpscreen .cv-screen-actions button");
  const n = await buttons.count();
  const all = [];
  for (let i = 0; i < n; i++) all.push({ text: (await buttons.nth(i).innerText()).trim(), one: await oneLine(buttons.nth(i)), box: await box(buttons.nth(i)) });
  await shot("help");
  check("every button in Help's header has its words on one line", n >= 4 && all.every((b) => b.one), JSON.stringify(all.map((b) => [b.text, Math.round(b.box.height)])));
  check("on one line beside the search at this width", new Set(all.map((b) => Math.round(b.box.top))).size === 1, JSON.stringify(all.map((b) => [b.text, Math.round(b.box.top)])));
  check("and all are of one height", new Set(all.map((b) => Math.round(b.box.height))).size === 1, JSON.stringify(all.map((b) => [b.text, Math.round(b.box.height)])));
}

// The same header in a smaller window: one row while there is room for it,
// and below that whole buttons on a second row, none cut and none outside.
for (const [width, height] of [[1280, 800], [1024, 768]]) {
  await page.setViewportSize({ width, height });
  await settle(page);
  const head = await box(page.locator(".cv-helpscreen .cv-screen-head"));
  const buttons = page.locator(".cv-helpscreen .cv-screen-head button");
  const all = [];
  for (let i = 0; i < await buttons.count(); i++) all.push({ text: (await buttons.nth(i).innerText()).trim(), one: await oneLine(buttons.nth(i)), box: await box(buttons.nth(i)) });
  const actions = [];
  const inRow = page.locator(".cv-helpscreen .cv-screen-actions button");
  for (let i = 0; i < await inRow.count(); i++) actions.push({ text: (await inRow.nth(i).innerText()).trim(), box: await box(inRow.nth(i)) });
  const rows = new Set(actions.map((b) => Math.round(b.box.top))).size;
  const title = await box(page.locator(".cv-helpscreen .cv-screen-title"));
  const searchBox = await box(page.locator(".cv-help-search"));
  check(`at ${width} px the search does not lie over the screen's title`, searchBox.left >= title.right, JSON.stringify({ title: [Math.round(title.left), Math.round(title.right)], search: [Math.round(searchBox.left), Math.round(searchBox.right)] }));
  await shot(`help-${width}`);
  check(`at ${width} px every button in Help's header has its words on one line and is inside the header`,
    all.every((b) => b.one && b.box.left >= head.left - 1 && b.box.right <= head.right + 1 && b.box.bottom <= head.bottom + 1), JSON.stringify(all.map((b) => [b.text, b.one, Math.round(b.box.left), Math.round(b.box.right)])));
  check(`at ${width} px the search is still a field to type in`, (await box(page.locator(".cv-help-search"))).width >= 7 * rem, JSON.stringify(await box(page.locator(".cv-help-search"))));
  if (width >= 1280) check(`at ${width} px they are on one row`, rows === 1, JSON.stringify(actions.map((b) => [b.text, Math.round(b.box.top)])));
  else check(`at ${width} px they are on two rows at most`, rows <= 2, JSON.stringify(actions.map((b) => [b.text, Math.round(b.box.top)])));
}

await browser.close();
if (failures) { console.log(`${failures} failure(s)`); process.exit(1); }
console.log("all settingsfit checks passed");
