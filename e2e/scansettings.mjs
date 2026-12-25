// A scan remembers how it was set up — and never remembers a secret.
//
// Two things are checked here and the second matters more than the first:
//
//  1. what a discovery run was shaped like survives a restart, so repeating a
//     scan is one button rather than a form;
//  2. **no password, enable secret, community string or v3 passphrase is ever
//     written to the settings table.** That table is plain text in the same
//     database as the projects. Secrets belong in the vault, which is
//     encrypted, and are referenced from settings only by credential id.
//
// The requirement: no secret typed into the app is ever written anywhere it
// could be committed or published.
//
//     npm run dev            # in another terminal
//     node e2e/scansettings.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

// Deliberately distinctive, so a leak is unmistakable wherever it surfaces.
const SECRETS = {
  password: "PLAINTEXT-SSH-SECRET-9f2a",
  enable: "PLAINTEXT-ENABLE-SECRET-7c4b",
  community: "PLAINTEXT-COMMUNITY-3e8d",
  authPass: "PLAINTEXT-V3-AUTH-1b6f",
  privPass: "PLAINTEXT-V3-PRIV-5a0c",
};

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "scan", name: "Scan", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });

await page.addInitScript(({ p }) => {
  if (!localStorage.getItem("corelens.projects.v1")) {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  }
  const listeners = {}, callbacks = {};
  let next = 1;
  // A settings table that behaves like the real one, and a log of every write
  // so the test can inspect what was actually stored.
  // Backed by localStorage: addInitScript runs again on reload, so a plain
  // object here would be wiped and "restart" would test nothing.
  const SKEY = "cv.e2e.settings";
  window.__cvSettings = JSON.parse(localStorage.getItem(SKEY) ?? "{}");
  window.__cvSettingWrites = [];
  window.__cvVaultCalls = [];
  const persist = () => localStorage.setItem(SKEY, JSON.stringify(window.__cvSettings));
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt,
        updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") {
        const saved = localStorage.getItem("cv.e2e.doc");
        return Promise.resolve({ meta, document_version: p.documentVersion,
          document: saved ? JSON.parse(saved) : p.document });
      }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...window.__cvSettings });
      if (cmd === "set_setting") {
        window.__cvSettingWrites.push(args);
        if (args.value === null || args.value === undefined) delete window.__cvSettings[args.key];
        else window.__cvSettings[args.key] = args.value;
        persist();
        return Promise.resolve();
      }
      if (cmd === "describe_subnet")
        return Promise.resolve({ network: "192.168.77.0", broadcast: "192.168.77.255", prefix: 24, hosts: 254 });
      // A vault that behaves like the real one, so "Keep for this
      // project" can be driven end to end. Backed by localStorage, because
      // the restart below has to find it again.
      const VKEY = "cv.e2e.vault";
      const vault = () => JSON.parse(localStorage.getItem(VKEY) ?? '{"exists":false,"unlocked":false,"kept":false,"creds":[]}');
      const putVault = (v) => localStorage.setItem(VKEY, JSON.stringify(v));
      if (cmd === "vault_status") {
        const v = vault();
        return Promise.resolve({ exists: v.exists, unlocked: v.unlocked, credentials: v.creds.length,
          minimumPassphrase: 12, keptInKeychain: v.kept });
      }
      if (cmd === "create_vault") {
        putVault({ exists: true, unlocked: true, kept: false, creds: [] });
        window.__cvVaultCalls.push(cmd);
        return Promise.resolve();
      }
      if (cmd === "unlock_vault") {
        const v = vault(); v.unlocked = true; putVault(v);
        return Promise.resolve();
      }
      if (cmd === "remember_vault_key") {
        const v = vault(); v.kept = true; putVault(v);
        window.__cvVaultCalls.push(cmd);
        return Promise.resolve();
      }
      if (cmd === "unlock_vault_from_keychain") {
        const v = vault();
        if (!v.kept) return Promise.resolve("off");
        v.unlocked = true; putVault(v);
        return Promise.resolve("opened");
      }
      if (cmd === "delete_credential") {
        const v = vault();
        v.creds = v.creds.filter((c) => c.id !== args.id);
        putVault(v);
        window.__cvVaultCalls.push(cmd);
        return Promise.resolve();
      }
      if (cmd === "save_credential") {
        const v = vault();
        const c = args.credential;
        // An id that is already there is an overwrite, exactly as the
        // real command's ON CONFLICT(id) DO UPDATE does.
        const existing = c.id && v.creds.find((x) => x.id === c.id);
        if (existing) {
          Object.assign(existing, { label: c.label, username: c.username, secret: c.secret });
          putVault(v);
          window.__cvVaultCalls.push("save_credential:replace");
          return Promise.resolve(existing.id);
        }
        const id = `cred-${v.creds.length + 1}`;
        // The whole point: the secret goes in here, and nowhere else.
        v.creds.push({ id, label: c.label, kind: c.kind, username: c.username,
          detail: c.detail ?? "", hasSecondSecret: Boolean(c.second_secret ?? c.secondSecret),
          secret: c.secret });
        putVault(v);
        window.__cvVaultCalls.push(cmd);
        return Promise.resolve(id);
      }
      if (cmd === "list_credentials") {
        const v = vault();
        if (!v.unlocked) return Promise.resolve([]);
        return Promise.resolve(v.creds.map(({ secret, ...rest }) => rest));
      }
      if (cmd === "save_project") {
        localStorage.setItem("cv.e2e.doc", JSON.stringify(args.package.document));
        return Promise.resolve();
      }
      return Promise.resolve([]);
    },
  };
}, { p: project });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);

