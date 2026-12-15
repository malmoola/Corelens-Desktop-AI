import { describe, expect, it } from 'vitest';

import { isPublicRange, publicRangeNote, subnetReach } from './subnetReach';

describe('what listing a range among a crawl\'s subnets does', () => {
  it('reads the private ranges and the shared range as private', () => {
    for (const cidr of ['10.0.0.0/8', '10.44.3.0/24', '172.16.0.0/12', '172.31.255.0/24', '192.168.0.0/16', '192.168.77.8/30', '100.64.0.0/10', '100.127.4.0/24']) {
      expect(subnetReach(cidr), cidr).toBe('private');
    }
  });

  it('reads anything that holds an address outside them as public', () => {
    for (const cidr of ['203.0.113.0/24', '198.51.100.0/22', '192.0.2.8/29', '172.32.0.0/16', '100.128.0.0/16', '192.169.0.0/24', '11.0.0.0/8']) {
      expect(subnetReach(cidr), cidr).toBe('public');
    }
    // Wider than a private range, so part of it is public.
    for (const cidr of ['10.0.0.0/7', '172.16.0.0/11', '192.168.0.0/15', '100.64.0.0/9', '0.0.0.0/0']) {
      expect(subnetReach(cidr), cidr).toBe('public');
      expect(isPublicRange(cidr), cidr).toBe(true);
    }
  });

  it('keeps apart what no crawl follows, listed or not', () => {
    for (const cidr of ['127.0.0.0/8', '169.254.1.0/24', '224.0.0.0/4', '239.1.1.0/24', '0.0.0.0/32', '255.255.255.255/32']) {
      expect(subnetReach(cidr), cidr).toBe('unfollowed');
      expect(isPublicRange(cidr), cidr).toBe(false);
    }
  });

  it('reads the range a typed address is in, not the text', () => {
    expect(subnetReach(' 10.1.2.3/24 ')).toBe('private');
    expect(subnetReach('203.0.113.77/24')).toBe('public');
  });

  it('has nothing to say about text that is not a range', () => {
    for (const text of ['', '10.1.0.0', '10.1.0.0/33', 'site-a', '2001:db8::/32', '10.1.0.0/24/2']) {
      expect(subnetReach(text), text).toBeNull();
      expect(isPublicRange(text), text).toBe(false);
    }
  });
});

describe('what a public range says under its row', () => {
  it('is that a neighbour there is logged in to, and under the collector that a scan answer is not', () => {
    expect(publicRangeNote('10.20.0.0/16', 'collector')).toBeNull();
    expect(publicRangeNote('10.20.0.0/16', 'classic')).toBeNull();
    const collector = publicRangeNote('203.0.113.0/24', 'collector')!;
    expect(collector).toMatch(/a neighbour here is logged in to only because it is listed/);
    expect(collector).toMatch(/only answered a scan of it is not/);
    // The classic crawler logs in to what answers its scan: its note promises nothing else.
    expect(publicRangeNote('203.0.113.0/24', 'classic')).toBe('Public range: devices here are logged in to only because it is listed.');
  });
});
