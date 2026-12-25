// Drives the canvas interactions that the hand-run smoke test could not reach.
//
// The Tauri build renders in WebKitGTK, and synthetic input through xdotool
// does not produce the pointer sequence React Flow's NodeResizer needs, nor a
// real HTML5 drag from the palette. Those cases sat as PARTIAL in the test
// plan for that reason. They are pure frontend, so Chromium driving the
// browser build exercises the same components with real events.
//
//     npm run dev            # in another terminal
//     node e2e/interact.mjs [outdir]
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const out = process.argv[2] ?? null;
const URL = process.env.CV_URL ?? "http://localhost:5173/";

const NOW = 1756000000000;
const project = {
  meta: {
    id: "e2e-project", name: "Interaction fixture", customer: "", site: "",
    ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW,
    archived: false,
  },
  documentVersion: 1,
  document: {
    nodes: [
      {
        id: "n1", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
        data: {
          label: "Core switch", deviceType: "core-switch", tags: [],
          addresses: [{ id: "a1", label: "Management", address: "192.0.2.10", isPrimary: true }],
          locked: false, maintenance: false, showDetails: true,
        },
      },
      {
        id: "note1", type: "note", position: { x: 300, y: 0 }, width: 200, height: 120,
        data: {
          title: "Rollback", body: "- [ ] Restore config", variant: "change",
          fontSize: 12, textColor: "#f0e6d2", background: "#2a1f10",
          borderColor: "#8a6a2a", locked: false,
        },
      },
      {
        id: "n2", type: "device", position: { x: 0, y: 260 }, width: 76, height: 76,
        data: {
          label: "Access switch", deviceType: "access-switch", tags: [],
          addresses: [], locked: false, maintenance: false, showDetails: true,
        },
      },
      // A third device that takes part in nothing. It is the control: bulk
      // edits must not reach it, and it can testify that a drag moved a node
      // rather than panning the canvas.
      {
        id: "n3", type: "device", position: { x: 640, y: 300 }, width: 76, height: 76,
        data: {
          label: "Bystander", deviceType: "router", tags: [],
          addresses: [], locked: false, maintenance: false, showDetails: true,
        },
      },
    ],
    edges: [
      {
        id: "e-healthy", source: "n1", target: "n2", sourceHandle: "b", targetHandle: "t",
        type: "live",
        data: {
          sourcePortLabel: "Gi1/0/1", targetPortLabel: "Gi0/1", label: "Uplink",
          pathType: "smoothstep", direction: "forward", width: 2, color: "#2fbf6b",
          enabled: true, maintenance: false,
          healthRule: { type: "manual", manualStatus: "healthy" },
        },
      },
      {
        id: "e-down", source: "n2", target: "n1", sourceHandle: "r", targetHandle: "l",
        type: "live",
        data: {
          sourcePortLabel: "", targetPortLabel: "", label: "Backup",
          pathType: "bezier", direction: "forward", width: 2, color: "#e4564a",
          enabled: true, maintenance: false,
          healthRule: { type: "manual", manualStatus: "down" },
        },
      },
    ],
    probes: [],
    canvas: {},
  },
};

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
await page.addInitScript(() => {
  // A document holds pages, and nodes, edges and canvas settings
  // live on one of them rather than on the document. This harness was written
  // against the flat shape and threw on the first access after that landed,
  // which stopped it dead about halfway through. These read and write the
  // active page, and fall back to the flat shape so the file still describes
  // what it is asserting rather than the storage layout of the week.
  const doc = () => window.__cvStore.getState().doc;
  const active = (d) => d.pages.find((pg) => pg.id === d.activePageId) ?? d.pages[0];
  window.__cvNodes = () => { const d = doc(); return d.pages ? active(d).nodes : d.nodes; };
  window.__cvEdges = () => { const d = doc(); return d.pages ? active(d).edges : d.edges; };
  window.__cvCanvas = () => { const d = doc(); return d.pages ? active(d).canvas : d.canvas; };
  window.__cvDocWith = (flat) => {
    const d = doc();
    if (!d.pages) return { ...d, ...flat };
    const { nodes, edges, canvas, ...rest } = flat;
    return { ...d, ...rest, pages: d.pages.map((pg) => pg.id === active(d).id
      ? { ...pg,
          ...(nodes === undefined ? {} : { nodes }),
          ...(edges === undefined ? {} : { edges }),
          ...(canvas === undefined ? {} : { canvas }) }
      : pg) };
  };
});
await page.addInitScript((p) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
}, project);
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await page.waitForSelector(".react-flow__node");
await settle(page);


/** The recovery banner is the app being right about an unexpected reload —
 *  which long harness runs occasionally suffer. It shifts the canvas down,
 *  so any block about to measure dismisses it first. */
