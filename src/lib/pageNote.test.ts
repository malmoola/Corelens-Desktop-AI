import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { forgetPageNote, keepPageNote, NOTE_STALE_MS, scriptMemoryMb, takePageNote, type KeptNote } from './pageNote';

const KEY = 'corelens.pageRestart.note';

// The tests run without a browser: the window's storage, as far as it is used.
const kept = new Map<string, string>();
vi.stubGlobal('localStorage', {
  get length() {
    return kept.size;
  },
  getItem: (k: string) => kept.get(k) ?? null,
  setItem: (k: string, v: string) => void kept.set(k, String(v)),
  removeItem: (k: string) => void kept.delete(k),
  clear: () => kept.clear(),
});

const note = (over: Partial<KeptNote> = {}): KeptNote => ({
  at: 1_000_000,
  started: 1_000_000 - 1_340_000,
  devices: 150,
  links: 190,
  pages: 2,
  inFront: 152,
  monitoring: true,
  jobs: 1,
  shells: 2,
  heapMb: 38,
  lastAction: 'page-switch',
  lastActionAt: 1_000_000 - 12_000,
  ...over,
});

beforeEach(() => localStorage.clear());
afterEach(() => localStorage.clear());

describe('the note a page keeps about itself', () => {
  it('is handed over by the page after it as ages and counts', () => {
    keepPageNote(note());
    expect(takePageNote(1_003_400)).toEqual({
      ageSeconds: 3,
      upSeconds: 1340,
      devices: 150,
      links: 190,
      pages: 2,
      inFront: 152,
      monitoring: true,
      jobs: 1,
      shells: 2,
      lastAction: 'page-switch',
      lastActionSeconds: 12,
      heapMb: 38,
    });
  });

  it('is handed over once', () => {
    keepPageNote(note());
    expect(takePageNote(1_000_500)).not.toBeNull();
    expect(takePageNote(1_000_600)).toBeNull();
    expect(localStorage.getItem(KEY)).toBeNull();
  });

  it('is replaced by the next one, never added to: any number of notes keep one', () => {
    for (let i = 0; i < 500; i++) keepPageNote(note({ at: 1_000_000 + i * 20_000, devices: i }));
    expect(localStorage.length).toBe(1);
    expect(takePageNote(1_000_000 + 499 * 20_000)?.devices).toBe(499);
  });

  it('is gone once the page leaves on purpose or closes its project', () => {
    keepPageNote(note());
    forgetPageNote();
    expect(takePageNote(1_000_500)).toBeNull();
  });

  it('says nothing where none was left, where it cannot be read, or where it is from another day', () => {
    expect(takePageNote(1_000_500)).toBeNull();
    localStorage.setItem(KEY, '{not json');
    expect(takePageNote(1_000_500)).toBeNull();
    expect(localStorage.getItem(KEY), 'and what could not be read is not kept').toBeNull();
    localStorage.setItem(KEY, JSON.stringify({ devices: 3 }));
    expect(takePageNote(1_000_500)).toBeNull();
    keepPageNote(note());
    expect(takePageNote(1_000_000 + NOTE_STALE_MS + 1)).toBeNull();
    // A clock set back since: not a note from the future.
    keepPageNote(note());
    expect(takePageNote(999_000)).toBeNull();
  });

  it('hands over numbers and one word, whatever the storage was made to hold', () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({
        ...note(),
        devices: -4,
        links: 'CORE-SW1',
        pages: 2.9,
        inFront: Number.MAX_VALUE,
        monitoring: 'yes',
        jobs: null,
        heapMb: 'much',
        lastAction: 'Edit CORE-SW1 at 192.0.2.10\nFORGED line',
        lastActionAt: 'then',
        name: 'Head office',
      }),
    );
    const got = takePageNote(1_000_500)!;
    expect(got.devices).toBe(0);
    expect(got.links).toBe(0);
    expect(got.pages).toBe(2);
    expect(got.inFront).toBe(4_000_000_000);
    expect(got.monitoring).toBe(false);
    expect(got.jobs).toBe(0);
    expect(got.heapMb).toBeNull();
    // Lower-case letters, digits and dashes are all a word of the page's is made of.
    expect(got.lastAction).toBe('dit-1at1920210line');
    expect(got.lastActionSeconds).toBe(0);
    expect(Object.keys(got).sort()).toEqual(
      ['ageSeconds', 'devices', 'heapMb', 'inFront', 'jobs', 'lastAction', 'lastActionSeconds', 'links', 'monitoring', 'pages', 'shells', 'upSeconds'].sort(),
    );
  });
});

describe('the memory a page can tell of itself', () => {
  const real = Object.getOwnPropertyDescriptor(globalThis.performance, 'memory');
  afterEach(() => {
    if (real) Object.defineProperty(globalThis.performance, 'memory', real);
    else delete (globalThis.performance as { memory?: unknown }).memory;
  });

  it('is megabytes where the engine gives a figure', () => {
    Object.defineProperty(globalThis.performance, 'memory', { configurable: true, value: { usedJSHeapSize: 38 * 1048576 + 1000 } });
    expect(scriptMemoryMb()).toBe(38);
  });

  it('is not made up where the engine gives none', () => {
    Object.defineProperty(globalThis.performance, 'memory', { configurable: true, value: undefined });
    expect(scriptMemoryMb()).toBeNull();
  });
});
