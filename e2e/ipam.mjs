// The address register, driven through the real app.
//
// "Is it possible to add an IPAM to the app" — this is the answer, and the
// checks here are the ones that decide whether it is worth having: subnets
// that appear without being typed, a mask taken from a device's own connected
// route, a next-free address that is actually free, and holding one back.
//
// Documentation addresses only, and invented names: nothing from anyone's
// network is a fixture.
//
//     npm run dev            # in another terminal
//     node e2e/ipam.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, addresses, extra = {}) => ({
  id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
  data: {
    label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true,
    addresses: addresses.map((address, i) => ({ id: `${id}-a${i}`, label: i === 0 ? "Management" : "Loopback0", address, isPrimary: i === 0 })),
    ...extra,
  },
});

const project = {
  meta: { id: "ipam", name: "Addresses", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      // A crawled router that knows its own mask: a /25, not the /24 that
      // guessing would give.
      device("n1", "LAB-RTR", 0, ["192.0.2.129"], {
        discoveredVia: "CDP",
        mac: "00:00:5e:00:53:01",
        inventory: {
          collectedAt: NOW, ports: [], vlans: [], spanningTree: [],
          routes: [
            { family: 4, prefix: "192.0.2.128/25", protocol: "connected", nextHops: [], interface: "Vlan10" },
            // Its own address on it, which is no subnet.
            { family: 4, prefix: "192.0.2.129/32", protocol: "connected", nextHops: [], interface: "Vlan10" },
            { family: 4, prefix: "0.0.0.0/0", protocol: "static", nextHops: ["192.0.2.254"] },
          ],
        },
      }),
      device("n2", "LAB-SW", 200, ["192.0.2.130"]),
      // On a different network entirely, so a second block has to appear.
      device("n3", "LAB-SRV", 400, ["198.51.100.10"]),
    ],
    edges: [],
    probes: [],
    canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });

await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  // What the installed application has in place of the engine's own
  // dialogs: a confirm that answers with a promise (the dialog plugin's,
  // which the page is not allowed), and on a Mac a prompt that is never
  // drawn and answers null.
  window.confirm = (m) => window.__TAURI_INTERNALS__.invoke("plugin:dialog|confirm", { message: String(m) });
  window.prompt = () => null;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: false, unlocked: false, credentials: 0, minimumPassphrase: 12 });
      return Promise.resolve([]);
    },
  };
}, { p: project });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
if (await page.locator(".cv-recovery").count()) {
  await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  await settle(page);
}

// The register is a screen of its own now, opened from the toolbar.
await page.locator(".cv-btn-register").click();
await settle(page);
await page.locator('.cv-register-tabs button', { hasText: "Addresses" }).click();
await settle(page);

const rowFor = (cidr) => page.locator(".cv-ipam-subnet", { hasText: cidr }).first();
// What can be done with a subnet is behind the button at its row's end.
const rowDo = async (cidr, what) => {
  await rowFor(cidr).locator(".cv-ipam-more button").click();
  await page.locator(".cv-menu button", { hasText: what }).click();
  await settle(page);
};
const cellText = async (cidr, n) => (await rowFor(cidr).locator("td").nth(n).innerText()).trim();

// ----------------------------------------------- what it knows without being told

check("the register opens on what the project already knows",
  (await page.locator(".cv-ipam-subnet").count()) === 2, `${await page.locator(".cv-ipam-subnet").count()} subnet row(s)`);
check("a crawled connected route gives the real mask, not a guessed /24",
  (await rowFor("192.0.2.128/25").count()) === 1);
check("and it is named after the interface it is on", (await cellText("192.0.2.128/25", 1)) === "Vlan10");
check("a device with no route falls back to its /24",
  (await rowFor("198.51.100.0/24").count()) === 1);
check("the /25 counts both devices on it", (await cellText("192.0.2.128/25", 3)).includes("2 of 126"),
  await cellText("192.0.2.128/25", 3));
check("and offers the first address nothing is on", (await cellText("192.0.2.128/25", 5)).startsWith("192.0.2.131"),
  await cellText("192.0.2.128/25", 5));
check("it says where the subnet came from", (await cellText("192.0.2.128/25", 6)) === "connected route",
  await cellText("192.0.2.128/25", 6));

// Expanding shows the addresses themselves.
// Opens a subnet, and leaves an already-open one open: the toggle bit me.
const expand = async (cidr) => {
  const toggle = rowFor(cidr).locator("button.cv-link");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") {
    await toggle.click();
    await settle(page);
  }
};
await expand("192.0.2.128/25");
const addressRows = await page.locator(".cv-ipam-addresses tbody tr").allInnerTexts();
check("expanding a subnet lists what is on it",
  addressRows.some((t) => t.includes("192.0.2.129") && t.includes("LAB-RTR")), addressRows.join(" | "));
check("with the interface each address is on", addressRows.some((t) => t.includes("Management")));
check("and where it was learned", addressRows.some((t) => t.includes("found by a crawl")));