// ------------------------------------------------------------ set a scan up

const field = (label) =>
  page.locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input, select").first();
// Types into the field if the form has one. A field the form does not show
// is said, not waited for: filling one that is not there waited out the
// harness's whole hang guard before.
const type = async (label, text) => {
  const f = field(label);
  if (await f.count()) await f.fill(text);
  else console.log(`(no "${label}" field on this form)`);
};

await page.locator(".cv-subnet-row input").first().fill("192.168.77.0/24");
await settle(page);

// The seed and the login, as an operator would type them.
const seed = page.locator('input[placeholder*="10."], .cv-crawl-seed input').first();
if (await seed.count()) await seed.fill("192.168.77.7");
await type("Username", "Corelens");
await type("Password", SECRETS.password);
await type("Enable password", SECRETS.enable);

// Open the SNMP section and fill in a v3 credential.
const snmp = page.locator(".cv-snmp summary").first();
if (await snmp.count()) {
  await snmp.click();
  await settle(page);
  const version = field("Version");
  if (await version.count()) await version.selectOption("v3");
  await settle(page);
  await type("User", "LABUSR");
  await type("Auth password", SECRETS.authPass);
  await type("Privacy password", SECRETS.privPass);
}
await settle(page);

// ------------------------------------------- nothing secret reached settings

const writes = await page.evaluate(() => window.__cvSettingWrites);
const stored = await page.evaluate(() => window.__cvSettings);
const blob = JSON.stringify({ writes, stored });

check("the scan shape was written to settings",
  writes.some((w) => w.key === "scanSubnets"), JSON.stringify(writes.map((w) => w.key)));

for (const [what, secret] of Object.entries(SECRETS)) {
  check(`the ${what} never reaches the settings table`, !blob.includes(secret));
}

