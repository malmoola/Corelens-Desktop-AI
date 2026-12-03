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

const root = fileURLToPath(new URL('.', import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.tsx$/.test(name) && !/\.test\.tsx$/.test(name) ? [path] : [];
  });
}

/** What a prop's value is made of, where it is made afresh on each render. */
function inlineKind(expr: ts.Expression): string | null {
  let e: ts.Expression = expr;
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isSatisfiesExpression(e) || ts.isNonNullExpression(e)) {
    e = e.expression;
  }
  if (ts.isObjectLiteralExpression(e)) return 'an object';
  if (ts.isArrayLiteralExpression(e)) return 'an array';
  if (ts.isArrowFunction(e)) return 'an arrow function';
  if (ts.isFunctionExpression(e)) return 'a function';
  if (ts.isNewExpression(e)) return 'a new object';
  return null;
}

/** Every `<ReactFlow …>` prop in a source file that is made inline. */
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