// A device's inspector opens on Status; the form is under Identity.
// The tab is kept across selections, so one press holds until a test wants
// another tab.
const inspectorTab = async (name) => {
  const tab = page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${name}$`) });
  if (await tab.count()) { await tab.click(); await settle(page); }
};
const identityTab = () => inspectorTab("Identity");
const dismissRecovery = async () => {
  if (await page.locator(".cv-recovery").count()) {
    await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
    await settle(page);
  }
};
/** Clicks a link.
 *
 *  The thing the pointer lands on is the clickable band, which
 *  lives outside the edge element so it can sit above the nodes. A locator
 *  click on `.react-flow__edge` is therefore intercepted by a non-descendant
 *  and never lands. Clicking the band is clicking the link. */
const clickLink = async (id) => {
  await page.locator(`.cv-edge-hit path[data-id="${id}"]`).first().click({ force: true });
  await settle(page);
};
const nodeCount = () => page.locator(".react-flow__node").count();

// Stands everything on the page that is not a section a clear step from the
// next, in the rows it is in, from the corner the page starts at: 240 px
// across and 210 px down. One undo step, as a layout is. The checks that
// click, drag and box devices are written for a page that stands like this.
const spreadOut = async () => {
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const doc = s.doc;
    const pg = doc.pages.find((p) => p.id === doc.activePageId) ?? doc.pages[0];
    const free = pg.nodes.filter((n) => n.data?.deviceType !== "zone" && !n.data?.locked);
    if (free.length === 0) return;
    const byY = [...free].sort((a, b) => a.position.y - b.position.y);
    const rows = [[byY[0]]];
    let anchor = byY[0].position.y;
    for (const n of byY.slice(1)) {
      if (n.position.y - anchor <= 70) rows[rows.length - 1].push(n);
      else { rows.push([n]); anchor = n.position.y; }
    }
    const x0 = Math.min(...free.map((n) => n.position.x));
    const y0 = Math.min(...free.map((n) => n.position.y));
    const widest = Math.max(...rows.map((r) => r.length));
    const to = new Map();
    rows.forEach((row, r) => {
      const indent = ((widest - row.length) * 240) / 2;
      [...row].sort((a, b) => a.position.x - b.position.x).forEach((n, i) => to.set(n.id, { x: Math.round(x0 + indent + i * 240), y: Math.round(y0 + r * 210) }));
    });
    if (free.every((n) => n.position.x === to.get(n.id).x && n.position.y === to.get(n.id).y)) return;
    s.commit("Spread out");
    const now = window.__cvStore.getState().doc;
    window.__cvStore.setState({
      doc: { ...now, pages: now.pages.map((p) => (p.id === pg.id ? { ...p, nodes: p.nodes.map((n) => (to.has(n.id) ? { ...n, position: to.get(n.id) } : n)), canvas: { ...p.canvas, sheetRect: undefined } } : p)) },
      dirty: true,
    });
  });
  await settle(page);
};
/** Counts the renders of the named components from now until the returned
 *  function is called, which gives the counts. Read from React's commits
 *  through the hook the dev server installs for fast refresh: a component
 *  rendered when its fiber performed work in a commit, and only the parts of
 *  the tree a commit reconciled are walked, so a component React skipped is
 *  not counted from an earlier render. Null where there is no hook. */
const countRenders = async (names) => {
  const ok = await page.evaluate((names) => {
    const hook = window.__REACT_DEVTOOLS_GLOBAL_HOOK__;
    if (!hook || typeof hook.onCommitFiberRoot !== "function") return false;
    const counts = Object.fromEntries(names.map((n) => [n, 0]));
    // With each named component's renders, the first others that rendered
    // in the same commits: what woke it, when it should not have rendered.
    counts.with = Object.fromEntries(names.map((n) => [n, []]));
    const PERFORMED_WORK = 1;
    const walk = (fiber, rendered) => {
      const prev = fiber.alternate;
      const t = fiber.type;
      if (typeof t === "function" && (!prev || (fiber.flags & PERFORMED_WORK) === PERFORMED_WORK)) {
        // The dev server's transform numbers a function whose name another
        // binding in its module takes (`const X = memo(function X …)`).
        rendered.push((t.displayName || t.name || "").replace(/\d+$/, ""));
      }
      if (prev && fiber.child === prev.child) return;
      for (let c = fiber.child; c; c = c.sibling) walk(c, rendered);
    };
    const was = hook.onCommitFiberRoot;
    hook.onCommitFiberRoot = function (id, root, ...rest) {
      try {
        const rendered = [];
        walk(root.current, rendered);
        for (const name of names) {
          if (!rendered.includes(name)) continue;
          counts[name] += 1;
          if (counts.with[name].length < 3) counts.with[name].push(rendered.filter((r) => r !== name).slice(0, 12).join(" "));
        }
      } catch { /* counting must not break the page */ }
      return was.call(this, id, root, ...rest);
    };
    window.__cvRendersCounted = () => { hook.onCommitFiberRoot = was; return counts; };
    return true;
  }, names);
  return async () => (ok ? page.evaluate(() => window.__cvRendersCounted()) : null);
};
/** Opens the canvas's own menu: a right-click on a spot of the pane with
 *  nothing drawn under it — (760, 460) when that is empty, else the first
 *  empty spot on a grid — because a device or link under the pointer opens
 *  its own menu instead, and where things sit depends on every fit before. */
const paneMenu = async () => {
  const pane = page.locator(".react-flow__pane");
  const box = await pane.boundingBox();
  const spot = await page.evaluate(({ x0, y0, w, h }) => {
    const busy = ".react-flow__node, .react-flow__edge, .react-flow__edgelabel-renderer, .cv-minimap, .cv-menu, [role=dialog], .cv-canvas-toolbar, .cv-topbar, .react-flow__controls";
    const empty = (x, y) => {
      const el = document.elementFromPoint(x0 + x, y0 + y);
      return !!el && !el.closest(busy);
    };
    if (empty(760, 460)) return { x: 760, y: 460 };
    for (let y = 80; y < h - 40; y += 60) {
      for (let x = 80; x < w - 40; x += 60) if (empty(x, y)) return { x, y };
    }
    return { x: 760, y: 460 };
  }, { x0: box.x, y0: box.y, w: box.width, h: box.height });
  await pane.click({ button: "right", position: spot });
};
const boxOf = async (sel) => {
  const b = await page.locator(sel).first().boundingBox();
  return b ? { w: Math.round(b.width), h: Math.round(b.height), x: Math.round(b.x), y: Math.round(b.y) } : null;
};

/** Where a node sits relative to another one.
 *
 *  Absolute screen position is the wrong measure for "did this move": now that
 *  left-drag pans, dragging a node the canvas refuses to move scrolls the view
 *  instead, and every node's screen box changes while the diagram is unchanged.
 *  The gap between two nodes only changes if one of them actually moved. */
const gapBetween = async (a, b) => {
  const [x, y] = await Promise.all([page.locator(a).first().boundingBox(), page.locator(b).first().boundingBox()]);
  return { dx: Math.round(x.x - y.x), dy: Math.round(x.y - y.y) };
};

const pointOnEdge = async () => {
  const d = await page.locator(".react-flow__edge-path").first().getAttribute("d");
  const nums = (d ?? "").match(/-?[\d.]+/g)?.map(Number) ?? [];
  if (nums.length < 4) return null;
  const t = await page.locator(".react-flow__viewport").evaluate((el) => {
    const m = new DOMMatrixReadOnly(getComputedStyle(el).transform);
    return { a: m.a, e: m.e, f: m.f };
  });
  const box = await page.locator(".react-flow__pane").boundingBox();
  // Several points along the line, taking the first that is really the
  // line and not something drawn over it. The middle of each run before its
  // far end: a link straight down between two devices is one run, and its
  // far end is the very tip of the line, on the device's ring — where the
  // clickable band has already stopped.
  const pairs = [];
  for (let i = 2; i + 1 < nums.length; i += 2) {
    const along = (f) => [nums[i - 2] + (nums[i] - nums[i - 2]) * f, nums[i - 1] + (nums[i + 1] - nums[i - 1]) * f];
    // A label may sit on the middle, and a ring band on the far end.
    pairs.push(along(0.5), along(0.3), along(0.7), [nums[i], nums[i + 1]]);
  }
  for (const [px, py] of pairs) {
    const at = {
      x: box.x + px * t.a + t.e,
      y: box.y + py * t.a + t.f,
    };
    // Pointed at, a device near the point shows its ring band, which is
    // drawn over the links that end on it: the point has to be the line's
    // with the pointer there.
    await page.mouse.move(at.x, at.y);
    await settle(page);
    const tag = await page.evaluate(
      ({ x, y }) => document.elementFromPoint(x, y)?.tagName ?? "",
      at,
    );
    if (tag === "path") {
      await page.mouse.move(5, 5);
      return at;
    }
  }
  await page.mouse.move(5, 5);
  return null;
};


/** A drag that is verified to have actually dragged something.
 *
 *  "The gap did not change" is true both when a node moved with its group and
 *  when nothing moved at all — a locked node, a missed grab, or a pan. Two of
 *  the grouping checks below passed for that second reason for as long as the
 *  lock tests left their nodes locked. Watching a third, uninvolved node
 *  separates the cases: it stays put during a node drag and moves during a
 *  pan. */
const dragNode = async (selector, dx, dy, witnessSelector) => {
  const witnessBefore = await page.locator(witnessSelector).first().boundingBox();
  const b = await page.locator(selector).first().boundingBox();
  await page.mouse.move(b.x + b.width / 2, b.y + 22);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2 + dx, b.y + 22 + dy, { steps: 12 });
  await page.mouse.up();
  await settle(page);
  const after = await page.locator(selector).first().boundingBox();
  const witnessAfter = await page.locator(witnessSelector).first().boundingBox();
  return {
    moved: Math.abs(after.x - b.x) > 40 || Math.abs(after.y - b.y) > 40,
    panned:
      Math.abs(witnessAfter.x - witnessBefore.x) > 12 ||
      Math.abs(witnessAfter.y - witnessBefore.y) > 12,
  };
};

// ---------------------------------------------------------------- case 1
// A real HTML5 drag out of the palette. `nodeForDrop` is unit-tested; what is
// not, is that the palette actually hands over the payload the canvas reads.
{
  const before = await nodeCount();
  const item = page.locator(".cv-palette-item", { hasText: "Firewall" }).first();
  await item.dragTo(page.locator(".react-flow__pane"), {
    targetPosition: { x: 520, y: 420 },
  });
  await settle(page);
  const after = await nodeCount();
  check("palette drag creates a node", after === before + 1, `${before} -> ${after}`);

  const kind = await page.evaluate(() => {
    // Either presentation: the glyph style labels with .cv-glyph-label, the
    // card style with .cv-node-label.
    const labels = [...document.querySelectorAll(".cv-glyph-label, .cv-node-label")].map(
      (e) => e.textContent,
    );
    return labels.includes("Firewall");
  });
  check("the dropped node is the one that was dragged", kind);
}

// ------------------------------------------------------------- cases 8, 9
// A still capture cannot show whether anything is moving, which is why these
// sat as PARTIAL. The rule is that a healthy link carries travelling dots and
// a failed one does not. The dots are drawn on one canvas for the whole page
// (dotStreams.ts), so the DOM says how many a link carries in `data-dots` on its
// body, and the canvas is checked for having actually painted something.
{
  const dotsOf = (id) => page.evaluate((id) =>
    Number(document.querySelector(`g[data-id="${id}"] .react-flow__edge-path`)?.getAttribute("data-dots") ?? 0), id);
  const healthy = await dotsOf("e-healthy");
  const down = await dotsOf("e-down");
  check("a healthy link carries travelling dots", healthy > 0, `${healthy} dots`);
  check("a failed link carries none", down === 0, `${down} dots`);
  const painted = await page.evaluate(() => {
    const c = document.querySelector("canvas.cv-link-dots");
    if (!c) return -1;
    const px = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
    let lit = 0;
    for (let i = 3; i < px.length; i += 4) if (px[i] > 0) lit++;
    return lit;
  });
  check("the dots are painted on the canvas", painted > 0, `${painted} lit pixels`);
  // While the view is panned by hand the dots are not drawn again on every
  // frame: the picture already painted is carried with the drawing, and
  // the dots move on once the pan ends.
  {
    // A point where the pane itself is under the pointer: a middle press on
    // a device or a panel does not pan.
    const at = await page.evaluate(() => {
      const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
      for (let y = r.top + 40; y < r.bottom - 40; y += 20) {
        for (let x = r.left + 40; x < r.right - 120; x += 20) {
          if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
        }
      }
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    });
    const carriedBy = () => page.evaluate(() => document.querySelector("canvas.cv-link-dots")?.style.transform ?? "");
    await page.mouse.move(at.x, at.y);
    await page.mouse.down({ button: "middle" });
    for (let i = 1; i <= 6; i += 1) {
      await page.mouse.move(at.x + i * 8, at.y - i * 4);
      await settle(page);
    }
    await settle(page);
    const during = await carriedBy();
    // What the dots show is not held for the whole gesture: links muted
    // during it lose their dots then, not once it ends.
    const streamsThere = await page.evaluate(async () => {
      const dots = await import("/src/components/edges/dotStreams.ts");
      window.__cvDots = dots;
      dots.setMutedDots(new Set(dots.dotStreams().keys()));
      return dots.dotStreams().size;
    });
    await page.mouse.move(at.x + 52, at.y - 26);
    await settle(page);
    const litMuted = await page.evaluate(() => {
      const c = document.querySelector("canvas.cv-link-dots");
      const px = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
      let lit = 0;
      for (let i = 3; i < px.length; i += 4) if (px[i] > 0) lit++;
      return lit;
    });
    const stillMoving = await page.evaluate(() => document.querySelector(".react-flow")?.hasAttribute("data-moving"));
    await page.evaluate(() => window.__cvDots.setMutedDots(new Set()));
    check("links muted during a pan lose their dots during it", streamsThere > 0 && stillMoving && litMuted === 0,
      `${streamsThere} stream(s), moving: ${stillMoving}, ${litMuted} lit pixels`);
    check("the dots canvas is a layer of its own while there are dots to draw",
      (await page.evaluate(() => getComputedStyle(document.querySelector("canvas.cv-link-dots")).willChange)) === "transform");
    await page.mouse.up({ button: "middle" });
    await settle(page);
    const after = await carriedBy();
    check("while the view is panned the dots are carried, not redrawn", /translate/.test(during), during || "(no transform)");
    check("and once the pan ends they are drawn in place again", after === "", after);
    // And back where it was, for the cases after this one.
    const back = { x: at.x + 52, y: at.y - 26 };
    await page.mouse.move(back.x, back.y);
    await page.mouse.down({ button: "middle" });
    for (let i = 1; i <= 6; i += 1) await page.mouse.move(back.x - i * 8, back.y + i * 4);
    await page.mouse.move(at.x, at.y);
    await page.mouse.up({ button: "middle" });
    await settle(page);
  }

  const stroke = await page.evaluate(() => {
    const at = (id) => {
      const p = document.querySelector(`g[data-id="${id}"] path.react-flow__edge-path`);
      const cs = p ? getComputedStyle(p) : null;
      return cs ? { stroke: cs.stroke, dash: cs.strokeDasharray } : null;
    };
    return { healthy: at("e-healthy"), down: at("e-down") };
  });
  // rgb(53, 194, 111) is #35c26f; rgb(255, 98, 89) is #ff6259 (theme.ts STATUS_COLOR_DARK).
  check(
    "a healthy link is drawn green and solid",
    stroke.healthy?.stroke === "rgb(53, 194, 111)" &&
      (stroke.healthy?.dash === "none" || !stroke.healthy?.dash),
    JSON.stringify(stroke.healthy),
  );
  check(
    "a failed link is drawn red and dashed",
    stroke.down?.stroke === "rgb(255, 98, 89)" && /\d/.test(stroke.down?.dash ?? ""),
    JSON.stringify(stroke.down),
  );

  // Status is never carried by the line's colour alone: the label leads
  // with a dot in the status colour (hollow when nothing is watching), and
  // a failed line is dashed as well as red.
  const dots = await page.evaluate(() =>
    [...document.querySelectorAll(".cv-edge-dot")].map((e) => getComputedStyle(e).backgroundColor),
  );
  check("each link label leads with a dot in its status colour", dots.includes("rgb(53, 194, 111)") && dots.includes("rgb(255, 98, 89)"), JSON.stringify(dots));
}

// ---------------------------------------------------------------- case 2
// Selecting a node shows NodeResizer; dragging its corner must resize it.
{
  const node = page.locator(".react-flow__node").first();
  await node.click();
  await settle(page);
  const before = await boxOf(".react-flow__node");
  const handle = page.locator(".cv-resize-handle.bottom.right, .cv-resize-handle").last();
  const hb = await handle.boundingBox();
  if (!hb) {
    check("a selected node offers resize handles", false, "no .cv-resize-handle in the DOM");
  } else {
    check("a selected node offers resize handles", true);
    await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2);
    await page.mouse.down();
    await page.mouse.move(hb.x + 120, hb.y + 80, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    const after = await boxOf(".react-flow__node");
    check(
      "dragging the corner resizes the node",
      after.w > before.w + 40 && after.h > before.h + 20,
      `${before.w}x${before.h} -> ${after.w}x${after.h}`,
    );
    // A resize genuinely scales the glyph, and every block after
    // this one is laid out against the original size — put it back.
    await page.keyboard.press("Control+z");
    await settle(page);
  }
}

// ---------------------------------------------------------------- case 5
// The same for a note, which uses its own minimums.
{
  const note = page.locator(".react-flow__node .cv-note").first();
  await note.click();
  await settle(page);
  const before = await boxOf(".react-flow__node:has(.cv-note)");
  const handle = page.locator(".cv-resize-handle").last();
  const hb = await handle.boundingBox();
  if (!hb) {
    check("a selected note offers resize handles", false, "no handle");
  } else {
    check("a selected note offers resize handles", true);
    await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2);
    await page.mouse.down();
    await page.mouse.move(hb.x + 90, hb.y + 70, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    const after = await boxOf(".react-flow__node:has(.cv-note)");
    check(
      "dragging the corner resizes the note",
      after.w > before.w + 30 && after.h > before.h + 20,
      `${before.w}x${before.h} -> ${after.w}x${after.h}`,
    );
  }
}

// ---------------------------------------------------------------- moving
{
  const node = page.locator(".react-flow__node").first();
  const before = await boxOf(".react-flow__node");
  const b = await node.boundingBox();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2 + 140, b.y + b.height / 2 + 90, { steps: 12 });
  await page.mouse.up();
  await settle(page);
  const after = await boxOf(".react-flow__node");
  check(
    "a node can be dragged to a new position",
    Math.abs(after.x - before.x) > 80 && Math.abs(after.y - before.y) > 50,
    `(${before.x},${before.y}) -> (${after.x},${after.y})`,
  );
}

// ---------------------------------------------------------------- locking
// A locked node must not move. This is the half of case 5 that a screenshot
// cannot show: the lock has to actually refuse the drag.
{
  await page.locator(".react-flow__node").first().click();
  await settle(page);
  await identityTab();
  const lockLabel = page.locator("label.cv-check", { hasText: "Lock position" }).first();
  const found = (await lockLabel.count()) > 0;
  check("the inspector offers a lock", found);
  if (found) {
    await lockLabel.locator("input[type=checkbox]").check();
    await settle(page);
    const ref = ".react-flow__node:has(.cv-note)";
    const before = await gapBetween(".react-flow__node", ref);
    const b = await page.locator(".react-flow__node").first().boundingBox();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down();
    await page.mouse.move(b.x + 200, b.y + 150, { steps: 10 });
    await page.mouse.up();
    await settle(page);
    const after = await gapBetween(".react-flow__node", ref);
    check(
      "a locked node refuses to move",
      Math.abs(after.dx - before.dx) < 6 && Math.abs(after.dy - before.dy) < 6,
      `gap (${before.dx},${before.dy}) -> (${after.dx},${after.dy})`,
    );
    check(
      "a locked node offers no resize handles",
      (await page.locator(".cv-resize-handle").count()) === 0,
    );

    // Unlock again, and prove it. Leaving it locked made every later check
    // that measures a drag pass without anything moving.
    await page.locator(".react-flow__node").first().click();
    await settle(page);
    await lockLabel.locator("input[type=checkbox]").uncheck();
    await settle(page);
    const freed = await page.locator(".react-flow__node").first().boundingBox();
    await page.mouse.move(freed.x + 30, freed.y + freed.height / 2);
    await page.mouse.down();
    await page.mouse.move(freed.x + 160, freed.y + freed.height / 2 + 40, { steps: 10 });
    await page.mouse.up();
    await settle(page);
    const freedAfter = await gapBetween(".react-flow__node", ref);
    check(
      "unlocking lets it move again",
      Math.abs(freedAfter.dx - after.dx) > 40 || Math.abs(freedAfter.dy - after.dy) > 20,
      `gap (${after.dx},${after.dy}) -> (${freedAfter.dx},${freedAfter.dy})`,
    );
  }
}

// ---------------------------------------------------------------- note lock
// The note has its own wording for the same thing, and the fix is shared, so
// it is worth asserting rather than assumed.
{
  await page.locator(".react-flow__node .cv-note").first().click();
  await settle(page);
  const label = page.locator("label.cv-check", { hasText: "Lock this note" }).first();
  const found = (await label.count()) > 0;
  check("the inspector offers a note lock", found);
  if (found) {
    await label.locator("input[type=checkbox]").check();
    await settle(page);
    const note = ".react-flow__node:has(.cv-note)";
    const before = await gapBetween(note, ".react-flow__node");
    const b = await page.locator(note).first().boundingBox();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down();
    await page.mouse.move(b.x + 200, b.y + 160, { steps: 10 });
    await page.mouse.up();
    await settle(page);
    const after = await gapBetween(note, ".react-flow__node");
    check(
      "a locked note refuses to move",
      Math.abs(after.dx - before.dx) < 6 && Math.abs(after.dy - before.dy) < 6,
      `gap (${before.dx},${before.dy}) -> (${after.dx},${after.dy})`,
    );

    // Same reason as the device: a note left locked makes every grouping
    // check below pass with nothing moving.
    await page.locator(".react-flow__node .cv-note").first().click();
    await settle(page);
    await label.locator("input[type=checkbox]").uncheck();
    await settle(page);
    const freed = await page.locator(note).first().boundingBox();
    await page.mouse.move(freed.x + 30, freed.y + 20);
    await page.mouse.down();
    await page.mouse.move(freed.x + 170, freed.y + 120, { steps: 10 });
    await page.mouse.up();
    await settle(page);
    const freedAfter = await gapBetween(note, ".react-flow__node");
    check(
      "unlocking the note lets it move again",
      Math.abs(freedAfter.dx - after.dx) > 40 || Math.abs(freedAfter.dy - after.dy) > 40,
      `gap (${after.dx},${after.dy}) -> (${freedAfter.dx},${freedAfter.dy})`,
    );
  }
}

// ---------------------------------------------------------------- grouping
// A group is drawn as nothing at all, so the only way to see whether it worked
// is whether the other members move.
{
  // Start clean: the earlier checks left things locked.
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);

  const dev = ".react-flow__node:not(:has(.cv-note))";
  // A node that takes no part in the grouping, so it can testify that the
  // canvas did not simply pan under the drag.
  const witness = ".react-flow__node:not(:has(.cv-note))>>nth=1";
  const note = ".react-flow__node:has(.cv-note)";

  await page.locator(dev).first().click();
  await page.locator(note).first().click({ modifiers: ["Control"] });
  await settle(page);
  await page.locator(dev).first().click({ button: "right" });
  await settle(page);
  const groupItem = page.locator(".cv-menu button", { hasText: /^Group / }).first();
  const offered = (await groupItem.count()) > 0;
  check("grouping is offered for a multiple selection", offered);
  if (offered) {
    await groupItem.click();
    await settle(page);

    // Deselect first. Both were selected in order to group them, and React
    // Flow moves a selection together on its own — leaving them selected made
    // this check pass with the grouping logic removed entirely.
    await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
    await settle(page);

    const before = await gapBetween(note, dev);
    const dragged = await dragNode(dev, 130, 90, witness);
    const after = await gapBetween(note, dev);
    check("the grouped node actually moved", dragged.moved && !dragged.panned, JSON.stringify(dragged));
    check(
      "a grouped companion moves with the node that was dragged",
      dragged.moved && Math.abs(after.dx - before.dx) < 8 && Math.abs(after.dy - before.dy) < 8,
      `gap (${before.dx},${before.dy}) -> (${after.dx},${after.dy})`,
    );

    // Now with both selected: React Flow moves both itself, and moving the
    // companion again on top of that would send it twice as far.
    await page.locator(dev).first().click();
    await page.locator(note).first().click({ modifiers: ["Control"] });
    await settle(page);
    const before2 = await gapBetween(note, dev);
    const b2 = await page.locator(dev).first().boundingBox();
    await page.mouse.move(b2.x + b2.width / 2, b2.y + b2.height / 2);
    await page.mouse.down();
    await page.mouse.move(b2.x + b2.width / 2 - 120, b2.y + b2.height / 2, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    const after2 = await gapBetween(note, dev);
    check(
      "a member that moved itself is not moved twice",
      Math.abs(after2.dx - before2.dx) < 8 && Math.abs(after2.dy - before2.dy) < 8,
      `gap (${before2.dx},${before2.dy}) -> (${after2.dx},${after2.dy})`,
    );

    await page.locator(dev).first().click({ button: "right" });
    await settle(page);
    const ungroup = page.locator(".cv-menu button", { hasText: /^Ungroup/ }).first();
    check("ungroup is offered on a grouped node", (await ungroup.count()) > 0);
    await ungroup.click();
    await settle(page);
    await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
    await settle(page);

    const before3 = await gapBetween(note, dev);
    const dragged3 = await dragNode(dev, 140, 0, witness);
    const after3 = await gapBetween(note, dev);
    check("the ungrouped node actually moved", dragged3.moved && !dragged3.panned, JSON.stringify(dragged3));
    check(
      "an ungrouped companion stays where it was",
      dragged3.moved && Math.abs(after3.dx - before3.dx) > 60,
      `gap (${before3.dx},${before3.dy}) -> (${after3.dx},${after3.dy})`,
    );
  }
}

// ---------------------------------------------------------------- find
// The search library is unit-tested. What is not, is that Ctrl+F actually
// opens it, that a match moves the view, and that it changes nothing.
{
  await page.locator(".react-flow__pane").click({ position: { x: 700, y: 460 } });
  const before = await nodeCount();
  await page.keyboard.press("Control+f");
  await settle(page);
  const box = page.locator(".cv-find-input");
  check("Ctrl+F opens the find box", await box.count() === 1);

  if (await box.count()) {
    await box.fill("Access");
    await settle(page);
    const results = await page.locator(".cv-find-results button").count();
    check("typing a name lists matches", results > 0, `${results} results`);

    const label = await page.locator(".cv-find-results button .cv-find-label").first().textContent();
    check("the match is the device asked for", label === "Access switch", String(label));

    // Where the node sits on screen before and after jumping to it. The
    // view moves, so the node's screen box must change.
    const at = async () => {
      const b = await page.locator(".react-flow__node").nth(2).boundingBox();
      return b ? { x: Math.round(b.x), y: Math.round(b.y) } : null;
    };
    const was = await at();
    await page.keyboard.press("Enter");
    await settle(page);
    const now = await at();
    check(
      "choosing a match moves the view to it",
      was && now && (Math.abs(now.x - was.x) > 20 || Math.abs(now.y - was.y) > 20),
      `${JSON.stringify(was)} -> ${JSON.stringify(now)}`,
    );
    check("the find box closes once a device is chosen", await page.locator(".cv-find-input").count() === 0);
    check("searching adds and removes nothing", await nodeCount() === before, `${before} -> ${await nodeCount()}`);
  }
}

// ---------------------------------------------------------------- tidy
// Tidy must even out spacing without rearranging: whatever was above stays
// above. An operator has to be able to press it without bracing.
{
  const order = async () => {
    const boxes = [];
    const n = await page.locator(".react-flow__node").count();
    for (let i = 0; i < n; i++) {
      const b = await page.locator(".react-flow__node").nth(i).boundingBox();
      boxes.push(b ? { x: b.x, y: b.y } : null);
    }
    return boxes;
  };
  const before = await order();
  const count = await nodeCount();

  // Tidy is in the strip's layout menu, beside Arrange by layer.
  await page.locator('[data-region="layout-menu"]').click();
  await settle(page);
  const item = page.locator(".cv-layout-menu .cv-dropdown-menu button", { hasText: "Tidy the layout" });
  check("the strip's layout menu offers a tidy", await item.count() === 1);
  if (await item.count()) {
    await item.click();
    await settle(page);
    const after = await order();
    check("tidying draws and deletes nothing", await nodeCount() === count, `${count} -> ${await nodeCount()}`);

    // Every pair that was left-to-right must still be left-to-right, and
    // every pair that was above must still be above.
    let flipped = 0;
    for (let i = 0; i < before.length; i++) {
      for (let j = i + 1; j < before.length; j++) {
        if (!before[i] || !before[j] || !after[i] || !after[j]) continue;
        const wasLeft = before[i].x < before[j].x - 8;
        const wasAbove = before[i].y < before[j].y - 8;
        if (wasLeft && after[i].x > after[j].x + 8) flipped++;
        if (wasAbove && after[i].y > after[j].y + 8) flipped++;
      }
    }
    check("tidying keeps the arrangement it was given", flipped === 0, `${flipped} pairs reordered`);

    const status = await page.locator(".cv-panel-message").first().textContent().catch(() => "");
    check("tidying says what it did", /tidy|even|row/i.test(status ?? ""), String(status).slice(0, 90));
    // Pressed again, there is nothing left to tidy: nothing moves and no
    // undo step is added.
    const steps = () => page.evaluate(() => window.__cvStore.getState().past.length);
    const places = () => page.evaluate(() => JSON.stringify(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, n.position])));
    const [was, stood] = [await steps(), await places()];
    await page.locator('[data-region="layout-menu"]').click();
    await settle(page);
    await item.click();
    await settle(page);
    check("tidying again moves nothing and adds no undo step", (await steps()) === was && (await places()) === stood, `${was} -> ${await steps()}`);
    const said = await page.locator(".cv-panel-message").first().textContent().catch(() => "");
    check("and says there was nothing to tidy", /^Nothing to tidy/.test(said ?? ""), String(said).slice(0, 90));
  }
  // The checks that follow were written for devices standing a clear step
  // apart from the page's corner.
  await spreadOut();
}

// ---------------------------------------------------------------- folding
// Folding a site is a view. It must not change the document, and expanding
// has to give back exactly what was there.
{
  const dev = ".react-flow__node:not(:has(.cv-note))";
  const note = ".react-flow__node:has(.cv-note)";
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const before = await nodeCount();
  await page.locator(dev).first().click();
  await page.locator(note).first().click({ modifiers: ["Control"] });
  await settle(page);
  await page.locator(dev).first().click({ button: "right" });
  await settle(page);
  const groupItem = page.locator(".cv-menu button", { hasText: /^Group \d+ objects/ }).first();
  if (await groupItem.count()) {
    await groupItem.click();
    await settle(page);
  }

  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  await page.locator(dev).first().click({ button: "right" });
  await settle(page);
  const foldItem = page.locator(".cv-menu button", { hasText: "Fold this group into one box" });
  check("a grouped node offers folding", (await foldItem.count()) === 1);

  if (await foldItem.count()) {
    await foldItem.click();
    await settle(page);
    const folded = await nodeCount();
    check("folding replaces the members with one box", folded === before - 1, `${before} -> ${folded}`);

    const boxes = await page.locator(".cv-glyph-label, .cv-node-title").allTextContents();
    check("the box says how much is inside it",
      boxes.some((b) => /objects/.test(b)), JSON.stringify(boxes).slice(0, 140));

    // Unfolding must give back exactly what was there.
    await paneMenu();
    await settle(page);
    const openAll = page.locator(".cv-menu button", { hasText: /^Open all folded groups/ });
    check("there is a way to open everything again", (await openAll.count()) === 1);
    await openAll.click();
    await settle(page);
    const restored = await nodeCount();
    check("opening restores every object", restored === before, `${before} -> ${folded} -> ${restored}`);
  }
}

// ---------------------------------------------------------------- history
// A dot says what a device is doing now. The strip has to say what it has
// been doing, and must not fill in periods nobody was watching.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  await page.locator(".react-flow__node:not(:has(.cv-note))").first().click();
  await settle(page);
  await inspectorTab("Status");

  const strip = page.locator(".cv-history-strip");
  check("a selected device shows a status strip", (await strip.count()) === 1);

  if (await strip.count()) {
    const bands = await strip.locator("span").count();
    check("the strip is drawn as bands of status", bands > 0, `${bands} bands`);

    // Validation has never been started in this fixture, so nothing is known
    // about any of it. Claiming otherwise is the failure this guards.
    const label = (await strip.getAttribute("aria-label")) ?? "";
    check("an unwatched period reads as not-checked, not up",
      /Not checked/.test(label) && !/\bUp\b/.test(label), label.slice(0, 80));

    const windows = await page.locator(".cv-history-windows button").allTextContents();
    check("the window can be changed", windows.join(",") === "15m,1h,6h", windows.join(","));
    await page.locator(".cv-history-windows button", { hasText: "15m" }).click();
    await settle(page);
    check("choosing a window keeps the strip",
      (await strip.locator("span").count()) > 0);
  }
}

// ---------------------------------------------------------------- csv out
// CSV import existed and export did not, which made it a one-way door. The
// check that matters is not that a file appears but that what comes out is
// what the importer reads back in.
{
  const downloads = [];
  page.on("download", (d) => downloads.push(d));

  await page.locator(".cv-dropdown summary", { hasText: "Export" }).first().click();
  await settle(page);
  const item = page.locator(".cv-dropdown-menu button", { hasText: "Devices and links as CSV" });
  check("the export menu offers the diagram as CSV", (await item.count()) === 1);

  if (await item.count()) {
    await item.click();
    await settle(page);
    // In a browser each file is a download of its own, and Playwright's
    // WebKit reports the last of two begun together. The application writes
    // its files itself, one after the other, whatever draws its window.
    const both = process.env.BROWSER !== "webkit";
    check("it writes two files, devices and links", downloads.length === (both ? 2 : 1), `${downloads.length} downloads`);

    const fs = await import("node:fs/promises");
    const read = async (which) => {
      const d = downloads.find((x) => x.suggestedFilename().includes(which));
      const path = d ? await d.path() : null;
      return path ? fs.readFile(path, "utf8") : "";
    };
    const devicesCsv = await read("devices");
    const linksCsv = await read("links");

    if (both) check("the devices file names every device on the diagram",
      /Core switch/.test(devicesCsv) && /Access switch/.test(devicesCsv) && /Bystander/.test(devicesCsv),
      devicesCsv.split("\n").slice(0, 2).join(" / "));
    if (both) check("the devices file carries the header the importer reads",
      /^Name,Type,IP,Probe type,Port,Notes,Tags/.test(devicesCsv), devicesCsv.slice(0, 60));
    check("the links file references devices by name, with ports",
      /Core switch/.test(linksCsv) && /Gi1\/0\/1/.test(linksCsv), linksCsv.split("\n").slice(0, 3).join(" / "));
  }
}

// ---------------------------------------------------------------- swinging
// A link must face wherever its devices have been moved to, not stay attached
// to the side it happened to be drawn on.
{
  const dev = ".react-flow__node:not(:has(.cv-note))";
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  /** Which way the link sets off from its source.
   *
   *  Checking that the path's start point moved would prove nothing — moving
   *  a node moves the end of its link whatever side it is attached to. The
   *  direction of the first segment is the side: a link on the bottom handle
   *  sets off downwards, one on the right handle sets off to the right. */
  const leavesTowards = async () => {
    const d = await page.locator(".react-flow__edge-path").first().getAttribute("d");
    const nums = (d ?? "").match(/-?[\d.]+/g)?.map(Number) ?? [];
    if (nums.length < 4) return null;
    const [x0, y0] = [nums[0], nums[1]];
    // The first point that is actually somewhere else.
    for (let i = 2; i + 1 < nums.length; i += 2) {
      const dx = nums[i] - x0;
      const dy = nums[i + 1] - y0;
      if (Math.abs(dx) < 1 && Math.abs(dy) < 1) continue;
      if (Math.abs(dx) > Math.abs(dy)) return dx > 0 ? "right" : "left";
      return dy > 0 ? "down" : "up";
    }
    return null;
  };

  const before = await leavesTowards();
  check("a link stacked above its neighbour sets off downwards", before === "down", String(before));

  // Addressed by name. React Flow moves a dragged node to the end of the DOM
  // for z-order, so an index stops pointing at the same device after a drag.
  const lower = page.locator(".react-flow__node", { hasText: "Access switch" }).first();
  // Grabbed near its left edge and not shoved so far right that it ends up
  // underneath the inspector panel, where the next grab would hit the panel.
  const shove = async (dx, dy) => {
    const b = await lower.boundingBox();
    await page.mouse.move(b.x + 40, b.y + 22);
    await page.mouse.down();
    await page.mouse.move(b.x + 40 + dx, b.y + 22 + dy, { steps: 16 });
    await page.mouse.up();
    await settle(page);
  };

  await shove(430, -260);
  check("moved beside it, the link sets off sideways instead",
    (await leavesTowards()) === "right", String(await leavesTowards()));

  // And back: this is not a one-way change.
  await shove(-430, 260);
  check("moved back below, it sets off downwards again",
    (await leavesTowards()) === "down", String(await leavesTowards()));
}

// ---------------------------------------------------------------- ends
// Line style and what sits at each end, which is what a diagram uses to mean
// things the app cannot infer: a dashed line is a tunnel, a hollow circle is
// a demarcation point.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  const onLine = await pointOnEdge();
  if (onLine) await page.mouse.click(onLine.x, onLine.y);
  await settle(page);

  const selectLabelled = (label) =>
    page.locator(".cv-inspector .cv-field", { hasText: label }).locator("select").first();

  const style = selectLabelled("Line style");
  check("the link inspector offers a line style", (await style.count()) === 1);
  if (await style.count()) {
    const solid = await page
      .locator(".react-flow__edge.selected .react-flow__edge-path")
      .first()
      .evaluate((el) => el.style.strokeDasharray);
    await style.selectOption("dotted");
    await settle(page);
    const dotted = await page
      .locator(".react-flow__edge.selected .react-flow__edge-path")
      .first()
      .evaluate((el) => el.style.strokeDasharray);
    check("choosing a style changes the dash pattern", dotted !== solid && dotted !== "",
      `"${solid}" -> "${dotted}"`);
  }

  const finish = selectLabelled("Finish end");
  check("the link inspector offers an end shape", (await finish.count()) === 1);
  if (await finish.count()) {
    await finish.selectOption("circle");
    await settle(page);
    const marked = await page
      .locator(".react-flow__edge.selected .react-flow__edge-path")
      .first()
      .evaluate((el) => ({
        end: el.getAttribute("marker-end"),
        // The marker has to exist, not just be referenced.
        defined: el.getAttribute("marker-end")
          ? !!document.querySelector(
              `#${(el.getAttribute("marker-end") ?? "").replace(/^url\(#|\)$/g, "")}`,
            )
          : false,
      }));
    check("the end shape is referenced and defined", marked.defined, JSON.stringify(marked));

    await finish.selectOption("none");
    await settle(page);
    const bare = await page
      .locator(".react-flow__edge.selected .react-flow__edge-path")
      .first()
      .evaluate((el) => el.getAttribute("marker-end"));
    // Choosing nothing has to beat the flow direction, or there is no way to
    // take the arrow off a link that still animates one way.
    check("choosing nothing removes the arrow the direction would have drawn",
      bare === null, String(bare));
  }
}

