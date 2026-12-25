/**
 * The dock's tabs that do not fit its row, behind one button at the row's
 * end.
 *
 * The row keeps its height, so in a dock down the right the tabs past it
 * were out of sight with nothing to say there were any, and out of the
 * mouse's reach. The tab that is open is always brought into the row; the
 * button is there only while some other tab is not wholly in it, and its
 * menu names those.
 */
import { useEffect, useState, type RefObject } from 'react';

import { t } from '../i18n';
import type { DockTab } from '../state/store';
import { ContextMenu } from './ContextMenu';
import { ChromeIcon } from './chromeIcons';

/** The tabs of `row` that are not wholly inside it, in its order. */
function outOfSight(row: HTMLElement): DockTab[] {
  const r = row.getBoundingClientRect();
  if (r.width === 0) return [];
  return [...row.querySelectorAll<HTMLElement>('button[role="tab"][data-tab]')]
    .filter((b) => {
      const at = b.getBoundingClientRect();
      return at.right > r.right + 1 || at.left < r.left - 1 || at.top >= r.bottom - 1 || at.bottom <= r.top + 1;
    })
    .map((b) => b.dataset.tab as DockTab);
}

export function DockTabsMore({ row, tab, labels, onChoose }: {
  row: RefObject<HTMLDivElement | null>;
  tab: DockTab;
  /** What each tab is called now: a count in one makes it wider. */
  labels: Readonly<Record<string, string>>;
  onChoose: (tab: DockTab) => void;
}) {
  const [hidden, setHidden] = useState<DockTab[]>([]);
  const [at, setAt] = useState<{ x: number; y: number } | null>(null);
  const wide = Object.values(labels).join('|');
  // The observer says what the row is as soon as it is asked, and again when
  // the row's size changes; the row scrolled says so itself.
  useEffect(() => {
    const el = row.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const measure = () => {
      const now = outOfSight(el);
      setHidden((was) => (was.join() === now.join() ? was : now));
    };
    el.addEventListener('scroll', measure);
    // The tab that is open comes into the row first, whenever the row is
    // another width: it is narrower once the dock has moved to the side.
    const seen = new ResizeObserver(() => {
      el.querySelector(`button[data-tab="${tab}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      measure();
    });
    seen.observe(el);
    return () => {
      el.removeEventListener('scroll', measure);
      seen.disconnect();
    };
  }, [row, tab, wide]);
  if (hidden.length === 0) return null;
  return (
    <>
      <button type="button" className="cv-icon-btn cv-tabs-more" data-action="dock-tabs-more" aria-haspopup="menu" aria-expanded={at !== null}
        title={t('dock.moreTabs', { count: hidden.length })}
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          setAt((was) => (was ? null : { x: box.left, y: box.bottom + 4 }));
        }}>
        <ChromeIcon name="more" />
        <span className="cv-sr">{t('dock.moreTabs', { count: hidden.length })}</span>
      </button>
      {at && (
        <ContextMenu x={at.x} y={at.y} onClose={() => setAt(null)}
          items={hidden.map((id) => ({ label: labels[id] ?? id, onSelect: () => onChoose(id) }))} />
      )}
    </>
  );
}
