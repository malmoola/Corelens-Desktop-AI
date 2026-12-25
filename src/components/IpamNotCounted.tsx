/**
 * The addresses the register leaves out, counted, each kind with its
 * reason; which they are, behind a press. Written out in full, a few
 * hundred dual-stack devices were a paragraph longer than the window.
 */
import { t } from '../i18n';
import type { IpamModel } from '../lib/ipam';
import { isIpv6 } from '../lib/terminalTarget';

/** Written with a prefix or a zone, an IPv6 address is still one. */
const bare = (address: string) => address.trim().replace(/\/\d+$/, '').replace(/%.*$/, '');

export function IpamNotCounted({ skipped }: { skipped: IpamModel['skipped'] }) {
  const v6 = skipped.filter((s) => isIpv6(bare(s.address)));
  const unread = skipped.filter((s) => !isIpv6(bare(s.address)));
  const group = (kind: 'v6' | 'unread', list: IpamModel['skipped']) =>
    list.length > 0 && (
      <details className="cv-help cv-ipam-notcounted" data-region="ipam-not-counted" data-why={kind}>
        <summary>{t(kind === 'v6' ? 'ipam.notCounted.v6' : 'ipam.notCounted.unread', { count: list.length })}</summary>
        <ul>
          {list.map((s, i) => (
            <li key={`${s.nodeId}-${i}`}>
              {s.label} <span className="cv-mono">{s.address}</span>
            </li>
          ))}
        </ul>
      </details>
    );
  return (
    <>
      {group('v6', v6)}
      {group('unread', unread)}
    </>
  );
}