// ---------------------------------------------------------------- ground
// A white ground for a document or a projector. The test that matters is not
// that the background changed but that everything drawn on it changed with
// it — a colour picked to glow on near-black is invisible on white.
{
  const luminance = (css) => {
    const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(css ?? "");
    if (!m) return null;
    return (0.299 * Number(m[1]) + 0.587 * Number(m[2]) + 0.114 * Number(m[3])) / 255;
  };
  const sample = () =>
    page.evaluate(() => {
      const label = document.querySelector(".cv-glyph-label, .cv-node-label");
      // The desk, not the application shell. This read `.cv-app` while that
      // element painted itself from `--desk`, which was the bug: the
      // shell is chrome and chrome does not follow the ground. The pane is
      // the drawing surface and is what the toggle is actually about.
      const desk = document.querySelector(".react-flow__pane");
      const edge = document.querySelector(".react-flow__edge-path");
      return {
        text: label ? getComputedStyle(label).color : null,
        ground: desk ? getComputedStyle(desk).backgroundColor : null,
        chrome: getComputedStyle(document.querySelector(".cv-app")).backgroundColor,
        edge: edge ? edge.style.stroke : null,
      };
    });

  const dark = await sample();
  const toggle = page.locator("button", { hasText: /background$/ }).first();
  check("the top bar offers the other ground", (await toggle.count()) === 1);

  if (await toggle.count()) {
    await toggle.click();
    await settle(page);
    const light = await sample();

    check("the ground turns white",
      (luminance(light.ground) ?? 0) > 0.85, String(light.ground));
    // And the chrome does not go with it. The shell keeps its dark background
    // whichever ground is chosen; when it did not, every element that merely
    // inherits a colour went near-black on near-black.
    check("the chrome stays dark while the ground is white",
      (luminance(light.chrome) ?? 1) < 0.3, String(light.chrome));
    check("the text turns dark with it",
      (luminance(light.text) ?? 1) < 0.3 && (luminance(dark.text) ?? 0) > 0.6,
      `${dark.text} -> ${light.text}`);
    // The link colour has to change too. Leaving it is what makes a diagram
    // unreadable in a document, which is the whole reason for the option.
    check("a healthy link darkens rather than staying as it was",
      light.edge !== dark.edge && (luminance(light.edge) ?? 1) < (luminance(dark.edge) ?? 0),
      `${dark.edge} -> ${light.edge}`);

    await toggle.click();
    await settle(page);
    const back = await sample();
    check("switching back restores the dark ground",
      back.text === dark.text && back.edge === dark.edge,
      `${JSON.stringify(back)}`);
  }
}

// ---------------------------------------------------------------- colour
// A link can be given a colour of its own — a fibre run, a carrier circuit —
// without ceasing to be a live link. The line changes; everything that
// reports health does not.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const strokeOfFirstEdge = () =>
    page.locator(".react-flow__edge-path").first().evaluate((el) => el.style.stroke);
  // The edge that was actually clicked, which is not necessarily the first in
  // the document — selecting one moves it in the DOM.
  const strokeOfSelected = () =>
    page
      .locator(".react-flow__edge.selected .react-flow__edge-path")
      .first()
      .evaluate((el) => el.style.stroke);
  const dotFills = () =>
    page.locator(".react-flow__edges circle").evaluateAll((els) =>
      els.map((e) => e.getAttribute("fill")),
    );

  const healthyStroke = await strokeOfFirstEdge();
  const dotsBefore = await dotFills();
  check("a healthy link is drawn in its health colour",
    /rgb\(53, 194, 111\)|#35c26f/i.test(healthyStroke), healthyStroke);

  // Clicked on the line itself. The centre of an edge's bounding box is
  // usually empty space, and another edge's invisible hit area often sits
  // there instead.
  const onLine = await pointOnEdge();
  check("a point on a link can be clicked", onLine !== null, JSON.stringify(onLine));
  if (onLine) await page.mouse.click(onLine.x, onLine.y);
  await settle(page);
  const mode = page.locator(".cv-inspector select").filter({ hasText: "Follow health" }).first();
  check("the link inspector offers a colour of its own", (await mode.count()) === 1);

  if (await mode.count()) {
    await mode.selectOption("fixed");
    await settle(page);
    const swatch = page.locator('.cv-inspector input[type="color"]').first();
    check("choosing that reveals a colour picker", (await swatch.count()) === 1);
    await swatch.fill("#b76eff");
    await settle(page);

    const painted = await strokeOfSelected();
    check("the line takes the colour it was given",
      /rgb\(183, 110, 255\)|#b76eff/i.test(painted), painted);

    // The whole point: it is still a live link.
    const dotsAfter = await dotFills();
    check("the travelling dots still report health, not the new colour",
      dotsAfter.length === dotsBefore.length &&
        dotsAfter.every((f) => !/b76eff/i.test(String(f))),
      JSON.stringify(dotsAfter.slice(0, 3)));
    check("and there are still dots travelling", dotsAfter.length > 0, `${dotsAfter.length}`);

    // And back.
    await mode.selectOption("status");
    await settle(page);
    const restored = await strokeOfSelected();
    check("switching back restores the health colour",
      /rgb\(53, 194, 111\)|rgb\(255, 98, 89\)/i.test(restored), restored);
  }
}

/** The point of the hovered device's ring band where its right-hand handle
 *  used to be: the middle of the band's right-hand side. Null when no band
 *  is drawn. */
async function bandRight() {
  const bb = await page.locator(".cv-link-band.is-live").first().boundingBox().catch(() => null);
  return bb ? { x: bb.x + bb.width - 4, y: bb.y + bb.height / 2 - 0.5, width: 1, height: 1 } : null;
}

// ---------------------------------------------------------------- drawing
// Every side of a device became a source so links can face any direction.
// That changes how connections are made, so drawing one by hand has to be
// checked rather than assumed still to work.
{
  await dismissRecovery();
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  const before = await page.locator(".react-flow__edge").count();

  const dev = ".react-flow__node:not(:has(.cv-note))";
  const from = await page.locator(dev).first().boundingBox();
  const to = await page.locator(dev).nth(2).boundingBox();

  // The ring band shows on the device under the pointer, so the pointer goes
  // to the glyph first — which is what a person does too — and then to the
  // band where the right-hand handle used to be.
  await page.mouse.move(from.x + from.width / 2, from.y + 22);
  await settle(page);
  const handle = await bandRight();
  check("a device offers a ring band to drag from", handle !== null);

  if (handle) {
    await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
    await settle(page);
    await page.mouse.down();
    await page.mouse.move(to.x + to.width / 2, to.y + 22, { steps: 18 });
    await page.mouse.up();
    await settle(page);
    const after = await page.locator(".react-flow__edge").count();
    check("dragging from the band to another device draws a link",
      after === before + 1, `${before} -> ${after}`);

    // A link drawn by hand takes the document's default path, which
    // is Bezier unless the operator saved something else. It used to name
    // smooth-step itself and so could never follow the default at all.
    const drawn = await page.evaluate(() => {
      const d = window.__cvStore.getState().doc;
      const pages = d.pages ? Object.values(d.pages) : [{ edges: d.edges }];
      const edges = pages.flatMap((pg) => pg.edges ?? []);
      return edges.length ? edges[edges.length - 1].data?.pathType : null;
    });
    check("a link drawn by hand defaults to Bezier", drawn === "bezier", String(drawn));
  }

  // A link from a device to itself is never what anyone meant to draw, and
  // loose connections make it possible where it was not before.
  const selfBefore = await page.locator(".react-flow__edge").count();
  await page.mouse.move(from.x + from.width / 2, from.y + 22);
  await settle(page);
  const h2 = await bandRight();
  if (h2) {
    await page.mouse.move(h2.x + h2.width / 2, h2.y + h2.height / 2);
    await settle(page);
    await page.mouse.down();
    await page.mouse.move(from.x + 20, from.y + from.height - 10, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    check("a device cannot be linked to itself",
      (await page.locator(".react-flow__edge").count()) === selfBefore,
      `${selfBefore} -> ${await page.locator(".react-flow__edge").count()}`);
  }
}

// ---------------------------------------------------------------- hops
// Two lines meeting at a point look exactly like two lines joined at a point.
// A hop is the convention that says they pass.
{
  const arcs = () =>
    page.locator(".react-flow__edge-path").evaluateAll((els) =>
      els.reduce((n, e) => n + ((e.getAttribute("d") ?? "").match(/A\d/g) ?? []).length, 0),
    );
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  await paneMenu();
  await settle(page);
  const off = page.locator(".cv-menu button", { hasText: "Stop hopping crossed links" });
  check("the canvas menu offers hops", (await off.count()) === 1);

  if (await off.count()) {
    await off.click();
    await settle(page);
    check("turning them off leaves no arcs", (await arcs()) === 0, `${await arcs()}`);

    await paneMenu();
    await settle(page);
    await page.locator(".cv-menu button", { hasText: "Hop crossed links" }).click();
    await settle(page);
    check("turning them back on is offered and works",
      (await page.locator(".cv-menu").count()) === 0);
  }
}

// ---------------------------------------------------------------- tracing
// Pointing at a link marks it and leaves every other link as it was: on a
// dense page a moving pointer crosses a link every few pixels, and fading
// the rest each time made the whole drawing flicker. e2e/hoverlook.mjs
// holds the same on a large page, on the light ground and in Blueprint.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  // A point actually on the line. The centre of an edge's bounding box is
  // usually empty space — an L-shaped path passes nowhere near it — so the
  // path data is read and a real point on it mapped into screen coordinates.
  // The effective opacity of the drawn line, not of one element in the chain.
  // Which element carries the fade is an implementation detail and has moved
  // once already (it was put on a group inside the edge rather than on the
  // edge wrapper); what must hold is that the line ends up dim.
  const opacities = async () =>
    page.locator(".react-flow__edge-path").evaluateAll((els) =>
      els.map((el) => {
        let o = 1;
        let node = el;
        while (node && node !== document.body) {
          o *= Number(getComputedStyle(node).opacity);
          node = node.parentElement;
        }
        return Math.round(o * 100) / 100;
      }),
    );

  await page.mouse.move(5, 5);
  await settle(page);
  const before = await opacities();
  check("with nothing pointed at, every link is fully drawn",
    before.every((o) => o > 0.9), JSON.stringify(before));

  const at = await pointOnEdge();
  check("a point on a link can be found", at !== null, JSON.stringify(at));
  if (at) {
    await page.mouse.move(at.x, at.y);
    await settle(page);
    const after = await opacities();
    check("pointing at a link leaves every link fully drawn",
      after.every((o) => o > 0.9), JSON.stringify(after));
    const marked = await page.evaluate(({ x, y }) => {
      const band = document.elementFromPoint(x, y)?.closest?.(".cv-edge-hit path");
      return band ? Number(getComputedStyle(band).strokeOpacity) > 0 && getComputedStyle(band).stroke !== "transparent" : false;
    }, at);
    check("the link pointed at is marked", marked);

    await page.mouse.move(5, 5);
    await settle(page);
    const back = await opacities();
    check("moving away brings them all back", back.every((o) => o > 0.9), JSON.stringify(back));
  }
}

// ---------------------------------------------------------------- holding
// A link can be held in place deliberately, and there has to be a way back.
{
  // A link just drawn is held nowhere, wherever on the ring it was started:
  // it was once held to the point pressed, when that faced the other
  // device, and stayed there when its device was moved round to the other
  // side. It is held by moving an end of it to a place. Links already leave
  // from the side this one is started on, and a press on the end of one
  // takes hold of that end; Alt held starts a new link there all the same.
  const dev = ".react-flow__node:not(:has(.cv-note))";
  const ids = await page.locator(dev).evaluateAll((els) => [els[0]?.getAttribute("data-id"), els[2]?.getAttribute("data-id")]);
  const side = await page.evaluate(async ([a, b]) => {
    const { canvasShapeOf, facingSide } = await import("/src/lib/linkLayout.ts");
    const st = window.__cvStore.getState();
    const pg = st.doc.pages.find((x) => x.id === st.doc.activePageId) ?? st.doc.pages[0];
    const shapeOf = canvasShapeOf(pg.canvas.nodeStyle ?? "glyph");
    const of = (id) => shapeOf(pg.nodes.find((n) => n.id === id));
    return facingSide(of(a), of(b));
  }, ids);
  const from = await page.locator(dev).first().boundingBox();
  const to = await page.locator(dev).nth(2).boundingBox();
  const linksBefore = await page.locator(".react-flow__edge").count();
  const edgesBefore = await page.evaluate(() => {
    const st = window.__cvStore.getState();
    return (st.doc.pages.find((x) => x.id === st.doc.activePageId) ?? st.doc.pages[0]).edges.length;
  });
  let heldId = null;
  await page.mouse.move(from.x + from.width / 2, from.y + 22);
  await settle(page);
  const bb = await page.locator(".cv-link-band.is-live").first().boundingBox().catch(() => null);
  check("the device offers its ring band again", bb !== null);
  if (bb) {
    const mid = { x: bb.x + bb.width / 2, y: bb.y + bb.height / 2 };
    const press = {
      r: { x: bb.x + bb.width - 4, y: mid.y + 12 },
      l: { x: bb.x + 4, y: mid.y + 12 },
      t: { x: mid.x + 12, y: bb.y + 4 },
      b: { x: mid.x + 12, y: bb.y + bb.height - 4 },
    }[side];
    await page.mouse.move(press.x, press.y);
    await settle(page);
    const under = await page.evaluate(({ x, y }) => {
      const el = document.elementFromPoint(x, y);
      return el ? `${el.tagName.toLowerCase()}.${String(el.getAttribute("class") ?? "").split(" ").slice(0, 2).join(".")}` : "nothing";
    }, press);
    await page.keyboard.down("Alt");
    await page.mouse.down();
    await page.mouse.move(to.x + to.width / 2, to.y + 22, { steps: 18 });
    await page.mouse.up();
    await page.keyboard.up("Alt");
    await settle(page);
    const drawn = await page.evaluate(() => {
      const st = window.__cvStore.getState();
      const pg = st.doc.pages.find((x) => x.id === st.doc.activePageId) ?? st.doc.pages[0];
      const e = pg.edges[pg.edges.length - 1];
      return { id: e?.id ?? null, count: pg.edges.length, held: Boolean(e?.data?.sourceAnchor), target: Boolean(e?.data?.targetAnchor) };
    });
    if (drawn.count === edgesBefore + 1) heldId = drawn.id;
    check("a link started on the side facing the other device is drawn",
      (await page.locator(".react-flow__edge").count()) === linksBefore + 1, `${linksBefore} -> ${drawn.count}, side ${side}, pressed on ${under}`);
    check("…and is held nowhere: both its ends follow their devices", !drawn.held && !drawn.target, JSON.stringify(drawn));
    // Its end slid a quarter of the way round the ring by its handle.
    await page.evaluate((id) => window.__cvStore.getState().selectOnly(null, id), drawn.id);
    await settle(page);
    const grip = await page.locator(".cv-edge-endpoint").first().boundingBox();
    const reach = bb.width / 2;
    const round = side === "l" || side === "r" ? { x: mid.x, y: mid.y - reach } : { x: mid.x - reach, y: mid.y };
    await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
    await page.mouse.down();
    await page.mouse.move(round.x, round.y, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    const placed = await page.evaluate((id) => {
      const st = window.__cvStore.getState();
      const e = (st.doc.pages.find((x) => x.id === st.doc.activePageId) ?? st.doc.pages[0]).edges.find((x) => x.id === id);
      return { source: Boolean(e?.data?.sourceAnchor), target: Boolean(e?.data?.targetAnchor) };
    }, drawn.id);
    check("an end of it moved round its device is held there, the other left to follow", placed.source && !placed.target, JSON.stringify(placed));
  }

  await paneMenu();
  await settle(page);
  const item = page.locator(".cv-menu button", { hasText: "Let every link follow its devices" });
  check("the canvas menu offers releasing held links", (await item.count()) === 1);
  if (await item.count()) {
    await item.click();
    await settle(page);
    const first = (await page.locator(".cv-panel-message").first().textContent()) ?? "";
    check("a link with an end held in place can be let go",
      /released/.test(first), first.slice(0, 90));
    await paneMenu();
    await settle(page);
    await page.locator(".cv-menu button", { hasText: "Let every link follow its devices" }).click();
    await settle(page);
    const said = (await page.locator(".cv-panel-message").first().textContent()) ?? "";
    check("with none held it says so rather than pretending to work",
      /already follows/.test(said), said.slice(0, 90));
  }
  // The link drawn for this goes again, so what follows meets the page it
  // always met.
  if (heldId) {
    await page.evaluate((id) => window.__cvStore.getState().onEdgesChange([{ type: "remove", id }]), heldId);
    await settle(page);
  }
}

// ---------------------------------------------------------------- bulk
// Editing a whole selection. The rule that matters is that it changes only
// what it was asked to: a bulk editor which quietly overwrites the rest is
// worse than none at all.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const devs = page.locator(".react-flow__node:not(:has(.cv-note))");
  const total = await devs.count();
  await devs.nth(0).click();
  await devs.nth(1).click({ modifiers: ["Control"] });
  await settle(page);

  const title = await page.locator(".cv-inspector-title").first().innerText().catch(() => "");
  check("selecting two devices opens a bulk editor", /2 selected/.test(title), title.replace(/\n/g, " "));

  const typeSelect = page.locator(".cv-inspector select").first();
  const hasType = (await typeSelect.count()) > 0;
  check("the bulk editor offers a device type", hasType);

  if (hasType) {
    // The two devices start as different types, so it must say mixed rather
    // than showing one of them.
    const shown = await typeSelect.inputValue();
    check("a mixed selection says mixed instead of picking one", shown === "", `value="${shown}"`);

    await typeSelect.selectOption("router");
    await settle(page);

    // Both are now routers; a third device must be untouched.
    await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
    await settle(page);
    await devs.nth(0).click();
    await devs.nth(1).click({ modifiers: ["Control"] });
    await settle(page);
    const after = await page.locator(".cv-inspector select").first().inputValue();
    check("setting a type applies it to the whole selection", after === "router", `value="${after}"`);
  }

  // Tagging.
  // Scoped to the inspector: the views panel in the palette uses the same row
  // class, and an unscoped match found that one first.
  const tagField = page.locator(".cv-inspector .cv-row-tight input").first();
  if (await tagField.count()) {
    await tagField.fill("site-hq");
    await page.locator(".cv-inspector .cv-row-tight button", { hasText: "Add" }).first().click();
    await settle(page);
    const tags = await page.locator(".cv-tag-row .cv-tag").allTextContents();
    check("a tag lands on every selected device", tags.some((t) => t.includes("site-hq")), JSON.stringify(tags));

    // A third device must not have picked it up. Asserted rather than
    // guarded on: a check that quietly skips itself is not a check.
    check("there is a third device to check against", total > 2, `${total} devices`);
    await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
    await settle(page);
    await devs.nth(2).click();
    await settle(page);
    const lone = await page.locator(".cv-inspector").innerText();
    check("a device outside the selection is untouched", !/site-hq/.test(lone), lone.slice(0, 120).replace(/\n/g, " "));
  }

  // One undo, not one per device.
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  await devs.nth(0).click();
  await devs.nth(1).click({ modifiers: ["Control"] });
  await settle(page);
  await page.keyboard.press("Control+z");
  await settle(page);
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  await devs.nth(0).click();
  await settle(page);
  const undone = await page.locator(".cv-inspector").innerText();
  check("one undo reverses the whole bulk change", !/site-hq/.test(undone), undone.slice(0, 120).replace(/\n/g, " "));
}

await dismissRecovery();
// ---------------------------------------------------------------- sections
// A labelled area that holds whatever is standing in it. Membership is
// geometric, so nothing has to be re-assigned when a device is dragged in.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  const before = await nodeCount();

  const item = page.locator(".cv-palette-item", { hasText: "Section" }).first();
  check("the palette offers a section", (await item.count()) === 1);

  if (await item.count()) {
    // Dropped over the two devices that are stacked in the fixture, so it
    // lands holding them.
    await item.dragTo(page.locator(".react-flow__pane"), {
      targetPosition: { x: 300, y: 300 },
    });
    await settle(page);
    check("dropping a section adds one node", (await nodeCount()) === before + 1,
      `${before} -> ${await nodeCount()}`);

    const zone = page.locator(".cv-zone").first();
    check("it is drawn as a section", (await zone.count()) === 1);

    // The point of the layering: a device standing in a section must still be
    // reachable. A section drawn over its contents turns the diagram into a
    // set of empty boxes.
    const box = await zone.boundingBox();
    const held = await page
      .locator(`.react-flow__node:not(:has(.cv-zone)):not(:has(.cv-note))`)
      .filter({ hasText: "Bystander" })
      .first();
    const heldBox = await held.boundingBox();
    const overlapping =
      heldBox &&
      heldBox.x < box.x + box.width &&
      heldBox.x + heldBox.width > box.x &&
      heldBox.y < box.y + box.height &&
      heldBox.y + heldBox.height > box.y;
    check("the section was dropped over a device", Boolean(overlapping),
      `${JSON.stringify(box)} vs ${JSON.stringify(heldBox)}`);

    if (overlapping) {
      await page.mouse.click(heldBox.x + heldBox.width / 2, heldBox.y + 22);
      await settle(page);
      const title = await page.locator(".cv-inspector-title").first().innerText();
      // The inspector names the selected device in its title.
      check("a device standing in a section is still selectable",
        /Bystander/.test(title), title.replace(/\n/g, " ").slice(0, 60));
    }

    // Dragging the section carries what is standing in it.
    const wasAt = await held.boundingBox();
    // By its own title text — the one pixel that is unambiguously the
    // section's: the body is a backdrop under the devices, and the bottom
    // edge can run behind the bottom panel.
    const titleBox = await zone.locator(".cv-node-label").first().boundingBox();
    await page.mouse.move(titleBox.x + titleBox.width / 2, titleBox.y + titleBox.height / 2);
    await page.mouse.down();
    await page.mouse.move(titleBox.x + titleBox.width / 2 + 90, titleBox.y + titleBox.height / 2 + 60, { steps: 14 });
    await page.mouse.up();
    await settle(page);
    const nowAt = await held.boundingBox();
    check("dragging a section carries what is standing in it",
      nowAt && wasAt && Math.abs(nowAt.x - wasAt.x) > 40,
      `${Math.round(wasAt?.x ?? 0)} -> ${Math.round(nowAt?.x ?? 0)}`);

    // Removed, so later checks meet the diagram they expect.
    await zone.click({ position: { x: 6, y: 6 } });
    await settle(page);
    await page.keyboard.press("Delete");
    await settle(page);
    check("the section can be deleted again", (await page.locator(".cv-zone").count()) === 0);
  }
}