// The address rows used to be laid out under the subnet's headings, so
// an interface label printed under "Used" and a MAC under "Free". Read the
// cells against their own header, which is the only way to catch that.
const addressCell = async (address, heading) => {
  // Several subnets can be open at once, so pick the table the address is in
  // rather than the first one on the page.
  const table = page.locator(".cv-ipam-addresses", { has: page.locator(`tbody tr:has-text("${address}")`) }).first();
  const headings = await table.locator("thead th").allInnerTexts();
  // The headings are uppercased by the stylesheet, so compare without case.
  const at = headings.findIndex((h) => h.trim().toLowerCase() === heading.toLowerCase());
  if (at < 0) return `no such column: ${headings.join("|")}`;
  const row = table.locator("tbody tr", { hasText: address }).first();
  return (await row.locator("td").nth(at).innerText()).trim();
};
check("the interface sits under Interface", (await addressCell("192.0.2.129", "Interface")) === "Management",
  await addressCell("192.0.2.129", "Interface"));
check("the device's name sits under Name", (await addressCell("192.0.2.129", "Name")) === "LAB-RTR",
  await addressCell("192.0.2.129", "Name"));
check("the MAC sits under MAC", (await addressCell("192.0.2.129", "MAC")) === "00:00:5e:00:53:01",
  await addressCell("192.0.2.129", "MAC"));
check("a device's address is held as nothing in particular",
  (await addressCell("192.0.2.129", "Held as")) === "", await addressCell("192.0.2.129", "Held as"));

// ------------------------------------------------------------ declaring a subnet

await page.locator("button", { hasText: "Add subnet" }).first().click();
await settle(page);
const field = (label, root = ".cv-ipam-add") =>
  page.locator(`${root} .cv-field`, { has: page.locator(`span:text-is("${label}")`) }).locator("input, select").first();
await field("Subnet").fill("203.0.113.64/29");
await field("Name").fill("Point to point");
await field("VLAN").fill("40");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);

check("a declared subnet joins the register", (await rowFor("203.0.113.64/29").count()) === 1);
check("with its name and VLAN", (await cellText("203.0.113.64/29", 1)) === "Point to point" && (await cellText("203.0.113.64/29", 2)) === "40");
check("empty, and saying so", (await cellText("203.0.113.64/29", 3)).includes("0 of 6"), await cellText("203.0.113.64/29", 3));

// A subnet typed inside its own range is stored as the network address.
await page.locator("button", { hasText: "Add subnet" }).first().click();
await settle(page);
await field("Subnet").fill("203.0.113.70/29");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
check("the same subnet typed from inside it is refused, once",
  (await page.locator(".cv-problem").innerText()).includes("already in the register"),
  await page.locator(".cv-problem").innerText());
await page.locator("button", { hasText: "Cancel" }).first().click();
await settle(page);

// ------------------------------------------- addresses the register owns

await rowDo("203.0.113.64/29", "Add address");
await settle(page);
check("the address form starts on the next free address",
  (await field("Address").inputValue()) === "203.0.113.65", await field("Address").inputValue());
await field("Name").fill("New firewall");
await field("Note").fill("Waiting on the circuit");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);

check("a held address counts as used", (await cellText("203.0.113.64/29", 3)).includes("1 of 6"),
  await cellText("203.0.113.64/29", 3));
check("and the next free address moves past it", (await cellText("203.0.113.64/29", 5)).startsWith("203.0.113.66"),
  await cellText("203.0.113.64/29", 5));

let entries = await page.evaluate(() => window.__cvStore.getState().doc.ipam.entries);
check("the record is kept on the project, with its kind and note",
  entries.length === 1 && entries[0].address === "203.0.113.65" && entries[0].label === "New firewall"
    && entries[0].kind === "reserved" && entries[0].note === "Waiting on the circuit",
  JSON.stringify(entries));

await expand("203.0.113.64/29");
check("and it is listed with the rest of the subnet",
  (await addressCell("203.0.113.65", "Name")) === "New firewall", await addressCell("203.0.113.65", "Name"));
check("saying what it is held as", (await addressCell("203.0.113.65", "Held as")) === "reserved",
  await addressCell("203.0.113.65", "Held as"));

// An address in use by something not on the diagram — a printer, a server.
await rowDo("203.0.113.64/29", "Add address");
await settle(page);
await field("Address").fill("203.0.113.67");
await field("Name").fill("Warehouse printer");
await field("Held as").selectOption("in-use");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
check("an address in use elsewhere can be recorded", (await cellText("203.0.113.64/29", 3)).includes("2 of 6"),
  await cellText("203.0.113.64/29", 3));

