/**
 * What a run saw and nothing followed: routing neighbours, network makers'
 * MACs in ARP and endpoint tables, routed networks no subnet of the run
 * covers. Each is a candidate with what said so. Addresses can be ticked
 * and added to the seeds of the next run, one at a time or a kind at once
 * with the box in its heading; a network is swept first. Nothing is
 * contacted from here: the person presses Discover, which the help names.
 */
import { useMemo, useState } from 'react';

import { t } from '../i18n';
import type { LeftOut } from '../lib/ipc';
import { groupPicked, seedable, SEEDS_MOST, unreachedGroups, withGroupPicked, type SeedsAdded } from '../lib/leftOut';

/** How many candidates of one kind are listed before "and N more". */
const SHOWN = 200;

/** `place`: which screen shows it (`collect`, `review`), on the element for the harnesses. */
export function UnreachedList({ left, onAdd, place }: { left: LeftOut | null | undefined; onAdd: (addresses: string[]) => SeedsAdded; place?: string }) {
  const groups = useMemo(() => unreachedGroups(left), [left]);
  const [picked, setPicked] = useState<string[]>([]);
  const [added, setAdded] = useState<SeedsAdded | null>(null);
  const total = groups.reduce((n, g) => n + g.items.length, 0);
  if (total === 0) return null;
  // What starts a run where this list is shown: Discover, whose seeds the
  // addresses join, under the review and under Advanced alike.
  const button = t('discover.run');
  const canSeed = new Set(seedable(groups.flatMap((g) => g.items)));
  const toggle = (address: string) => {
    setAdded(null);
    setPicked((p) => (p.includes(address) ? p.filter((a) => a !== address) : [...p, address]));
  };
  const add = () => {
    setAdded(onAdd(picked));
    setPicked([]);
  };
  return (
    <details className="cv-discover-failures" data-region="unreached" data-place={place}>
      <summary>{t('unreached.heading', { count: total })}</summary>
      <p className="cv-help">{t('unreached.help', { button })}</p>
      {groups.map((g) => {
        // What the box in the heading ticks: the addresses listed under it
        // that can be seeds, and none of those counted and not shown.
        const listed = g.items.slice(0, SHOWN).map((u) => u.address).filter((a) => canSeed.has(a));
        const state = groupPicked(picked, listed);
        return (
          <div className="cv-failure-group" key={g.kind} data-kind={g.kind}>
            <h5>
              {listed.length > 1 ? (
                <label className="cv-check">
                  <input type="checkbox" data-action="pick-group" checked={state === 'all'}
                    ref={(el) => { if (el) el.indeterminate = state === 'some'; }}
                    aria-label={t('unreached.pickGroup', { count: listed.length })} title={t('unreached.pickGroup', { count: listed.length })}
                    onChange={() => { setAdded(null); setPicked((p) => withGroupPicked(p, listed, state !== 'all')); }} />{' '}
                  {g.title}
                </label>
              ) : g.title}
            </h5>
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
        );
      })}
      <button type="button" className="cv-btn cv-btn-small" data-action="add-seeds" disabled={picked.length === 0} onClick={add}>
        {t('unreached.addSeeds', { count: picked.length })}
      </button>
      {added !== null && (
        <p className="cv-help" data-hint="seeds-added">
          {t('unreached.added', { count: added.added, button })}
          {added.leftOut > 0 && <> {t('discover.seedsLeftOut', { count: added.leftOut, most: SEEDS_MOST })}</>}
        </p>
      )}
    </details>
  );
}