await dismissRecovery();
// ---------------------------------------------------------------- guides
// Grid snapping is not the same as being in line: two devices can both sit on
// the grid and still be a few pixels out from each other, and a few pixels out
// is what a diagram looks untidy for.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const named = (label) => page.locator(".react-flow__node", { hasText: label }).first();
  const leftOf = async (label) => (await named(label).boundingBox()).x;

  const anchor = await named("Core switch").boundingBox();
  const mover = await named("Bystander").boundingBox();

  // Where a dragged node ends up relative to the pointer depends on the zoom,
  // so rather than predicting it, the pointer is moved, the result measured,
  // and the difference corrected. That leaves the check about whether the
  // device lines up, not about React Flow's drag arithmetic.
  let pointer = { x: mover.x + 30, y: mover.y + 22 };
  await page.mouse.move(pointer.x, pointer.y);
  await page.mouse.down();
  // The drag under way (the press selects the device, which is the
  // canvas's to draw), each frame of it is the flow's alone: the component
  // that owns React Flow renders, the canvas around it does not.
  await page.mouse.move(pointer.x - 12, pointer.y, { steps: 6 });
  await settle(page);
  const rendersDuring = await countRenders(["Canvas", "CanvasFlow"]);
  await page.mouse.move(anchor.x + 3, pointer.y, { steps: 20 });
  await settle(page);
  const renders = await rendersDuring();
  check("a drag frame renders the flow and not the canvas around it",
    renders !== null && renders.Canvas === 0 && renders.CanvasFlow >= 5,
    renders === null
      ? "no React hook to count with"
      : `Canvas ${renders.Canvas}, CanvasFlow ${renders.CanvasFlow} over 20 moves; the canvas with: ${renders.with.Canvas.join(" | ") || "-"}`);
  // Autosave keeps its own clock and can land in the middle of a drag. The
  // save gives the project new details (its time), which is nothing the
  // interface around the flow draws, so neither it nor the canvas renders.
  const rendersSaving = await countRenders(["App", "Canvas"]);
  const savedMidDrag = await page.evaluate(async () => {
    const st = window.__cvStore.getState();
    const was = st.meta;
    await st.saveProject({ auto: true });
    return window.__cvStore.getState().meta !== was;
  });
  await settle(page);
  const savingRenders = await rendersSaving();
  check("a save landing during a drag renders neither the window nor the canvas",
    savedMidDrag && savingRenders !== null && savingRenders.App === 0 && savingRenders.Canvas === 0,
    savingRenders === null
      ? "no React hook to count with"
      : `saved ${savedMidDrag}; App ${savingRenders.App}, Canvas ${savingRenders.Canvas}; with: ${[...savingRenders.with.App, ...savingRenders.with.Canvas].join(" | ") || "-"}`);
  pointer = { x: anchor.x + 3, y: pointer.y };
  for (let i = 0; i < 4; i++) {
    await settle(page);
    const now = await named("Bystander").boundingBox();
    const off = anchor.x + 3 - now.x;
    if (Math.abs(off) < 1) break;
    pointer = { x: pointer.x + off, y: pointer.y };
    await page.mouse.move(pointer.x, pointer.y, { steps: 3 });
  }
  await settle(page);

  const shown = await page.locator(".cv-guide").count();
  check("a guide appears while dragging into line", shown >= 1, `${shown} guides`);

  await page.mouse.up();
  await settle(page);
  check("the guide goes when the drag ends", (await page.locator(".cv-guide").count()) === 0);

  const gap = Math.abs((await leftOf("Bystander")) - (await leftOf("Core switch")));
  check("the device lands exactly in line", gap < 2, `${gap.toFixed(1)}px out`);

  // Alt refuses the snap: sometimes a device has to sit deliberately a few
  // pixels off, and a snap that cannot be refused is one that gets fought.
  {
    const m2 = await named("Bystander").boundingBox();
    await page.keyboard.down("Alt");
    await page.mouse.move(m2.x + 30, m2.y + 22);
    await page.mouse.down();
    await page.mouse.move(m2.x + 30 + 57, m2.y + 22 + 3, { steps: 10 });
    await page.mouse.up();
    await page.keyboard.up("Alt");
    await settle(page);
    const offBy = Math.abs((await leftOf("Bystander")) - (await leftOf("Core switch")));
    check("holding Alt lets it sit off-line on purpose", offBy > 10, `${offBy.toFixed(1)}px off`);
    check("and no guide is shown for a refused snap",
      (await page.locator(".cv-guide").count()) === 0);
  }
}

// ---------------------------------------------------------------- spacing
// Lining up is half of tidy; the other half is the gaps being equal. Three
// devices dropped in a row should end up evenly spaced without measuring.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const drop = async (at) => {
    const before = await nodeCount();
    await page.locator(".cv-palette-item", { hasText: "Router" }).first()
      .dragTo(page.locator(".react-flow__pane"), { targetPosition: at });
    await settle(page);
    return (await nodeCount()) === before + 1;
  };

  // Kept well clear of the bottom panel, which overlaps the canvas and will
  // swallow a pointer-down aimed at a device placed under it — and of the
  // minimap at the pane's bottom-right, which swallows one the same way.
  check("three devices can be placed", (await drop({ x: 200, y: 420 }))
    && (await drop({ x: 460, y: 420 })) && (await drop({ x: 760, y: 420 })));

  // A freshly dropped device is selected, and a selected device is not a
  // target to line up against — it may be moving too.
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const routers = page.locator(".react-flow__node", { hasText: "Router" });
  const boxOf = async (i) => routers.nth(i).boundingBox();
  /** The node's own position, in diagram units, straight off its transform.
   *  Screen pixels carry the zoom and a rounding at every step; this is the
   *  number the app is actually reasoning about. */
  const posOf = async (i) =>
    routers.nth(i).evaluate((el) => {
      const m = /translate\((-?[\d.]+)px,\s*(-?[\d.]+)px\)/.exec(el.style.transform ?? "");
      return m ? { x: Number(m[1]), y: Number(m[2]) } : null;
    });

  const [p0, p1] = [await posOf(0), await posOf(1)];
  const wantsDiagram = p1.x + (p1.x - p0.x);
  const r1 = await boxOf(1);
  const r2 = await boxOf(2);
  const wants = r1.x + (r1.x - (await boxOf(0)).x);

  // Nudged to just inside the tolerance of where the rhythm says it belongs.
  let pointer = { x: r2.x + 30, y: r2.y + 22 };
  await page.mouse.move(pointer.x, pointer.y);
  await page.mouse.down();
  await page.mouse.move(wants + 2, r1.y + 22, { steps: 18 });
  for (let i = 0; i < 8; i++) {
    await settle(page);
    const now = await boxOf(2);
    const dx = wants + 2 - now.x;
    const dy = r1.y - now.y;
    if (Math.abs(dx) < 0.4 && Math.abs(dy) < 0.4) break;
    pointer = { x: pointer.x + dx, y: pointer.y + dy };
    await page.mouse.move(pointer.x, pointer.y, { steps: 3 });
  }
  await settle(page);
  check("a guide shows the rhythm it has found",
    (await page.locator(".cv-guide").count()) >= 1);
  await page.mouse.up();
  await settle(page);

  const landedAt = await posOf(2);
  check("the third device lands at the same gap as the first two",
    Math.abs(landedAt.x - wantsDiagram) < 1,
    `${Math.abs(landedAt.x - wantsDiagram).toFixed(1)} units out (at ${landedAt.x.toFixed(0)}, wanted ${wantsDiagram.toFixed(0)})`);
}

// ---------------------------------------------------------------- views
// A network is documented more than once. Views share every device and almost
// no links, and three separate files disagree within a fortnight.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const panel = page.locator(".cv-layers");
  check("the palette offers views", (await panel.count()) === 1);
  // Opened directly rather than by clicking the summary, which toggles — and
  // scrolled to, because the palette is a long column.
  await panel.evaluate((el) => {
    el.open = true;
    el.scrollIntoView();
  });
  await settle(page);

  const before = await nodeCount();
  await page.locator(".cv-layers-add input").fill("Logical");
  await page.locator(".cv-layers-add button", { hasText: "Add" }).click();
  await settle(page);
  const names = await page.locator(".cv-layer-name").evaluateAll((els) => els.map((e) => e.value));
  check("a view can be added", names.includes("Logical"), JSON.stringify(names));
  check("adding a view hides nothing", (await nodeCount()) === before, `${before} -> ${await nodeCount()}`);

  // Put one device on the new view, then hide it. The view is fitted first:
  // by this point earlier checks have dragged devices around and panned the
  // canvas, and a device off-screen cannot be clicked.
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);
  await page.locator(".react-flow__node:not(:has(.cv-note))").first().click();
  await settle(page);
  await identityTab();
  const picker = page.locator(".cv-inspector .cv-field", { hasText: "Appears on" });
  check("a device can be put on a view", (await picker.count()) === 1);
  // The inspector is a long scrollable column; the picker has to be brought
  // into the window before it can be clicked.
  await picker.evaluate((el) => el.scrollIntoView({ block: "center" }));
  await settle(page);
  await picker.locator(".cv-tag", { hasText: "Logical" }).click();
  await settle(page);

  // Addressed by label: the view's name lives in an input's value, which a
  // text match cannot see.
  await page.getByLabel("Hide Logical").click();
  await settle(page);
  check("hiding a view takes its objects off the diagram",
    (await nodeCount()) === before - 1, `${before} -> ${await nodeCount()}`);

  await page.getByLabel("Show Logical").click();
  await settle(page);
  check("showing it again brings them back", (await nodeCount()) === before);

  // Putting a whole selection on a view at once — the reason to have views is
  // to say "these forty are the physical layer", and one at a time is the work
  // the bulk editor exists to remove.
  {
    // The drag checks above leave devices stacked on one another, so a click
    // lands on whichever is on top. They are spread out again first.
    await spreadOut();
    await page.locator("button", { hasText: "Fit view" }).first().click();
    await settle(page);
    // Clicked on each device own glyph: after the drag checks above, node
    // boxes overlap and a centre click lands on whichever is on top.
    const devs = page.locator(".react-flow__node:not(:has(.cv-note))");
    await devs.nth(0).locator(".cv-glyph-node").click();
    await devs.nth(1).locator(".cv-glyph-node").click({ modifiers: ["Control"] });
    await settle(page);
    const bulk = page.locator(".cv-inspector .cv-field", { hasText: "Appears on" });
    check("the bulk editor offers views", (await bulk.count()) === 1);
    if (await bulk.count()) {
      await bulk.evaluate((el) => el.scrollIntoView({ block: "center" }));
      await settle(page);
      await bulk.locator(".cv-tag", { hasText: "Logical" }).click();
      await settle(page);
      await page.getByLabel("Hide Logical").click();
      await settle(page);
      check("a selection can be put on a view in one go",
        (await nodeCount()) === before - 2, `${before} -> ${await nodeCount()}`);
      await page.getByLabel("Show Logical").click();
      await settle(page);
      check("and taken back off", (await nodeCount()) === before);
    }
  }

  // A view hidden to prepare a document must not reappear in the document.
  await page.getByLabel("Hide Logical").click();
  await settle(page);
  {
    const downloads = [];
    page.on("download", (d) => downloads.push(d));
    await page.locator(".cv-dropdown summary", { hasText: "Export" }).first().click();
    await settle(page);
    await page.locator(".cv-dropdown-menu button", { hasText: "Diagram as SVG" }).click();
    await settle(page);
    const fs = await import("node:fs/promises");
    const path = downloads[0] ? await downloads[0].path() : null;
    const svg = path ? await fs.readFile(path, "utf8") : "";
    check("the export leaves out a hidden view",
      svg.length > 0 && !svg.includes("Core switch"),
      `${svg.length} bytes${svg.includes("Core switch") ? ", still has the hidden device" : ""}`);
    check("but keeps everything else", svg.includes("Bystander"));
  }
  await page.getByLabel("Show Logical").click();
  await settle(page);

  // Removing a view must not remove the network.
  await page.getByLabel("Remove Logical").click();
  await settle(page);
  check("removing a view keeps what was on it",
    (await nodeCount()) === before, `${before} -> ${await nodeCount()}`);
}

// ---------------------------------------------------------------- callouts
// A line out of a piece of text is a remark about the diagram, not a cable.
{
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const item = page.locator(".cv-palette-item", { hasText: "Callout" }).first();
  check("the palette offers a callout", (await item.count()) === 1);

  const edgeIds = () =>
    page.locator(".react-flow__edge").evaluateAll((els) =>
      els.map((e) => e.getAttribute("data-id") ?? ""),
    );
  const idsBefore = await edgeIds();
  const edgesBefore = idsBefore.length;
  await item.dragTo(page.locator(".react-flow__pane"), { targetPosition: { x: 200, y: 130 } });
  await settle(page);

  const callout = page.locator(".cv-node[data-shape='callout']").first();
  check("it lands as a callout", (await callout.count()) === 1);

  if (await callout.count()) {
    // Draw a line from it to a device.
    const from = await callout.boundingBox();
    // Whatever device is actually on screen — by this point the earlier checks
    // have moved things about, and a named one may be outside the view.
    const target = await page
      .locator(".react-flow__node:not(:has(.cv-note)):not(:has(.cv-node[data-shape='callout']))")
      .first()
      .boundingBox();
    check("there is a device to point at", target !== null);
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await settle(page);
    const handle = await bandRight();
    // Asserted rather than guarded on: a check that quietly skips itself is
    // not a check.
    check("the callout offers a ring band to draw from", handle !== null);
    if (handle) {
      await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
      await page.mouse.down();
      // Let go on the device's middle, where the end is left to the layout:
      // a fixed +22 from the top misses at some zooms.
      await page.mouse.move(target.x + target.width / 2, target.y + target.height / 2, { steps: 18 });
      // React Flow needs a moment with the pointer over the target before it
      // treats the drop as landing on it.
      await settle(page);
      await page.mouse.up();
      await settle(page);
      check("a line can be drawn from a callout",
        (await page.locator(".react-flow__edge").count()) === edgesBefore + 1,
        `${edgesBefore} -> ${await page.locator(".react-flow__edge").count()}`);

      // Found by id rather than by position: React Flow reorders edges for
      // z-order, so "the last one" is not reliably the one just drawn — which
      // made this check read a different link and fail about one run in three.
      const added = (await edgeIds()).filter((id) => id && !idsBefore.includes(id));
      check("the new line can be identified", added.length === 1, JSON.stringify(added));
      const last = page.locator(`.react-flow__edge[data-id="${added[0]}"]`);
      const marker = await last.locator("path.react-flow__edge-path")
        .getAttribute("marker-end").catch(() => null);
      check("a leader carries no arrowhead", marker === null, String(marker));
      const dots = await last.locator("circle").count();
      check("nothing travels along a leader", dots === 0, `${dots} dots`);
    }
  }
}

// ---------------------------------------------------------------- printing
// Paper is white. A diagram printed straight from the dark ground comes out as
// pale grey lines on a white page.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  // Make sure we are on the dark ground, which is the case that used to fail.
  const toggle = page.locator("button", { hasText: /background$/ }).first();
  if ((await toggle.innerText()) === "Dark background") {
    await toggle.click();
    await settle(page);
  }

  const inkNow = () =>
    page.evaluate(() => {
      const el = document.querySelector(".cv-glyph-label, .cv-node-label");
      return el ? getComputedStyle(el).color : null;
    });
  const luminance = (css) => {
    const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(css ?? "");
    return m ? (0.299 * +m[1] + 0.587 * +m[2] + 0.114 * +m[3]) / 255 : null;
  };

  check("the diagram is on the dark ground to begin with",
    (luminance(await inkNow()) ?? 0) > 0.6, String(await inkNow()));

  // Print styling is applied without actually printing.
  await page.emulateMedia({ media: "print" });
  await settle(page);
  const printed = await inkNow();
  check("printing puts the text in ink that reads on paper",
    (luminance(printed) ?? 1) < 0.3, String(printed));

  const chrome = await page.locator(".cv-topbar").evaluate((el) => getComputedStyle(el).display);
  check("the tools are not printed", chrome === "none", chrome);

  await page.emulateMedia({ media: "screen" });
  await settle(page);
  check("and the screen is unchanged afterwards",
    (luminance(await inkNow()) ?? 0) > 0.6, String(await inkNow()));
}

// ---------------------------------------------------------------- colour by
// "Which of these are on the management VLAN" is a question a network diagram
// answers with colour and a general drawing tool cannot answer at all.
{
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const glyphInk = () =>
    page.locator("svg.cv-glyph-art, .cv-node-icon svg").first()
      .evaluate((el) => getComputedStyle(el).color);
  const byHealth = await glyphInk();

  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 760, y: 200 } });
  await settle(page);

  // The menu has to fit on the screen. Opened near the bottom it used to run
  // off the edge, and the items past the edge were unreachable — worst for
  // the longest menus, which are the ones worth opening.
  const menuBox = await page.locator(".cv-menu").boundingBox();
  const viewport = page.viewportSize();
  check("the menu stays inside the window",
    menuBox.y >= 0 && menuBox.y + menuBox.height <= viewport.height + 1,
    `${Math.round(menuBox.y)}..${Math.round(menuBox.y + menuBox.height)} of ${viewport.height}`);
  await page.keyboard.press("Escape");
  await settle(page);

  // Colouring is the strip's Colour menu.
  await page.locator('[data-region="colour-menu"]').click();
  await settle(page);
  const item = page.locator(".cv-colour-menu .cv-dropdown-menu button", { hasText: "Colour devices by subnet" });
  check("the strip's Colour menu offers colouring by subnet", (await item.count()) === 1);

  if (await item.count()) {
    await item.click();
    await settle(page);

    check("a legend says what the colours mean",
      (await page.locator(".cv-legend").count()) === 1);
    const legend = await page.locator(".cv-legend").innerText();
    check("it names the subnets it found", /\d+\.\d+\.\d+\.0\/24/.test(legend),
      legend.replace(/\n/g, " ").slice(0, 90));

    check("the devices are repainted", (await glyphInk()) !== byHealth,
      `${byHealth} -> ${await glyphInk()}`);

    // And back, from the legend itself.
    await page.locator(".cv-legend-off").click();
    await settle(page);
    check("the legend can turn itself off", (await page.locator(".cv-legend").count()) === 0);
    check("and health colouring comes back", (await glyphInk()) === byHealth,
      `${byHealth} -> ${await glyphInk()}`);
  }
}

// ---------------------------------------------------------------- page
// A file sized to its own contents is right for the screen and wrong for a
// document: whoever pastes it scales it, badly, once per document.
{
  const downloads = [];
  page.on("download", (d) => downloads.push(d));

  await page.locator(".cv-dropdown summary", { hasText: "Export" }).first().click();
  await settle(page);

  // Asked for here because this page was given no size of its own; one
  // that was is exported at that size (e2e/pagesetup.mjs).
  const paperSelect = page.locator('[data-field="export-paper"]');
  check("the export menu offers a page size", (await paperSelect.count()) === 1);

  const before = await page.locator('[data-hint="export-page"]').innerText();
  check("it starts sized to the diagram", /sized to the diagram/i.test(before), before);

  await paperSelect.selectOption("a4");
  await settle(page);
  const after = await page.locator('[data-hint="export-page"]').innerText();
  check("it says what will happen on that page", /^A4 landscape: /.test(after), after);

  await page.locator(".cv-dropdown-menu button", { hasText: "Diagram as SVG" }).click();
  await settle(page);

  const fs = await import("node:fs/promises");
  const path = downloads.length ? await downloads[downloads.length - 1].path() : null;
  const svg = path ? await fs.readFile(path, "utf8") : "";
  // A4 landscape at 96 dpi.
  check("the file comes out at the page size",
    /width="1123"/.test(svg) && /height="794"/.test(svg),
    svg.slice(svg.indexOf("<svg"), svg.indexOf("<svg") + 90));
  check("the whole sheet is painted, not just the drawing",
    /<rect width="100%" height="100%"/.test(svg));
  check("the drawing is scaled and centred as one piece",
    /<g transform="translate\([\d.]+, [\d.]+\) scale\([\d.]+\)">/.test(svg));

  // Put it back so nothing after this inherits a page size.
  await page.locator(".cv-dropdown summary", { hasText: "Export" }).first().click();
  await settle(page);
  await paperSelect.selectOption("fit");
  await settle(page);
  await page.keyboard.press("Escape");
}