// Every key written must be one the backend's allow-list accepts. A key it
// rejects is a silent no-op, which would look like "it did not save".
const ALLOWED = new Set([
  "backupFolder", "exportFolder", "iconLibraryDir",
  "scanSeed", "scanSubnets", "scanPort", "scanMaxHops", "scanCredentialId",
  // The SNMP credentials' shape as one JSON string. Never their
  // secrets — the check above asserts that.
  "scanSnmpRows",
  // Which subnets have their scan box ticked.
  "scanSweep",
  // Whether Discover everything is ticked.
  "scanFollowAnywhere",
  // What the run may log in to, and how: the kinds of device, the engine,
  // the transport, hopping through, the wait for a second factor.
  "scanLoginKinds", "scanEngine", "scanTransport", "scanHopThrough", "scanSecondFactor",
  // Whether a second connection with the older SSH algorithms is forbidden.
  "scanForbidOlderSsh",
  // How hard a run pushes: at once, each device's time, the retries, the
  // gaps and the pause, as numbers in one JSON string.
  "scanPace",
  // The most devices one run may visit, a number.
  "scanMaxDevices",
  // How the estate is reached: the older-SSH addresses, the jump server
  // (address, port, saved login by id, reach) and the API login by id.
  "scanLegacySsh", "scanJumpServer", "scanApiCredentialId",
  // The collector's options under Advanced: the platform and role given,
  // light commands only, and the FMC's address.
  "scanOsHint", "scanRole", "scanLightOnly", "scanFmcHost",
]);
const rejected = writes.map((w) => w.key).filter((k) => !ALLOWED.has(k));
check("every key written is one the backend actually stores",
  rejected.length === 0, rejected.join(", "));

// --------------------------------------------- keep it, once, ever
// An installed app must keep the passwords it is given, so that a rescan or a
// backup does not ask for them again.
// A fresh install has no vault, so this starts from nothing, exactly as a real
// one does.

const loginFormEarly = page.locator('.cv-discover-form', { has: page.locator('span:text-is("Username")') }).first();
const keep = page.locator(".cv-panel button", { hasText: /^Save$/ }).first();
check("the run's own form offers to keep the credential", (await keep.count()) === 1);
await keep.click();
await settle(page);
await field("Vault passphrase").fill("not-a-real-passphrase");
await field("Again").fill("not-a-real-passphrase");
await page.locator("button", { hasText: "Create vault and keep" }).first().click();
await settle(page);

const vaultCalls = await page.evaluate(() => window.__cvVaultCalls);
check("it makes the vault, keeps the credential and the key",
  ["create_vault", "save_credential", "remember_vault_key"].every((c) => vaultCalls.includes(c)),
  vaultCalls.join(", "));

const afterKeep = JSON.stringify({
  writes: await page.evaluate(() => window.__cvSettingWrites),
  stored: await page.evaluate(() => window.__cvSettings),
  doc: await page.evaluate(() => window.__cvStore.getState().doc),
});
for (const [what, secret] of Object.entries(SECRETS)) {
  check(`keeping it puts no ${what} in settings or the project`, !afterKeep.includes(secret));
}
const kept = await page.evaluate(() => window.__cvStore.getState().doc.credentialDefaults);
check("the project records which credential it uses, by id", kept?.ssh === "cred-1", JSON.stringify(kept));

// --------------------------------- the SNMP credential is kept as well
// "I need to save the credentials please both SNMP and discovery on the
// projects." The SSH half is above; this is the other one.

const snmpRow = page.locator(".cv-snmp-row").first();
if (await snmpRow.count()) {
  await snmpRow.locator("button", { hasText: /^Save$/ }).first().click();
  await settle(page);
  const keptSnmp = await page.evaluate(() => window.__cvStore.getState().doc.credentialDefaults?.snmp ?? []);
  check("the project records its SNMP credential too", keptSnmp.length === 1, JSON.stringify(keptSnmp));
  const blob = JSON.stringify({
    settings: await page.evaluate(() => window.__cvSettings),
    doc: await page.evaluate(() => window.__cvStore.getState().doc),
  });
  check("and neither the community nor the v3 passphrases went with it",
    !blob.includes(SECRETS.authPass) && !blob.includes(SECRETS.privPass) && !blob.includes(SECRETS.community));
}

// ------------------------------- the form no longer says it never saves

const formText = await page.locator(".cv-discover-status").innerText();
check("the form does not claim credentials are never saved",
  !/never saved|this run only/i.test(formText), formText.slice(0, 90));
check("and says what keeping one does", /vault/i.test(formText), formText.slice(0, 90));

// ------------------------- replace, forget for this project, and wipe

const heldButton = (label) => page.locator(".cv-keep-cred-held button", { hasText: label }).first();
check("a kept credential offers to be replaced", (await heldButton("Replace").count()) === 1);
check("to be dropped by this project", (await heldButton("Forget for this project").count()) === 1);
check("and to be wiped outright", (await heldButton("Wipe").count()) === 1);

