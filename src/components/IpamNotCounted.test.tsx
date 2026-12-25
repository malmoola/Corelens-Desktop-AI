import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { IpamNotCounted } from './IpamNotCounted';

const say = (html: string) => [...html.matchAll(/<summary>(.*?)<\/summary>/g)].map((m) => m[1]);

describe('the addresses the register leaves out', () => {
  it('are counted with the reason, and listed only when asked for', () => {
    const skipped = Array.from({ length: 238 }, (_, i) => ({ nodeId: `n${i}`, label: `SW-${i}`, address: `2001:db8::${(i + 1).toString(16)}` }));
    const html = renderToStaticMarkup(<IpamNotCounted skipped={skipped} />);
    expect(say(html)).toEqual([
      'Not counted: 238 IPv6 addresses. The register is IPv4 only, because “how many addresses are free” is not a question an IPv6 prefix has an answer to.',
    ]);
    // Closed until it is pressed, and whole when it is.
    expect(html).not.toContain('<details open');
    expect(html).not.toMatch(/<details[^>]* open/);
    expect(html.match(/<li>/g)).toHaveLength(238);
  });

  it('say apart what is IPv6 and what is no address at all', () => {
    const html = renderToStaticMarkup(
      <IpamNotCounted skipped={[
        { nodeId: 'a', label: 'EDGE-1', address: 'fe80::1%eth0' },
        { nodeId: 'b', label: 'EDGE-2', address: '2001:db8::2/64' },
        { nodeId: 'c', label: 'PRINTER', address: 'by the door' },
      ]} />,
    );
    expect(say(html)).toHaveLength(2);
    expect(say(html)[0]).toMatch(/^Not counted: 2 IPv6 addresses\./);
    expect(say(html)[1]).toBe('Not counted: 1 entry that is not an IP address.');
  });

  it('say nothing where nothing was left out', () => {
    expect(renderToStaticMarkup(<IpamNotCounted skipped={[]} />)).toBe('');
  });
});