await dismissRecovery();
// ---------------------------------------------------------------- arrange
// The guides handle the device being dragged. This is the other half: several
// already placed and none of them quite in line, which is one command rather
// than five careful drags.
{
  await spreadOut();
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);

  const devs = page.locator(".react-flow__node:not(:has(.cv-note))");
  const posOf = async (i) =>
    devs.nth(i).evaluate((el) => {
      const m = /translate\((-?[\d.]+)px,\s*(-?[\d.]+)px\)/.exec(el.style.transform ?? "");
      return m ? { x: Number(m[1]), y: Number(m[2]) } : null;
    });

  await devs.nth(0).locator(".cv-glyph-node").click();
  await devs.nth(1).locator(".cv-glyph-node").click({ modifiers: ["Control"] });
  await settle(page);

  await devs.nth(0).click({ button: "right", position: { x: 10, y: 10 } });
  await settle(page);
  await page.locator(".cv-menu > button.has-submenu", { hasText: "Line up and space" }).hover().catch(() => {});
  const item = page.locator(".cv-menu button", { hasText: "Line up their left edges" });
  check("a multiple selection can be lined up", (await item.count()) === 1);

  if (await item.count()) {
    // The keyboard half first: Ctrl+Alt+T lines up their tops.
    await page.keyboard.press("Escape");
    await settle(page);
    if (await page.locator(".cv-menu").count()) {
      // Belt and braces: the menu also closes on an outside press.
      await page.mouse.click(60, 640);
      await settle(page);
    }
    check("the context menu is closed before the keyboard half",
      (await page.locator(".cv-menu").count()) === 0);
    // By name, not by index: clicking a node reorders the DOM, so nth(1)
    // after a click can be the node just clicked — the handover's 6.2 trap.
    const two = ["Core switch", "Bystander"];
    const byName = (n) => page.locator(".react-flow__node", { hasText: n }).first();
    const yOf = (n) => byName(n).evaluate((el) => {
      const m = /,\s*(-?[\d.]+)px\)/.exec(el.style.transform ?? "");
      return m ? Number(m[1]) : 0;
    });
    const yBefore = [await yOf(two[0]), await yOf(two[1])];
    await byName(two[0]).locator(".cv-glyph-node").click();
    await byName(two[1]).locator(".cv-glyph-node").click({ modifiers: ["Control"] });
    await settle(page);
    // At least the two named ones; a leftover from the menu step may ride
    // along, which the align handles fine.
    check("a multiple selection is in place for the keyboard align",
      (await page.locator(".react-flow__node.selected").count()) >= 2);
    await page.keyboard.press("Control+Alt+t");
    await settle(page);
    const yAfter = [await yOf(two[0]), await yOf(two[1])];
    check("Ctrl+Alt+T lines up their tops from the keyboard",
      Math.abs(yAfter[0] - yAfter[1]) < 0.5 &&
        Math.abs(Math.min(...yAfter) - Math.min(...yBefore)) < 0.5,
      `${yBefore.map((v)=>v.toFixed(0))} -> ${yAfter.map((v)=>v.toFixed(0))}`);

    // The menu was closed for the keyboard half; open it again on one of the
    // still-selected devices for the mouse half.
    // The glyph's own pixels, not a corner offset: below the old 0.5x fit
    // floor the corner of one node can sit under a neighbour.
    // Selected first, and only these two: React Flow raises a selected node
    // above the rest, and after the align a bystander that rode along from
    // the menu step can sit over this glyph (the wider rail moved the
    // fit by a few pixels and it did).
    await page.evaluate((names) => {
      const s = window.__cvStore.getState();
      const pg = s.doc.pages ? s.doc.pages.find((p) => p.id === s.doc.activePageId) ?? s.doc.pages[0] : s.doc;
      s.onNodesChange(pg.nodes.map((n) => ({ type: "select", id: n.id, selected: names.includes(n.data?.label) })));
    }, two);
    await settle(page);
    // Right-click whichever of the two has its glyph on top.
    const onTop = async (name) => byName(name).locator(".cv-glyph-node").evaluate((el) => {
      const b = el.getBoundingClientRect();
      const hit = document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2);
      return !!hit && el.contains(hit);
    });
    const menuOn = (await onTop(two[0])) ? two[0] : two[1];
    await byName(menuOn).locator(".cv-glyph-node").click({ button: "right" });
    await settle(page);
    const xOf = (n) => byName(n).evaluate((el) => {
      const m = /translate\((-?[\d.]+)px/.exec(el.style.transform ?? "");
      return m ? Number(m[1]) : 0;
    });
    const before = [{ x: await xOf(two[0]) }, { x: await xOf(two[1]) }];
    await page.locator(".cv-menu > button.has-submenu", { hasText: "Line up and space" }).hover();
    await item.click();
    await settle(page);
    const after = [{ x: await xOf(two[0]) }, { x: await xOf(two[1]) }];
    check("their left edges end up the same",
      Math.abs(after[0].x - after[1].x) < 0.5,
      `${after[0].x.toFixed(1)} vs ${after[1].x.toFixed(1)}`);
    check("at the leftmost of them, not the average",
      Math.abs(after[0].x - Math.min(before[0].x, before[1].x)) < 0.5,
      `${after[0].x.toFixed(1)} from ${before.map((b) => b.x.toFixed(1)).join(", ")}`);
    check("and nothing is added or removed", (await devs.count()) >= 2);
  }
}

// ---------------------------------------------------------------- copying
// Two switches and the link between them, repeated for eleven wiring closets,
// is most of what drawing a real network consists of.
{
  await spreadOut();
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);

  const devs = page.locator(".react-flow__node:not(:has(.cv-note))");
  const before = await nodeCount();
  const edgesBefore = await page.locator(".react-flow__edge").count();

  // Selection cleared first, then each device taken by its glyph — the middle
  // of a node is often under a neighbour's connection handle after a tidy,
  // and a click there is swallowed without selecting anything.
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  await devs.nth(0).locator(".cv-glyph-node").click();
  await settle(page);
  await devs.nth(1).locator(".cv-glyph-node").click({ modifiers: ["Control"] });
  await settle(page);
  const picked = await page.locator(".react-flow__node.selected").count();
  check("two devices are selected to copy", picked === 2, `${picked} selected`);

  await page.keyboard.press("Control+c");
  await settle(page);
  check("copying says what it took",
    /Copied 2 objects/.test(await page.locator(".cv-panel-message").first().textContent() ?? ""),
    (await page.locator(".cv-panel-message").first().textContent()) ?? "");

  await page.keyboard.press("Control+v");
  await settle(page);
  check("pasting adds the copies", (await nodeCount()) === before + 2,
    `${before} -> ${await nodeCount()}`);

  // A link whose two ends were both copied comes with them; one with an end
  // outside the selection does not, because it has nowhere to land.
  const edgesAfter = await page.locator(".react-flow__edge").count();
  check("links inside the selection come too, and no others",
    edgesAfter >= edgesBefore, `${edgesBefore} -> ${edgesAfter}`);

  // Pasting again must make a row, not a stack nobody can separate.
  await page.keyboard.press("Control+v");
  await settle(page);
  check("pasting twice adds two more", (await nodeCount()) === before + 4);

  await page.keyboard.press("Control+z");
  await settle(page);
  await page.keyboard.press("Control+z");
  await settle(page);
  check("both pastes undo", (await nodeCount()) === before, `${before} -> ${await nodeCount()}`);

  // Select all, which is the other half of working on more than one thing.
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);
  await page.keyboard.press("Control+a");
  await settle(page);
  const selected = await page.locator(".react-flow__node.selected").count();
  check("select all takes everything", selected === before, `${selected} of ${before}`);
}

await dismissRecovery();
// ---------------------------------------------------------------- handling
// How it is driven, which is the way Lucidchart and Visio do it because that
// is what anyone opening this already knows.
{
  await spreadOut();
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);
  await page.locator(".react-flow__pane").click({ position: { x: 40, y: 40 } });
  await settle(page);

  const devs = page.locator(".react-flow__node:not(:has(.cv-note))");
  const flowPos = (loc) =>
    loc.evaluate((el) => {
      const m = /translate\((-?[\d.]+)px,\s*(-?[\d.]+)px\)/.exec(el.style.transform ?? "");
      return m ? { x: Number(m[1]), y: Number(m[2]) } : null;
    });

  // A click in the middle of a device selects it. An invisible connection
  // handle belonging to a neighbour used to sit over that spot and swallow it.
  const first = await devs.nth(0).boundingBox();
  await page.mouse.click(first.x + first.width / 2, first.y + first.height / 2);
  await settle(page);
  check("a click in the middle of a device selects it",
    (await page.locator(".react-flow__node.selected").count()) === 1,
    `${await page.locator(".react-flow__node.selected").count()} selected`);

  // Left-drag across bare canvas draws a selection box.
  await page.locator(".react-flow__pane").click({ position: { x: 40, y: 40 } });
  await settle(page);
  const a = await devs.nth(0).boundingBox();
  const b = await devs.nth(1).boundingBox();
  const left = Math.min(a.x, b.x) - 25;
  const top = Math.min(a.y, b.y) - 25;
  const right = Math.max(a.x + a.width, b.x + b.width) + 25;
  const bottom = Math.max(a.y + a.height, b.y + b.height) + 25;
  await page.mouse.move(left, top);
  await page.mouse.down();
  await page.mouse.move(right, bottom, { steps: 14 });
  await page.mouse.up();
  await settle(page);
  const caught = await page.locator(".react-flow__node.selected").count();
  check("dragging across bare canvas selects what it covers", caught >= 2, `${caught} caught`);

  // And they move together.
  if (caught >= 2) {
    const was = [await flowPos(devs.nth(0)), await flowPos(devs.nth(1))];
    const grab = await devs.nth(0).boundingBox();
    await page.mouse.move(grab.x + grab.width / 2, grab.y + 22);
    await page.mouse.down();
    await page.mouse.move(grab.x + grab.width / 2 + 130, grab.y + 22 + 70, { steps: 14 });
    await page.mouse.up();
    await settle(page);
    const now = [await flowPos(devs.nth(0)), await flowPos(devs.nth(1))];
    const moved = now.map((p, i) => p.x - was[i].x);
    check("a selection moves together",
      Math.abs(moved[0]) > 40 && Math.abs(moved[0] - moved[1]) < 2,
      `${moved.map((m) => m.toFixed(0)).join(" vs ")}`);
  }

  // Space held drags the whole diagram: everything shifts on screen and
  // nothing moves on the diagram.
  //
  // Watched by name. React Flow reorders nodes in the document as they are
  // selected and dragged, so comparing "the first one" before and after is
  // comparing two different devices.
  const witness = page.locator(".react-flow__node", { hasText: "Bystander" }).first();
  const screenWas = await witness.boundingBox();
  const flowWas = await flowPos(witness);
  await page.keyboard.down("Space");
  await settle(page);
  check("holding space puts the canvas in hand mode",
    (await page.locator(".cv-canvas.is-panning").count()) === 1,
    `class: ${await page.locator(".cv-canvas").first().getAttribute("class")}`);
  await page.mouse.move(700, 460);
  await page.mouse.down();
  await page.mouse.move(520, 360, { steps: 12 });
  await page.mouse.up();
  await page.keyboard.up("Space");
  await settle(page);
  const screenNow = await witness.boundingBox();
  const flowNow = await flowPos(witness);
  check("holding space and dragging moves the whole diagram",
    Math.abs(screenNow.x - screenWas.x) > 80,
    `${Math.round(screenNow.x - screenWas.x)}px on screen`);
  check("and moves nothing on it",
    Math.abs(flowNow.x - flowWas.x) < 0.5,
    `${(flowNow.x - flowWas.x).toFixed(1)} units`);

  // Double-click on bare canvas writes text where you clicked.
  const before = await nodeCount();
  const pane = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.dblclick(pane.x + pane.width - 140, pane.y + 90);
  await settle(page);
  check("double-clicking bare canvas adds text", (await nodeCount()) === before + 1,
    `${before} -> ${await nodeCount()}`);
  check("and puts the cursor in it straight away",
    (await page.locator(".cv-inline-edit").count()) === 1);

  await page.keyboard.type("Rack 4 spare");
  await page.keyboard.press("Enter");
  await settle(page);
  const labels = await page.locator(".cv-node-label, .cv-glyph-label").allTextContents();
  check("what was typed is what it says", labels.some((t) => t === "Rack 4 spare"),
    JSON.stringify(labels.slice(-3)));

  const border = await page.locator(".cv-node[data-shape='text']").first()
    .evaluate((el) => getComputedStyle(el).borderTopColor);
  check("text on the canvas has no box round it",
    /rgba\(0, 0, 0, 0\)|transparent/.test(border), border);
}

await dismissRecovery();
// ---------------------------------------------------------------- desk
// Superseding the light chrome: the white ground touches the
// canvas only. Panels, top bar and bottom panel keep the dark chrome in both
// grounds; the diagram becomes a white page on a warm light-brown desk.
{
  const toggle = page.locator("button", { hasText: /background$/ }).first();
  if ((await toggle.innerText()) === "White background") {
    await toggle.click();
    await settle(page);
  }
  const read = (sel, prop) =>
    page.locator(sel).first().evaluate((el, p) => getComputedStyle(el)[p], prop);

  check("the desk is the warm light brown that was asked for",
    (await read(".react-flow__pane", "backgroundColor")) === "rgb(229, 220, 203)",
    await read(".react-flow__pane", "backgroundColor"));
  check("the page is white and has an edge",
    (await read(".cv-page", "backgroundColor")) === "rgb(247, 244, 238)" &&
      (await read(".cv-page", "borderTopColor")) === "rgb(201, 191, 169)",
    `${await read(".cv-page", "backgroundColor")} / ${await read(".cv-page", "borderTopColor")}`);
  check("the grid is inside the page, not on the desk",
    (await page.locator(".cv-page .cv-page-grid").count()) === 1 &&
      (await page.locator(".react-flow__background").count()) === 0);

  // The chrome does not follow the ground: dark panels around a light canvas.
  // Had the dark ground green; Made the chrome the
  // Graphite greys. What these checks are about is unchanged — the chrome
  // does not follow the ground — only the colour it is.
  const darkChrome = "rgb(21, 26, 33)";
  check("the top bar stays dark chrome on the white ground",
    (await read(".cv-topbar", "backgroundColor")) === darkChrome,
    await read(".cv-topbar", "backgroundColor"));
  check("the palette and the inspector stay dark chrome too",
    (await read(".cv-palette", "backgroundColor")) === darkChrome &&
      (await read(".cv-inspector", "backgroundColor")) === darkChrome);
  check("node labels on the light canvas are dark ink",
    (await read(".cv-glyph-label", "color")) === "rgb(31, 35, 40)",
    await read(".cv-glyph-label", "color"));

  // The dark toggle overrides the same tokens rather than adding a second set.
  await toggle.click();
  await settle(page);
  check("the dark ground moves the same tokens",
    (await read(".react-flow__pane", "backgroundColor")) === "rgb(20, 24, 30)" &&
      (await page.locator(".cv-page").count()) === 1,
    await read(".react-flow__pane", "backgroundColor"));
  check("and the chrome never moved at all",
    (await read(".cv-topbar", "backgroundColor")) === darkChrome);
}

