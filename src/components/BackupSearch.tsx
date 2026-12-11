import { useEffect, useRef, useState } from 'react';

import { nodesForBackupDevices, searchSummary } from '../lib/configSearch';
import { describeCapture } from '../lib/fileNames';
import { ipc, type ConfigSearchDevice, type ConfigSearchResult } from '../lib/ipc';
import { useStore } from '../state/store';
import { t } from '../i18n';

/** A capture opened to be read, at the line that sent someone there. */
type Opened = { device: string; folder: string; file: string; line: number | null };

/**
 * Searches every device's newest backed-up configuration at once, and
 * lists the devices whose configuration has no such line. Reads the backup
 * folder only; nothing is sent to a device.
 *
 * Its own component because the Backups panel already carries capture,
 * browsing, before-and-after and checks; this reads the newest captures and
 * nothing else.
 */
export function BackupSearch() {
  const [pattern, setPattern] = useState('');
  const [regex, setRegex] = useState(false);
  const [ignoreCase, setIgnoreCase] = useState(true);
  const [kind, setKind] = useState<'running' | 'startup'>('running');
  const [result, setResult] = useState<ConfigSearchResult | null>(null);
  const [asked, setAsked] = useState('');
  const [searching, setSearching] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [opened, setOpened] = useState<Opened | null>(null);
  const [text, setText] = useState<string | null>(null);
  const hitRef = useRef<HTMLSpanElement>(null);

  const search = () => {
    const wanted = pattern;
    if (!wanted) return;
    setProblem(null);
    setNote(null);
    setSearching(true);
    void ipc
      .searchBackups(wanted, regex, ignoreCase, kind)
      .then((r) => {
        setResult(r);
        setAsked(wanted);
      })
      .catch((e: unknown) => {
        setResult(null);
        setProblem(e instanceof Error ? e.message : String(e));
      })
      .finally(() => setSearching(false));
  };

  const open = (o: Opened) => {
    setOpened(o);
    setText(null);
    void ipc
      .readCapture(o.folder, o.file)
      .then(setText)
      .catch((e: unknown) => {
        setOpened(null);
        setProblem(e instanceof Error ? e.message : String(e));
      });
  };

  // The line that was asked for, brought into view once the text is there.
  useEffect(() => {
    if (text !== null) hitRef.current?.scrollIntoView?.({ block: 'center' });
  }, [text]);

  const select = (devices: ConfigSearchDevice[]) => {
    const st = useStore.getState();
    const { pageId, ids, found } = nodesForBackupDevices(st.doc, devices);
    if (!pageId || ids.length === 0) {
      setNote(t('configSearch.noneDrawn'));
      return;
    }
    if (pageId !== st.doc.activePageId) st.setActivePage(pageId);
    useStore.getState().selectAll(new Set(ids));
    setNote(
      found < devices.length
        ? t('configSearch.selectedSome', { count: ids.length, drawn: found, asked: devices.length })
        : t('configSearch.selected', { count: ids.length }),
    );
  };

  const summary = result ? searchSummary(result) : null;

  return (
    <section className="cv-config-search" data-region="config-search">
      <h4 className="cv-backup-head">{t('configSearch.title')}</h4>
      <p className="cv-help">{t('configSearch.hint')}</p>
      <form
        className="cv-config-search-form"
        onSubmit={(e) => {
          e.preventDefault();
          search();
        }}
      >
        <input
          className="cv-input cv-mono"
          value={pattern}
          maxLength={1000}
          aria-label={t('configSearch.pattern')}
          placeholder={regex ? t('configSearch.patternRegex') : t('configSearch.patternText')}
          onChange={(e) => setPattern(e.target.value)}
        />
        <select className="cv-input" value={kind} aria-label={t('configSearch.kind')}
          onChange={(e) => setKind(e.target.value === 'startup' ? 'startup' : 'running')}>
          <option value="running">{t('configSearch.running')}</option>
          <option value="startup">{t('configSearch.startup')}</option>
        </select>
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={regex} onChange={(e) => setRegex(e.target.checked)} />
          {t('configSearch.regex')}
        </label>
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={ignoreCase} onChange={(e) => setIgnoreCase(e.target.checked)} />
          {t('configSearch.ignoreCase')}
        </label>
        <button type="submit" className="cv-btn cv-btn-small" data-action="config-search" disabled={searching || !pattern}>
          {searching ? t('configSearch.searching') : t('configSearch.search')}
        </button>
      </form>

      {problem && <p className="cv-discover-problem" role="alert">{problem}</p>}

      {result && summary && (
        <div className="cv-config-search-result" data-region="config-search-result">
          <p className="cv-help" data-region="config-search-summary">
            {result.devices.length === 0
              ? t('configSearch.nothingToSearch')
              : t('configSearch.summary', {
                  lines: t('plural.line', { count: summary.lines }),
                  withIt: t('configSearch.devicesWith', { count: summary.withIt.length }),
                  without: t('configSearch.devicesWithout', { count: summary.without.length }),
                  pattern: asked,
                })}
          </p>
          {result.devices.length > 0 && (
            <div className="cv-discover-actions">
              <button type="button" className="cv-btn cv-btn-small" data-action="select-with" disabled={summary.withIt.length === 0}
                onClick={() => select(summary.withIt)}>
                {t('configSearch.selectWith', { count: summary.withIt.length })}
              </button>
              <button type="button" className="cv-btn cv-btn-small" data-action="select-without" disabled={summary.without.length === 0}
                onClick={() => select(summary.without)}>
                {t('configSearch.selectWithout', { count: summary.without.length })}
              </button>
            </div>
          )}
          {note && <p className="cv-help" data-region="config-search-note">{note}</p>}

          {result.hits.length > 0 && (
            <table className="cv-table cv-config-search-hits">
              <thead>
                <tr>
                  <th>{t('configSearch.colDevice')}</th>
                  <th>{t('configSearch.colLine')}</th>
                  <th>{t('configSearch.colIn')}</th>
                  <th>{t('configSearch.colText')}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {result.hits.map((h) => (
                  <tr key={`${h.folder}/${h.file}/${h.line}`} data-device={h.device}>
                    <td>{h.device}</td>
                    <td className="cv-mono">{h.line}</td>
                    <td className="cv-mono cv-muted">{h.section.join(' › ') || t('configSearch.topLevel')}</td>
                    <td className="cv-mono">{h.text}</td>
                    <td>
                      <button type="button" className="cv-btn cv-btn-small" data-action="open-hit"
                        aria-label={t('configSearch.openAt', { device: h.device, line: h.line })}
                        onClick={() => open({ device: h.device, folder: h.folder, file: h.file, line: h.line })}>
                        {t('configSearch.open')}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {result.truncated && <p className="cv-help">{t('configSearch.truncated', { count: result.hits.length })}</p>}

          {summary.without.length > 0 && (
            <div className="cv-config-search-without" data-region="config-search-without">
              <p className="cv-help">{t('configSearch.withoutHead', { pattern: asked })}</p>
              <ul>
                {summary.without.map((d) => (
                  <li key={`${d.folder}/${d.file}`} data-device={d.device}>
                    <span>{d.device}</span>
                    {d.address && <span className="cv-mono cv-muted">{d.address}</span>}
                    <span className="cv-muted">{describeCapture(d.file)}</span>
                    <button type="button" className="cv-btn cv-btn-small" data-action="open-without"
                      onClick={() => open({ device: d.device, folder: d.folder, file: d.file, line: null })}>
                      {t('configSearch.open')}
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {result.noCapture.length > 0 && (
            <p className="cv-help" data-region="config-search-no-capture">
              {t('configSearch.noCapture', { count: result.noCapture.length, names: result.noCapture.join(', ') })}
            </p>
          )}
          {result.leftOut.map((l) => (
            <p key={l.device} className="cv-discover-problem">{l.device}: {l.reason}</p>
          ))}
        </div>
      )}

      {opened && (
        <div className="cv-capture-view" data-region="capture-view">
          <div className="cv-capture-view-head">
            <strong>{opened.device}</strong>
            <span className="cv-muted">{describeCapture(opened.file)}</span>
            <button type="button" className="cv-btn cv-btn-small" data-action="close-capture" onClick={() => setOpened(null)}>
              {t('configSearch.close')}
            </button>
          </div>
          {text === null ? (
            <p className="cv-help">{t('configSearch.reading')}</p>
          ) : (
            <pre className="cv-capture-view-body" tabIndex={0} aria-label={t('configSearch.captureText', { device: opened.device })}>
              {text.split('\n').map((l, i) => {
                const n = i + 1;
                const hit = n === opened.line;
                return (
                  <span key={n} ref={hit ? hitRef : undefined} className={hit ? 'is-hit' : undefined} data-line={n}>
                    <span className="cv-capture-view-n">{n}</span>
                    {l.replace(/\r$/, '')}
                    {'\n'}
                  </span>
                );
              })}
            </pre>
          )}
        </div>
      )}
    </section>
  );
}
