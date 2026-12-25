// Drives the change report against the real panel.
//
// The report tells the review's own comparison of a crawl with the page,
// before anything is pressed. That comparison is unit-tested. What those
// tests cannot show is that a crawl result actually reaches the report and
// renders, that the report and the review opened after it say the same of
// one crawl, and that a line of the report shows on the diagram what it is
// about. That path runs through the Tauri event bridge, which does not exist
// in a browser. So the bridge is stubbed here and a crawl result is
// delivered exactly the way the backend delivers one. Everything above the
// stub is the real application. Invented names and documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/change.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

// A diagram drawn by an earlier crawl: a core switch with a cable to each
// of two others.
const drawn = (id, label, type, role, address, x, y) => ({
  id, type: "device", position: { x, y }, width: 176, height: 96,
  data: { label, hostname: label, role, deviceType: type, tags: ["discovered"],
    addresses: [{ id: `a-${id}`, label: "Management", address, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true },
});
const project = {
  meta: {
    id: "change-fixture", name: "Change fixture", customer: "", site: "", ticket: "",
    engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false,
  },
  documentVersion: 1,
  document: {
    nodes: [
      drawn("n1", "CORE-SW", "core-switch", "Core switch", "192.0.2.1", 0, 0),
      drawn("n2", "ACC-SW", "access-switch", "Access switch", "192.0.2.2", 0, 260),
      drawn("n3", "OLD-SW", "access-switch", "Access switch", "192.0.2.9", 300, 260),
    ],
    edges: [
      { id: "e1", source: "n1", target: "n2", sourceHandle: "b", targetHandle: "t", type: "live",
        data: { sourcePortLabel: "Gi1/0/1", targetPortLabel: "Gi0/1", label: "", notes: "Discovered: cdp",
          pathType: "smoothstep", direction: "forward", width: 2, color: "#2fbf6b",
          enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } },
      { id: "e2", source: "n1", target: "n3", sourceHandle: "b", targetHandle: "t", type: "live",
        data: { sourcePortLabel: "Gi1/0/3", targetPortLabel: "Gi0/1", label: "", notes: "Discovered: cdp",
          pathType: "smoothstep", direction: "forward", width: 2, color: "#2fbf6b",
          enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } },
    ],
    probes: [], canvas: {},
  },
};

const neighbor = (name, local, remote, ip) => ({
  deviceId: name, shortName: name,
  addresses: ip ? [{ ip, interface: null, isManagement: true }] : [],
  localInterface: local, remoteInterface: remote, platform: null, capabilities: [],
  version: null, class: "switch", discoveredBy: "cdp", chassisId: null, vendor: null,
});
const device = (hostname, address, neighbors = []) => ({
  hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }],
  probeTarget: address, class: "switch", platform: null, version: null,
  neighbors, hops: 0, reachedBy: "ssh", attached: [],
});