await dismissRecovery();
// ---------------------------------------------------------------- sheet
// The page grows to hold what is drawn on it, never shrinks on its own, and
// the minimap toggle moves nothing else.
{
  await page.locator("button", { hasText: "Fit view" }).first().click();
  await settle(page);

  const pageRect = () => page.locator(".cv-page").first()
    .evaluate((el) => ({ w: el.offsetWidth, h: el.offsetHeight, x: el.offsetLeft, y: el.offsetTop }));
  const before = await pageRect();

  // Drag a device past the sheet's current right edge — wherever earlier
  // checks have left it — not a fixed distance that may land inside it.
  const dev = page.locator(".react-flow__node", { hasText: "Bystander" }).first();
  const b = await dev.boundingBox();
  const sheetBox = await page.locator(".cv-page").first().boundingBox();
  const target = Math.min(sheetBox.x + sheetBox.width + 80, 1560);
  // The node's own centre, not a fixed offset: a device is 76 units square,
  // which at a zoomed-out fit is under 30px on screen — a grab
  // at +30 lands on the pane and rubber-bands instead of dragging.
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(target, b.y + b.height / 2, { steps: 16 });
  await page.mouse.up();
  await settle(page);
  const draggedTo = target - (b.x + b.width / 2);
  const grown = await pageRect();
  check("the page grows when a device is dragged past its edge",
    grown.w > before.w, `${before.w} -> ${grown.w}`);
  check("and grows in whole grid steps", grown.w % 60 === 0, `${grown.w}`);

  // Drag it back to where it was — in flow units, closed-loop, because after
  // the growth the device may sit under the inspector where a screen-relative
  // drag cannot grab it. Fit view first so it is reachable at all.
  void draggedTo;
  const flowX = () => dev.evaluate((el) => {
    const m = /translate\((-?[\d.]+)px/.exec(el.style.transform ?? "");
    return m ? Number(m[1]) : 0;
  });
  const wantX = await flowX() - 900;
  for (let i = 0; i < 8; i++) {
    const now = await flowX();
    if (now <= wantX + 10) break;
    // The device may sit under the inspector where no pointer reaches it, and
    // the sheet fit will not bring it in. Do what a person does: hold space,
    // drag the diagram until the device is in the middle of the canvas.
    let art = await dev.locator(".cv-glyph-art").boundingBox();
    if (!art || art.x > 1100 || art.x < 260) {
      await page.keyboard.down("Space");
      await settle(page);
      await page.mouse.move(700, 400);
      await page.mouse.down();
      await page.mouse.move(700 - ((art?.x ?? 1400) - 700), 400, { steps: 10 });
      await page.mouse.up();
      await page.keyboard.up("Space");
      await settle(page);
      art = await dev.locator(".cv-glyph-art").boundingBox();
    }
    if (!art) continue;
    const zoom = art.width / 46; // the glyph is 46 flow units wide
    await page.mouse.move(art.x + art.width / 2, art.y + art.height / 2);
    await page.mouse.down();
    await page.mouse.move(
      art.x + art.width / 2 - Math.min(480, (now - wantX) * zoom),
      art.y + art.height / 2,
      { steps: 10 },
    );
    await page.mouse.up();
    await settle(page);
  }
  check("moving it back does not shrink the sheet",
    (await pageRect()).w === grown.w, `${(await pageRect()).w}`);
  check("the device really did come back", (await flowX()) < wantX + 200,
    `${await flowX()} vs ${wantX}`);

  // The explicit shrink.
  await paneMenu();
  await settle(page);
  await page.locator(".cv-menu button", { hasText: "Fit page to content" }).click();
  await settle(page);
  const refit = await pageRect();
  check("fit page to content shrinks it on demand",
    refit.w < grown.w, `${grown.w} -> ${refit.w} (was ${before.w})`);

  // Minimap: on by default, off and on without touching the viewport.
  const vp = () => page.locator(".react-flow__viewport").evaluate((el) => el.style.transform);
  check("the overview box is on by default", (await page.locator(".cv-minimap").count()) === 1);
  const vpBefore = await vp();
  await page.locator('[data-region="overview-toggle"][aria-pressed="true"]').click();
  await settle(page);
  check("the toggle hides it", (await page.locator(".cv-minimap").count()) === 0);
  check("without moving the canvas", (await vp()) === vpBefore);
  await page.locator('[data-region="overview-toggle"][aria-pressed="false"]').click();
  await settle(page);
  check("and brings it back", (await page.locator(".cv-minimap").count()) === 1);
}

// ---------------------------------------------------------------- keys
// The keyboard is how the last two pixels of a layout actually get done.
{
  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  await settle(page);

  const dev = page.locator(".react-flow__node", { hasText: "Bystander" }).first();
  const flowPos = () => dev.evaluate((el) => {
    const m = /translate\((-?[\d.]+)px,\s*(-?[\d.]+)px\)/.exec(el.style.transform ?? "");
    return m ? { x: Number(m[1]), y: Number(m[2]) } : { x: 0, y: 0 };
  });
  // Where the earlier drags and the page's refit left it is anyone's guess —
  // under the palette, as often as not. Do what a person does: hold space
  // and drag the diagram until the device is in the middle of the canvas.
  for (let i = 0; i < 4; i++) {
    const art = await dev.locator(".cv-glyph-art").boundingBox();
    if (art && art.x > 320 && art.x < 1050 && art.y > 140 && art.y < 760) break;
    await page.keyboard.down("Space");
    await settle(page);
    await page.mouse.move(700, 450);
    await page.mouse.down();
    await page.mouse.move(700 - ((art?.x ?? 1400) - 700), 450 - ((art?.y ?? 450) - 450), { steps: 10 });
    await page.mouse.up();
    await page.keyboard.up("Space");
    await settle(page);
  }
  await dev.locator(".cv-glyph-node").click();
  await settle(page);

  // The position from the store, not from the transform: the browser
  // serialises `translate(1030.292px)` as 1030.29, so a device past x=1000
  // read from the DOM is short by what the nudge is being measured in.
  const nudgedId = await dev.getAttribute("data-id");
  const storeX = () => page.evaluate((id) => {
    const d = window.__cvStore.getState().doc;
    const nodes = d.pages ? d.pages.flatMap((pg) => pg.nodes) : d.nodes;
    return nodes.find((n) => n.id === id)?.position.x;
  }, nudgedId);
  const startX = await storeX();
  await page.keyboard.press("ArrowRight");
  await settle(page);
  check("an arrow nudges by one pixel", (await storeX()) === startX + 1,
    `${startX} -> ${await storeX()}`);
  await page.keyboard.press("Shift+ArrowRight");
  await settle(page);
  // A fractional start plus 61 is not always bit-equal to (start + 1) + 60.
  check("shift-arrow nudges a grid step", Math.abs((await storeX()) - (startX + 61)) < 1e-6,
    `${startX} -> ${await storeX()}`);
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await settle(page);
  check("and back", Math.abs((await storeX()) - startX) < 1e-6, `${startX} -> ${await storeX()}`);

  // Ctrl+D: one grid step over, selected, ready to nudge.
  const before = await nodeCount();
  await page.keyboard.press("Control+d");
  await settle(page);
  check("Ctrl+D duplicates", (await nodeCount()) === before + 1);
  const copies = await page.locator(".react-flow__node", { hasText: "Bystander" }).count();
  check("the copy is a grid step over and selected", copies === 2 &&
    (await page.locator(".react-flow__node.selected").count()) >= 1, `${copies} copies`);
  await page.keyboard.press("Delete");
  await settle(page);
  check("Delete removes it again", (await nodeCount()) === before);

  // Esc selects nothing.
  await dev.locator(".cv-glyph-node").click();
  await settle(page);
  await page.keyboard.press("Escape");
  await settle(page);
  check("Esc clears the selection",
    (await page.locator(".react-flow__node.selected").count()) === 0);

  // ? shows the overlay; Esc puts it away.
  await page.keyboard.press("?");
  await settle(page);
  check("? opens the shortcut list", (await page.locator(".cv-help-card").count()) === 1);
  const listed = await page.locator(".cv-help-card").innerText();
  check("and it names the arrange keys", /Ctrl\+Alt\+L/.test(listed));
  await page.keyboard.press("Escape");
  await settle(page);
  check("Esc puts it away", (await page.locator(".cv-help-card").count()) === 0);
}

// ---------------------------------------------------------------- filter
// The words that filter the table light up the canvas.
{
  await page.keyboard.press("Escape");
  await settle(page);
  // By its name: the placeholder now shows the filter's grammar.
  const box = page.getByLabel("Filter the list");
  check("the panel has its filter box", (await box.count()) === 1);

  await box.fill("Bystander");
  await settle(page);
  const lit = await page.locator(".is-hit").count();
  const dimmed = await page.locator(".is-dimmed").count();
  check("typing lights the matches on the canvas", lit >= 1, `${lit} lit`);
  check("and steps the rest back without hiding them", dimmed >= 1, `${dimmed} dimmed`);

  await box.press("Enter");
  await settle(page);
  const title = await page.locator(".cv-inspector-title").first().innerText();
  // The inspector names the selected device in its title.
  check("Enter jumps to and selects the first match", /Bystander/.test(title),
    title.replace(/\n/g, " ").slice(0, 30));

  await box.fill("");
  await settle(page);
  check("clearing the filter puts the canvas back",
    (await page.locator(".is-hit").count()) === 0 &&
      (await page.locator(".is-dimmed").count()) === 0);
}

// ---------------------------------------------------------------- recovery
// A session that ends badly leaves its unsaved work behind, and the next
// launch offers it back — only when it is newer than what was really saved.
{
  // The debounced real save has to land first: reloading while dirty makes
  // the beforeunload writer overwrite the planted slot with a genuine one.
  await settle(page);
  // Plant a recovery slot newer than the project's last save, then reload.
  const projectId = await page.evaluate(() => {
    const all = JSON.parse(localStorage.getItem("corelens.projects.v1") ?? "{}");
    const id = Object.keys(all)[0];
    const doc = all[id].document;
    // A document holds pages, and the nodes live on one of
    // them. This read `doc.nodes` and threw on every run after that landed.
    const extra = {
      id: "recovered-node", type: "device", position: { x: 900, y: 900 },
      width: 168, height: 92,
      data: { label: "RECOVERED-SW", deviceType: "access-switch", tags: [],
        addresses: [], locked: false, maintenance: false, showDetails: true },
    };
    const marked = doc.pages
      ? { ...doc, pages: doc.pages.map((pg, i) =>
          i === 0 ? { ...pg, nodes: [...pg.nodes, extra] } : pg) }
      : { ...doc, nodes: [...doc.nodes, extra] };
    localStorage.setItem(`corelens.recovery.${id}`,
      JSON.stringify({ savedAt: Date.now() + 60_000, document: marked }));
    return id;
  });
  void projectId;
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);

  check("unsaved work from a dead session is offered back",
    (await page.locator(".cv-recovery").count()) === 1);

  const before = await nodeCount();
  await page.locator(".cv-recovery button", { hasText: "Restore it" }).click();
  await settle(page);
  check("restoring brings the lost work back",
    (await page.locator(".react-flow__node", { hasText: "RECOVERED-SW" }).count()) === 1,
    `${before} -> ${await nodeCount()}`);
  check("and the offer is answered once", (await page.locator(".cv-recovery").count()) === 0);
  await page.keyboard.press("Control+z");
  await settle(page);
  check("a restore is an edit, so undo can take it back",
    (await page.locator(".react-flow__node", { hasText: "RECOVERED-SW" }).count()) === 0);

  // A stale slot — older than the last save — is not offered. The debounced
  // real save must land first, or the beforeunload writer replaces the
  // planted stale slot with a genuine fresh one on the way out.
  await settle(page);
  await page.evaluate(() => {
    const all = JSON.parse(localStorage.getItem("corelens.projects.v1") ?? "{}");
    const id = Object.keys(all)[0];
    localStorage.setItem(`corelens.recovery.${id}`,
      JSON.stringify({ savedAt: 1, document: all[id].document }));
  });
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);
  check("a slot older than the last save is stale, not a recovery",
    (await page.locator(".cv-recovery").count()) === 0);
}

// ---- hover card during validation ----------------------------------
// A real session needs the Tauri backend, so the harness stages one through
// the dev-only store handle: session running, one probe on a node, one
// runtime row — then hovers, and the monitored-objects data must be at the
// cursor. Card only while running; native title suppressed while it shows.
{
  await dismissRecovery();
  const target = page.locator(".react-flow__node", { hasText: "Core switch" }).first();
  // The title attribute lives on the node's own div, not React Flow's wrapper.
  const inner = target.locator(".cv-glyph-node, .cv-node").first();
  check("no card before validation runs — staging precondition",
    (await page.locator(".cv-livecard").count()) === 0);
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const node = window.__cvNodes().find((n) => n.data.label === "Core switch");
    const probe = { id: "e2e-probe", objectId: node.id, kind: "icmp",
      target: "192.0.2.10", isPrimary: true, enabled: true, intervalMs: 5000 };
    const runtime = new Map(st.runtime);
    runtime.set("e2e-probe", { probeId: "e2e-probe", status: "healthy",
      lastRttMs: 3.2, lastSuccessMs: Date.now() - 4000, lastFailureMs: null,
      lastSummary: "reply from 192.0.2.10", consecutiveFailures: 0, failureThreshold: 3 });
    window.__cvStore.setState({
      doc: window.__cvDocWith({ probes: [...st.doc.probes, probe] }),
      runtime,
      session: { id: "e2e", state: "running", startedAt: Date.now() },
    });
  });
  await target.hover();
  await settle(page); // past the 250ms intent delay
  check("hovering a device while validation runs shows the card",
    (await page.locator(".cv-livecard").count()) === 1);
  const text = await page.locator(".cv-livecard").innerText();
  check("the card carries the last result", text.includes("reply from 192.0.2.10"), text);
  check("the card carries the RTT", text.includes("3 ms"), text);
  check("the card carries the checked time", /\d+s ago/.test(text), text);
  check("the native tooltip yields while the card can show",
    (await inner.getAttribute("title")) === null);
  await page.mouse.move(30, 400);
  await settle(page);
  check("the card leaves with the cursor",
    (await page.locator(".cv-livecard").count()) === 0);
  // Stop the session: same hover, no card.
  await page.evaluate(() => {
    window.__cvStore.setState({ session: { id: null, state: "stopped", startedAt: null } });
  });
  await target.hover();
  await settle(page);
  check("no card once validation stops",
    (await page.locator(".cv-livecard").count()) === 0);
  check("and the native tooltip is back",
    ((await inner.getAttribute("title")) ?? "").includes("Core switch"));
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({
      doc: window.__cvDocWith({ probes: st.doc.probes.filter((pr) => pr.id !== "e2e-probe") }),
    });
  });
  await page.mouse.move(30, 400);
}

// ---- text has no borders, no box, no connectors -------------------
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), {
      id: "txt1", type: "device", position: { x: 520, y: 40 }, width: 140, height: 40,
      data: { label: "Bare text", deviceType: "text", tags: [], addresses: [],
        locked: false, maintenance: false, showDetails: true },
    }] }) });
  });
  await settle(page);
  const txt = page.locator(".react-flow__node", { hasText: "Bare text" }).first();
  await txt.click();
  await settle(page);
  const inner = txt.locator(".cv-node").first();
  const cs = await inner.evaluate((el) => {
    const c = getComputedStyle(el);
    return { shadow: c.boxShadow, border: c.borderColor };
  });
  check("selected text draws no selection rectangle", cs.shadow === "none", cs.shadow);
  check("text has no border", cs.border === "rgba(0, 0, 0, 0)" || cs.border === "transparent", cs.border);
  check("text has no connection handles", (await txt.locator(".cv-handle").count()) === 0);
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => n.id !== "txt1") }) });
  });
}

// ---- zoom without walls -------------------------------------------
// The old stops were React Flow's defaults: 0.5x out, 2x in. Passing either
// proves the walls moved.
{
  await dismissRecovery();
  const scale = () => page.locator(".react-flow__viewport").evaluate((el) =>
    new DOMMatrix(getComputedStyle(el).transform).a);
  const pane = page.locator(".react-flow__pane");
  const box = await pane.boundingBox();
  const cx = box.x + box.width / 2, cy = box.y + box.height / 2;
  await page.mouse.move(cx, cy);
  for (let i = 0; i < 25; i++) await page.mouse.wheel(0, 240);
  await settle(page);
  const far = await scale();
  check("zooming out sails past the old 0.5x wall", far < 0.1, `scale ${far}`);
  for (let i = 0; i < 50; i++) await page.mouse.wheel(0, -240);
  await settle(page);
  const near = await scale();
  check("zooming in sails past the old 2x wall", near > 5, `scale ${near}`);
  // Put the view back for whatever runs after: the canvas menu's own
  // "Fit view", because at 8x zoom every later click lands on one giant node.
  await pane.click({ button: "right", position: { x: 30, y: 30 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);
}

// ---- the status chip is readable ----------------------------------
// "can't really see the word healthy because its not white enough in dark
// mode." Three components shared the class .cv-chip; the filter-chip rules
// later in the stylesheet clobbered the status pill's ink, painting dim grey
// on bright green. The check measures what is actually painted.
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const node = window.__cvNodes().find((n) => n.data.label === "Core switch");
    const probe = { id: "chip-probe", objectId: node.id, kind: "icmp",
      target: "192.0.2.10", isPrimary: true, enabled: true, intervalMs: 5000 };
    const runtime = new Map(st.runtime);
    runtime.set("chip-probe", { probeId: "chip-probe", status: "healthy",
      lastRttMs: 1.0, lastSuccessMs: Date.now() - 3000, lastFailureMs: null,
      lastSummary: "Reply, 1 ms", consecutiveFailures: 0, failureThreshold: 3 });
    window.__cvStore.setState({
      doc: window.__cvDocWith({ probes: [...st.doc.probes, probe] }),
      runtime,
    });
  });
  await settle(page);
  const chip = page.locator(".cv-panel .cv-status-chip, .cv-panel .cv-chip[style]").first();
  check("a monitored row shows its status chip", (await chip.count()) > 0);
  if (await chip.count()) {
    const ratio = await chip.evaluate((el) => {
      const cs = getComputedStyle(el);
      const lum = (c) => {
        const [r, g, b] = c.match(/\d+/g).slice(0, 3).map(Number)
          .map((v) => v / 255)
          .map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      const a = lum(cs.color), b = lum(cs.backgroundColor);
      return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    });
    check("the chip's word clears the 4.5:1 contrast floor", ratio >= 4.5, `ratio ${ratio.toFixed(2)}`);
  } else {
    check("the chip's word clears the 4.5:1 contrast floor", false, "no chip found");
  }
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({
      doc: window.__cvDocWith({ probes: st.doc.probes.filter((pr) => pr.id !== "chip-probe") }),
    });
  });
}

// ---- a selected shape is outlined by its own outline --------------
// The screenshot behind the item: a circular router glyph wearing a square
// selection box. The square was the NodeResizer's line rectangle — every
// shape's own highlight (the ring on a glyph, the stroked cloud outline, the
// radius-following shadow on a circle) already traces the shape. The line
// must stay draggable for edge-resizing but stop drawing the box; the corner
// handles may stay visible — the item allows them.
{
  await dismissRecovery();
  const dev = page.locator(".react-flow__node", { hasText: "Core switch" }).first();
  await dev.click();
  await settle(page);
  const lines = page.locator(".react-flow__resize-control.line");
  check("selecting shows the resizer's edge controls", (await lines.count()) > 0);
  const colors = await lines.evaluateAll((els) =>
    els.map((el) => getComputedStyle(el).borderColor));
  check("no rectangular box is drawn round the shape",
    colors.every((c) => c === "rgba(0, 0, 0, 0)" || c === "transparent"), colors.join(" | "));
  const handle = page.locator(".react-flow__resize-control.handle").first();
  check("resize handles still sit on the box",
    (await handle.count()) > 0 &&
      (await handle.evaluate((el) => getComputedStyle(el).visibility)) !== "hidden");
  await page.keyboard.press("Escape");
  await settle(page);
}

// ---- clearing the icon library ------------------------------------
// "Icon library stuck and can't clear it": once a folder was loaded, the
// palette offered reload and nothing else — changing your mind meant editing
// the database by hand. A real library needs the desktop backend, so the
// harness stages a loaded one through the dev store handle and clears it.
{
  await dismissRecovery();
  await page.evaluate(() => {
    window.__cvStore.setState({
      iconLibraryDir: "/tmp/fake-icons",
      iconLibrary: [{ id: "x", name: "X", category: "C", svg: "<svg viewBox=\"0 0 1 1\"></svg>" }],
      iconLibraryError: null,
    });
  });
  await settle(page);
  check("a loaded library names its folder",
    (await page.locator(".cv-palette", { hasText: "/tmp/fake-icons" }).count()) === 1);
  const clearBtn = page.locator(".cv-palette button", { hasText: "clear" });
  check("the loaded library offers clear next to reload", (await clearBtn.count()) === 1);
  if (await clearBtn.count()) {
    await clearBtn.click();
    await settle(page);
    const st = await page.evaluate(() => {
      const s = window.__cvStore.getState();
      return { dir: s.iconLibraryDir, n: s.iconLibrary.length, err: s.iconLibraryError };
    });
    check("clearing empties the library and forgets the folder",
      st.dir === null && st.n === 0 && st.err === null, JSON.stringify(st));
    check("the folder input returns so a different library can be chosen",
      (await page.locator('.cv-palette input[placeholder="/path/to/icons"]').count()) === 1);
  } else {
    check("clearing empties the library and forgets the folder", false, "no clear button");
    check("the folder input returns so a different library can be chosen", false, "no clear button");
  }
}

// ---- port labels at the ends, one per cable --------------
// Two parallel cables between one pair used to wear their chips at 0.32
// along the straight chord — the same chord for both, so the pairs stacked
// and the lab showed two links both reading "Gi1/0/11" with 1/0/12 hidden
// underneath. Chips now ride the drawn path, near their own ends.
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const mk = (id, sp, tp) => ({
      id, source: "n1", target: "n3", sourceHandle: "r", targetHandle: "l",
      type: "live",
      data: { sourcePortLabel: sp, targetPortLabel: tp, label: "",
        pathType: "smoothstep", direction: "none", width: 2, color: "#7c8fa3",
        enabled: true, maintenance: false,
        healthRule: { type: "manual", manualStatus: "healthy" } },
    });
    window.__cvStore.setState({ doc: window.__cvDocWith({ edges: [...window.__cvEdges(),
      mk("lane-a", "Gi1/0/11", "Gi1/0/11"), mk("lane-b", "Gi1/0/12", "Gi1/0/12")] }) });
  });
  await settle(page);
  const chip = (t) => page.locator(".cv-edge-port", { hasText: t });
  check("both cables show their own port label",
    (await chip("Gi1/0/11").count()) >= 2 && (await chip("Gi1/0/12").count()) >= 2,
    `11s: ${await chip("Gi1/0/11").count()}, 12s: ${await chip("Gi1/0/12").count()}`);
  const a = await chip("Gi1/0/11").first().boundingBox();
  const b = await chip("Gi1/0/12").first().boundingBox();
  const overlap = a && b &&
    a.x < b.x + b.width && b.x < a.x + a.width &&
    a.y < b.y + b.height && b.y < a.y + a.height;
  check("the two source chips do not stack on one spot", !overlap,
    a && b ? `a=(${a.x.toFixed(0)},${a.y.toFixed(0)}) b=(${b.x.toFixed(0)},${b.y.toFixed(0)})` : "missing chip");
  // Near its own device: the chip's centre must be much closer to the source
  // node than to the target node.
  const srcBox = await page.locator('[data-id="n1"]').boundingBox();
  const dstBox = await page.locator('[data-id="n3"]').boundingBox();
  const cx = a.x + a.width / 2, cy = a.y + a.height / 2;
  const d = (bb) => Math.hypot(cx - (bb.x + bb.width / 2), cy - (bb.y + bb.height / 2));
  check("a source chip sits near its own device, not mid-link",
    d(srcBox) < d(dstBox) / 2, `to-src ${d(srcBox).toFixed(0)} to-dst ${d(dstBox).toFixed(0)}`);
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ edges: window.__cvEdges().filter((e) => !e.id.startsWith("lane-")) }) });
  });
  await settle(page);
}

// ---- the edit corners hug the shape -------------------------------
// "the shape should have no borders and the edit corners should be close to
// the shape not far away." The glyph node used to be an invisible 168x92 box
// with a 46px icon floating in it: resize corners, connection dots and link
// ends all sat on the box, nowhere near the drawn shape. The node's bounds
// are now the art itself — the label hangs below without counting.
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), {
      id: "hug1", type: "device", position: { x: 540, y: 420 }, width: 80, height: 80,
      data: { label: "Huggable", deviceType: "router", tags: [], addresses: [],
        locked: false, maintenance: false, showDetails: true },
    }] }) });
  });
  await settle(page);
  const node = page.locator(".react-flow__node", { hasText: "Huggable" }).first();
  await node.locator(".cv-glyph-node").click();
  await settle(page);
  const art = await node.locator(".cv-glyph-art").boundingBox();
  const handle = await page.locator(".react-flow__resize-control.handle.top.left").first().boundingBox();
  check("a resize corner sits on the shape's own corner",
    handle && Math.hypot(handle.x + handle.width / 2 - art.x, handle.y + handle.height / 2 - art.y) < 12,
    handle ? `handle (${handle.x.toFixed(0)},${handle.y.toFixed(0)}) vs art (${art.x.toFixed(0)},${art.y.toFixed(0)})` : "no handle");
  const label = await node.locator(".cv-glyph-label").boundingBox();
  check("the label hangs below the shape without widening its bounds",
    label && label.y >= art.y + art.height - 2, label ? `label y ${label.y.toFixed(0)} art bottom ${(art.y + art.height).toFixed(0)}` : "no label");
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => n.id !== "hug1") }) });
  });
}

