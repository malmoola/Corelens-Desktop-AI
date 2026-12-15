/**
 * No failure to draw leaves an empty window.
 *
 * A component that throws while it draws takes with it everything up to the
 * nearest boundary, and with none above it React takes the whole window
 * down. Each part of the frame has a boundary of its own, so one that fails
 * leaves the others working, and one more stands round the application for
 * whatever fails outside them all. This fails on the next part written
 * into the frame without one, the way chromeIcons.test.ts fails on the next
 * symbol.
 */
import { renderToStaticMarkup } from 'react-dom/server';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

import { ErrorBoundary } from './ErrorBoundary';
import { readText } from '../lib/sourceText.fixture';

const source = (path: string) => {
  const url = new URL(path, import.meta.url);
  return ts.createSourceFile(path, readText(url), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
};

const tagOf = (node: ts.Node): string | null =>
  ts.isJsxElement(node) ? node.openingElement.tagName.getText() : ts.isJsxSelfClosingElement(node) ? node.tagName.getText() : null;

/** Every element of a component (a capitalised tag) in the file, with
 *  whether a boundary stands somewhere above it, and that boundary's
 *  attributes. */
function components(file: ts.SourceFile): { tag: string; line: number; boundary: string | null }[] {
  const out: { tag: string; line: number; boundary: string | null }[] = [];
  const walk = (node: ts.Node, boundary: string | null) => {
    const tag = tagOf(node);
    if (tag && /^[A-Z]/.test(tag)) out.push({ tag, line: file.getLineAndCharacterOfPosition(node.getStart()).line + 1, boundary });
    const inside = tag === 'ErrorBoundary' && ts.isJsxElement(node) ? node.openingElement.attributes.getText() : boundary;
    ts.forEachChild(node, (child) => walk(child, inside));
  };
  walk(file, null);
  return out;
}

/** What a boundary shows once something under it has failed. */
function failed(props: { what: string; wholeWindow?: boolean }): string {
  const boundary = new ErrorBoundary({ ...props, children: null });
  boundary.state = ErrorBoundary.getDerivedStateFromError(new Error('settings is null'));
  return renderToStaticMarkup(<>{boundary.render()}</>);
}

describe('the boundary round the whole application', () => {
  it('is what the application is drawn inside', () => {
    const drawn = components(source('../main.tsx'));
    const app = drawn.filter((c) => c.tag === 'App');
    expect(app).toHaveLength(1);
    expect(app[0]!.boundary, 'main.tsx draws <App /> with no boundary round it').toMatch(/\bwholeWindow\b/);
  });

  it('says the window stopped, that nothing was closed, what failed, and two ways on', () => {
    const markup = failed({ what: 'The window', wholeWindow: true });
    expect(markup).toContain('data-region="window-failed"');
    expect(markup).toContain('role="alert"');
    expect(markup).toMatch(/The window stopped working\./);
    expect(markup).toMatch(/still open/);
    expect(markup).toContain('settings is null');
    expect(markup).toMatch(/data-action="window-retry"[^>]*>Try again</);
    expect(markup).toMatch(/data-action="window-reload"[^>]*>Reload the window</);
    // It does not claim the rest of the interface is still there.
    expect(markup).not.toMatch(/rest of Corelens is still running/);
  });

  it('leaves a panel that failed saying so in its own place', () => {
    const markup = failed({ what: 'The inspector' });
    expect(markup).toMatch(/The inspector stopped working\./);
    expect(markup).toMatch(/rest of Corelens is still running/);
    expect(markup).toContain('settings is null');
    expect(markup).not.toContain('window-failed');
  });
});

describe('the frame of the application', () => {
  // A context provider draws nothing of its own and has to stand above
  // every part that reads it; what it holds has boundaries of its own.
  const NOT_DRAWN = new Set(['ErrorBoundary', 'ReactFlowProvider']);

  it('draws every part inside a boundary of its own', () => {
    const bare = components(source('../App.tsx'))
      .filter((c) => !NOT_DRAWN.has(c.tag) && c.boundary === null)
      .map((c) => `<${c.tag}> at App.tsx:${c.line}`);
    expect(bare, 'drawn with no boundary: a failure in it takes the whole window').toEqual([]);
  });

  it('is read at all: the parts it is known to draw are found', () => {
    const tags = new Set(components(source('../App.tsx')).map((c) => c.tag));
    for (const part of ['Canvas', 'TopBar', 'StatusLine', 'DockHost', 'ProjectScreen', 'CrashBanner', 'AskDialog']) {
      expect(tags.has(part), part).toBe(true);
    }
  });
});