// An excluded address is neither free nor used.
await rowDo("203.0.113.64/29", "Add address");
await settle(page);
await field("Address").fill("203.0.113.70");
await field("Name").fill("Reserved by the router");
await field("Held as").selectOption("excluded");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
check("an excluded address is not counted as used", (await cellText("203.0.113.64/29", 3)).includes("2 of 6"),
  await cellText("203.0.113.64/29", 3));
check("and is not counted as free either", (await cellText("203.0.113.64/29", 4)) === "3",
  await cellText("203.0.113.64/29", 4));

// Editing one.
await expand("203.0.113.64/29");
await page.locator(".cv-ipam-addresses tbody tr", { hasText: "203.0.113.67" }).first()
  .locator("button", { hasText: "Edit" }).click();
await settle(page);
await field("Name", ".cv-ipam-addresses .cv-ipam-add").fill("Warehouse printer 2");
await page.locator(".cv-ipam-addresses .cv-ipam-add button", { hasText: "Save" }).first().click();
await settle(page);
entries = await page.evaluate(() => window.__cvStore.getState().doc.ipam.entries);
check("an address record can be renamed",
  entries.some((e) => e.address === "203.0.113.67" && e.label === "Warehouse printer 2"), JSON.stringify(entries));

// Removing one.
await page.locator(".cv-ipam-addresses tbody tr", { hasText: "203.0.113.70" }).first()
  .locator("button", { hasText: "Remove" }).click();
await settle(page);
entries = await page.evaluate(() => window.__cvStore.getState().doc.ipam.entries);
check("and removed", !entries.some((e) => e.address === "203.0.113.70"), JSON.stringify(entries));

// ------------------------------------------------- editing the subnets

// A subnet the app worked out for itself is named, which adopts it.
await rowDo("198.51.100.0/24", "Rename");
await settle(page);
await field("Name").fill("Server VLAN");
await field("VLAN").fill("120");
await page.locator(".cv-ipam-add button", { hasText: "Save" }).first().click();
await settle(page);
check("naming a derived subnet adopts it into the register",
  (await cellText("198.51.100.0/24", 1)) === "Server VLAN", await cellText("198.51.100.0/24", 1));
check("and it now says it was declared", (await cellText("198.51.100.0/24", 6)).startsWith("declared"),
  await cellText("198.51.100.0/24", 6));
check("while still saying what derived it",
  (await cellText("198.51.100.0/24", 6)).includes("addresses on the diagram"), await cellText("198.51.100.0/24", 6));
check("the device on it is still there", (await page.evaluate(() =>
  window.__cvStore.getState().doc.ipam.subnets.length)) === 2);

// Renaming a declared one.
await rowDo("203.0.113.64/29", "Edit");
await settle(page);
await field("Name").fill("Point to point — renamed");
await page.locator(".cv-ipam-add button", { hasText: "Save" }).first().click();
await settle(page);
check("a declared subnet can be renamed",
  (await cellText("203.0.113.64/29", 1)) === "Point to point — renamed", await cellText("203.0.113.64/29", 1));

// A bad VLAN is refused rather than stored.
await rowDo("203.0.113.64/29", "Edit");
await settle(page);
await field("VLAN").fill("9999");
await page.locator(".cv-ipam-add button", { hasText: "Save" }).first().click();
await settle(page);
check("a VLAN outside 1–4094 is refused",
  (await page.locator(".cv-problem").innerText()).includes("1 to 4094"), await page.locator(".cv-problem").innerText());
await page.locator(".cv-ipam-add button", { hasText: "Cancel" }).first().click();
await settle(page);

// Removing a subnet returns it to derived — the addresses on it are real.
await rowDo("198.51.100.0/24", "Remove");
await settle(page);
check("removing an adopted subnet leaves the subnet itself",
  (await rowFor("198.51.100.0/24").count()) === 1);
check("derived again, and unnamed", (await cellText("198.51.100.0/24", 6)) === "addresses on the diagram",
  await cellText("198.51.100.0/24", 6));
check("with its address still on it", (await cellText("198.51.100.0/24", 3)).includes("1 of 254"),
  await cellText("198.51.100.0/24", 3));

// One undo puts it back, because the register is part of the document.
// Undo from the register itself: the diagram is behind this screen, and the
// shortcut is on the window rather than on the canvas.
await page.keyboard.press("Control+z");
await settle(page);
check("one undo restores a removed subnet",
  (await page.evaluate(() => window.__cvStore.getState().doc.ipam.subnets.length)) === 2);

// ----------------------------------------------- ranges, and what free means

await rowDo("203.0.113.64/29", "Add range");
await settle(page);
await field("From").fill("203.0.113.68");
await field("To").fill("203.0.113.69");
await field("Name").fill("Guest pool");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);

check("a DHCP pool is not counted as used", (await cellText("203.0.113.64/29", 3)).includes("2 of 6"),
  await cellText("203.0.113.64/29", 3));
check("and the subnet says how many are in it", (await cellText("203.0.113.64/29", 3)).includes("in a pool"),
  await cellText("203.0.113.64/29", 3));