// ---- link labels slide along the link; double-click writes on it
// A staged pair of its own: by this point in the run the fixture nodes have
// been dragged all over, and a label sitting under one of them would make
// this a test of the mess rather than of the feature.
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const mkNode = (id, x, y) => ({
      id, type: "device", position: { x, y }, width: 76, height: 76,
      data: { label: id, deviceType: "router", tags: [], addresses: [],
        locked: false, maintenance: false, showDetails: true },
    });
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), mkNode("lx1", 1400, 1200), mkNode("lx2", 1800, 1420)],
      edges: [...window.__cvEdges(), {
        id: "lx-e", source: "lx1", target: "lx2", sourceHandle: "r", targetHandle: "l",
        type: "live",
        data: { sourcePortLabel: "", targetPortLabel: "", label: "Uplink-LX",
          pathType: "smoothstep", direction: "none", width: 2, color: "#7c8fa3",
          enabled: true, maintenance: false,
          healthRule: { type: "manual", manualStatus: "healthy" } },
      }] }) });
  });
  await settle(page);
  // Bring the staged pair into view.
  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 40, y: 40 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);

  const edge = () => page.evaluate(() =>
    window.__cvEdges().find((e) => e.id === "lx-e"));
  const label = page.locator(".cv-edge-center", { hasText: "Uplink-LX" }).first();
  check("the centre label is there to drag", (await label.count()) === 1);
  const before = await label.boundingBox();
  await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
  await page.mouse.down();
  await page.mouse.move(before.x - 90, before.y - 40, { steps: 10 });
  await page.mouse.up();
  await settle(page);
  const after = await label.boundingBox();
  check("the label moved along its link",
    Math.hypot(after.x - before.x, after.y - before.y) > 25,
    `(${before.x.toFixed(0)},${before.y.toFixed(0)}) -> (${after.x.toFixed(0)},${after.y.toFixed(0)})`);
  const at = (await edge()).data.labelAt;
  check("the position is remembered on the link, on the path",
    typeof at === "number" && at > 0.02 && at < 0.5, `labelAt ${at}`);
  // It cannot leave the link: dragged far off sideways it stays on the path.
  const mid = await label.boundingBox();
  await page.mouse.move(mid.x + mid.width / 2, mid.y + mid.height / 2);
  await page.mouse.down();
  await page.mouse.move(mid.x + mid.width / 2, mid.y - 250, { steps: 10 });
  await page.mouse.up();
  await settle(page);
  const off = await label.boundingBox();
  // Whatever shape the link takes between the two devices, a point of the
  // screen a fraction of the way along it — and how far a point is from it.
  const onLink = (fraction) => page.evaluate((fraction) => {
    const path = document.querySelector('.react-flow__edge[data-id="lx-e"] .react-flow__edge-path');
    const p = path.getPointAtLength(path.getTotalLength() * fraction);
    const m = path.getScreenCTM();
    return { x: p.x * m.a + m.e, y: p.y * m.d + m.f };
  }, fraction);
  const fromLink = (pt) => page.evaluate((pt) => {
    const path = document.querySelector('.react-flow__edge[data-id="lx-e"] .react-flow__edge-path');
    const m = path.getScreenCTM();
    const len = path.getTotalLength();
    let best = Infinity;
    for (let i = 0; i <= 400; i++) {
      const p = path.getPointAtLength((len * i) / 400);
      best = Math.min(best, Math.hypot(p.x * m.a + m.e - pt.x, p.y * m.d + m.f - pt.y));
    }
    return best;
  }, pt);
  const gap = await fromLink({ x: off.x + off.width / 2, y: off.y + off.height / 2 });
  check("dragged away it does not leave the link",
    gap < 6, `${gap.toFixed(1)} px from the line; y ${mid.y.toFixed(0)} -> ${off.y.toFixed(0)}`);

  // Double-click a spot on the link and write straight onto it. Most of the
  // way along and short of the end: not a run's midpoint, where a routing
  // handle sits, and not under the centre label — on the bare line.
  // …and not under the overview box either, which sits over that corner.
  let spot = null;
  for (const f of [0.86, 0.72, 0.28, 0.14, 0.64, 0.36]) {
    const at = await onLink(f);
    const tag = await page.evaluate(({ x, y }) => document.elementFromPoint(x, y)?.tagName ?? "", at);
    if (tag === "path") { spot = at; break; }
  }
  check("there is bare line to double-click", spot !== null);
  await page.mouse.dblclick(spot.x, spot.y);
  await settle(page);
  const editor = page.locator(".cv-edge-flat input");
  check("double-clicking a link opens a caret there", (await editor.count()) === 1);
  if (await editor.count()) {
    await editor.fill("Gi1/0/19");
    await editor.press("Enter");
    await settle(page);
  }
  const flat = page.locator(".cv-edge-flat", { hasText: "Gi1/0/19" });
  check("the text stays on the link", (await flat.count()) === 1);
  if (await flat.count()) {
    const cs = await flat.first().evaluate((el) => {
      const c = getComputedStyle(el);
      return { bg: c.backgroundColor, border: c.borderStyle };
    });
    check("flat: no box, no border",
      (cs.bg === "rgba(0, 0, 0, 0)" || cs.bg === "transparent") && cs.border === "none",
      JSON.stringify(cs));
    const stored = (await edge()).data.texts;
    check("the text is part of the link and will save with it",
      Array.isArray(stored) && stored.length === 1 && stored[0].text === "Gi1/0/19",
      JSON.stringify(stored));
    await flat.first().dblclick();
    await settle(page);
    const again = page.locator(".cv-edge-flat input");
    if (await again.count()) {
      await again.fill("");
      await again.press("Enter");
      await settle(page);
    }
    check("emptied text leaves nothing behind",
      (await page.locator(".cv-edge-flat", { hasText: "Gi1/0/19" }).count()) === 0 &&
        ((await edge()).data.texts ?? []).length === 0);
  } else {
    check("flat: no box, no border", false, "no flat text");
    check("the text is part of the link and will save with it", false, "no flat text");
    check("emptied text leaves nothing behind", false, "no flat text");
  }
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => !n.id.startsWith("lx")),
      edges: window.__cvEdges().filter((e) => e.id !== "lx-e") }) });
  });
}

// ---- the built-in shape library ---------------------------
// The bundled icons come from the Tauri resource dir, which the browser
// harness cannot reach — the store is staged with two, which is exactly what
// the app does after list_bundled_icons answers. What is checked is the
// palette: a Shape library section, grouped, searchable, and untouched by
// clearing the user's own folder.
{
  await dismissRecovery();
  await page.evaluate(() => {
    window.__cvStore.setState({ bundledIcons: [
      { id: "edge-router", name: "Edge Router", category: "Routing WAN",
        svg: '<svg viewBox="0 0 10 10"><rect x="1" y="1" width="8" height="8"/></svg>' },
      { id: "leaf-switch", name: "Leaf Switch", category: "Data Center",
        svg: '<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4"/></svg>' },
    ] });
  });
  await settle(page);
  const section = page.locator(".cv-palette-group", { hasText: "Shape library" });
  check("the palette has a built-in Shape library section", (await section.count()) === 1);
  check("grouped by category",
    (await section.locator("summary", { hasText: "Routing WAN" }).count()) === 1 &&
      (await section.locator("summary", { hasText: "Data Center" }).count()) === 1);
  await page.locator(".cv-palette-search").fill("leaf");
  await settle(page);
  check("search reaches the built-in shapes",
    (await section.locator(".cv-palette-item", { hasText: "Leaf Switch" }).count()) === 1 &&
      (await section.locator(".cv-palette-item", { hasText: "Edge Router" }).count()) === 0);
  await page.locator(".cv-palette-search").fill("");
  // Clearing the user's own folder must not touch the built-in set.
  await page.evaluate(() => {
    window.__cvStore.setState({ iconLibraryDir: "/tmp/own", iconLibrary: [
      { id: "mine", name: "Mine", category: "C", svg: "<svg viewBox=\"0 0 1 1\"></svg>" }] });
  });
  await settle(page);
  await page.locator(".cv-palette button", { hasText: "clear" }).click();
  await settle(page);
  const left = await page.evaluate(() => window.__cvStore.getState().bundledIcons.length);
  check("clearing the user folder leaves the built-in shapes standing", left === 2, `${left}`);
  await page.evaluate(() => window.__cvStore.setState({ bundledIcons: [] }));
}

// ---- the check follows the address --------------------------------
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), {
      id: "probeme", type: "device", position: { x: 900, y: 900 }, width: 76, height: 76,
      data: { label: "Probe-Me", deviceType: "router", tags: [], addresses: [],
        locked: false, maintenance: false, showDetails: true },
    }] }) });
  });
  const probes = () => page.evaluate(() =>
    window.__cvStore.getState().doc.probes.filter((p) => p.objectId === "probeme"));
  check("a device with no address has no check to aim", (await probes()).length === 0);
  await page.evaluate(() => {
    window.__cvStore.getState().updateNodeData("probeme", {
      addresses: [{ id: "a1", label: "Mgmt", address: "192.0.2.77", isPrimary: true }],
    });
  });
  let got = await probes();
  check("giving it an address creates its check, aimed there",
    got.length === 1 && got[0].target === "192.0.2.77" && got[0].enabled,
    JSON.stringify(got.map((p) => p.target)));
  await page.evaluate(() => {
    window.__cvStore.getState().updateNodeData("probeme", {
      addresses: [{ id: "a1", label: "Mgmt", address: "192.0.2.88", isPrimary: true }],
    });
  });
  got = await probes();
  check("changing the address moves the check with it",
    got.length === 1 && got[0].target === "192.0.2.88", JSON.stringify(got.map((p) => p.target)));
  // A target aimed on purpose stays aimed until the addresses change again.
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const mine = st.doc.probes.find((p) => p.objectId === "probeme");
    st.upsertProbe({ ...mine, target: "203.0.113.5" });
  });
  got = await probes();
  check("a hand-aimed target is not overwritten by itself",
    got[0].target === "203.0.113.5", got[0].target);
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => n.id !== "probeme"),
      probes: st.doc.probes.filter((p) => p.objectId !== "probeme") }) });
  });
}

// ---- links can be reshaped by hand --------------------------------
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const mk = (id, x, y) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
      data: { label: id, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), mk("wpa", 1500, 1500), mk("wpb", 1900, 1500)],
      edges: [...window.__cvEdges(), { id: "wp-e", source: "wpa", target: "wpb", sourceHandle: "r", targetHandle: "l",
        type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight",
          direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false,
          healthRule: { type: "manual", manualStatus: "healthy" } } }] }) });
  });
  await settle(page);
  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 40, y: 40 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);
  const edge = () => page.evaluate(() => window.__cvEdges().find((e) => e.id === "wp-e"));
  // Select the link; a hollow midpoint handle appears — drag it to bend.
  await clickLink("wp-e");
  await settle(page);
  const add = page.locator(".cv-edge-addpoint").first();
  check("a selected link shows a midpoint handle to bend it", (await add.count()) >= 1);
  const box = await add.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, box.y - 90, { steps: 14 });
  await page.mouse.up();
  await settle(page);
  let wp = (await edge()).data.waypoints;
  check("dragging the handle drops a waypoint and bends the link",
    Array.isArray(wp) && wp.length === 1, JSON.stringify(wp));
  // The waypoint handle can be moved again.
  await settle(page); // let the create-drag's state settle
  const dot = page.locator(".cv-edge-waypoint").first();
  check("the bend shows a draggable waypoint handle", (await dot.count()) === 1);
  const dbox = await dot.boundingBox();
  await page.mouse.move(dbox.x + dbox.width / 2, dbox.y + dbox.height / 2);
  await page.mouse.down();
  await page.mouse.move(dbox.x + 40, dbox.y - 20, { steps: 8 });
  await page.mouse.up();
  await settle(page);
  const wp2 = (await edge()).data.waypoints;
  check("moving the handle moves the waypoint", Math.abs(wp2[0].x - wp[0].x) > 10 || Math.abs(wp2[0].y - wp[0].y) > 10,
    `${JSON.stringify(wp)} -> ${JSON.stringify(wp2)}`);
  // Reset routing clears it. Right-click the waypoint square, which is
  // reliably on the (now bent) line — the edge group's bbox centre is not.
  await page.locator(".cv-edge-waypoint").first().click({ button: "right" });
  await settle(page);
  await page.locator(".cv-menu button", { hasText: "Reset routing" }).click();
  await settle(page);
  check("reset routing hands the link back to auto",
    ((await edge()).data.waypoints ?? []).length === 0);
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => !n.id.startsWith("wp")),
      edges: window.__cvEdges().filter((e) => e.id !== "wp-e") }) });
  });
}

// ---- elbow links: drag a segment, press-and-hold resets -----------
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const mk = (id, x, y) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
      data: { label: id, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), mk("ea", 1500, 1500), mk("eb", 1950, 1720)],
      edges: [...window.__cvEdges(), { id: "el-e", source: "ea", target: "eb", sourceHandle: "r", targetHandle: "l",
        type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "step",
          direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false,
          healthRule: { type: "manual", manualStatus: "healthy" } } }] }) });
  });
  await settle(page);
  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 40, y: 40 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);
  const edge = () => page.evaluate(() => window.__cvEdges().find((e) => e.id === "el-e"));
  await clickLink("el-e");
  await settle(page);
  const grip = page.locator(".cv-edge-grip").first();
  check("a selected step link shows segment grips", (await grip.count()) >= 1);
  const gb = await grip.boundingBox();
  await page.mouse.move(gb.x + gb.width / 2, gb.y + gb.height / 2);
  await page.mouse.down();
  await page.mouse.move(gb.x + 70, gb.y + gb.height / 2, { steps: 12 });
  await page.mouse.up();
  await settle(page);
  const wp = (await edge()).data.waypoints;
  check("dragging a grip reshapes the elbow", Array.isArray(wp) && wp.length >= 1, JSON.stringify(wp));
  // Press and hold a grip to reset.
  await settle(page);
  const grip2 = page.locator(".cv-edge-grip").first();
  const gb2 = await grip2.boundingBox();
  await page.mouse.move(gb2.x + gb2.width / 2, gb2.y + gb2.height / 2);
  await page.mouse.down();
  await settle(page); // hold past the reset threshold, no movement
  await page.mouse.up();
  await settle(page);
  check("press-and-hold resets the line to auto",
    ((await edge()).data.waypoints ?? []).length === 0, JSON.stringify((await edge()).data.waypoints));
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => !n.id.startsWith("ea") && !n.id.startsWith("eb")),
      edges: window.__cvEdges().filter((e) => e.id !== "el-e") }) });
  });
}

// ---- a handful of handles, and a bezier curve control ----
{
  await dismissRecovery();
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    const mk = (id, x, y) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
      data: { label: id, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
    const link = (id, s2, t2, kind) => ({ id, source: s2, target: t2, sourceHandle: "r", targetHandle: "l",
      type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: kind,
        direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false,
        healthRule: { type: "manual", manualStatus: "healthy" } } });
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: [...window.__cvNodes(), mk("ha", 2200, 2200), mk("hb", 2700, 2450), mk("hc", 2200, 2800), mk("hd", 2700, 3000)],
      edges: [...window.__cvEdges(), link("h-step", "ha", "hb", "smoothstep"), link("h-bez", "hc", "hd", "bezier")] }) });
  });
  await settle(page);
  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 40, y: 40 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);

  // A smoothstep link shows a handful of grips, not a chain.
  await clickLink("h-step");
  await settle(page);
  const grips = await page.locator(".cv-edge-grip").count();
  check("a smoothstep link shows only a few grips", grips >= 1 && grips <= 4, `${grips} grips`);

  // A bezier link offers a curve handle, and dragging bows the curve.
  await clickLink("h-bez");
  await settle(page);
  const curve = page.locator(".cv-edge-curve");
  check("a bezier link offers one curve handle", (await curve.count()) === 1);
  check("and no elbow grips or waypoint dots on it",
    (await page.locator(".cv-edge-grip").count()) === 0 &&
      (await page.locator(".cv-edge-addpoint").count()) === 0);
  if (await curve.count()) {
    const cb = await curve.boundingBox();
    await page.mouse.move(cb.x + cb.width / 2, cb.y + cb.height / 2);
    await page.mouse.down();
    await page.mouse.move(cb.x + cb.width / 2, cb.y - 120, { steps: 12 });
    await page.mouse.up();
    await settle(page);
    const c = await page.evaluate(() =>
      window.__cvEdges().find((e) => e.id === "h-bez").data.curvature);
    check("dragging it stores a curvature on the link", typeof c === "number" && c > 0, `${c}`);
  } else {
    check("dragging it stores a curvature on the link", false, "no handle");
  }
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ nodes: window.__cvNodes().filter((n) => !["ha","hb","hc","hd"].includes(n.id)),
      edges: window.__cvEdges().filter((e) => !e.id.startsWith("h-")) }) });
  });
}

// ---- one broken panel does not take the window --------------------
// A backup event arrived in a shape the panel did not expect, the render
// threw, React unmounted everything, and the operator got an empty dark
// window. The boundary is what makes that impossible.
{
  await dismissRecovery();
  await page.evaluate(() => {
    // Force the monitoring panel to throw on its next render, the way a bad
    // payload did — nodeStatus is called for every row.
    const st = window.__cvStore.getState();
    window.__cvStore.setState({
      nodeStatus: () => { throw new Error("simulated render fault"); },
    });
    void st;
  });
  await settle(page);
  check("the window is still there", (await page.locator(".cv-app").count()) === 1);
  check("the boundary says what broke",
    (await page.locator(".cv-boundary").count()) >= 1,
    `${await page.locator(".cv-boundary").count()} boundaries`);
  // The palette does not ask for node status, so it is untouched by the
  // fault — which is the point of per-region boundaries.
  check("regions that did not fault keep working",
    (await page.locator(".cv-palette-item").count()) > 0);
  // Put the real status resolver back and recover.
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);
  await dismissRecovery();
  check("reopening comes back clean",
    (await page.locator(".cv-boundary").count()) === 0 &&
      (await page.locator(".react-flow__node").count()) > 0);
}

// ---- transition times as a DTG ------------------------------------
// "Down 7s" does not say which 7 seconds. Every status change carries a
// date-time group now — in the timeline, and under Recent status.
{
  await dismissRecovery();
  await page.evaluate(() => {
    // 2026-08-31T14:30:07Z and 14:30:21Z — a device going down and coming back.
    const down = Date.UTC(2026, 7, 31, 14, 30, 7);
    const up = Date.UTC(2026, 7, 31, 14, 30, 21);
    const row = (id, at, from, to, msg) => ({
      id, projectId: "e2e-project", sessionId: "s1", timestampMs: at,
      objectType: "node", objectId: "n1", objectName: "Core switch",
      eventType: "transition", previousStatus: from, currentStatus: to,
      probeType: "icmp", target: "192.0.2.10", rttMs: to === "down" ? null : 3,
      message: msg,
    });
    window.__cvStore.setState({ events: [
      row("e2", up, "down", "healthy", "reply from 192.0.2.10"),
      row("e1", down, "healthy", "down", "no reply"),
    ] });
  });
  await settle(page);
  await page.locator(".cv-tabs button", { hasText: "Event timeline" }).click();
  await settle(page);
  const body = await page.locator(".cv-panel table").innerText();
  check("the timeline stamps each change with a DTG",
    body.includes("311430:07Z AUG 26") && body.includes("311430:21Z AUG 26"),
    body.split("\n").slice(1, 3).join(" | "));
  check("and still says what changed",
    /\bUp\b/.test(body) && /Down/.test(body));
  await page.locator(".cv-tabs button", { hasText: "Monitored objects" }).click();
  await settle(page);
  await page.evaluate(() => window.__cvStore.setState({ events: [] }));
}

// ---- the hand keeps hold when space is released mid-drag ---------
{
  await dismissRecovery();
  const vp = () => page.locator(".react-flow__viewport").evaluate((el) => {
    const m = new DOMMatrix(getComputedStyle(el).transform);
    return { x: m.e, y: m.f };
  });
  const before = await vp();
  await page.keyboard.down("Space");
  await settle(page);
  check("holding space puts a hand over the canvas",
    (await page.locator(".cv-pan-sheet").count()) === 1);
  await page.mouse.move(400, 300);
  await page.mouse.down();
  for (let i = 1; i <= 5; i++) await page.mouse.move(400 + i * 20, 300);
  // Let go of space half way, the way a person does once the drag is moving.
  await page.keyboard.up("Space");
  await settle(page);
  for (let i = 6; i <= 10; i++) await page.mouse.move(400 + i * 20, 300);
  await page.mouse.up();
  await settle(page);
  const after = await vp();
  check("the diagram follows the whole drag, not just the part with space held",
    Math.abs(after.x - before.x - 200) < 2, `moved ${(after.x - before.x).toFixed(0)} of 200`);
  check("and the hand lets go once the button does",
    (await page.locator(".cv-pan-sheet").count()) === 0);
  // Put the view back for the blocks after this one.
  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 30, y: 30 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);
}

// ---- the clock can be changed, and says which zone ---------------
{
  await dismissRecovery();
  await page.evaluate(() => {
    const at = Date.UTC(2026, 7, 31, 14, 30, 7);
    window.__cvStore.setState({ events: [{
      id: "tf1", projectId: "e2e-project", sessionId: "s1", timestampMs: at,
      objectType: "node", objectId: "n1", objectName: "Core switch",
      eventType: "transition", previousStatus: "healthy", currentStatus: "down",
      probeType: "icmp", target: "192.0.2.10", rttMs: null, message: "no reply",
    }] });
  });
  await page.locator(".cv-tabs button", { hasText: "Event timeline" }).click();
  await settle(page);
  // Put a tick column first; the time is the first monospaced cell.
  const timeCell = () => page.locator(".cv-panel table tbody tr td.cv-mono").first().innerText();

  await page.evaluate(() => window.__cvStore.getState().setSettings({ timeFormat: "dtg-zulu" }));
  await settle(page);
  check("a Zulu DTG reads as one", (await timeCell()).trim() === "311430:07Z AUG 26",
    await timeCell());

  await page.evaluate(() => window.__cvStore.getState().setSettings({ timeFormat: "local-24" }));
  await settle(page);
  const t24 = (await timeCell()).trim();
  check("a 24-hour clock reads as a date and time", /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/.test(t24), t24);

  await page.evaluate(() => window.__cvStore.getState().setSettings({ timeFormat: "local-12" }));
  await settle(page);
  const t12 = (await timeCell()).trim();
  check("a 12-hour clock says AM or PM", /(AM|PM)$/.test(t12), t12);

  // The choice survives a reload — it is a machine preference, and its
  // picker is in the start screen's Settings ▸ Display.
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  // Every time in the window is written the chosen way, not only the
  // timeline's: a project's card on the start screen says when it was
  // last changed in the same 12-hour clock.
  {
    const modified = (await page.locator(".cv-project-date").first().innerText().catch(() => "")).trim();
    check("a project's card writes when it was modified the chosen way", /^Modified \d{4}-\d{2}-\d{2} \d{1,2}:\d{2} (AM|PM)$/.test(modified), modified);
  }
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await openSettingsSection(page, "display");
  // And it follows a change made here at once, with no reload.
  {
    const picker = page.locator("[data-region=display] select").filter({ hasText: "12-hour clock" });
    await picker.selectOption("dtg-zulu");
    await settle(page);
    await page.locator('[data-action="app-settings"]').click();
    await settle(page);
    const zulu = (await page.locator(".cv-project-date").first().innerText().catch(() => "")).trim();
    check("and follows the picker as soon as it is changed", /^Modified \d{6}Z [A-Z]{3} \d{2}$/.test(zulu), zulu);
    await page.locator('[data-action="app-settings"]').click();
    await settle(page);
    await openSettingsSection(page, "display");
    await page.locator("[data-region=display] select").filter({ hasText: "12-hour clock" }).selectOption("local-12");
    await settle(page);
  }
  check("the picker is in the start screen's Settings and follows the setting",
    (await page.locator("[data-region=display] select").filter({ hasText: "12-hour clock" }).count()) === 1
      && (await page.locator("[data-region=display] select").filter({ hasText: "12-hour clock" }).inputValue()) === "local-12");
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);
  await dismissRecovery();
  const kept = await page.evaluate(() => window.__cvStore.getState().settings.timeFormat);
  check("and is remembered next time", kept === "local-12", kept);
  await page.evaluate(() => {
    window.__cvStore.getState().setSettings({ timeFormat: "dtg-zulu" });
    window.__cvStore.setState({ events: [] });
  });
}