// Replace: the same record is overwritten, so the project's reference holds.
await heldButton("Replace").click();
await settle(page);
await field("Username").fill("Corelens2");
await field("Password").fill("PLAINTEXT-REPLACED-4d1e");
await page.locator("button", { hasText: "Save over it" }).first().click();
await settle(page);
const replaced = await page.evaluate(() => window.__cvVaultCalls);
check("replacing writes over the same saved credential",
  replaced.includes("save_credential:replace"), replaced.join(", "));
check("and the project still points at it",
  (await page.evaluate(() => window.__cvStore.getState().doc.credentialDefaults?.ssh)) === "cred-1");
const vaultNow = await page.evaluate(() => JSON.parse(localStorage.getItem("cv.e2e.vault")));
check("the new password went into the vault, not the settings",
  vaultNow.creds.find((c) => c.id === "cred-1")?.secret === "PLAINTEXT-REPLACED-4d1e",
  JSON.stringify(vaultNow.creds.map((c) => c.id)));
check("and no password is in the settings table",
  !JSON.stringify(await page.evaluate(() => window.__cvSettings)).includes("PLAINTEXT-REPLACED-4d1e"));

// Forget: this project stops using it; the vault keeps it.
await heldButton("Forget for this project").click();
await settle(page);
check("forgetting it clears the project's reference",
  !(await page.evaluate(() => window.__cvStore.getState().doc.credentialDefaults?.ssh)));
// The SSH one is forgotten by the project; it and the SNMP one both stay.
check("but leaves the credential in the vault",
  (await page.evaluate(() => JSON.parse(localStorage.getItem("cv.e2e.vault")).creds.some((c) => c.id === "cred-1"))));

// Choose it again, then delete it outright.
await field("Credentials").selectOption("cred-1");
await settle(page);
check("choosing it again records it on the project",
  (await page.evaluate(() => window.__cvStore.getState().doc.credentialDefaults?.ssh)) === "cred-1");
await heldButton("Wipe").click();
await settle(page);
check("deleting asks first", (await page.locator(".cv-keep-cred-held .cv-help").count()) === 1);
await page.locator(".cv-keep-cred-held button", { hasText: "Wipe it" }).first().click();
await settle(page);
// Only that one goes: the SNMP credential kept above is nothing to do with it.
check("deleting takes that credential out of the vault",
  !(await page.evaluate(() => JSON.parse(localStorage.getItem("cv.e2e.vault")).creds.some((c) => c.id === "cred-1"))));
check("and leaves the others alone",
  (await page.evaluate(() => JSON.parse(localStorage.getItem("cv.e2e.vault")).creds.length)) === 1);
check("and the project stops referring to it",
  !(await page.evaluate(() => window.__cvStore.getState().doc.credentialDefaults?.ssh)));
check("so the password fields come back",
  (await loginFormEarly.locator('.cv-field', { has: page.locator('span:text-is("Password")') }).count()) === 1);

// Put one back, so the restart below has something to find.
await field("Username").fill("Corelens");
await field("Password").fill(SECRETS.password);
await page.locator(".cv-panel button", { hasText: /^Save$/ }).first().click();
await settle(page);

// The project's own login is a tick, not something applied silently.
const projectTick = page.locator(".cv-cred-project input").first();
check("the project's saved login is offered as a checkbox", (await projectTick.count()) === 1);
check("named, so it is clear which login is being offered",
  // On Discover the tick covers every login the project keeps; one
  // kept reads "Use this project's saved login — <name>", several "Use all N
  // of this project's saved logins — starting with <name>".
  /Use (this project.s saved login|all \d+ of this project.s saved logins) — (starting with )?\S/.test(await page.locator(".cv-cred-project").first().textContent()),
  (await page.locator(".cv-cred-project").first().textContent()).slice(0, 120));
await projectTick.uncheck();
await settle(page);
check("unticking it goes back to typing one for this run",
  (await page.locator('.cv-discover-form .cv-field', { has: page.locator('span:text-is("Password")') }).count()) >= 1);
