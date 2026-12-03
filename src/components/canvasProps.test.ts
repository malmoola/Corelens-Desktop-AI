/**
 * React Flow compares the props it is given by reference, render by render.
 * Many of them it copies into its own store when they change, and every
 * copy is a store update that runs each of its subscribers again: for every
 * link and every device on the page. The canvas renders on every frame of a
 * drag, so a prop written inline (an object, an array or a function made
 * afresh each time) was a store update on every frame for nothing. This
 * fails on the next one, the way chromeIcons.test.ts fails on the next
 * symbol.
 */
import { readdirSync, readFileSync, statSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

// Every source file of the front end, wherever a <ReactFlow> may be written.
const root = fileURLToPath(new URL('..', import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.tsx$/.test(name) && !/\.test\.tsx$/.test(name) ? [path] : [];
  });
}

/** A call to a React hook (`useCallback`, `React.useMemo`, `useStore` …),
 *  whose answer is the hook's to keep steady. */
function isHookCall(e: ts.Expression): boolean {
  if (!ts.isCallExpression(e)) return false;
  const callee = e.expression;
  const name = ts.isIdentifier(callee) ? callee.text : ts.isPropertyAccessExpression(callee) ? callee.name.text : '';
  return /^use[A-Z]/.test(name);
}

/** The declaration of `name` in the functions around `at` (the component and
 *  any closure the element is written in), not in a function nested inside
 *  one of them, and not at module scope, where a value is made once. */
function renderScoped(name: string, at: ts.Node): ts.VariableDeclaration | ts.FunctionDeclaration | null {
  for (let scope: ts.Node | undefined = at.parent; scope; scope = scope.parent) {
    if (!ts.isFunctionLike(scope)) continue;
    const body = (scope as ts.FunctionLikeDeclaration).body;
    if (!body) continue;
    let found: ts.VariableDeclaration | ts.FunctionDeclaration | null = null;
    const look = (node: ts.Node) => {
      if (found) return;
      if (
        (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.name.text === name) ||
        (ts.isFunctionDeclaration(node) && node.name?.text === name)
      ) {
        found = node;
        return;
      }
      if (ts.isFunctionLike(node)) return;
      ts.forEachChild(node, look);
    };
    ts.forEachChild(body, look);
    if (found) return found;
  }
  return null;
}

/** What a prop's value is made of, where it is made afresh on each render:
 *  written inline, in either branch of a condition, by a call, or under a
 *  name the render itself declares. */
function inlineKind(expr: ts.Expression, seen: Set<ts.Node> = new Set()): string | null {
  let e: ts.Expression = expr;
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isSatisfiesExpression(e) || ts.isNonNullExpression(e)) {
    e = e.expression;
  }
  if (ts.isObjectLiteralExpression(e)) return 'an object';
  if (ts.isArrayLiteralExpression(e)) return 'an array';
  if (ts.isArrowFunction(e)) return 'an arrow function';
  if (ts.isFunctionExpression(e)) return 'a function';
  if (ts.isClassExpression(e)) return 'a class';
  if (ts.isNewExpression(e)) return 'a new object';
  if (ts.isConditionalExpression(e)) return inlineKind(e.whenTrue, seen) ?? inlineKind(e.whenFalse, seen);
  if (ts.isBinaryExpression(e)) {
    const op = e.operatorToken.kind;
    if (op === ts.SyntaxKind.AmpersandAmpersandToken || op === ts.SyntaxKind.BarBarToken || op === ts.SyntaxKind.QuestionQuestionToken) {
      return inlineKind(e.left, seen) ?? inlineKind(e.right, seen);
    }
    return null;
  }
  if (ts.isCallExpression(e)) return isHookCall(e) ? null : 'made by a call';
  if (ts.isIdentifier(e) && !seen.has(e)) {
    seen.add(e);
    const decl = renderScoped(e.text, e);
    if (decl && ts.isFunctionDeclaration(decl)) return `a function, made on every render as \`${e.text}\``;
    if (!decl?.initializer || seen.has(decl)) return null;
    seen.add(decl);
    const kind = inlineKind(decl.initializer, seen);
    return kind && !kind.includes(', made on every render as') ? `${kind}, made on every render as \`${e.text}\`` : kind;
  }
  return null;
}