// Six usable, two taken by records, two in the pool.
check("the pool comes out of free, not out of nowhere", (await cellText("203.0.113.64/29", 4)) === "2",
  await cellText("203.0.113.64/29", 4));

const ranges = await page.evaluate(() => window.__cvStore.getState().doc.ipam.ranges);
check("the range is kept on the project",
  ranges.length === 1 && ranges[0].from === "203.0.113.68" && ranges[0].kind === "dhcp", JSON.stringify(ranges));

await expand("203.0.113.64/29");
check("and it is listed above the addresses",
  (await page.locator(".cv-ipam-ranges tbody tr").allInnerTexts()).some((t) => t.includes("Guest pool")));

// A range that runs backwards is refused rather than stored.
await rowDo("203.0.113.64/29", "Add range");
await settle(page);
await field("From").fill("203.0.113.70");
await field("To").fill("203.0.113.66");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
check("a range that runs backwards is refused",
  (await page.locator(".cv-problem").innerText()).includes("before"), await page.locator(".cv-problem").innerText());
await page.locator(".cv-ipam-add button", { hasText: "Cancel" }).first().click();
await settle(page);

// Removing it gives the addresses back.
await expand("203.0.113.64/29");
await page.locator(".cv-ipam-ranges tbody tr", { hasText: "Guest pool" }).first()
  .locator("button", { hasText: "Remove" }).click();
await settle(page);
check("removing the pool returns its addresses to free", (await cellText("203.0.113.64/29", 4)) === "4",
  await cellText("203.0.113.64/29", 4));

// ------------------------- a device's own address, edited from here

await expand("192.0.2.128/25");
await page.locator(".cv-ipam-addresses tbody tr", { hasText: "192.0.2.130" }).first()
  .locator("button", { hasText: "Edit" }).click();
await settle(page);
const deviceForm = page.locator(".cv-ipam-addresses .cv-ipam-add").first();
check("editing a device's address says it edits the device",
  (await deviceForm.locator(".cv-help").innerText()).includes("on the diagram"),
  (await deviceForm.locator(".cv-help").innerText()).slice(0, 60));
await deviceForm.locator('.cv-field', { has: page.locator('span:text-is("Name")') })
  .locator("input").first().fill("LAB-SW renamed");
await deviceForm.locator('.cv-field', { has: page.locator('span:text-is("Address")') })
  .locator("input").first().fill("192.0.2.131");
await deviceForm.locator("button", { hasText: "Save" }).first().click();
await settle(page);

const moved = await page.evaluate(() => {
  const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === "n2");
  return { label: n.data.label, address: n.data.addresses[0].address };
});
check("the edit writes through to the device on the diagram",
  moved.label === "LAB-SW renamed" && moved.address === "192.0.2.131", JSON.stringify(moved));
check("and the register shows it where it now is",
  (await addressCell("192.0.2.131", "Name")) === "LAB-SW renamed", await addressCell("192.0.2.131", "Name"));

// Undo from the register itself: the diagram is behind this screen, and the
// shortcut is on the window rather than on the canvas.
await page.keyboard.press("Control+z");
await settle(page);
const back = await page.evaluate(() => {
  const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === "n2");
  return { label: n.data.label, address: n.data.addresses[0].address };
});
check("one undo puts the device back", back.label === "LAB-SW" && back.address === "192.0.2.130",
  JSON.stringify(back));

// ------------------------------------------------ the fuller record

await rowDo("192.0.2.128/25", "Add address");
await settle(page);
await field("Address").fill("192.0.2.200");
await field("Name").fill("Badge reader");
await field("Used as").selectOption("static");
await field("Hostname").fill("badge-01");
await field("FQDN").fill("badge-01.example.invalid");
await field("MAC").fill("00:00:5e:00:53:23");
await field("Owner").fill("Facilities");
await field("Purpose").fill("Door controller");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
await expand("192.0.2.128/25");
check("an address record carries a hostname", (await addressCell("192.0.2.200", "Hostname")) === "badge-01");
check("an owner", (await addressCell("192.0.2.200", "Owner")) === "Facilities");
check("a purpose", (await addressCell("192.0.2.200", "Purpose")) === "Door controller");
check("and what it is used as", (await addressCell("192.0.2.200", "Used as")) === "static",
  await addressCell("192.0.2.200", "Used as"));

// The filter box reaches all of it.
await page.locator(".cv-ipam-filter").fill("Facilities");
await settle(page);
// Other open subnets keep their heading and say they match nothing, so count
// the rows that are actually addresses.
const left = (await page.locator(".cv-ipam-addresses tbody tr").allInnerTexts())
  .filter((x) => /\d+\.\d+\.\d+\.\d+/.test(x));
check("the filter finds an address by its owner",
  left.length === 1 && left[0].includes("192.0.2.200"), left.join(" | "));
await page.locator(".cv-ipam-filter").fill("");
await settle(page);