// OLD-SW is gone: the core it was cabled to was read and does not name it
// any more. ACC-SW has moved to Gi1/0/9. NEW-SW has appeared.
const crawlResult = {
  devices: [
    device("CORE-SW", "192.0.2.1", [
      neighbor("ACC-SW", "Gi1/0/9", "Gi0/1", "192.0.2.2"),
      neighbor("NEW-SW", "Gi1/0/5", "Gi0/1", "192.0.2.5"),
    ]),
    device("ACC-SW", "192.0.2.2"),
  ],
  // NEW-SW was seen and not logged into: a crawl hands every neighbour
  // nobody reached over in this list as well, which is the row the results
  // table offers it on, unticked.
  notVisited: [neighbor("NEW-SW", "Gi1/0/5", "Gi0/1", "192.0.2.5")],
  failures: [],
  cancelled: false,
};
// The diagram as it stands: every device answers and the cable is where it is drawn.
const sameResult = {
  devices: [
    device("CORE-SW", "192.0.2.1", [neighbor("ACC-SW", "Gi1/0/1", "Gi0/1", "192.0.2.2"), neighbor("OLD-SW", "Gi1/0/3", "Gi0/1", "192.0.2.9")]),
    device("ACC-SW", "192.0.2.2", [neighbor("CORE-SW", "Gi0/1", "Gi1/0/1", "192.0.2.1")]),
    device("OLD-SW", "192.0.2.9", [neighbor("CORE-SW", "Gi0/1", "Gi1/0/3", "192.0.2.1")]),
  ],
  notVisited: [],
  failures: [],
  cancelled: false,
};

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1100 } });
// A device's inspector is tabbed; the control a check wants is under
// its tab, and the choice holds across selections.
const inspectorTab = async (name) => {
  const tab = page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${name}$`) });
  if (await tab.count()) { await tab.click(); await settle(page); }
};

await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));

  // The smallest thing that behaves like Tauri's bridge: callbacks can be
  // registered, listeners remembered, and every other command answers
  // harmlessly rather than throwing and taking the panel down with it.
  const listeners = {};
  const callbacks = {};
  let next = 1;
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) {
      const id = next++;
      callbacks[id] = cb;
      return id;
    },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") {
        listeners[args.event] = args.handler;
        return Promise.resolve(next++);
      }
      // Once the bridge exists the app takes the desktop path, so the two
      // calls that gate the project screen have to answer for real.
      if (cmd === "list_projects") {
        return Promise.resolve([
          {
            id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
            engineer: "", description: "", created_at: p.meta.createdAt,
            updated_at: p.meta.updatedAt, archived: false,
          },
        ]);
      }
      if (cmd === "load_project") {
        return Promise.resolve({
          meta: {
            id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
            engineer: "", description: "", created_at: p.meta.createdAt,
            updated_at: p.meta.updatedAt, archived: false,
          },
          document_version: p.documentVersion,
          document: p.document,
        });
      }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      // Anything else answers with an empty list. Components ask for
      // collections, and null makes them throw on `.length`.
      return Promise.resolve([]);
    },
  };
}, { p: project });

page.on("console", (m) => { if (m.type() === "error") console.log("PAGE ERROR:", m.text().slice(0, 200)); });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await page.waitForSelector(".react-flow__node");

await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);

check("no report before a crawl has run", (await page.locator(".cv-change").count()) === 0);

await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), crawlResult);
await settle(page);

const report = page.locator(".cv-change");
// A line of the report: its title, and the words after it.
const linesUnder = (group) => report.locator(`.cv-change-group[data-group="${group}"] li`);
const titlesUnder = (group) => linesUnder(group).locator(".cv-change-title").allTextContents();
// The review, opened by Add with every row ticked, and closed again.
const review = page.locator(".cv-reconcile");
const reviewTitles = (kind) => review.locator(`.cv-reconcile-group.is-${kind} .cv-reconcile-title`).allTextContents();
const openReview = async () => {
  await page.locator("button", { hasText: /^Select all \d+$/ }).first().click();
  await settle(page);
  await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
  await review.waitFor();
  await settle(page);
};
const closeReview = async () => {
  await review.locator("button", { hasText: /^Cancel$/ }).click();
  await settle(page);
};
const sorted = (xs) => [...xs].sort();
const same = (a, b) => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));

check("a finished crawl produces a change report, before anything is pressed", (await report.count()) === 1 && (await review.count()) === 0);

if (await report.count()) {
  const text = await report.innerText();
  check("it says a device has gone", /Gone/.test(text) && /OLD-SW/.test(text), text.slice(0, 200));
  check("it says a device is new", /New/.test(text) && /NEW-SW/.test(text));
  check("it reports the link that moved port", /Gi1\/0\/1/.test(text) && /Gi1\/0\/9/.test(text), text.slice(0, 400));

  const gone = await linesUnder("gone").allTextContents();
  check("only the missing device is listed as gone", gone.length === 1 && gone[0].includes("OLD-SW was not found"), JSON.stringify(gone));
  // This run has no subnet limit: what was not found is told, and the
  // line says the review will not offer to remove it.
  check("with no subnet limit the line says the review does not offer to remove it", gone.length === 1 && /no subnet limit/.test(gone[0]) && /does not offer to remove it/.test(gone[0]) && (await linesUnder("gone").first().getAttribute("data-only-told")) === "yes", JSON.stringify(gone));

  const added = await titlesUnder("new");
  check(
    "a device that has not changed is not called new",
    added.length === 1 && added[0].includes("NEW-SW") && !added.some((a) => a.includes("CORE-SW")),
    JSON.stringify(added),
  );
  const linksGone = await titlesUnder("links-gone");
  const linksNew = await titlesUnder("links-new");
  check("the cable that moved port is a link gone and a link new", linksGone.length === 1 && /CORE-SW Gi1\/0\/1 – ACC-SW Gi0\/1/.test(linksGone[0]) && linksNew.some((l) => l.includes("CORE-SW Gi1/0/9") && l.includes("ACC-SW Gi0/1")), `${JSON.stringify(linksGone)} ${JSON.stringify(linksNew)}`);

  // The report is a report. Pressing nothing must change nothing.
  const nodes = await page.locator(".react-flow__node").count();
  check("reporting draws nothing on its own", nodes === 3, `${nodes} nodes`);

  // "OLD-SW is gone" is only useful if you can see which box that is.
  const goneLine = linesUnder("gone").locator(".cv-change-show").first();
  check("a change can be gone to from the report", (await goneLine.count()) === 1);
  if (await goneLine.count()) {
    await goneLine.click();
    await settle(page);
    const title = await page.locator(".cv-inspector-title").first().innerText();
    // A selected device is named in the inspector's title and has its tabs.
    check("clicking it selects the device the line is about",
      !/^Diagram$/.test(title.trim()) && (await page.locator(".cv-inspector-tabs").count()) === 1, title.replace(/\n/g, " ").slice(0, 40));
    await inspectorTab("Identity");
    const label = await page.locator(".cv-inspector input").first().inputValue();
    check("and it is the right one", label === "OLD-SW", label);
    check("going to a change still changes nothing",
      (await page.locator(".react-flow__node").count()) === 3);
  }
  // A link that went is shown the same way: the line selects the link drawn.
  const linkLine = linesUnder("links-gone").locator(".cv-change-show").first();
  if (await linkLine.count()) {
    await linkLine.click();
    await settle(page);
    const picked = await page.evaluate(() => { const s = window.__cvStore.getState(); return { node: s.selectedNodeId, edge: s.selectedEdgeId }; });
    check("a link gone can be gone to: its line selects the link drawn", picked.edge === "e1" && picked.node === null, JSON.stringify(picked));
  } else {
    check("a link gone can be gone to: its line selects the link drawn", false, "no line to press");
  }
  // A device not drawn yet has nowhere to go to.
  check("a new device, not drawn yet, is a line and no button", (await linesUnder("new").locator(".cv-change-show").count()) === 0 && (await linesUnder("new").locator(".cv-change-title").count()) === 1);

  // The review opened after it lists the same comparison: what the report
  // called new is what the review offers to add, and with no subnet limit
  // neither offers anything for removal.
  await openReview();
  const offeredNew = await reviewTitles("added");
  check("what the report calls new is what the review offers to add", same(offeredNew, [...added, ...linksNew]), `${JSON.stringify(sorted(offeredNew))} against ${JSON.stringify(sorted([...added, ...linksNew]))}`);
  check("with no subnet limit the review offers nothing for removal, as the report said", (await reviewTitles("removed")).length === 0 && !((await review.innerText()).includes("OLD-SW")));
  check("the report stays where it was, above the review", (await report.count()) === 1 && (await report.evaluate((el) => Boolean(el.compareDocumentPosition(document.querySelector(".cv-reconcile")) & Node.DOCUMENT_POSITION_FOLLOWING))));
  await closeReview();
  check("reading the review changed nothing either", (await page.locator(".react-flow__node").count()) === 3);

  // Inside a subnet limit the same device and link are proposals, and the
  // report and the review name the same ones in the same words.
  const limit = page.locator('input[aria-label="Stay inside these subnets 1"]');
  if (await limit.count()) {
    await limit.fill("192.0.2.0/24");
    await settle(page);
    const goneIn = await linesUnder("gone").allTextContents();
    check("inside a subnet limit the device not found is one the review will offer to remove", goneIn.length === 1 && /is inside this run's subnets, and the devices it was cabled to were read and none reports it/.test(goneIn[0]) && (await linesUnder("gone").first().getAttribute("data-only-told")) === null, JSON.stringify(goneIn));
    const reportGone = [...(await titlesUnder("gone")), ...(await titlesUnder("links-gone"))];
    const reportNew = [...(await titlesUnder("new")), ...(await titlesUnder("links-new"))];
    const reportChanged = await titlesUnder("changed");
    const reportMoved = await titlesUnder("moved");
    await openReview();
    const notFound = await review.locator(".cv-reconcile-group.is-removed li").evaluateAll((lis) => lis.map((li) => [li.querySelector("input").checked, li.querySelector(".cv-reconcile-title").textContent]));
    check("the review offers, unticked, to remove what the report called gone", same(notFound.map((r) => r[1]), reportGone) && notFound.every((r) => r[0] === false) && reportGone.length === 2, `${JSON.stringify(notFound)} against ${JSON.stringify(reportGone)}`);
    check("and to add what the report called new", same(await reviewTitles("added"), reportNew), JSON.stringify(await reviewTitles("added")));
    // Every finding of the report is a row of the review; what the review
    // lists besides is counted under the report, never left unsaid.
    const reviewChanged = await reviewTitles("changed");
    const asides = [await report.locator('[data-hint="change-reread"]').count(), await report.locator('[data-hint="change-located"]').count()];
    check("what the report calls changed or moved is in the review under the same name", reportChanged.every((c) => reviewChanged.includes(c)) && same(await reviewTitles("moved"), reportMoved) && (reviewChanged.length === reportChanged.length || asides.some((n) => n > 0)), `${JSON.stringify(reviewChanged)} against ${JSON.stringify(reportChanged)}`);
    await closeReview();
    // The same devices from a run that was stopped: what it does not show,
    // it may only not have got to. Nothing is gone and no removal offered.
    // Nor is a device gone that the run failed on.
    for (const [what, over] of [
      ["a run that was stopped", { cancelled: true }],
      ["a run the missing device refused the login of", { failures: [{ address: "192.0.2.9", reason: "the login was refused", kind: "auth-rejected" }] }],
    ]) {
      await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), { ...crawlResult, ...over });
      await settle(page);
      const text = (await report.count()) ? await report.innerText() : "";
      check(`${what} calls no device gone`, /NEW-SW/.test(text) && !/OLD-SW/.test(text), text.slice(0, 300));
      await openReview();
      const offered = await reviewTitles("removed");
      check(`and ${what} offers no removal of it`, !offered.some((x) => x.includes("OLD-SW")) && (what.endsWith("stopped") ? offered.length === 0 : true), JSON.stringify(offered));
      await closeReview();
    }
    await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), crawlResult);
    await settle(page);
    await limit.fill("");
    await settle(page);
  } else {
    check("inside a subnet limit the device not found is one the review will offer to remove", false, "the subnet limit's field was not found");
  }
}

if (process.argv[2]) {
  await page.locator(".cv-change").first().scrollIntoViewIfNeeded().catch(() => {});
  await settle(page);
  const box = await page.locator(".cv-change").first().boundingBox().catch(() => null);
  await page.screenshot({
    path: `${process.argv[2]}/change-report.png`,
    clip: box ? { x: box.x - 12, y: box.y - 12, width: Math.min(box.width + 24, 1580), height: box.height + 24 } : undefined,
  });
}
// A crawl that finds the diagram as it is drawn.
await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), sameResult);
await settle(page);
{
  const state = (await report.count()) ? await report.getAttribute("data-state") : null;
  const text = (await report.count()) ? await report.innerText() : "";
  check("a crawl that finds everything where it is drawn says nothing has changed", state === "same" && /Nothing this crawl read has changed/.test(text) && (await report.locator(".cv-change-group").count()) === 0, `${state} ${text.slice(0, 300)}`);
}

// ------------------------------------------------ what the tables say differently
// Read a second time after a trunk lost a VLAN: the switch it was taken off
// is named with the trunk, the switch whose root port moved with the tree,
// and the third with neither. The review lists them in the same words.
{
  const switchOf = (d, vlans, root, blocked) => ({
    ...d,
    ports: [{ port: "Gi1/0/1", description: "", status: "connected", vlan: "trunk", duplex: "full", speed: "10G", media: "" }],
    portVlans: [{ port: "Gi1/0/1", mode: "trunk", vlan: 1, trunkVlans: vlans }],
    vlans: [{ id: 10, name: "DATA", status: "active", ports: [] }, { id: 30, name: "LAB", status: "active", ports: [] }],
    spanningTree: [{ instance: "VLAN0030", vlan: 30, protocol: null, rootBridge: "0200.0000.0001", rootPort: root, rootPriority: 32798, bridgeAddress: null, isRoot: false, ports: [{ port: blocked, role: "Altn", state: "BLK", cost: 4 }] }],
  });
  const read = (first, second) => ({ ...sameResult, devices: [
    switchOf(sameResult.devices[0], first, "Gi1/0/1", "Gi1/0/2"),
    switchOf(sameResult.devices[1], [10, 30], ...second),
    switchOf(sameResult.devices[2], [10, 30], "Gi1/0/1", "Gi1/0/2"),
  ] });
  await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), read([10, 30], ["Gi1/0/1", "Gi1/0/2"]));
  await settle(page);
  await openReview();
  await review.locator("button", { hasText: /^Apply/ }).click();
  await settle(page);
  await page.waitForTimeout(20);
  await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), read([10], ["Gi1/0/2", "Gi1/0/1"]));
  await page.waitForFunction(() => document.querySelector(".cv-change")?.dataset.state === "changed");
  const text = await report.innerText();
  const lines = await linesUnder("changed").allTextContents();
  check("a second run says on which switch a trunk lost a VLAN and on which the root port moved, and never that nothing changed",
    !/Nothing this crawl read has changed/.test(text) && lines.length === 2
      && lines.some((l) => /^CORE-SW/.test(l) && l.includes("Trunk Gi1/0/1: VLAN 30 no longer carried"))
      && lines.some((l) => /^ACC-SW/.test(l) && l.includes("Spanning tree VLAN0030: root port Gi1/0/1 → Gi1/0/2")), JSON.stringify(lines));
  check("and counts the device in which nothing differs apart", /^1 device had its tables read again with nothing in them different/.test((await report.locator('[data-hint="change-reread"]').innerText()).trim()), text.slice(0, 500));
  await openReview();
  const listed = await review.locator(".cv-reconcile-group.is-changed li").allTextContents();
  check("the review lists them in the same words, and the third as read again",
    listed.length === 3 && listed.some((l) => /CORE-SW/.test(l) && /no longer carried/.test(l)) && listed.some((l) => /ACC-SW/.test(l) && /root port/.test(l)) && listed.some((l) => /OLD-SW/.test(l) && /read again/.test(l)), JSON.stringify(listed));
  if (process.argv[2]) await page.locator(".cv-change").first().screenshot({ path: `${process.argv[2]}/second-run.png` });
  await closeReview();
  await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), sameResult);
  await settle(page);
}

// ------------------------------------------------ a run of several dozen devices
// The results table sorts by its headings, and a tick under a sort is the
// row's own. The review of that many changes has a filter box, and each
// kind is ticked or unticked at once, the changes shown and no other.
{
  const floor = Array.from({ length: 36 }, (_, i) => device(`FLOOR-SW-${String(i + 1).padStart(2, "0")}`, `198.51.100.${i + 1}`));
  // Met out of order, as a run meets them.
  const met = [...floor.slice(18), ...floor.slice(0, 18)];
  await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), { devices: met, notVisited: [], failures: [], cancelled: false });
  await settle(page);
  const table = page.locator('[data-region="discover-results"]');
  const column = async (n) => (await table.locator(`tbody tr td:nth-child(${n})`).allInnerTexts()).map((x) => x.trim());
  const heading = (key) => table.locator(`thead [data-column="${key}"]`);
  const sortedBy = () => table.locator("thead th[aria-sort]").evaluateAll((ths) => ths.map((th) => `${th.querySelector("button").dataset.column} ${th.getAttribute("aria-sort")}`).join(","));

  const asMet = await column(2);
  const byName = [...asMet].sort((a, b) => a.localeCompare(b, "en", { numeric: true, sensitivity: "base" }));
  check("the results table lists the devices in the order the run met them",
    floor.every((f) => asMet.includes(f.hostname)) && asMet.indexOf("FLOOR-SW-19") < asMet.indexOf("FLOOR-SW-01") && (await sortedBy()) === "", asMet.join(","));
  await heading("name").click();
  await settle(page);
  check("a press on Device sorts by name", JSON.stringify(await column(2)) === JSON.stringify(byName) && (await sortedBy()) === "name ascending", `${await sortedBy()} ${(await column(2)).join(",")}`);
  await heading("name").click();
  await settle(page);
  check("a second press turns the order round", JSON.stringify(await column(2)) === JSON.stringify([...byName].reverse()) && (await sortedBy()) === "name descending", `${await sortedBy()} ${(await column(2)).join(",")}`);

  // A tick under a sort is the row's own, whatever order the rows are then shown in.
  const ticked = () => table.locator("tbody tr").evaluateAll((trs) => trs.filter((tr) => tr.querySelector("input").checked).map((tr) => tr.children[1].textContent.trim()));
  const tickedBefore = await ticked();
  const firstShown = (await column(2))[0];
  const firstBox = table.locator("tbody tr").first().locator("input");
  check("each tick is named for its device", (await firstBox.getAttribute("aria-label")) === `Include ${firstShown}`, await firstBox.getAttribute("aria-label"));
  await firstBox.click();
  await settle(page);
  check("a tick under a sort unticks the row pressed and no other", tickedBefore.includes(firstShown) && same(await ticked(), tickedBefore.filter((n) => n !== firstShown)), `${firstShown}: ${(await ticked()).length} of ${tickedBefore.length}`);
  await heading("name").click();
  await settle(page);
  check("a third press gives the run's order back", JSON.stringify(await column(2)) === JSON.stringify(asMet) && (await sortedBy()) === "", `${await sortedBy()} ${(await column(2)).join(",")}`);
  check("and the tick stayed with its device", same(await ticked(), tickedBefore.filter((n) => n !== firstShown)));

  await heading("address").click();
  await settle(page);
  const addresses = await column(5);
  const quad = (a) => a.split(".").map(Number);
  const byAddress = [...addresses].sort((a, b) => { const [x, y] = [quad(a), quad(b)]; for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i] - y[i]; return 0; });
  check("Probe address sorts as addresses, not as text",
    JSON.stringify(addresses) === JSON.stringify(byAddress) && addresses.indexOf("198.51.100.10") === addresses.indexOf("198.51.100.9") + 1 && (await sortedBy()) === "address ascending",
    `${await sortedBy()} ${addresses.join(",")}`);

  await openReview();
  const added = review.locator(".cv-reconcile-group.is-added");
  const addedCount = async () => (await added.locator('[data-field="review-count"]').innerText()).trim();
  const applying = async () => Number(((await review.locator("button", { hasText: /^Apply \d+ changes?$/ }).innerText()).match(/\d+/) ?? ["-1"])[0]);
  const total = await review.locator("li").count();
  const news = await reviewTitles("added");
  check("a run of several dozen new devices is a review of more than thirty changes", total > 30 && floor.every((f) => news.includes(f.hostname)), `${total}: ${news.join(",")}`);
  const box = review.locator('[data-region="review-filter"]');
  check("a review that long has a filter box", (await box.count()) === 1);
  check("and each kind says how many of its changes are ticked", (await addedCount()) === `${news.length} of ${news.length} ticked`, await addedCount());
  const applyingBefore = await applying();

  const thirties = floor.slice(29).map((f) => f.hostname);
  await box.fill("floor-sw-3");
  await settle(page);
  check("typing into it leaves the changes that match, without regard to case", same(await review.locator(".cv-reconcile-title").allTextContents(), thirties), (await review.locator(".cv-reconcile-title").allTextContents()).join(","));
  const filtered = ((await review.locator('[data-hint="review-filtered"]').innerText().catch(() => "")) ?? "").trim();
  check("and it says how many are shown, and that Apply takes what is ticked beyond them", filtered === `7 of ${total} shown. Apply takes every ticked change, shown or not.`, filtered);
  check("the kind still counts every change it has, and Apply every tick", (await addedCount()) === `${news.length} of ${news.length} ticked` && (await applying()) === applyingBefore, `${await addedCount()} ${await applying()}`);
  await added.locator('[data-action="review-none"]').click();
  await settle(page);
  check("None, under a filter, unticks the changes shown", (await applying()) === applyingBefore - 7 && (await addedCount()) === `${news.length - 7} of ${news.length} ticked`, `${await applying()} ${await addedCount()}`);
  await box.fill("");
  await settle(page);
  const unticked = await added.locator("li").evaluateAll((lis) => lis.filter((li) => !li.querySelector("input").checked).map((li) => li.querySelector(".cv-reconcile-title").textContent));
  check("and no other: with the filter cleared, only those are unticked", same(unticked, thirties) && (await added.locator("li").count()) === news.length, unticked.join(","));
  await added.locator('[data-action="review-all"]').click();
  await settle(page);
  check("All ticks every change of the kind again", (await applying()) === applyingBefore && (await addedCount()) === `${news.length} of ${news.length} ticked`, `${await applying()} ${await addedCount()}`);
  await closeReview();
}

// ------------------------------------------------ the report once a result was applied
// A run whose devices brought their routes is added to the diagram. The
// report under "Applied …" then tells of that same result: it confirms the
// diagram matches the run, and does not offer the devices the tables they
// have just been given as tables "read again".
{
  const route = { family: 4, prefix: "203.0.113.0/24", protocol: "S", nextHops: ["198.51.100.254"], interface: null, distance: 1, metric: 0 };
  const routed = ["RT-EXAMPLE-1", "RT-EXAMPLE-2", "RT-EXAMPLE-3", "RT-EXAMPLE-4"].map((name, i) => ({ ...device(name, `198.51.100.${201 + i}`), routes: [route] }));
  const plain = ["SW-EXAMPLE-1", "SW-EXAMPLE-2"].map((name, i) => device(name, `198.51.100.${211 + i}`));
  // With every device already drawn found where it is, so nothing else differs.
  await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), { devices: [...sameResult.devices, ...routed, ...plain], notVisited: [], failures: [], cancelled: false });
  await settle(page);
  await openReview();
  const offered = await reviewTitles("added");
  check("a run of routed and plain devices is offered for adding", [...routed, ...plain].every((d) => offered.includes(d.hostname)), offered.join(","));
  await review.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
  await settle(page);
  // The report compares again after a pause once the page has changed.
  await page.waitForFunction(() => document.querySelector(".cv-change")?.dataset.state === "same", null, { timeout: 10_000 }).catch(() => {});
  const state = (await report.count()) ? { state: await report.getAttribute("data-state"), applied: await report.getAttribute("data-applied") } : null;
  const text = (await report.count()) ? (await report.innerText()).replace(/\s+/g, " ") : "";
  check("once its changes are applied the report says the diagram matches the run, not that nothing has changed",
    state?.state === "same" && state.applied === "true" && /The diagram now matches this run/.test(text) && !/Nothing this crawl read has changed/.test(text), `${JSON.stringify(state)} ${text.slice(0, 300)}`);
  check("and does not count the devices that took the run's tables as read again", (await report.locator('[data-hint="change-reread"]').count()) === 0 && !/read again/.test(text), text.slice(0, 300));
  // The same result looked at again in the review has nothing left to offer.
  const again = page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last();
  if (await again.count()) {
    await page.locator("button", { hasText: /^Select all \d+$/ }).first().click().catch(() => {});
    await settle(page);
    await again.click();
    await settle(page);
    const left = (await review.count()) ? await review.locator(".cv-reconcile-title").allTextContents() : [];
    check("the review of the same result offers none of it again", left.length === 0, left.join(","));
    if (await review.count()) await closeReview();
  }
}

await browser.close();
console.log(failures === 0 ? "\nall change-report checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
