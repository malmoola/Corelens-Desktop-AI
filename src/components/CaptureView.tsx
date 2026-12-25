import { useEffect, useRef } from 'react';

import { describeCapture } from '../lib/fileNames';
import { t } from '../i18n';
import { useStore } from '../state/store';

/**
 * One capture read in the app, numbered, with the line that sent someone
 * there brought into view. The search's results open it at the line found;
 * a device's list of captures opens it at the top.
 */
export function CaptureView({
  device,
  file,
  text,
  line,
  onClose,
}: {
  device: string;
  file: string;
  /** `null` while it is being read. */
  text: string | null;
  line: number | null;
  onClose: () => void;
}) {
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const hitRef = useRef<HTMLSpanElement>(null);
  // The line that was asked for, brought into view once the text is there.
  useEffect(() => {
    if (text !== null) hitRef.current?.scrollIntoView?.({ block: 'center' });
  }, [text]);
  return (
    <div className="cv-capture-view" data-region="capture-view">
      <div className="cv-capture-view-head">
        <strong>{device}</strong>
        <span className="cv-muted">{describeCapture(file, timeFormat)}</span>
        <button type="button" className="cv-btn cv-btn-small" data-action="close-capture" onClick={onClose}>
          {t('configSearch.close')}
        </button>
      </div>
      {text === null ? (
        <p className="cv-help">{t('configSearch.reading')}</p>
      ) : (
        <pre className="cv-capture-view-body" tabIndex={0} aria-label={t('configSearch.captureText', { device })}>
          {text.split('\n').map((l, i) => {
            const n = i + 1;
            const hit = n === line;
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
  );
}
