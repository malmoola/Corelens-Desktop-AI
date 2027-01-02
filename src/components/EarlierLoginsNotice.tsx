/**
 * Said once after an update: SSH logins saved from now on go only to the
 * devices they are chosen for, while those saved before are still tried in
 * turn on any device. One button keeps them all to chosen devices; the
 * other leaves them as they are. Either answer puts it away for good.
 */
import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop } from '../lib/ipc';
import { problemText } from '../lib/problem';
import { useStore } from '../state/store';

export function EarlierLoginsNotice() {
  const [count, setCount] = useState(0);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!isDesktop) return;
    let live = true;
    void ipc.credentialsTriedInTurn().then((n) => { if (live && typeof n === 'number') setCount(n); }, () => undefined);
    return () => { live = false; };
  }, []);
  if (count === 0) return null;
  const answer = (only: boolean) => {
    setBusy(true);
    const say = useStore.getState().setStatusMessage;
    ipc.credentialsTriedInTurnSettle(only)
      .then(() => { setCount(0); if (only) say(t('earlierLogins.done', { count })); })
      .catch((e: unknown) => say(problemText(e)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="cv-lan-banner" role="status" data-region="earlier-logins">
      <span>{t('earlierLogins.notice', { count })}</span>
      <button type="button" className="cv-btn cv-btn-small" data-action="earlier-logins-all" disabled={busy} onClick={() => answer(true)}>{t('earlierLogins.all', { count })}</button>
      <button type="button" className="cv-btn cv-btn-small" data-action="earlier-logins-keep" disabled={busy} onClick={() => answer(false)}>{t('earlierLogins.keep')}</button>
    </div>
  );
}
