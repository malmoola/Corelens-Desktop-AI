// A Vite plugin for the harness runs' dev server only: every `import()` in
// the code the server hands the page is passed to `globalThis.__cvImport`
// when there is one (e2e/harness.mjs puts it there), so a module still being
// loaded counts as work the page has not finished.
//
// The page cannot otherwise tell: a module and the modules it imports are
// fetched by the browser itself, with no fetch or timer of the page's own
// outstanding, and Playwright hears of each request only some time after it
// starts. Between one module arriving and the next one's request being
// reported, the page looked idle and `settle` could return before the
// import had finished (a question asked after `await import(...)` was not
// there yet when the harness looked for it).
//
// Without the harness's tracker the call is the import itself, unchanged.

const MARK = "cv-imports-tracked";
const SCRIPT = /\.[cm]?[jt]sx?$/;

function importExpressions(ast) {
  const found = [];
  const walk = (node) => {
    if (Array.isArray(node)) {
      for (const n of node) walk(n);
      return;
    }
    if (!node || typeof node.type !== "string") return;
    if (node.type === "ImportExpression") found.push(node);
    for (const key in node) {
      if (key === "type" || key === "start" || key === "end") continue;
      const v = node[key];
      if (v && typeof v === "object") walk(v);
    }
  };
  walk(ast);
  return found;
}

export default function trackImports() {
  return {
    name: "corelens-harness-track-imports",
    transformIndexHtml() {
      // What e2e/harness.mjs looks for to know the page's imports are counted.
      return [{ tag: "meta", attrs: { name: MARK, content: "1" }, injectTo: "head" }];
    },
    transform(code, id) {
      const path = id.split("?")[0];
      if (!SCRIPT.test(path) || id.startsWith("\0") || !code.includes("import(")) return null;
      let ast;
      try {
        ast = this.parse(code);
      } catch (err) {
        // A module that will not parse fails in the page as well; its
        // imports are not worth a second error here.
        this.warn(`imports in ${id} are not tracked: ${err instanceof Error ? err.message : String(err)}`);
        return null;
      }
      const all = importExpressions(ast);
      // An import() inside another's argument is left as it is: the outer
      // one is not over before it is.
      const calls = all.filter((c) => !all.some((o) => o !== c && o.start <= c.start && c.end <= o.end));
      if (!calls.length) return null;
      // From the end backwards, so the offsets still to be used stay valid.
      calls.sort((a, b) => b.start - a.start);
      let out = code;
      for (const c of calls) {
        out = `${out.slice(0, c.start)}(globalThis.__cvImport ?? ((p) => p))(${out.slice(c.start, c.end)})${out.slice(c.end)}`;
      }
      // Columns move on the lines changed; nothing moves to another line.
      return { code: out, map: null };
    },
  };
}

export { MARK };