// --------------------------------------------------------- tags
// A tag is worth nothing unless it can be set and then found, so both halves
// are driven here rather than only the filter grammar being unit-tested.
await page.locator(".cv-ipam-addresses tr", { hasText: "192.0.2.200" }).first()
  .locator("button", { hasText: "Edit" }).first().click();
await settle(page);
await field("Tags").fill("PCI, Door");
await page.locator(".cv-ipam-add button", { hasText: /^Save$/ }).first().click();
await settle(page);

const rowsMatching = async (q) => {
  await page.locator(".cv-ipam-filter").fill(q);
  await settle(page);
  return (await page.locator(".cv-ipam-addresses tbody tr").allInnerTexts())
    .filter((x) => /\d+\.\d+\.\d+\.\d+/.test(x));
};

let found = await rowsMatching("tag:pci");
check("a tag can be set and then found, whatever case it was typed in",
  found.length === 1 && found[0].includes("192.0.2.200"), found.join(" | "));

found = await rowsMatching("tag:pci tag:door");
check("two tags both have to match", found.length === 1, found.join(" | "));

found = await rowsMatching("tag:pc");
check("a tag matches exactly, so a partial word finds nothing", found.length === 0, found.join(" | "));

found = await rowsMatching("-tag:pci");
check("a leading minus excludes the tagged one",
  found.length > 0 && !found.some((x) => x.includes("192.0.2.200")), found.join(" | "));

found = await rowsMatching("source:typed tag:pci");
check("a field term and a tag term combine", found.length === 1, found.join(" | "));

// ------------------------------------------------- bulk actions
// The bar only appears once a filter is narrowing the list: "do this to all
// of them" is only a sensible offer when "them" is a chosen set.
await page.locator(".cv-ipam-filter").fill("");
await settle(page);
check("no bulk bar until something is filtered", (await page.locator(".cv-ipam-bulk").count()) === 0);

await page.locator(".cv-ipam-filter").fill("source:typed");
await settle(page);
check("a filter offers to act on what it found", (await page.locator(".cv-ipam-bulk").count()) === 1);

const typedBefore = (await page.locator(".cv-ipam-addresses tbody tr").allInnerTexts())
  .filter((x) => /\d+\.\d+\.\d+\.\d+/.test(x)).length;
await page.locator(".cv-ipam-bulk select").selectOption("add-tags");
await page.locator(".cv-ipam-bulk-value").fill("audited");
await settle(page);
const applyBtn = page.locator(".cv-ipam-bulk button").first();
check("the button says how many it will change", /Apply to \d+/.test(await applyBtn.innerText()),
  await applyBtn.innerText());
await applyBtn.click();
await settle(page);

const audited = await rowsMatching("tag:audited");
check("one decision tagged every match", audited.length === typedBefore && typedBefore > 1,
  `${audited.length} tagged of ${typedBefore} matched`);

// A bulk edit is one decision, so it undoes as one — the whole reason
// applyIpamBulk exists rather than a loop over updateIpamEntry.
await page.locator(".cv-ipam-filter").fill("");
await settle(page);
// Through the store rather than Ctrl+Z: the claim under test is that the whole
// bulk edit is a single commit, not that the keyboard shortcut is wired up.
await page.evaluate(() => window.__cvStore.getState().undo());
await settle(page);
const afterUndo = await rowsMatching("tag:audited");
check("and one undo puts all of them back", afterUndo.length === 0, `${afterUndo.length} still tagged`);

// "Hold as" holds the matches as one of the three kinds there are, chosen
// from a list. It was typed into the box the other actions use, and
// anything but the exact lower-case word made every match "in use" without
// a word: `Excluded`, a trailing space, what was left from a tag.
{
  await page.locator(".cv-ipam-filter").fill("source:typed");
  await settle(page);
  await page.locator(".cv-ipam-bulk select").first().selectOption("set-kind");
  await settle(page);
  const holdAs = page.locator("select.cv-ipam-bulk-value");
  check("Hold as offers the kinds to choose from, not a box to type one in",
    (await holdAs.count()) === 1 && (await page.locator("input.cv-ipam-bulk-value").count()) === 0);
  const kinds = (await holdAs.count()) ? await holdAs.locator("option").evaluateAll((os) => os.map((o) => o.value)) : [];
  check("the three there are", JSON.stringify(kinds) === JSON.stringify(["reserved", "in-use", "excluded"]), JSON.stringify(kinds));
  if (await holdAs.count()) await holdAs.selectOption("excluded");
  await page.locator(".cv-ipam-bulk button").first().click();
  await settle(page);
  const held = await page.evaluate(() => (window.__cvStore.getState().doc.ipam.entries ?? []).map((e) => e.kind));
  check("and every match is held as the one chosen", held.length > 1 && held.every((k) => k === "excluded"), JSON.stringify(held));
  await page.evaluate(() => window.__cvStore.getState().undo());
  await settle(page);
  await page.locator(".cv-ipam-bulk select").first().selectOption("add-tags");
  await page.locator(".cv-ipam-filter").fill("");
  await settle(page);
}

