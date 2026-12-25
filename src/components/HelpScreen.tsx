/**
 * The user guide, in the app.
 *
 * The same `docs/USER_GUIDE.md` that ships in the repository, built into the
 * app's files and read from them when Help is first opened, and shown here — one copy, so what the app says and what the repository
 * says cannot drift apart. Sections down the left, the section you picked on
 * the right, and a search box that reads the whole of every section rather than
 * only the titles, because nobody looking for "why is my device grey" knows
 * which of thirty headings it lives under.
 *
 * A screen rather than a dialog, for the same reason the register is one:
 * it is read alongside the work, at length, and a dialog that covers
 * the thing you are reading about is a dialog you close before you have
 * finished.
 */
import { ScreenHead } from './ScreenFrame';
import { DiagnosticBundleButton } from './DiagnosticBundle';
import { OpenLogFolderButton, ProblemReportButton } from './CrashBanner';
import { ReleaseNotesButton } from './WhatsNew';
import { useEffect, useMemo, useRef, useState } from 'react';

import { t } from '../i18n';
import { openOutside } from '../lib/externalLink';
import { helpInline, helpSections, searchHelp, type HelpBlock, type HelpSection } from '../lib/helpDoc';
import type { InlinePiece } from '../lib/noteMarkdown';
import { loadGuide } from '../lib/onDemand';
import { useStore } from '../state/store';
import { problemText } from '../lib/problem';
import { onOneRow, watchRowFit } from '../lib/stripFit';

/** One piece of a line: what a note draws. */
function Piece({ piece }: { piece: InlinePiece }) {
  switch (piece.kind) {
    case 'code':
      return <code>{piece.text}</code>;
    case 'link':
      return (
        <a href={piece.url} target="_blank" rel="noreferrer noopener" onClick={openOutside}>
          {piece.text}
        </a>
      );
    case 'bold':
      return <strong>{piece.text}</strong>;
    case 'italic':
      return <em>{piece.text}</em>;
    case 'strike':
      return <s>{piece.text}</s>;
    default:
      return <span>{piece.text}</span>;
  }
}

/** `**bold**`, `*italic*`, `` `code` `` and links, as the notes already do,
 *  and bold that holds italic, which the release notes use. */
function Inline({ text }: { text: string }) {
  return (
    <>
      {helpInline(text).map((piece, i) =>
        piece.kind === 'strong' ? (
          <strong key={`${i}-strong`}>
            {piece.pieces.map((p, j) => <Piece key={`${j}-${p.text}`} piece={p} />)}
          </strong>
        ) : (
          <Piece key={`${i}-${piece.text}`} piece={piece} />
        ),
      )}
    </>
  );
}

