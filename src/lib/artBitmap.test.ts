import { describe, expect, it } from 'vitest';
import { ART_TIERS, ART_VECTOR, ArtCache, artScaleStep, artTier, type ArtPicture, type Rasterise } from './artBitmap';

/** A rasteriser that draws nothing: it counts what it was asked for and
 *  what was let go, and finishes when told to. */
function fake() {
  const asked: string[] = [];
  const revoked: string[] = [];
  const waiting: (() => void)[] = [];
  const rasterise: Rasterise = (src, tier) => new Promise<ArtPicture | null>((resolve) => {
    asked.push(`${src}@${tier}`);
    waiting.push(() => {
      const url = `blob:${src}@${tier}`;
      resolve(src.startsWith('bad') ? null : { url, bytes: tier * tier * 4, revoke: () => revoked.push(url) });
    });
  });
  const finish = async () => {
    while (waiting.length > 0) {
      waiting.shift()!();
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    }
  };
  return { rasterise, asked, revoked, finish };
}

describe('the step a drawing is kept at', () => {
  it('is the smallest that is not smaller than it is drawn', () => {
    expect(artTier(46)).toBe(64);
    expect(artTier(64)).toBe(64);
    expect(artTier(76)).toBe(128);
    expect(artTier(152)).toBe(256);
    expect(artTier(1024)).toBe(1024);
  });

  it('is none past the largest step and on paper: the vector is shown', () => {
    expect(artTier(ART_TIERS[ART_TIERS.length - 1]! + 2)).toBeNull();
    expect(artTier(ART_VECTOR)).toBeNull();
  });

  it('follows the zoom in a few steps, never below the true scale', () => {
    const steps = new Set<number>();
    for (let zoom = 0.05; zoom <= 8; zoom *= 1.01) {
      const step = artScaleStep(zoom, 1);
      expect(step).toBeGreaterThanOrEqual(zoom - 1e-9);
      expect(step).toBeLessThanOrEqual(zoom * 2 ** 0.25 + 1e-9);
      steps.add(step);
    }
    // A little over seven doublings, four steps each.
    expect(steps.size).toBeLessThanOrEqual(31);
    expect(artScaleStep(1, 2)).toBe(2);
    expect(artScaleStep(0, 1)).toBe(ART_VECTOR);
  });
});

describe('the pictures kept', () => {
  it('one drawing at one size is drawn once, however many devices show it', async () => {
    const f = fake();
    const cache = new ArtCache(f.rasterise);
    let told = 0;
    for (let i = 0; i < 150; i++) cache.retain('art-a', 128, () => { told += 1; });
    expect(cache.urlOf('art-a', 128)).toBeUndefined();
    await f.finish();
    expect(f.asked).toEqual(['art-a@128']);
    expect(told).toBe(150);
    expect(cache.urlOf('art-a', 128)).toBe('blob:art-a@128');
    // A device arriving later is not told: the picture is already there.
    let late = 0;
    cache.retain('art-a', 128, () => { late += 1; });
    await f.finish();
    expect(late).toBe(0);
    expect(f.asked).toHaveLength(1);
  });

  it('each size of a drawing is its own picture, and the nearest made stands in for one being made', async () => {
    const f = fake();
    const cache = new ArtCache(f.rasterise);
    cache.retain('art-a', 64, () => {});
    await f.finish();
    cache.retain('art-a', 512, () => {});
    expect(cache.urlOf('art-a', 512)).toBeUndefined();
    expect(cache.nearest('art-a', 512)).toBe('blob:art-a@64');
    await f.finish();
    expect(cache.urlOf('art-a', 512)).toBe('blob:art-a@512');
    expect(cache.nearest('art-b', 64)).toBeUndefined();
  });

  it('stays within its budget: pictures nobody shows go, the longest unused first', async () => {
    const f = fake();
    const one = 128 * 128 * 4;
    const cache = new ArtCache(f.rasterise, 3 * one);
    const release = ['a', 'b', 'c'].map((src) => cache.retain(src, 128, () => {})!);
    await f.finish();
    expect(cache.stats()).toEqual({ bytes: 3 * one, pictures: 3, pending: 0 });
    // b is let go before a: b has been unused the longest.
    release[1]!();
    release[0]!();
    expect(cache.retain('d', 128, () => {})).not.toBeNull();
    await f.finish();
    expect(f.revoked).toEqual(['blob:b@128']);
    expect(cache.urlOf('a', 128)).toBe('blob:a@128');
    expect(cache.urlOf('b', 128)).toBeUndefined();
    expect(cache.stats().bytes).toBeLessThanOrEqual(3 * one);
  });

  it('makes no new picture when everything kept is being shown', async () => {
    const f = fake();
    const one = 128 * 128 * 4;
    const cache = new ArtCache(f.rasterise, 2 * one);
    cache.retain('a', 128, () => {});
    cache.retain('b', 128, () => {});
    await f.finish();
    expect(cache.retain('c', 128, () => {})).toBeNull();
    expect(f.asked).toEqual(['a@128', 'b@128']);
    expect(f.revoked).toEqual([]);
    expect(cache.stats().bytes).toBe(2 * one);
  });

  it('a drawing that cannot be drawn keeps nothing and is asked for again later', async () => {
    const f = fake();
    const cache = new ArtCache(f.rasterise);
    let told = 0;
    cache.retain('bad-art', 64, () => { told += 1; });
    await f.finish();
    expect(told).toBe(1);
    expect(cache.urlOf('bad-art', 64)).toBeUndefined();
    expect(cache.stats()).toEqual({ bytes: 0, pictures: 0, pending: 0 });
  });

  it('a release is counted once', async () => {
    const f = fake();
    const one = 64 * 64 * 4;
    const cache = new ArtCache(f.rasterise, one);
    const a1 = cache.retain('a', 64, () => {})!;
    cache.retain('a', 64, () => {});
    await f.finish();
    a1();
    a1();
    // Still shown by the second device: it may not be let go.
    expect(cache.retain('b', 64, () => {})).toBeNull();
    expect(cache.urlOf('a', 64)).toBe('blob:a@64');
  });
});