// ------------------------------ a subnet in a routing table of its own
// An address or a range added from the row of a subnet in another routing
// table is in that table. Both were filed in the Global one: the address
// under some Global subnet with this one still reading empty, and the range
// nowhere at all, where it could not be seen and so could not be removed.
{
  const lab = await page.evaluate(() => {
    window.__cvStore.getState().addIpamVrf({ name: "Lab" });
    const id = window.__cvStore.getState().doc.ipam.vrfs.find((v) => v.name === "Lab").id;
    window.__cvStore.getState().addIpamSubnet("198.18.5.0/24", { vrfId: id, name: "Lab users" });
    return id;
  });
  await settle(page);
  await rowDo("198.18.5.0/24", "Add address");
  await settle(page);
  await field("Name").fill("Lab server");
  await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
  await settle(page);
  const made = await page.evaluate(() => (window.__cvStore.getState().doc.ipam.entries ?? []).find((e) => e.label === "Lab server") ?? null);
  check("an address added from a subnet's row is in that subnet's routing table",
    made?.vrfId === lab && made?.address === "198.18.5.1", JSON.stringify(made));
  check("and counts in that subnet", (await cellText("198.18.5.0/24", 3)).includes("1 of 254"), await cellText("198.18.5.0/24", 3));

  await rowDo("198.18.5.0/24", "Add range");
  await settle(page);
  await field("From").fill("198.18.5.100");
  await field("To").fill("198.18.5.199");
  await field("Name").fill("Lab pool");
  await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
  await settle(page);
  check("a range added from it is drawn in it", (await cellText("198.18.5.0/24", 3)).includes("100 in a pool"), await cellText("198.18.5.0/24", 3));

  // A range that sits in no subnet has no row to be drawn in.
  const said = await page.evaluate(() => window.__cvStore.getState().addIpamRange({ from: "198.19.9.10", to: "198.19.9.20", kind: "dhcp" }));
  check("a range in no subnet is refused, not kept out of sight", /in no subnet/.test(said ?? ""), String(said));

  // Put back as it was: the routing table, its subnet, the address, the range.
  await page.evaluate(() => { for (let n = 0; n < 4; n += 1) window.__cvStore.getState().undo(); });
  await settle(page);
  check("(the register is as it was for what follows)", (await page.evaluate(() => (window.__cvStore.getState().doc.ipam.vrfs ?? []).length)) === 0);
}

// ------------------------------------------------- saved views
// A view holds only the query, never the rows it matched, so it cannot go
// stale — that is what is checked here: save, change the world, reopen.
await page.locator(".cv-ipam-filter").fill("");
await settle(page);
check("no view can be saved when nothing is filtered",
  (await page.locator("button", { hasText: "Save this view" }).count()) === 0);

await page.locator(".cv-ipam-filter").fill("tag:audited");
await settle(page);
// The name is asked for by the window itself: the engine's own prompt is
// not drawn on a Mac, where the button did nothing.
await page.locator("button", { hasText: "Save this view" }).first().click();
await settle(page);
check("the view's name is asked for in the window's own dialog", (await page.locator('[data-region="ask"] input').count()) === 1);
await page.locator('[data-region="ask"] input').fill("Needs auditing");
await page.keyboard.press("Enter");
await settle(page);
const views = await page.locator(".cv-ipam-views option").allInnerTexts();
check("a filter can be kept under a name", views.includes("Needs auditing"), views.join(" | "));

await page.locator(".cv-ipam-filter").fill("");
await settle(page);
await page.locator(".cv-ipam-views").selectOption({ label: "Needs auditing" });
await settle(page);
check("choosing it puts the filter back",
  (await page.locator(".cv-ipam-filter").inputValue()) === "tag:audited",
  await page.locator(".cv-ipam-filter").inputValue());

check("the view is stored as the query, not as the rows it matched",
  await page.evaluate(() => {
    const v = (window.__cvStore.getState().doc.ipam?.views ?? [])[0];
    return !!v && v.query === "tag:audited" && !("addresses" in v) && !("entries" in v);
  }));

await page.locator("button", { hasText: "Forget this view" }).first().click();
await settle(page);
check("and it can be forgotten again",
  !(await page.locator(".cv-ipam-views option").allInnerTexts()).includes("Needs auditing"));

await page.locator(".cv-ipam-filter").fill("");
await settle(page);

// -------------------------------------------------------------- the CSV export

const csv = await page.evaluate(async () => {
  const { ipamCsv } = await import("/src/lib/tableCsv.ts");
  return ipamCsv(window.__cvStore.getState().doc);
});
// Three devices and three typed records, plus the header.
check("the register exports a row per known address",
  csv.split("\n").filter(Boolean).length === 7, `${csv.split("\n").filter(Boolean).length} line(s)`);