function Block({ block }: { block: HelpBlock }) {
  switch (block.kind) {
    case 'heading':
      return <h3 className="cv-help-h3"><Inline text={block.text} /></h3>;
    case 'paragraph':
      return <p><Inline text={block.text} /></p>;
    case 'bullet':
      return <li><Inline text={block.text} /></li>;
    case 'number':
      return <li value={block.n}><Inline text={block.text} /></li>;
    case 'quote':
      return <blockquote><Inline text={block.text} /></blockquote>;
    case 'code':
      return <pre className="cv-help-code"><code>{block.lines.join('\n')}</code></pre>;
    case 'rule':
      return <hr />;
    case 'table':
      return (
        <div className="cv-help-tablewrap">
          <table className="cv-table">
            <thead>
              <tr>{block.head.map((h, i) => <th key={`${i}-${h}`}><Inline text={h} /></th>)}</tr>
            </thead>
            <tbody>
              {block.rows.map((row, r) => (
                <tr key={r}>
                  {row.map((cell, c) => <td key={`${c}-${cell}`}><Inline text={cell} /></td>)}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
  }
}

/** Bullets and numbers are wrapped in one list rather than one list each.
 *  Also what draws the release notes in "What's new". */
export function Blocks({ blocks }: { blocks: readonly HelpBlock[] }) {
  const out: React.ReactNode[] = [];
  for (let i = 0; i < blocks.length; i += 1) {
    const block = blocks[i]!;
    if (block.kind === 'bullet' || block.kind === 'number') {
      const run: HelpBlock[] = [];
      const kind = block.kind;
      while (i < blocks.length && blocks[i]!.kind === kind) {
        run.push(blocks[i]!);
        i += 1;
      }
      i -= 1;
      const List = kind === 'bullet' ? 'ul' : 'ol';
      out.push(
        <List key={`list-${i}`}>
          {run.map((b, n) => <Block key={`${n}-${'text' in b ? b.text : ''}`} block={b} />)}
        </List>,
      );
      continue;
    }
    out.push(<Block key={`b-${i}`} block={block} />);
  }
  return <>{out}</>;
}

export function HelpScreen() {
  const close = useStore((s) => s.setHelpOpen);
  const [sections, setSections] = useState<readonly HelpSection[] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    loadGuide()
      .then((text) => { if (live) setSections(helpSections(text)); })
      .catch((err: unknown) => { if (live) setFailed(problemText(err)); });
    return () => { live = false; };
  }, []);
  const [query, setQuery] = useState('');
  const [at, setAt] = useState('');

  const found = useMemo(() => (sections ? searchHelp(sections, query) : []), [sections, query]);
  // A search that has narrowed the list moves to its first hit, so the body
  // is never a section the list no longer offers.
  const shown = found.find((s) => s.id === at) ?? found[0];

  // The header's search, count and buttons on one row where they fit: the
  // count goes and the search narrows first, and what still does not fit
  // runs on to a second row beside the title, never over it.
  const actions = useRef<HTMLDivElement>(null);
  useEffect(() => (actions.current ? watchRowFit(actions.current, { steps: ['tight', 'rows'], fits: onOneRow }) : undefined), []);

  return (
    <div className="cv-helpscreen" data-region="help">
      <ScreenHead
        title={t('help.title')}
        onClose={() => close(false)}
        actions={(
          <div className="cv-help-actions" ref={actions}>
            <input className="cv-input cv-help-search" value={query} aria-label={t('help.search')}
              placeholder={t('help.search')} onChange={(e) => setQuery(e.target.value)} />
            {sections && <span className="cv-help cv-help-count">{t('help.found', { count: found.length })}</span>}
            <button type="button" className="cv-btn cv-btn-small" data-action="welcome-again"
              onClick={() => useStore.getState().showWelcome()}>
              {t('welcome.showAgain')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" data-action="tour-again"
              onClick={() => useStore.getState().showGuideAgain()}>
              {t('tour.showAgain')}
            </button>
            <ReleaseNotesButton className="cv-btn cv-btn-small" />
            <ProblemReportButton className="cv-btn cv-btn-small" />
            <OpenLogFolderButton className="cv-btn cv-btn-small" />
            <DiagnosticBundleButton className="cv-btn cv-btn-small" />
          </div>
        )}
      />

      <div className="cv-helpscreen-body">
        <nav className="cv-help-nav" aria-label={t('help.contents')}>
          {found.map((s) => (
            <button key={s.id} type="button"
              className={`cv-help-navitem${shown?.id === s.id ? ' is-active' : ''}`}
              aria-current={shown?.id === s.id} onClick={() => setAt(s.id)}>
              {s.title}
            </button>
          ))}
          {sections && found.length === 0 && <p className="cv-help">{t('help.noMatch')}</p>}
        </nav>

        <article className="cv-help-body">
          {!sections ? (
            <p className="cv-help" data-hint="help-loading">
              {failed ? t('help.loadFailed', { reason: failed }) : t('help.loading')}
            </p>
          ) : shown ? (
            <>
              <h2 className="cv-help-h2">{shown.title}</h2>
              <Blocks blocks={shown.blocks} />
            </>
          ) : (
            <p className="cv-help">{t('help.noMatch')}</p>
          )}
        </article>
      </div>
    </div>
  );
}
