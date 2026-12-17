import { describe, expect, it } from 'vitest';
import { PUBLIC_DOCS, checkAll, checkText } from './public-docs-check.mjs';

describe('the documents copied to the public page', () => {
  it('are free of addresses, hosts and pictures that are not generic examples', () => {
    expect(checkAll()).toEqual([]);
  });

  it('carry the four guides with the existing files', () => {
    const names = PUBLIC_DOCS.map(([, n]) => n);
    for (const n of ['PRIVACY.md', 'LICENSE', 'THIRD-PARTY-NOTICES.md', 'RELEASE-NOTES.md', 'USER_GUIDE.md', 'INSTALL-WINDOWS.md', 'INSTALL-MACOS.md', 'SECURITY-OVERVIEW.md', 'ADMIN-POLICY.md']) {
      expect(names).toContain(n);
    }
  });

  it('fails on a real address, a host, a picture, the private repository and an id', () => {
    expect(checkText('t', 'Target: 10.50.10.1')).toHaveLength(1);
    expect(checkText('t', 'Target: 2001:db8::1 and 192.0.2.7 and 203.0.113.9/24')).toEqual([]);
    expect(checkText('t', 'Target: 2a00:1450::1')).toHaveLength(1);
    expect(checkText('t', 'Open core-sw1.corp.internal now')).toHaveLength(1);
    expect(checkText('t', 'Open host.example.com and localhost')).toEqual([]);
    expect(checkText('t', '![x](shots/site-plan.png)')).toHaveLength(1);
    expect(checkText('t', 'see github.com/malmoola/Corelens-Desktop-AI')).not.toEqual([]);
    expect(checkText('t', 'see github.com/Ritaj-LLC/corelens-desktop-ai-public')).toEqual([]);
    expect(checkText('t', 'fixed in ' + 'LT' + '-123')).toHaveLength(1);
    expect(checkText('t', 'version 2.22.15 and 12:30:45')).toEqual([]);
  });
});