await projectTick.check();
await settle(page);
check("and ticking it puts the project's login back in first place",
  (await field("Credentials").inputValue()).startsWith("cred-"));

// The tick that forbids a second connection with the older SSH
// algorithms: off until ticked, and a choice like the others.
const forbidOlder = page.locator('[data-region="forbid-older-ssh"] input');
check("the tick that forbids the older SSH algorithms is off by default", (await forbidOlder.count()) === 1 && !(await forbidOlder.isChecked()));
await forbidOlder.check();
await settle(page);

// The most devices one run may visit, the older-SSH addresses and the jump
// server: kept with the project, by address and id only.
const mostDevices = page.locator('[data-field="discover-max-devices"]');
check("the most devices a run visits starts at 500", (await mostDevices.count()) === 1 && (await mostDevices.inputValue()) === "500");
check("and offers 100 to 5,000",
  JSON.stringify(await mostDevices.locator("option").evaluateAll((os) => os.map((o) => o.value))) === JSON.stringify(["100", "250", "500", "1000", "2000", "5000"]));
await mostDevices.selectOption("2000");
await page.locator('[data-region="legacy-ssh"] input').fill("192.0.2.31");
await page.locator('[data-region="jump-server"] input[type="checkbox"]').check();
await settle(page);
const jumpHostField = () => page.locator('[data-region="jump-server"] .cv-field', { has: page.locator('span:text-is("Jump server")') }).locator("input").first();
await jumpHostField().fill("192.0.2.10");
await settle(page);
const reached = (await page.evaluate(() => window.__cvSettings));
check("the most devices chosen is kept as a number", reached.scanMaxDevices === "2000", JSON.stringify(reached.scanMaxDevices));
check("the older-SSH addresses are kept", reached.scanLegacySsh === "192.0.2.31", JSON.stringify(reached.scanLegacySsh));
const jumpKept = (() => { try { return JSON.parse(reached.scanJumpServer ?? "null"); } catch { return null; } })();
check("the jump server is kept, ticked, with its address", jumpKept?.on === true && jumpKept?.host === "192.0.2.10", String(reached.scanJumpServer));
check("as its five fields and nothing else",
  !!jumpKept && Object.keys(jumpKept).every((k) => ["on", "host", "port", "credentialId", "reach"].includes(k)), String(reached.scanJumpServer));
for (const [what, secret] of Object.entries(SECRETS)) {
  check(`the jump server's setting holds no ${what}`, !String(reached.scanJumpServer).includes(secret));
}

// ------------------------------------------------- and it survives a restart

