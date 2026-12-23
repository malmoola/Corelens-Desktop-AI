/**
 * The Mac's local network permission, said when the live checks look like
 * it is off: every private address refused with "No route to host" while
 * the internet answers (see `localNetworkBlocked`). Shown on macOS only,
 * once per window until dismissed.
 */
import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { ipc } from '../lib/ipc';
import { checksSeen, localNetworkBlocked } from '../lib/localNetwork';
import { useRuntimeSlowly, useStore } from '../state/store';

/** The operating system the backend runs on, asked once per window. */
let osAsked: Promise<string | null> | null = null;
const backendOs = (): Promise<string | null> =>
  (osAsked ??= ipc.appInfo().then((info) => info.os ?? null, () => null));

/** Dismissed for as long as the window is open, across projects. */
let dismissed = false;

export function LocalNetworkBanner() {
  const [os, setOs] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    void backendOs().then((v) => { if (live) setOs(v); });
    return () => { live = false; };
  }, []);
  // The results are followed on a Mac alone, the one system that can keep
  // the checks off the local network: elsewhere the answer is always no, and
  // following them drew this again for every batch that arrived.
  return os === 'macos' ? <OnMac /> : null;
}

function OnMac() {
  const [hidden, setHidden] = useState(dismissed);
  const probes = useStore((s) => s.doc.probes);
  // At most four times a second, not once for every batch.
  const runtime = useRuntimeSlowly(250);
  const blocked = useMemo(() => localNetworkBlocked('macos', checksSeen(probes, runtime)), [probes, runtime]);
  if (hidden || !blocked) return null;
  return (
    <div className="cv-lan-banner" role="alert" data-region="local-network-banner">
      <span>{t('localNetwork.banner')}</span>
      <button type="button" className="cv-btn cv-btn-small" data-action="local-network-dismiss" aria-label={t('localNetwork.dismissLabel')}
        onClick={() => { dismissed = true; setHidden(true); }}>
        {t('localNetwork.dismiss')}
      </button>
    </div>
  );
}