/** Every `<ReactFlow …>` prop in a source file that is made afresh on each render. */
function inlineFlowProps(fileName: string, source: string): string[] {
  const sf = ts.createSourceFile(fileName, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const found: string[] = [];
  const visit = (node: ts.Node) => {
    if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && node.tagName.getText(sf) === 'ReactFlow') {
      for (const attr of node.attributes.properties) {
        if (ts.isJsxSpreadAttribute(attr)) {
          const kind = inlineKind(attr.expression);
          if (kind) found.push(`{...${kind}}`);
          continue;
        }
        const value = attr.initializer;
        if (!value || !ts.isJsxExpression(value) || !value.expression) continue;
        const kind = inlineKind(value.expression);
        if (kind) {
          const line = sf.getLineAndCharacterOfPosition(attr.getStart(sf)).line + 1;
          found.push(`${attr.name.getText(sf)} (line ${line}) is ${kind}`);
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return found;
}

describe('the props React Flow is given', () => {
  it('finds a prop written inline', () => {
    const sample = [
      'const a = <ReactFlow',
      '  nodes={nodes}',
      '  panOnDrag={[1]}',
      '  proOptions={{ hideAttribution: true }}',
      '  onNodeClick={(e, n) => go(n)}',
      '  onPaneClick={function () {}}',
      '  fitViewOptions={({ maxZoom: 2 }) as Options}',
      '  onConnect={onConnect}',
      '  fitView',
      '/>;',
    ].join('\n');
    expect(inlineFlowProps('sample.tsx', sample)).toEqual([
      'panOnDrag (line 3) is an array',
      'proOptions (line 4) is an object',
      'onNodeClick (line 5) is an arrow function',
      'onPaneClick (line 6) is a function',
      'fitViewOptions (line 7) is an object',
    ]);
  });

  it('finds one made inline inside a condition, by a call, or under a name', () => {
    const sample = [
      'const STEADY = { maxZoom: 2 };',
      'function Flow({ editing, panning, list }) {',
      '  const handler = () => go();',
      '  const options = panning ? { padding: 1 } : STEADY;',
      '  const kept = useCallback(() => go(), []);',
      '  const made = useMemo(() => list.filter(Boolean), [list]);',
      '  const fromStore = useStore.getState().onEdgesChange;',
      '  function onMove() {}',
      '  return <ReactFlow',
      '    onPaneClick={editing ? () => stop() : undefined}',
      '    panOnDrag={panning ? [0, 1] : PAN}',
      '    onNodeClick={editing && (() => go())}',
      '    nodes={list.filter(Boolean)}',
      '    fitViewOptions={Object.assign({}, STEADY)}',
      '    onEdgeClick={handler}',
      '    defaultEdgeOptions={options}',
      '    onConnect={kept}',
      '    edges={made}',
      '    onEdgesChange={fromStore}',
      '    proOptions={STEADY}',
      '    selectionOnDrag={!panning}',
      '    onMove={onMove}',
      '  />;',
      '}',
    ].join('\n');
    expect(inlineFlowProps('sample.tsx', sample)).toEqual([
      'onPaneClick (line 10) is an arrow function',
      'panOnDrag (line 11) is an array',
      'onNodeClick (line 12) is an arrow function',
      'nodes (line 13) is made by a call',
      'fitViewOptions (line 14) is made by a call',
      'onEdgeClick (line 15) is an arrow function, made on every render as `handler`',
      'defaultEdgeOptions (line 16) is an object, made on every render as `options`',
      'onMove (line 22) is a function, made on every render as `onMove`',
    ]);
  });

  it('are made once, not on every render', () => {
    const offenders: string[] = [];
    let seen = 0;
    for (const path of files(root)) {
      const source = readFileSync(path, 'utf8');
      if (!source.includes('<ReactFlow')) continue;
      seen += 1;
      for (const o of inlineFlowProps(path, source)) offenders.push(`${path.slice(root.length)}: ${o}`);
    }
    expect(seen, 'no <ReactFlow> was found to check').toBeGreaterThan(0);
    expect(offenders, 'hoist it to a module constant, or make it with useCallback or useMemo').toEqual([]);
  });
});
