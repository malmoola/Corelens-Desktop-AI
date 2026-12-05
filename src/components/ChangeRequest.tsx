import { t } from '../i18n';
import type { Change, ChangeRequestEdit } from '../lib/ipc';

/**
 * The ticket, class and window a change board asks for.
 *
 * A proposer may give them; they are shown as given by it until the
 * engineer edits them or ticks that they are right. They are kept with the
 * decision and in the change record, and nothing else reads them: a
 * standard or an emergency change is approved per device, and a High device
 * still needs its name typed, exactly as any other change.
 */
export function startingRequest(change: Change): ChangeRequestEdit {
  const r = change.request;
  return { ticket: r?.ticket ?? '', changeType: r?.changeType ?? '', window: r?.window ?? '', confirmed: false };
}

/** Whether the engineer has changed or confirmed anything. */
export function requestTouched(change: Change, edit: ChangeRequestEdit): boolean {
  const start = startingRequest(change);
  return edit.confirmed || edit.ticket !== start.ticket || edit.changeType !== start.changeType || edit.window !== start.window;
}

export function ChangeRequestFields({ change, edit, onEdit }: { change: Change; edit: ChangeRequestEdit; onEdit: (e: ChangeRequestEdit) => void }) {
  const given = change.request;
  const asGiven = !requestTouched(change, edit) && (given?.ticket || given?.changeType || given?.window);
  return (
    <fieldset className="cv-change-request" data-region="change-request">
      <legend>{t('changes.request.title')}</legend>
      <p className="cv-help" data-hint="change-request-by">
        {asGiven ? t('changes.request.asGiven', { proposer: change.proposer }) : t('changes.request.hint')}
      </p>
      <label className="cv-field">
        <span>{t('changes.request.ticket')}</span>
        <input className="cv-input" data-field="change-ticket" value={edit.ticket} maxLength={120} autoComplete="off" spellCheck={false} onChange={(e) => onEdit({ ...edit, ticket: e.target.value })} />
      </label>
      <label className="cv-field">
        <span>{t('changes.request.type')}</span>
        <select className="cv-input" data-field="change-class" value={edit.changeType} onChange={(e) => onEdit({ ...edit, changeType: e.target.value as ChangeRequestEdit['changeType'] })}>
          <option value="">{t('changes.request.type.none')}</option>
          <option value="standard">{t('changes.request.type.standard')}</option>
          <option value="normal">{t('changes.request.type.normal')}</option>
          <option value="emergency">{t('changes.request.type.emergency')}</option>
        </select>
      </label>
      <label className="cv-field">
        <span>{t('changes.request.window')}</span>
        <input className="cv-input" data-field="change-window" value={edit.window} maxLength={200} autoComplete="off" spellCheck={false} onChange={(e) => onEdit({ ...edit, window: e.target.value })} />
      </label>
      <label className="cv-check">
        <input type="checkbox" data-field="change-request-confirmed" checked={edit.confirmed} onChange={(e) => onEdit({ ...edit, confirmed: e.target.checked })} />
        <span>{t('changes.request.confirm')}</span>
      </label>
      <p className="cv-help">{t('changes.request.noEffect')}</p>
    </fieldset>
  );
}

/** What a decided change recorded for them, read only. */
export function ChangeRequestShown({ change }: { change: Change }) {
  const r = change.request;
  if (!r || (!r.ticket && !r.changeType && !r.window)) return null;
  return (
    <p className="cv-help" data-hint="change-request-shown">
      {t('changes.request.shown', {
        ticket: r.ticket || '—',
        type: r.changeType ? t(`changes.request.type.${r.changeType}`) : '—',
        window: r.window || '—',
        by: r.by === 'engineer' ? t('changes.request.byEngineer') : t('changes.request.byProposer'),
      })}
    </p>
  );
}
