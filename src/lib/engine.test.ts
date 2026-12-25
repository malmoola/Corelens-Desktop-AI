import { describe, expect, it } from 'vitest';
import { engineOf, markEngine } from './engine';

describe('which engine draws the window', () => {
  it('is Chromium wherever the engine says Chrome: WebView2, a browser, a headless one', () => {
    expect(engineOf('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0')).toBe('blink');
    expect(engineOf('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36')).toBe('blink');
    expect(engineOf('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/131.0.0.0 Safari/537.36')).toBe('blink');
    expect(engineOf('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chromium/131.0.0.0 Safari/537.36')).toBe('blink');
  });

  it('is WebKit in the window of a Mac and of Linux, which never say Chrome', () => {
    // The system's web view on a Mac says no browser at all.
    expect(engineOf('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)')).toBe('webkit');
    expect(engineOf('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15')).toBe('webkit');
    expect(engineOf('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15')).toBe('webkit');
  });

  it('is neither when it says neither, and when it says nothing', () => {
    expect(engineOf('Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0')).toBe('other');
    expect(engineOf('')).toBe('other');
    // A word that only contains the name is not the name.
    expect(engineOf('Mozilla/5.0 NotChrome/1.0')).toBe('other');
  });

  it('is written on the root element, once, for the stylesheet', () => {
    const root = { dataset: {} as Record<string, string> } as unknown as HTMLElement;
    expect(markEngine(root, 'Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36')).toBe('blink');
    expect(root.dataset.engine).toBe('blink');
    expect(markEngine(root, 'Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 (KHTML, like Gecko)')).toBe('webkit');
    expect(root.dataset.engine).toBe('webkit');
  });
});
