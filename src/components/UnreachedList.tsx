/**
 * What a run saw and nothing followed: routing neighbours, network makers'
 * MACs in ARP and endpoint tables, routed networks no subnet of the run
 * covers. Each is a candidate with what said so. Addresses can be ticked
 * and added to the seeds of the next run; a network is swept first. Nothing
 * is contacted from here: the person presses Collect.
 */
import { useMemo, useState } from 'react';

import { t } from '../i18n';
import type { LeftOut } from '../lib/ipc';
import { seedable, unreachedGroups } from '../lib/leftOut';

/** How many candidates of one kind are listed before "and N more". */
const SHOWN = 200;

/** `place`: which screen shows it (`collect`, `review`), on the element for the harnesses. */
export function UnreachedList({ left, onAdd, place }: { left: LeftOut | null | undefined; onAdd: (addresses: string[]) => void; place?: string }) {
  const groups = useMemo(() => unreachedGroups(left), [left]);
  const [picked, setPicked] = useState<string[]>([]);
  const [added, setAdded] = useState<number | null>(null);
  const total = groups.reduce((n, g) => n + g.items.length, 0);
  if (total === 0) return null;
  const canSeed = new Set(seedable(groups.flatMap((g) => g.items)));
  const toggle = (address: string) => {
    setAdded(null);
    setPicked((p) => (p.includes(address) ? p.filter((a) => a !== address) : [...p, address]));
  };
  const add = () => {
    onAdd(picked);
    setAdded(picked.length);
    setPicked([]);
  };
  return (
    <details className="cv-discover-failures" data-region="unreached" data-place={place}>
      <summary>{t('unreached.heading', { count: total })}</summary>
      <p className="cv-help">{t('unreached.help')}</p>
      {groups.map((g) => (
        <div className="cv-failure-group" key={g.kind} data-kind={g.kind}>
          <h5>{g.title}</h5>
          <ul>
            {g.items.slice(0, SHOWN).map((u) => (
              <li key={u.address} data-address={u.address}>
                {canSeed.has(u.address) ? (
                  <label className="cv-check">
                    <input type="checkbox" checked={picked.includes(u.address)} onChange={() => toggle(u.address)} aria-label={t('unreached.pick', { address: u.address })} />{' '}
                    <code>{u.address}</code>
                  </label>
                ) : (
                  <code>{u.address}</code>
                )}{' '}
                <span className="cv-help">{u.note}</span>
              </li>
            ))}
            {g.items.length > SHOWN && <li className="cv-muted">{t('discover.notVisitedMore', { count: g.items.length - SHOWN })}</li>}
          </ul>
        </div>
      ))}
      <button type="button" className="cv-btn cv-btn-small" data-action="add-seeds" disabled={picked.length === 0} onClick={add}>
        {t('unreached.addSeeds', { count: picked.length })}
      </button>
      {added !== null && <p className="cv-help" data-hint="seeds-added">{t('unreached.added', { count: added })}</p>}
    </details>
  );
}