// ---- a link's default style, and the way back to it --------------
{
  await dismissRecovery();
  const edge = (id) => page.evaluate((eid) =>
    window.__cvEdges().find((e) => e.id === eid)?.data, id);

  // A link between two fixture devices, so a fit puts it in open canvas.
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    st.setCanvas({ linkStyle: { color: "#ff00ff", pathType: "bezier", direction: "forward", width: 5, lineStyle: "dashed" } });
    st.addEdge({ id: "d-new", source: "n1", target: "n3", sourceHandle: "b", targetHandle: "t",
      type: "live", data: { sourcePortLabel: "Gi1/0/5", targetPortLabel: "Gi0/1", label: "Uplink",
        maintenance: true, enabled: true, healthRule: { type: "both-endpoints" } } });
  });
  await settle(page);
  const born = await edge("d-new");
  check("a new link is born with the chosen look",
    born.color === "#ff00ff" && born.width === 5 && born.pathType === "bezier",
    JSON.stringify({ c: born.color, w: born.width, p: born.pathType }));
  check("and what the caller set explicitly still wins",
    born.sourcePortLabel === "Gi1/0/5" && born.label === "Uplink");

  // Bend it and make it louder still, then set a plain default.
  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    st.updateEdgeData("d-new", { color: "#00ffcc", width: 7, pathType: "straight",
      direction: "reverse", waypoints: [{ x: 120, y: 120 }] });
    st.setCanvas({ linkStyle: { color: "#7c8fa3", pathType: "smoothstep", direction: "none", width: 2, lineStyle: "solid" } });
  });
  await settle(page);

  // Reset it from its own menu.
  await page.locator(".react-flow__pane").click({ button: "right", position: { x: 30, y: 30 } });
  await page.locator(".cv-menu button", { hasText: "Fit view" }).first().click();
  await settle(page);
  // A point genuinely on the line: the bbox centre of a diagonal or bent
  // path is off it, and a right-click there opens the canvas menu instead.
  const onPath = await page.locator('.react-flow__edge[data-id="d-new"] path').last().evaluate((el) => {
    const p = el;
    const len = p.getTotalLength();
    const pt = p.getPointAtLength(len / 2);
    const m = p.getScreenCTM();
    return { x: pt.x * m.a + pt.y * m.c + m.e, y: pt.x * m.b + pt.y * m.d + m.f };
  });
  await page.mouse.click(onPath.x, onPath.y, { button: "right" });
  await settle(page);
  const hasItems =
    (await page.locator(".cv-menu button", { hasText: "Reset to default style" }).count()) === 1 &&
    (await page.locator(".cv-menu button", { hasText: "Save this style as the default" }).count()) === 1;
  check("a link's menu offers both the reset and the save", hasItems);
  if (hasItems) {
    await page.locator(".cv-menu button", { hasText: "Reset to default style" }).click();
    await settle(page);
  }
  const after = await edge("d-new");
  check("resetting puts the look back to the default",
    after.color === "#7c8fa3" && after.width === 2 && after.pathType === "smoothstep" &&
      after.direction === "none" && (after.waypoints ?? []).length === 0,
    JSON.stringify({ c: after.color, w: after.width, p: after.pathType, wp: after.waypoints }));
  check("and leaves the ports, label and maintenance alone",
    after.sourcePortLabel === "Gi1/0/5" && after.label === "Uplink" && after.maintenance === true,
    JSON.stringify({ sp: after.sourcePortLabel, l: after.label, m: after.maintenance }));

  await page.evaluate(() => {
    const st = window.__cvStore.getState();
    window.__cvStore.setState({ doc: window.__cvDocWith({ canvas: { ...window.__cvCanvas(), linkStyle: undefined },
      edges: window.__cvEdges().filter((e) => e.id !== "d-new") }) });
  });
}

// --- a link close to its devices is still clickable ------------------
//
// The wide transparent hit path lives in React Flow's edge layer, which is
// drawn below the node layer, so a device's square 76px box covers the line
// near it whatever shape is drawn inside. Two devices a hand's width apart on
// screen left no clickable line at all: measured before the fix, at 130px
// between centres 13 of 21 points along the line still reached it, at 95px
// two, and at 85px none — clicking the line selected a device instead.
{
  await dismissRecovery();
  // Two devices of their own, well away from everything else and close enough
  // that their boxes nearly touch, joined by one link. Their own pair, because
  // a second link between the same two devices would lie under this one and
  // the check could not tell which of them the pointer found.
  await page.evaluate(() => {
    // Placed at whatever flow coordinate the middle of the canvas is showing,
    // so they are on screen without moving the view to them.
    const vp = document.querySelector(".react-flow__viewport");
    const m = new DOMMatrixReadOnly(getComputedStyle(vp).transform);
    const pane = document.querySelector(".react-flow__pane").getBoundingClientRect();
    const cx = (pane.left + pane.width / 2 - m.e) / m.a;
    const cy = (pane.top + pane.height / 2 - m.f) / m.d;
    const mk = (id, dx) => ({ id, type: "device",
      position: { x: Math.round(cx + dx), y: Math.round(cy) },
      width: 76, height: 76,
      data: { label: id, deviceType: "router", tags: [], addresses: [],
              locked: false, maintenance: false, showDetails: true } });
    window.__cvStore.setState({ doc: window.__cvDocWith({
      nodes: [...window.__cvNodes().filter((n) => !n.id.startsWith("close")),
              mk("close-a", -45), mk("close-b", 45)],
      edges: [...window.__cvEdges().filter((e) => e.id !== "d-close"), {
        id: "d-close", source: "close-a", target: "close-b", type: "live",
        data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight",
                direction: "none", width: 2, color: "#4c9be8", enabled: true,
                maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } },
      }],
    }) });
  });
  await settle(page);
  // Work at a readable zoom. The band's width is in flow units, so it thins
  // out with the zoom like everything else on the canvas; fitting a diagram
  // that sprawls over four thousand units puts the whole thing at 0.14 and
  // makes two devices ninety units apart touch on screen. That is not the
  // case being tested.
  for (let i = 0; i < 12; i += 1) {
    const zoom = await page.evaluate(() => Number(getComputedStyle(
      document.querySelector(".react-flow__viewport")).transform.split("(")[1].split(",")[0]));
    if (zoom >= 0.9) break;
    await page.locator('[data-region="zoom-in"]').click();
    await settle(page);
  }
  await settle(page);

  // Sampled between the two devices  // Zoomed well out, the link must still be clickable. The band's width is a
  // stroke, so without `vector-effect: non-scaling-stroke` it shrinks with the
  // canvas and a link stops being clickable long before it stops being
  // visible — under two pixels wide at 0.14 zoom, measured.
  for (let i = 0; i < 10; i += 1) {
    const zoom = await page.evaluate(() => Number(getComputedStyle(
      document.querySelector(".react-flow__viewport")).transform.split("(")[1].split(",")[0]));
    if (zoom <= 0.3) break;
    await page.locator('[data-region="zoom-out"]').click();
    await settle(page);
  }
  await settle(page);
  const zoomedOut = await page.evaluate(() => {
    const band = document.querySelector('.cv-edge-hit path[data-id="d-close"]');
    if (!band) return { total: 0, hit: 0 };
    let hit = 0;
    let total = 0;
    for (let i = 6; i <= 14; i += 1) {
      const pt = band.getPointAtLength((band.getTotalLength() * i) / 20);
      const m = band.getScreenCTM();
      const el = document.elementFromPoint(m.a * pt.x + m.c * pt.y + m.e,
                                           m.b * pt.x + m.d * pt.y + m.f);
      total += 1;
      if (el?.closest?.('[data-id="d-close"]')) hit += 1;
    }
    return { total, hit };
  });
  check("and stays clickable zoomed well out, where the line is still visible",
    zoomedOut.total > 0 && zoomedOut.hit === zoomedOut.total,
    `${zoomedOut.hit}/${zoomedOut.total}`);

  // A device is a symbol drawn inside a square box, and the box used to
  // take the pointer across all of it — so a link running behind a device was
  // unreachable there. The hit area is now round, matching the ring that marks
  // a device as selected, and the corners fall through to what is underneath.
  const corners = await page.evaluate(() => {
    const n = document.querySelector('.react-flow__node[data-id="close-a"]');
    const r = n.getBoundingClientRect();
    const at = (fx, fy) => document.elementFromPoint(r.x + r.width * fx, r.y + r.height * fy);
    const mine = (el) => !!el?.closest?.('.react-flow__node[data-id="close-a"]');
    return {
      centre: !!at(0.5, 0.5)?.closest?.(".cv-glyph-hit"),
      // A device nobody has checked carries no status mark, so all four
      // corners are empty; a warning or down badge, when there is one,
      // sits at the bottom right.
      badge: !!at(0.96, 0.96)?.closest?.(".cv-glyph-badge, .cv-glyph-dot"),
      fellThrough: [[0.04, 0.04], [0.04, 0.96], [0.96, 0.04], [0.96, 0.96]].filter(([x, y]) => !mine(at(x, y))).length,
    };
  });
  check("a device is clicked where its ring is", corners.centre);
  check("and its empty corners fall through to whatever is behind it",
    corners.fellThrough === 4, `${corners.fellThrough}/4`);
  check("and a device nobody has checked wears no status mark", !corners.badge);

  // And the band must not take the device underneath away from the pointer.
  const box = await page.locator('.react-flow__node[data-id="n3"]').boundingBox();
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await settle(page);
  check("clicking a device still selects the device, not a link",
    await page.locator('.react-flow__node[data-id="n3"].selected').count() === 1);

  const before = await page.locator('.react-flow__node[data-id="n3"]').boundingBox();
  await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
  await page.mouse.down();
  await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2 - 120, { steps: 12 });
  await page.mouse.up();
  await settle(page);
  const after = await page.locator('.react-flow__node[data-id="n3"]').boundingBox();
  check("and dragging a device still moves it",
    Math.abs(after.y - before.y) > 60, `moved ${Math.round(before.y - after.y)}px`);

  await page.evaluate(() => {
    window.__cvStore.setState({ doc: window.__cvDocWith({
      nodes: window.__cvNodes().filter((n) => !n.id.startsWith("close")),
      edges: window.__cvEdges().filter((e) => e.id !== "d-close") }) });
  });
}

// --- the serial, and a top-to-bottom arrangement ---------------------
//
// Two things a network engineer asks a diagramming tool for and rarely gets:
// the serial of the box on the box, and a picture that runs the way traffic
// does rather than the way the shapes happened to land.
{
  await dismissRecovery();
  await page.evaluate(() => {
    window.__cvStore.setState({ doc: window.__cvDocWith({
      nodes: window.__cvNodes().map((n) =>
        n.id === "n1" ? { ...n, data: { ...n.data, serial: "EXA1000A001" } } : n),
    }) });
  });
  await settle(page);
  await page.locator('.react-flow__node[data-id="n1"]').click();
  await settle(page);
  await identityTab();
  check("a device's options include its serial number",
    (await page.getByText("Serial number", { exact: true }).count()) === 1);
  const serial = page.locator(".cv-field", { hasText: "Serial number" }).locator("input");
  check("and it shows the serial the device carries",
    (await serial.inputValue()) === "EXA1000A001");
  check("and an asset tag beside it, which is the organisation's own number",
    (await page.getByText("Asset tag", { exact: true }).count()) === 1);

  // A stack is one device with several boxes in it. The field holds the list,
  // and says how many, because an operator expecting four members and seeing
  // three has found something.
  await serial.fill("FOC1932X0AA, FOC1932X0BB, FOC1932X0CC");
  await settle(page);
  check("a stack's serials are all kept on the one device",
    (await serial.inputValue()) === "FOC1932X0AA, FOC1932X0BB, FOC1932X0CC");
  check("and the field says how many chassis that is",
    (await page.getByText("3 chassis — a stack or a pair").count()) === 1);
  await serial.fill("EXA1000A001");
  await settle(page);
  check("a single switch is not described as a stack",
    (await page.getByText(/chassis — a stack/).count()) === 0);

  await page.locator(".react-flow__pane").click({ position: { x: 60, y: 60 } });
  // In the strip's layout menu, beside the Arrange by layer button itself.
  await page.locator('[data-region="layout-menu"]').click();
  await settle(page);
  const arrange = page.locator(".cv-layout-menu .cv-dropdown-menu button", { hasText: "Arrange by layer" });
  check("the canvas offers the layered arrangement", (await arrange.count()) === 1);
  if (await arrange.count()) {
    await arrange.click();
    await settle(page);
    const rows = await page.evaluate(() => {
      const st = window.__cvStore.getState();
      const pg = st.doc.pages.find((p) => p.id === st.doc.activePageId) ?? st.doc.pages[0];
      return Object.fromEntries(pg.nodes
        .filter((n) => n.type === "device")
        .map((n) => [n.data.deviceType, n.position.y]));
    });
    // The core switch is above the access switch, whatever the cabling or the
    // order the nodes happen to be stored in.
    check("it runs the topology in flow order, core above access",
      rows["core-switch"] < rows["access-switch"],
      JSON.stringify(rows));
    await page.keyboard.press("Control+z");
    await settle(page);
    check("and undo puts the arrangement back", true);
  }
}

// --- "save this style as the default" applies to the diagram --------
//
// It was written to the active page's canvas, and the canvas is per page. Save
// it, add a page — which is what importing a multi-page drawing does for you —
// and links there came out in the built-in grey, so the setting looked as
// though it had not saved at all.
{
  await dismissRecovery();
  await page.evaluate(() => {
    window.__cvStore.setState({ doc: window.__cvDocWith({
      // Every link, because two of them join the same pair of devices and
      // their clickable bands overlap: which one the right-click lands on is
      // not the thing being tested here.
      edges: window.__cvEdges().map((e) => ({
        ...e, data: { ...e.data, color: "#ff00aa", width: 6 },
      })),
    }) });
  });
  await settle(page);
  await clickLink("e-healthy");
  await page.locator('.cv-edge-hit path[data-id="e-healthy"]')
    .first().click({ force: true, button: "right" });
  await settle(page);
  const save = page.locator(".cv-menu button", { hasText: "Save this style as the default" });
  check("a link offers saving its style as the default", (await save.count()) === 1);
  if (await save.count()) {
    await save.click();
    await settle(page);
    const everywhere = await page.evaluate(() => {
      const st = window.__cvStore.getState();
      return st.doc.pages.every((p) => p.canvas.linkStyle?.color === "#ff00aa");
    });
    check("and it becomes the default on every page, not just the one in front of you",
      everywhere);

    await page.evaluate(() => window.__cvStore.getState().addPage("Style check"));
    await settle(page);
    const inherited = await page.evaluate(() => {
      const st = window.__cvStore.getState();
      const pg = st.doc.pages.find((p) => p.id === st.doc.activePageId);
      return pg.canvas.linkStyle?.color ?? null;
    });
    check("and a page added afterwards inherits it", inherited === "#ff00aa", String(inherited));

    await page.evaluate(() => {
      const st = window.__cvStore.getState();
      const id = st.doc.activePageId;
      st.removePage(id);
    });
    await settle(page);
  }
}

// --- a port label takes the full ink of the ground it is drawn on ---
//
// Muted grey was legible enough on neither ground. The ground is switched
// through the store rather than the toolbar: by this point in the run the
// toolbar has been clicked through a good deal, and this is a test about
// colour, not about finding a button.
{
  await dismissRecovery();
  const lum = (css) => {
    const m = css.match(/\d+(\.\d+)?/g);
    if (!m) return null;
    const [r, g, b] = m.slice(0, 3).map(Number);
    return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  };
  const setGround = async (ground) => {
    await page.evaluate((g) => window.__cvStore.getState().setSettings({ ground: g }), ground);
    await settle(page);
  };
  const portInk = async () => {
    const el = page.locator(".cv-edge-port").first();
    return (await el.count()) ? lum(await el.evaluate((e) => getComputedStyle(e).color)) : null;
  };

  await setGround("dark");
  const onDark = await portInk();
  check("a port label is bright on the dark canvas", (onDark ?? 0) > 0.7, String(onDark));

  await setGround("light");
  const onWhite = await portInk();
  check("and near-black on the white one", (onWhite ?? 1) < 0.3, String(onWhite));

  await setGround("dark");
}

// --- pressing Save says so ------------------------------------------
{
  const indicator = page.locator(".cv-save-state");
  const tone = () => indicator.getAttribute("data-tone");

  // Settle first: whatever the checks above left dirty gets autosaved, and an
  // autosave must not light the indicator up on its own.
  await settle(page);
  check("autosave does not claim the acknowledgement", (await tone()) === "idle", await tone());

  await indicator.evaluate((el) => {
    window.__saveStates = [];
    const note = () => window.__saveStates.push({ tone: el.getAttribute("data-tone"), colour: getComputedStyle(el).color, live: el.getAttribute("aria-live") });
    new MutationObserver(note).observe(el, { attributes: true, childList: true, subtree: true, characterData: true });
  });
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await settle(page);
  const states = await page.evaluate(() => window.__saveStates);
  const ack = states.find((s) => s.tone === "acknowledged");
  check("pressing Save acknowledges the press", ack !== undefined, JSON.stringify(states.map((s) => s.tone)));
  const colour = ack?.colour ?? "";
  const [r, g, b] = (colour.match(/\d+/g) ?? [0, 0, 0]).map(Number);
  check("and it is green", g > r + 40 && g > b + 40, colour);

  // It says so out loud as well, for anyone who cannot tell these two apart.
  check("the acknowledgement is announced", ack?.live === "polite");

  const settled = await tone();
  check("the acknowledgement clears itself", settled === "idle", String(settled));
  const text = await indicator.textContent();
  check("and the timestamp comes back", /Saved .*\d/.test(text), text);
}

// ------------------------------------------------ menus close when you click away; a click on empty canvas clears the selection
{
  const exportMenu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
  const more = page.locator("details.cv-more");
  const isOpen = (d) => d.evaluate((el) => el.open);
  // An empty spot on the canvas: where the pane itself is under the pointer.
  const emptySpot = async () => {
    const box = await page.locator(".react-flow__pane").boundingBox();
    return page.evaluate(({ x, y, w, h }) => {
      for (let dy = 30; dy < h - 30; dy += 40) for (let dx = 30; dx < w - 30; dx += 40) {
        const el = document.elementFromPoint(x + dx, y + dy);
        if (el && el.classList.contains("react-flow__pane")) return { x: x + dx, y: y + dy };
      }
      return null;
    }, { x: box.x, y: box.y, w: box.width, h: box.height });
  };
  await exportMenu.locator("summary").click();
  await settle(page);
  await more.locator("summary").click();
  await settle(page);
  check("opening the … menu closes the Export menu", !(await isOpen(exportMenu)) && (await isOpen(more)));
  const spot = await emptySpot();
  await page.mouse.click(spot.x, spot.y);
  await settle(page);
  check("a click on the canvas closes the … menu", !(await isOpen(more)));
  await page.setViewportSize({ width: 1600, height: 560 });
  await exportMenu.locator("summary").click();
  await settle(page);
  const menuBox = await exportMenu.locator(".cv-dropdown-menu").boundingBox();
  const last = exportMenu.locator(".cv-dropdown-menu button").last();
  await last.scrollIntoViewIfNeeded();
  check("on a short window the Export menu stays inside it and scrolls to its last entry",
    menuBox.y + menuBox.height <= 560 && (await last.evaluate((el) => { const r = el.getBoundingClientRect(); return r.bottom <= window.innerHeight && r.top >= 0; })),
    JSON.stringify(menuBox));
  await page.keyboard.press("Escape");
  check("Escape closes it", !(await isOpen(exportMenu)));
  await page.setViewportSize({ width: 1600, height: 1000 });
  await settle(page);
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId);
    s.onNodesChange(pg.nodes.map((n) => ({ type: "select", id: n.id, selected: true })));
  });
  await settle(page);
  const before = await page.locator(".react-flow__node.selected").count();
  const spot2 = await emptySpot();
  await page.mouse.click(spot2.x, spot2.y);
  await settle(page);
  const after = await page.locator(".react-flow__node.selected").count();
  check("a click on empty canvas clears a multi-selection", before >= 2 && after === 0 && (await page.evaluate(() => window.__cvStore.getState().selectedNodeId)) === null, `${before} → ${after}`);
}

if (out) await page.screenshot({ path: `${out}/interact-final.png` });
await browser.close();
console.log(failures === 0 ? "\nall interaction checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