check("the export carries the subnet, the device and the interface",
  csv.includes("192.0.2.128/25") && csv.includes("LAB-RTR") && csv.includes("Management"));
check("and what a typed address is held as",
  csv.includes("Warehouse printer 2") && csv.includes("in-use"), csv.split("\n").find((l) => l.includes("Warehouse")) ?? "");

// ------------------------------------------------ where, whose, which device, own fields

// Invented names throughout.
await page.locator('[data-region="register-setup"]').click();
await settle(page);
const section = (name) => page.locator(`.cv-ipam-setup-section[aria-label="${name}"]`);
const setupField = (sec, label) =>
  section(sec).locator(".cv-field", { has: page.locator(`span:text-is("${label}")`) }).locator("input, select").first();

const addPlace = async (sec, name) => {
  await section(sec).locator("button", { hasText: /^Add an? / }).click();
  await setupField(sec, "Name").fill(name);
  await section(sec).locator(".cv-ipam-add button", { hasText: "Add" }).click();
  await settle(page);
};
await addPlace("Sites", "Lab Site A");
await addPlace("Sites", "Lab Site B");
await addPlace("Tenants", "Lab Tenant");
check("a site is added to its list", (await section("Sites").locator("td", { hasText: "Lab Site A" }).count()) === 1);
check("a tenant is added to its list", (await section("Tenants").locator("td", { hasText: "Lab Tenant" }).count()) === 1);

await addPlace("Sites", "lab site a ");
check("the same site twice is refused, whatever the case",
  (await section("Sites").locator(".cv-problem").innerText()).includes("already"));
await section("Sites").locator("button", { hasText: "Cancel" }).click();

const addField = async (name, type, { choices, subnets = false, addresses = true } = {}) => {
  const sec = "Your own fields";
  await section(sec).locator("button", { hasText: "Add a field" }).click();
  await setupField(sec, "Name").fill(name);
  await setupField(sec, "Holds").selectOption(type);
  if (choices) await setupField(sec, "Choices, comma separated").fill(choices);
  const onSubnets = section(sec).locator("label", { hasText: "Subnets" }).locator("input");
  const onAddresses = section(sec).locator("label", { hasText: "Addresses" }).locator("input");
  if ((await onSubnets.isChecked()) !== subnets) await onSubnets.click();
  if ((await onAddresses.isChecked()) !== addresses) await onAddresses.click();
  await section(sec).locator(".cv-ipam-add button", { hasText: "Add" }).click();
  await settle(page);
};
await addField("Circuit ID", "text");
await addField("Tier", "choice", { choices: "gold, silver", subnets: true, addresses: true });
await addField("Cost", "number");
check("a field says what it is typed as in the filter box",
  (await section("Your own fields").innerText()).includes("circuit-id:"));
await addField("Tag", "text");
check("a field that would shadow a built-in filter is refused",
  (await section("Your own fields").locator(".cv-problem").innerText()).includes("already means"));
await section("Your own fields").locator("button", { hasText: "Cancel" }).click();

// ---- a subnet in a site, and an address that inherits it
await page.locator(".cv-register-tabs button", { hasText: "Addresses" }).click();
await settle(page);
await page.locator("button", { hasText: "Add subnet" }).first().click();
await settle(page);
await field("Subnet").fill("203.0.113.128/28");
await field("Site").selectOption({ label: "Lab Site A" });
await field("Tier").selectOption("gold");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
check("a subnet shows its site under its name",
  (await rowFor("203.0.113.128/28").innerText()).includes("Lab Site A"), await rowFor("203.0.113.128/28").innerText());

await rowDo("203.0.113.128/28", "Add address");
await settle(page);
await field("Name").fill("Lab camera");
await field("Tenant").selectOption({ label: "Lab Tenant" });
await field("Device on the diagram").selectOption({ label: "LAB-SW" });
await settle(page);
await field("Its interface").fill("Gi0/7");
await field("Circuit ID").fill("CKT-LAB-77");
await field("Cost").fill("forty");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
check("a value the field cannot hold is refused before anything is written",
  (await page.locator(".cv-problem").innerText()).includes("Cost is a number"),
  await page.locator(".cv-problem").innerText().catch(() => "no problem shown"));
await field("Cost").fill("40");
await page.locator(".cv-ipam-add button", { hasText: "Add" }).first().click();
await settle(page);
await expand("203.0.113.128/28");
const camera = (await page.locator(".cv-ipam-addresses tbody tr", { hasText: "Lab camera" }).count()) === 1;
check("the address is added", camera);
const addr = (await page.locator(".cv-ipam-addresses tbody tr", { hasText: "Lab camera" }).first().locator("td").first().innerText()).trim();
check("it takes its site from the subnet, and says so",
  (await addressCell(addr, "Site")) === "Lab Site A (from the subnet)", await addressCell(addr, "Site"));
