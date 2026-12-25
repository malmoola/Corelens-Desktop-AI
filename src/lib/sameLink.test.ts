import { describe, expect, it } from 'vitest';

import { portsLearned, severalLinks, standingOf, type DrawnLink, type FoundEnd } from './sameLink';
import type { LinkData } from '../types/domain';

const end = (node: string, port: string, members: string[] = [], bundlesRead = false): FoundEnd => ({ node, port, members, bundlesRead });
const drawn = (sourcePortLabel: string, targetPortLabel: string, data: Partial<LinkData> = {}): DrawnLink => ({ id: 'e', source: 'A', target: 'B', data: { sourcePortLabel, targetPortLabel, ...data } });
const channel = drawn('Po1', 'Po11', { bundle: { source: ['Te1/1/1', 'Te1/1/2'], target: ['Twe1/0/1', 'Twe1/0/2'] } });
/** One drawn before each end's members were kept: its note has one end's. */
const older = drawn('Po1', 'Po11', { notes: 'Discovered: Po1 ↔ Po11 — 2 bundled ports: Te1/1/1, Te1/1/2' });

describe('a link found again', () => {
  it('is the same whichever way round, and however its ports are abbreviated', () => {
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('A', 'GigabitEthernet0/1'), b: end('B', 'Gi0/2') })).toBe('same');
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('B', 'Gi0/2'), b: end('A', 'Gi0/1') })).toBe('same');
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('A', 'Gi0/2'), b: end('B', 'Gi0/1') })).toBeNull();
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('A', 'Gi0/1'), b: end('C', 'Gi0/2') })).toBeNull();
  });

  it('a member port is the port-channel drawn, whichever end had it, until its device says it is out of it', () => {
    for (const d of [channel, older]) {
      expect(standingOf(d, { a: end('A', 'Te1/1/1'), b: end('B', 'Twe1/0/1') })).toBe('whole');
      expect(standingOf(d, { a: end('B', 'Twe1/0/2'), b: end('A', 'Te1/1/2') })).toBe('whole');
      // A cable of neither end's members is a cable of its own.
      expect(standingOf(d, { a: end('A', 'Te1/1/4', [], true), b: end('B', 'Twe1/0/9', [], true) })).toBeNull();
      expect(standingOf(d, { a: end('A', 'Te1/1/1', [], true), b: end('B', 'Twe1/0/1', [], true) })).toBeNull();
    }
  });

  it('a port-channel named at one end alone is the one drawn, and the drawn far name stays', () => {
    const found = { a: end('A', 'Po1', ['Te1/1/1', 'Te1/1/2'], true), b: end('B', '', ['Twe1/0/1', 'Twe1/0/2']) };
    expect(standingOf(channel, found)).toBe('same');
    expect(portsLearned(channel, found)).toBeNull();
    // Another port-channel of the same two devices is another link.
    expect(standingOf(drawn('Po2', 'Po12'), found)).toBeNull();
    // Drawn from one end first: the far name is learned when it is read.
    const half = drawn('Po1', '');
    const both = { a: end('B', 'Po11', ['Twe1/0/1'], true), b: end('A', 'Po1', ['Te1/1/1'], true) };
    expect(standingOf(half, both)).toBe('same');
    expect(portsLearned(half, both)).toEqual({ sourcePortLabel: 'Po1', targetPortLabel: 'Po11' });
  });

  it('a port-channel each of its ends told alone is one link, known by its member ports', () => {
    const [near, far] = [['Te1/1/1', 'Te1/1/2'], ['Twe1/0/1', 'Twe1/0/2']];
    // Drawn from A, which named its own end; found from B, which names its own.
    const fromA = drawn('Po1', '', { bundle: { source: near, target: far } });
    const fromB = { a: end('B', 'Po11', far, true), b: end('A', '', near) };
    expect(standingOf(fromA, fromB)).toBe('same');
    expect(portsLearned(fromA, fromB)).toEqual({ sourcePortLabel: 'Po1', targetPortLabel: 'Po11' });
    // The far end names its ports in its own long words, and heard one of the two.
    expect(standingOf(fromA, { a: end('B', 'Po11', ['TwentyFiveGigE1/0/1', 'TwentyFiveGigE1/0/2'], true), b: end('A', '', ['TenGigabitEthernet1/1/2']) })).toBe('same');
    // Another port-channel of the two has none of its ports, at one end or at both.
    expect(standingOf(fromA, { a: end('B', 'Po12', ['Twe1/0/3', 'Twe1/0/4'], true), b: end('A', '', ['Te1/1/3', 'Te1/1/4']) })).toBeNull();
    expect(standingOf(fromA, { a: end('B', 'Po12', far, true), b: end('A', '', ['Te1/1/3', 'Te1/1/4']) })).toBeNull();
    // Of two port-channels to a pair whose units number their ports alike, the one with the near ports.
    const other = drawn('Po2', '', { bundle: { source: ['Te1/1/3', 'Te1/1/4'], target: far } });
    expect([fromA, other].map((d) => standingOf(d, fromB))).toEqual(['same', null]);
    // Drawn before each end's ports were kept, by the ports its note has.
    expect(standingOf(drawn('Po1', 'Po1', { notes: 'Discovered: Po1 \u2194 Po1 \u2014 2 bundled ports: Te1/1/1, Te1/1/2' }), fromB)).toBe('same');
  });

  it('two port-channels that end on one name at one side are two links', () => {
    // One drawn device for a pair, each unit with a Po1 of its own.
    const [one, two] = [['Te1/1/1', 'Te1/1/2'], ['Te1/1/3', 'Te1/1/4']];
    const po10 = drawn('Po10', 'Po1', { bundle: { source: one!, target: ['E1/1', 'E1/2'] } });
    const po20 = drawn('Po20', 'Po1', { bundle: { source: two!, target: ['E1/1', 'E1/2'] } });
    const older20 = drawn('Po20', 'Po1', { notes: 'Discovered: Po20 ↔ Po1 — 2 bundled ports: Te1/1/3, Te1/1/4' });
    const found = { a: end('A', 'Po10', one, true), b: end('B', 'Po1', ['E1/1', 'E1/2'], true) };
    expect(standingOf(po10, found)).toBe('same');
    expect(standingOf(po20, found)).toBeNull();
    expect(standingOf(older20, found)).toBeNull();
    // Renumbered, with the ports it had: one link still.
    expect(standingOf(drawn('Po9', 'Po1', { bundle: { source: one!, target: [] } }), found)).toBe('same');
    // The near end not read, and its ports named by the far one: the one with those ports.
    const unread = { a: end('A', '', one), b: end('B', 'Po1', ['E1/1', 'E1/2'], true) };
    expect([po10, po20].map((d) => standingOf(d, unread))).toEqual(['same', null]);
    // With no port named there, either could be it.
    const bare = { a: end('A', ''), b: end('B', 'Po1', ['E1/1', 'E1/2'], true) };
    expect([po10, po20].map((d) => standingOf(d, bare))).toEqual(['same', 'same']);
    expect(severalLinks([po10, po20], 'A')).toBe(true);
    expect(severalLinks([po10, drawn('', 'Po1')], 'A')).toBe(false);
  });

  it('a far end once drawn with the near end\'s name is put right, and drawn as no second link', () => {
    const found = { a: end('A', 'Po11', ['Te1/1/1', 'Te1/1/2'], true), b: end('B', 'Po1', ['E1/1', 'E1/2'], true) };
    const once = drawn('Po11', 'Po11', { notes: 'Discovered: Po11 ↔ Po11 — 2 bundled ports: Te1/1/1, Te1/1/2' });
    expect(standingOf(once, found)).toBe('same');
    expect(portsLearned(once, found)).toEqual({ sourcePortLabel: 'Po11', targetPortLabel: 'Po1' });
  });

  it('a drawn cable is a member of the port-channel found', () => {
    const found = { a: end('A', 'Po1', ['Te1/1/1', 'Te1/1/2'], true), b: end('B', 'Po11', ['Twe1/0/1', 'Twe1/0/2'], true) };
    expect(standingOf(drawn('Te1/1/1', 'Twe1/0/1'), found)).toBe('member');
    expect(standingOf(drawn('Te1/1/1', ''), found)).toBe('member');
    expect(standingOf(drawn('Te1/1/3', 'Twe1/0/3'), found)).toBeNull();
  });

  it('a port left out is not a different port, and two ports are', () => {
    expect(standingOf(drawn('Gi0/1', ''), { a: end('A', 'Gi0/1'), b: end('B', 'Gi0/2') })).toBe('same');
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('A', 'Gi0/1'), b: end('B', '') })).toBe('same');
    // Moved to another port of the far device: a cable that is gone and one that is new.
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('A', 'Gi0/1'), b: end('B', 'Gi0/3') })).toBeNull();
    // Nothing named at either end says nothing of which cable it is.
    expect(standingOf(drawn('Gi0/1', 'Gi0/2'), { a: end('A', ''), b: end('B', '') })).toBeNull();
  });

  it('the way out is one link a device, and never a cable to the same address', () => {
    const wayOut = drawn('Twe1/0/24', '', { relation: 'wayOut' });
    expect(standingOf(wayOut, { a: end('A', ''), b: end('B', ''), wayOut: true })).toBe('same');
    expect(portsLearned(wayOut, { a: end('A', ''), b: end('B', ''), wayOut: true })).toBeNull();
    expect(standingOf(wayOut, { a: end('A', 'Twe1/0/24'), b: end('B', '') })).toBeNull();
    expect(standingOf(drawn('Twe1/0/24', ''), { a: end('A', 'Twe1/0/24'), b: end('B', ''), wayOut: true })).toBeNull();
    for (const other of [{ layer3: true }, { overlay: true }, { relation: 'managed' as const }]) {
      expect(standingOf(drawn('Gi0/1', 'Gi0/2', other), { a: end('A', 'Gi0/1'), b: end('B', 'Gi0/2') })).toBeNull();
    }
  });
});
