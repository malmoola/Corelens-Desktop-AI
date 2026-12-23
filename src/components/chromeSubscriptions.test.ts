/**
 * What is on screen all the while a project is open does not follow the
 * whole document.
 *
 * The document, its pages and the open page's lists of devices and links
 * are new objects after every write to the page: a click that selects, a
 * device let go, a letter typed. The results are a new map after every
 * batch of them. A component that subscribes to one of those is drawn again
 * for every one of those writes, whatever it shows; the frame round the
 * canvas did, and a click cost three times the components it needed.
 *
 * Each of these reads what it shows through a selector that keeps its
 * answer while the answer is the same (`state/chromeSelectors.ts`), or reads
 * the store at the moment of a click.
 */
import { describe, expect, it } from 'vitest';

import { readText } from '../lib/sourceText.fixture';

const ALWAYS_ON_SCREEN = [
  '../App.tsx',
  './TopBar.tsx',
  './NavRail.tsx',
  './Palette.tsx',
  './CanvasToolbar.tsx',
  './PageTabs.tsx',
  './Page.tsx',
  './ColourLegend.tsx',
  './GuidePanel.tsx',
  './LocalNetworkBanner.tsx',
  './ChangeApproval.tsx',
  './StatusPanel.tsx',
];

/** The tabs of the dock that are open beside the canvas while the page is
 *  worked on, and the login chooser two of them hold. */
const OPEN_BESIDE_THE_CANVAS = [
  './CrawlPanel.tsx',
  './CredentialPicker.tsx',
  './DiscoverPanel.tsx',
  './BackupPanel.tsx',
  './PathCheckPanel.tsx',
];

/** A subscription to something every page write, or every batch of results, replaces. */
const WHOLE = /useStore\(\s*\(s\)\s*=>\s*(?:s\.doc|s\.doc\.pages|activePage\(s\.doc\)(?:\.(?:nodes|edges))?|s\.runtime)\s*\)/g;

describe('the frame round the canvas', () => {
  for (const file of ALWAYS_ON_SCREEN) {
    it(`${file} follows no whole document, page, list or result map`, () => {
      const found = readText(new URL(file, import.meta.url)).match(WHOLE) ?? [];
      expect(found).toEqual([]);
    });
  }

  for (const file of OPEN_BESIDE_THE_CANVAS) {
    it(`${file}, a tab left open, follows no whole document, page or list`, () => {
      const found = readText(new URL(file, import.meta.url)).match(WHOLE) ?? [];
      expect(found).toEqual([]);
    });
  }

  it('leaves the drawer\'s host alone on a selection while no drawer follows it', () => {
    const drawer = readText(new URL('./Drawer.tsx', import.meta.url));
    expect(drawer).not.toMatch(/useStore\(\s*\(s\)\s*=>\s*s\.selectedNodeId\s*\)/);
  });

  it('is told apart from a narrow subscription by the rule above', () => {
    const narrow = [
      'useStore((s) => s.doc.pages.length)',
      'useStore((s) => activePage(s.doc).canvas)',
      'useStore((s) => s.doc.probes)',
      'useStore(selectedNodeCount)',
      'useStore((s) => (exportOpen ? s.doc : null))',
    ];
    for (const line of narrow) expect(line.match(WHOLE), line).toBeNull();
    const whole = [
      'useStore((s) => s.doc)',
      'useStore((s) => s.doc.pages)',
      'useStore((s) => activePage(s.doc))',
      'useStore((s) => activePage(s.doc).nodes)',
      'useStore((s) => activePage(s.doc).edges)',
      'useStore((s) => s.runtime)',
    ];
    for (const line of whole) expect(line.match(WHOLE), line).not.toBeNull();
  });

  it('does not size its columns by which object is selected, only by whether one is', () => {
    const app = readText(new URL('../App.tsx', import.meta.url));
    expect(app).not.toMatch(/useStore\(\s*\(s\)\s*=>\s*s\.selected(?:Node|Edge)Id(?:\s*\?\?\s*s\.selected(?:Node|Edge)Id)?\s*\)/);
  });
});