await page.reload({ waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);

const subnetBack = await page.locator(".cv-subnet-row input").first().inputValue();
check("the subnet comes back after a restart", subnetBack === "192.168.77.0/24", subnetBack);
check("and so does the tick that forbids the older SSH algorithms",
  await page.locator('[data-region="forbid-older-ssh"] input').isChecked().catch(() => false),
  JSON.stringify((await page.evaluate(() => window.__cvSettings)).scanForbidOlderSsh));
check("and the most devices a run visits",
  (await page.locator('[data-field="discover-max-devices"]').inputValue().catch(() => "")) === "2000");
check("and the older-SSH addresses",
  (await page.locator('[data-region="legacy-ssh"] input').inputValue().catch(() => "")) === "192.0.2.31");
check("and the jump server, still ticked, with its address",
  (await page.locator('[data-region="jump-server"] input[type="checkbox"]').isChecked().catch(() => false))
    && (await jumpHostField().inputValue().catch(() => "")) === "192.0.2.10");

// Read from the settings table rather than the field: with a credential kept
// for the project the row shows the chooser, and the typed user is not on
// screen at all. The property under test is what was *stored*.
const snmpShape = (await page.evaluate(() => window.__cvSettings)).scanSnmpRows ?? "";
check("the SNMP v3 user comes back, because it is not a secret",
  snmpShape.includes("LABUSR"), snmpShape.slice(0, 120));

check("but the v3 passphrase does not, because it is",
  !snmpShape.includes(SECRETS.authPass) && !snmpShape.includes(SECRETS.privPass), snmpShape.slice(0, 120));

// The SNMP row comes back on its kept credential, with no passphrase
// asked for — the same bargain as the SSH one.
const snmpBack = page.locator(".cv-snmp-row").first();
if (await snmpBack.count()) {
  const chosen = await snmpBack
    .locator('.cv-field', { has: page.locator('span:text-is("Credentials")') })
    .locator("select").first().inputValue().catch(() => "");
  check("the SNMP row comes back on its kept credential", chosen.startsWith("cred-"), chosen);
  check("so no v3 passphrase is asked for again",
    (await snmpBack.locator('.cv-field', { has: page.locator('span:text-is("Auth password")') }).count()) === 0);
}

// And after the restart the password is not asked for at all.
const credBack = await field("Credentials").inputValue().catch(() => "");
check("the kept credential is chosen again by itself", /^cred-\d+$/.test(credBack), credBack);
// Scoped to the form the chooser is in: the fallback login further down the
// panel is a different question and stays where it is.
const loginForm = page.locator('.cv-discover-form', { has: page.locator('span:text-is("Credentials")') }).first();
check("so no password is asked for a second time",
  (await loginForm.locator('.cv-field', { has: page.locator('span:text-is("Password")') }).count()) === 0,
  `${await loginForm.locator('.cv-field', { has: page.locator('span:text-is("Password")') }).count()} field(s)`);

// Another project's login must not be on offer here.
//
// The vault is shared by every project on this computer and that is
// deliberate. What must not be shared is the *view*: "opening
// a second project and finding the first one's login in the form is wrong,
// and on a tool an engineer points at several customers' networks it is worse
// than wrong."
await page.evaluate(() => {
  const v = JSON.parse(localStorage.getItem("cv.e2e.vault"));
  v.creds.push({
    id: "cred-elsewhere",
    label: "Another Customer — admin",
    kind: "ssh",
    username: "admin",
    detail: "",
    hasSecondSecret: false,
    secret: "not-this-project's",
  });
  localStorage.setItem("cv.e2e.vault", JSON.stringify(v));
  window.__cvStore.getState().bumpVault();
});
await settle(page);

const offered = await field("Credentials").locator("option").allTextContents();
check("a login this project does not use is not offered",
  !offered.join(" ").includes("Another Customer"), JSON.stringify(offered));

// And it is reachable on purpose, saying plainly what it is.
const elsewhere = page.locator("button", { hasText: /saved elsewhere on this computer/ }).first();
check("the rest of the machine's vault is one deliberate click away",
  (await elsewhere.count()) === 1);
await elsewhere.click();
await settle(page);
const afterShowing = await field("Credentials").locator("option").allTextContents();
check("and then it is there", afterShowing.join(" ").includes("Another Customer"),
  JSON.stringify(afterShowing));

// ------------------------------- what the run may log in to is remembered
// Chosen before a run, because a login attempt is what sets off an alarm:
// routers and firewalls unticked here must still be unticked after a look
// at another tab. The form is taken off the screen and put back by that.
{
  const chip = (label) => page.locator(".cv-login-classes .cv-chip", { hasText: new RegExp(`^${label}$`) });
  const ticked = () => page.locator(".cv-login-classes .cv-chip.is-on").allInnerTexts();
  const before = await ticked();
  await chip("Routers").click();
  await chip("Firewalls").click();
  await settle(page);
  const chosen = await ticked();
  check("(routers and firewalls unticked under Log in to)", before.includes("Routers") && !chosen.includes("Routers") && !chosen.includes("Firewalls") && chosen.includes("Switches"), `${before.join(",")} -> ${chosen.join(",")}`);
  await page.locator('.cv-panel [role="tab"], .cv-panel button', { hasText: /^Event timeline/ }).first().click();
  await settle(page);
  await page.locator("button", { hasText: "Discover devices" }).first().click();
  await settle(page);
  const after = await ticked();
  check("what may be logged in to is as it was left, after a look at another tab", JSON.stringify(after) === JSON.stringify(chosen), `${chosen.join(",")} -> ${after.join(",")}`);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
