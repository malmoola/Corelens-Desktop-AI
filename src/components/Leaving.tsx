import { t } from '../i18n';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';

/**
 * The window while it saves what is not saved and goes: nothing more can be
 * drawn or typed, since no save would have it. What it is doing is said only
 * when it takes long enough to read.
 */
export function Leaving() {
  const leaving = useStore((s) => s.leaving);
  if (!leaving) return null;
  return (
    <div className="cv-modal-backdrop cv-leaving" role="presentation" data-region="leaving">
      <div ref={keepKeyboardIn} className="cv-leaving-said" role="status" tabIndex={-1}>{t(leaving === 'installing' ? 'leaving.installing' : 'leaving.saving')}</div>
    </div>
  );
}