check("its own tenant is its own", (await addressCell(addr, "Tenant")) === "Lab Tenant", await addressCell(addr, "Tenant"));
check("it is linked to the device on the diagram", (await addressCell(addr, "Device")) === "LAB-SW", await addressCell(addr, "Device"));
check("on the interface given", (await addressCell(addr, "Interface")) === "Gi0/7", await addressCell(addr, "Interface"));
check("its own fields are columns", (await addressCell(addr, "Circuit ID")) === "CKT-LAB-77", await addressCell(addr, "Circuit ID"));
check("and so is a number field", (await addressCell(addr, "Cost")) === "40", await addressCell(addr, "Cost"));

// ---- filtering by all of it
const filterBox = page.locator(".cv-ipam-filter");
const visibleAddresses = async () => page.locator(".cv-ipam-addresses tbody tr", { hasText: "Lab camera" }).count();
await filterBox.fill("circuit-id:ckt-lab");
await settle(page);
check("a custom field filters by its own name", (await visibleAddresses()) === 1);
await filterBox.fill('site:"lab site a" tenant:"lab tenant" device:lab-sw');
await settle(page);
check("site, tenant and device filter together", (await visibleAddresses()) === 1);
await filterBox.fill('site:"lab site b"');
await settle(page);
check("and exclude what does not match", (await visibleAddresses()) === 0);
await filterBox.fill("");
await settle(page);

// ---- the column chooser
await page.locator(".cv-ipam-columns > summary").click();
await page.locator(".cv-ipam-columns-list label", { hasText: "MAC" }).locator("input").uncheck();
await settle(page);
const headingsNow = (await page.locator(".cv-ipam-addresses").first().locator("thead th").allInnerTexts()).map((h) => h.trim().toLowerCase());
check("a hidden column leaves the table", !headingsNow.includes("mac") && headingsNow.includes("site"), headingsNow.join("|"));
check("and is remembered on this machine, as what is hidden",
  (await page.evaluate(() => localStorage.getItem("corelens.view.registerHiddenColumns"))) === '["mac"]');
await page.locator(".cv-ipam-columns-list label", { hasText: "MAC" }).locator("input").check();
await page.locator(".cv-ipam-columns > summary").click();
await settle(page);

// ---- removing a site in use leaves nothing pointing at it
await page.locator('[data-region="register-setup"]').click();
await settle(page);
check("a site says how much uses it",
  (await section("Sites").locator("tr", { hasText: "Lab Site A" }).innerText()).includes("Used by 1 record"));
await section("Sites").locator("tr", { hasText: "Lab Site A" }).locator("button", { hasText: "Remove" }).click();
await settle(page);
check("removing a site in use is asked about first, saying what names it",
  /1 record names it/.test(await page.locator('[data-region="ask"]').innerText().catch(() => "")) &&
  (await page.evaluate(() => window.__cvStore.getState().doc.ipam.sites.map((x) => x.name))).includes("Lab Site A"));
await page.locator('[data-region="ask"] [data-action="ask-yes"]').click();
await settle(page);
const leftover = await page.evaluate(() => {
  const ipam = window.__cvStore.getState().doc.ipam;
  return { sites: ipam.sites.map((x) => x.name), pointing: ipam.subnets.filter((x) => x.siteId).length };
});
check("the site is gone and nothing names it", leftover.sites.join() === "Lab Site B" && leftover.pointing === 0,
  JSON.stringify(leftover));

// ---- the history reads in names
await page.locator(".cv-register-tabs button", { hasText: "History" }).click();
await settle(page);
const history = await page.locator(".cv-register-body").innerText();
check("the history names the device and the field, not their ids",
  history.includes("LAB-SW") && history.includes("CKT-LAB-77") && !/\bn2\b/.test(history), history.slice(0, 400));

// ---- from an address to its device
// An address that belongs to a drawn device names it, and the name is the
// way there: the register closes and that device is selected on the diagram.
await page.locator(".cv-register-tabs button", { hasText: "Addresses" }).click();
await settle(page);
if ((await rowFor("192.0.2.128/25").count()) > 0) await expand("192.0.2.128/25");
{
  const link = page.locator('.cv-ipam-addresses tbody tr [data-action="show-on-diagram"]').first();
  const named = (await link.count()) ? (await link.innerText()).trim() : "";
  check("an address on a drawn device names the device as a link", named !== "", `${await page.locator('.cv-ipam-addresses [data-action="show-on-diagram"]').count()} links`);
  if (named) {
    await link.click();
    await settle(page);
    const went = await page.evaluate(() => {
      const s = window.__cvStore.getState();
      const node = s.doc.pages.flatMap((p) => p.nodes).find((n) => n.id === s.selectedNodeId);
      return { register: s.registerOpen, label: node?.data.label ?? null };
    });
    check("following it closes the register and selects that device on the diagram", went.register === false && went.label === named, JSON.stringify({ ...went, named }));
  }
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
