/**
 * The command palette: Ctrl/Cmd+K, then type.
 *
 * Without a prefix it searches the whole project — devices on every page,
 * their addresses, MACs, hostnames, serials, ports, VLANs and subnets, the probes, the
 * notes and the shapes — and choosing a result goes to it: to its page,
 * selected, in view. With `>` it lists commands instead. Arrow keys move,
 * Enter chooses, Escape closes.
 */
import { useEffect, useMemo, useRef, useState } from 'react';

import { fuzzyScore, searchAll, searchIndex, type SearchItem, type SearchKind } from '../lib/search';
import { useStore } from '../state/store';
import { DEVICE_LABEL, PALETTE_GROUPS } from './icons';
import { t, type MessageKey } from '../i18n';

export interface PaletteCommand {
  id: string;
  label: string;
  hint?: string;
  run: () => void;
}

const KIND_LABEL: Record<SearchKind, MessageKey> = {
  device: 'commandPalette.kindDevice',
  address: 'commandPalette.kindAddress',
  mac: 'commandPalette.kindMac',
  hostname: 'commandPalette.kindHostname',
  serial: 'commandPalette.kindSerial',
  port: 'commandPalette.kindPort',
  vlan: 'commandPalette.kindVlan',
  subnet: 'commandPalette.kindSubnet',
  probe: 'commandPalette.kindProbe',
  note: 'commandPalette.kindNote',
  shape: 'commandPalette.kindShape',
};

export function CommandPalette({
  commands,
  onGoTo,
  onAddShape,
  onClose,
}: {
  commands: PaletteCommand[];
  onGoTo: (item: SearchItem) => void;
  onAddShape: (type: string) => void;
  onClose: () => void;
}) {
  const doc = useStore((s) => s.doc);
  const [query, setQuery] = useState('');
  const [at, setAt] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  // Where the pointer was last seen. A list that opens or scrolls under a
  // pointer at rest is sent the same events as one it is moved over, and the
  // row it happened to lie on took the choice from the best match: only a
  // pointer that has moved chooses.
  const pointer = useRef<{ x: number; y: number } | null>(null);
  const moved = (e: React.MouseEvent) => pointer.current !== null && (pointer.current.x !== e.clientX || pointer.current.y !== e.clientY);

  const shapes = useMemo(
    () => [...new Set(PALETTE_GROUPS.flatMap((g) => g.items))].map((type) => ({ type, label: DEVICE_LABEL[type] })),
    [],
  );
  const index = useMemo(() => searchIndex(doc, shapes), [doc, shapes]);
  const commandMode = query.startsWith('>');

  const found = useMemo(() => (commandMode ? null : searchAll(index, query)), [commandMode, index, query]);
  const rows: { key: string; title: string; detail: string; kind: string; choose: () => void }[] = useMemo(() => {
    if (commandMode) {
      const q = query.slice(1).trim();
      return commands
        .map((c) => ({ c, score: q ? fuzzyScore(q, c.label) : 0 }))
        .filter((x) => x.score !== null)
        .sort((a, b) => (b.score ?? 0) - (a.score ?? 0))
        .map(({ c }) => ({ key: c.id, title: c.label, detail: c.hint ?? '', kind: 'Command', choose: c.run }));
    }
    return (found?.items ?? []).map((item, i) => ({
      key: `${item.kind}-${i}-${item.text}`,
      title: item.text,
      detail: item.detail,
      kind: t(KIND_LABEL[item.kind]),
      choose: () => (item.kind === 'shape' && item.shape ? onAddShape(item.shape) : onGoTo(item)),
    }));
  }, [commandMode, commands, found, onAddShape, onGoTo, query]);

  useEffect(() => input.current?.focus(), []);
  // Opening search is a step of the guided tour.
  useEffect(() => useStore.getState().noteGuide('search'), []);
  // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
  useEffect(() => setAt(0), [query]);
  useEffect(() => {
    list.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [at]);

  const choose = (i: number) => {
    const row = rows[i];
    if (!row) return;
    onClose();
    row.choose();
  };

  return (
    <div className="cv-palette-backdrop" role="presentation" onMouseDown={onClose}
      onMouseMove={(e) => { pointer.current = { x: e.clientX, y: e.clientY }; }}>
      <div className="cv-command-palette" role="dialog" aria-label={t('commandPalette.commandPalette')} onMouseDown={(e) => e.stopPropagation()}>
        <input
          ref={input}
          className="cv-input cv-command-input"
          role="combobox"
          aria-expanded="true"
          aria-controls="cv-command-results"
          aria-activedescendant={rows[at] ? `cv-command-${at}` : undefined}
          aria-label="Search the project, or type > for commands"
          placeholder="Search devices, addresses, ports, VLANs… or > for commands"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown') {
              e.preventDefault();
              setAt((i) => Math.min(rows.length - 1, i + 1));
            } else if (e.key === 'ArrowUp') {
              e.preventDefault();
              setAt((i) => Math.max(0, i - 1));
            } else if (e.key === 'Enter') {
              e.preventDefault();
              choose(at);
            } else if (e.key === 'Escape') {
              e.preventDefault();
              onClose();
            } else if (e.key === 'Tab') {
              // The field is all there is to stop at: Tab stays in it,
              // where it used to walk into the fields behind the palette,
              // which then took what was typed. The chat, find and
              // Diagnose are drawn above the palette and can be clicked
              // into, so the focus is not pulled back from them.
              e.preventDefault();
            }
            e.stopPropagation();
          }}
        />
        <ul ref={list} id="cv-command-results" className="cv-command-results" role="listbox">
          {rows.map((r, i) => (
            <li
              key={r.key}
              id={`cv-command-${i}`}
              role="option"
              aria-selected={i === at}
              className={i === at ? 'is-active' : ''}
              onMouseMove={(e) => { if (moved(e)) setAt(i); }}
              onMouseDown={(e) => {
                e.preventDefault();
                choose(i);
              }}
            >
              <span className="cv-command-kind">{r.kind}</span>
              <span className="cv-command-title">{r.title}</span>
              <span className="cv-command-detail">{r.detail}</span>
            </li>
          ))}
        </ul>
        <p className="cv-command-foot">
          {query && rows.length === 0 ? 'Nothing matches.' : commandMode ? `${t('plural.command', { count: rows.length })}` : query && found ? t(found.total > rows.length ? 'commandPalette.shown' : 'commandPalette.found', { shown: rows.length, count: found.total }) : 'Type to search every page. > for commands.'}
        </p>
      </div>
    </div>
  );
}
