import { describe, expect, it } from 'vitest';

import { addressOfHop } from '../components/TracertPanel';
import type { TracerouteHopDto } from './ipc';
import { traceVerdict as verdictOf, type Traced } from './traceVerdict';

const hop = (n: number, host: string | null): TracerouteHopDto => ({ hop: n, probes: [{ host, rttMs: host ? 1 : null }] });
const traceVerdict = (hops: TracerouteHopDto[], target: string, how: Partial<Traced> = {}) => verdictOf({ hops, target, address: null, complete: true, ...how }, addressOfHop);
const stars = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => hop(from + i, null));

describe('what a trace came to', () => {
  it('says the target answered, and at which hop', () => {
    expect(traceVerdict([hop(1, '192.0.2.1'), hop(2, null), hop(3, 'srv (198.51.100.7)')], '198.51.100.7')).toEqual({ kind: 'reached', hop: 3 });
  });

  it('says the target never answered, with the last hop that did', () => {
    expect(traceVerdict([hop(1, '_gateway (192.0.2.1)'), ...stars(2, 30)], '203.0.113.9'))
      .toEqual({ kind: 'notReached', last: { hop: 1, at: '_gateway (192.0.2.1)' }, silent: 29 });
  });

  it('does not take another device\'s last answer for the target\'s', () => {
    expect(traceVerdict([hop(1, '192.0.2.1'), hop(2, '192.0.2.254')], '203.0.113.9').kind).toBe('notReached');
  });

  it('says nothing answered at all', () => {
    expect(traceVerdict(stars(1, 30), '203.0.113.9')).toEqual({ kind: 'nothing' });
  });

  it('holds a trace to a name against the address the name was found under', () => {
    const got = [hop(1, '192.0.2.1'), hop(2, 'edge-7.example.net (203.0.113.80)')];
    expect(traceVerdict(got, 'www.example.net', { address: '203.0.113.80' })).toEqual({ kind: 'reached', hop: 2 });
    // Cut short after it had answered, it had answered.
    expect(traceVerdict(got, 'www.example.net', { address: '203.0.113.80', complete: false })).toEqual({ kind: 'reached', hop: 2 });
    // A gateway that said there is no way on, or the last turn of a loop.
    expect(traceVerdict([hop(1, '192.0.2.1'), hop(2, '192.0.2.254')], 'www.example.net', { address: '203.0.113.80' }))
      .toEqual({ kind: 'notReached', last: { hop: 2, at: '192.0.2.254' }, silent: 0 });
  });

  it('never takes the router a stopped trace had come to for the name it was sent to', () => {
    const routers = [hop(1, '192.0.2.1'), hop(2, '192.0.2.5'), hop(3, '198.51.100.7')];
    expect(traceVerdict(routers, 'www.example.net', { address: '203.0.113.80', complete: false }).kind).toBe('notReached');
    expect(traceVerdict(routers, 'www.example.net', { complete: false }).kind).toBe('unknown');
  });

  it('says of a name whose address is not known only what answered last', () => {
    expect(traceVerdict([hop(1, '192.0.2.1'), hop(2, '203.0.113.80')], 'www.example.net')).toEqual({ kind: 'unknown', last: { hop: 2, at: '203.0.113.80' } });
    expect(traceVerdict([hop(1, '192.0.2.1'), hop(2, null)], 'www.example.net').kind).toBe('notReached');
  });

  it('does not take a name beside lost probes for an answer', () => {
    const lost: TracerouteHopDto = { hop: 2, probes: [{ host: 'out.', rttMs: null }, { host: 'out.', rttMs: null }] };
    expect(traceVerdict([hop(1, '192.0.2.1'), lost], '203.0.113.9')).toEqual({ kind: 'notReached', last: { hop: 1, at: '192.0.2.1' }, silent: 1 });
  });
});
