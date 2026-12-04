import { describe, expect, it } from 'vitest';

import { CRAWL_GUIDE_STEPS, GUIDE_STEPS, guideProgress, guideSteps, newlyDone, type GuideState } from './guide';
import { SAMPLES } from './samples';
import type { ProbeRuntime } from '../types/domain';

const rt = (status: ProbeRuntime['status']): ProbeRuntime => ({ probeId: status, status, lastRttMs: null, lastSuccessMs: null, lastFailureMs: null, lastSummary: null, consecutiveFailures: 0, failureThreshold: 3 });
const state = (over: Partial<GuideState> = {}): GuideState => ({
  selectedDevice: false, selectedLink: false, sessionRunning: false, runtime: new Map(),
  seedGiven: false, loginGiven: false, crawlRunning: false, crawlFound: false, reviewPending: false, devicesDrawn: false,
  done: [], ...over,
});

describe('the guided tour', () => {
  it('ticks a step off when it is done, and remembers it after', () => {
    expect(newlyDone(state({ selectedDevice: true }))).toEqual(['select']);
    expect(newlyDone(state({ selectedDevice: true, done: ['select'] }))).toEqual([]);
    expect(guideProgress(state({ done: ['select'] }))[0]).toMatchObject({ done: true });
  });

  it('counts the answers only when both a green and a red one came back', () => {
    expect(newlyDone(state({ runtime: new Map([['a', rt('healthy')]]) }))).not.toContain('answer');
    expect(newlyDone(state({ runtime: new Map([['a', rt('healthy')], ['b', rt('down')]]) }))).toContain('answer');
  });

  it('leaves the steps noted elsewhere to be noted', () => {
    expect(GUIDE_STEPS.filter((s) => !s.now).map((s) => s.id)).toEqual(['search', 'report']);
    expect(newlyDone(state({ selectedDevice: true, selectedLink: true, sessionRunning: true }))).not.toContain('search');
  });

  it('comes with a sample made of invented data that the steps talk about', () => {
    const sample = SAMPLES.find((s) => s.name.includes('Guided tour'))!;
    const doc = sample.build();
    expect(doc.guide).toEqual({ done: [] });
    const labels = doc.pages[0]!.nodes.map((n) => (n.data as { label?: string }).label);
    for (const named of ['Core switch', 'Access switch 1', 'Edge firewall']) expect(labels).toContain(named);
    const core = doc.pages[0]!.nodes.find((n) => (n.data as { label?: string }).label === 'Core switch')!.data as { inventory?: { ports: unknown[] } };
    expect(core.inventory?.ports.length).toBeGreaterThan(0);
    const addresses = doc.pages[0]!.nodes.flatMap((n) => ((n.data as { addresses?: { address: string }[] }).addresses ?? []).map((a) => a.address));
    expect(addresses.every((a) => /^(192\.0\.2\.|198\.51\.100\.|203\.0\.113\.|127\.0\.0\.1$)/.test(a))).toBe(true);
  });
});

describe('the first-crawl tour', () => {
  const crawl = (over: Partial<GuideState> = {}) => newlyDone(state(over), 'crawl');

  it('has five steps in the order a first crawl takes, each read from what was done', () => {
    expect(CRAWL_GUIDE_STEPS.map((s) => s.id)).toEqual(['seed', 'login', 'run', 'review', 'diagram']);
    expect(CRAWL_GUIDE_STEPS.every((s) => s.now)).toBe(true);
    expect(CRAWL_GUIDE_STEPS.every((s) => s.title && s.detail)).toBe(true);
    expect(guideSteps('crawl')).toBe(CRAWL_GUIDE_STEPS);
    // A guide saved without a kind is the sample's.
    expect(guideSteps()).toBe(GUIDE_STEPS);
  });

  it('ticks nothing on a project where nothing has been done', () => {
    expect(crawl()).toEqual([]);
    expect(guideProgress(state(), 'crawl').every((p) => !p.done)).toBe(true);
  });

  it('ticks the seed and the login off from the form', () => {
    expect(crawl({ seedGiven: true })).toEqual(['seed']);
    expect(crawl({ loginGiven: true })).toEqual(['login']);
  });

  it('ticks the run off while it runs, or once its result is there', () => {
    expect(crawl({ crawlRunning: true })).toEqual(['run']);
    expect(crawl({ crawlFound: true })).toContain('run');
  });

  it('ticks the review off when the changes are listed, and the diagram only once they are applied', () => {
    expect(crawl({ crawlFound: true, reviewPending: true })).toEqual(['run', 'review']);
    expect(crawl({ crawlFound: true, reviewPending: true, devicesDrawn: true })).not.toContain('diagram');
    expect(crawl({ crawlFound: true, devicesDrawn: true, done: ['seed', 'login', 'run', 'review'] })).toEqual(['diagram']);
  });

  it('does not count devices drawn by hand as the crawl drawing them', () => {
    expect(crawl({ devicesDrawn: true })).toEqual([]);
  });

  it('keeps a step once done, after its condition no longer holds', () => {
    const p = guideProgress(state({ done: ['seed', 'login', 'run'] }), 'crawl');
    expect(p.filter((x) => x.done).map((x) => x.step.id)).toEqual(['seed', 'login', 'run']);
  });

  it('reads none of the sample tour\'s conditions', () => {
    expect(crawl({ selectedDevice: true, selectedLink: true, sessionRunning: true })).toEqual([]);
    expect(newlyDone(state({ seedGiven: true, loginGiven: true, crawlRunning: true }))).toEqual([]);
  });
});
