import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type ManagerConnection } from '../lib/ipc';
import { useStore } from '../state/store';
import { IconButton } from './chromeIcons';
import { useSettingsSection } from './settingsSection';

type Kind = ManagerConnection['kind'];

/** Cisco's regional API hosts for the cloud-delivered FMC, by region. Rust
 *  holds the same list and refuses any other host. */
const CDFMC_REGIONS: { region: string; host: string }[] = [
  { region: 'us', host: 'api.us.security.cisco.com' },
  { region: 'eu', host: 'api.eu.security.cisco.com' },
  { region: 'apj', host: 'api.apj.security.cisco.com' },
  { region: 'au', host: 'api.au.security.cisco.com' },
  { region: 'in', host: 'api.in.security.cisco.com' },
  { region: 'uae', host: 'api.uae.security.cisco.com' },
];

/** A help button that shows, beside its field, how to make what the field needs. */
function HowTo({ id, text }: { id: string; text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <IconButton icon="help" label={t('managers.howTo')} pressed={open} region={`managers-howto-${id}`}
        onClick={() => setOpen((o) => !o)} />
      {open && (
        <ol className="cv-help cv-settings-under" data-hint={`managers-howto-${id}`}>
          {text.split('\n').map((line) => <li key={line}>{line}</li>)}
        </ol>
      )}
    </>
  );
}

/**
 * The FMCs, cloud-delivered FMCs and ISE nodes this application reads
 * from, on the application's Settings page: one connection serves every
 * project. The password or token goes to Rust, sealed under the vault's
 * key; the page is never given it back.
 */
export function ManagerSettings() {
  const section = useSettingsSection();
  const vaultRevision = useStore((s) => s.vaultRevision);
  const [list, setList] = useState<ManagerConnection[]>([]);
  const [editing, setEditing] = useState<ManagerConnection | null>(null);
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<Kind>('fmc');
  const [label, setLabel] = useState('');
  const [host, setHost] = useState('');
  const [username, setUsername] = useState('');
  const [secret, setSecret] = useState('');
  const [problem, setProblem] = useState('');
  const [note, setNote] = useState('');

  const reload = useCallback(() => {
    ipc.managerConnections().then(setList).catch((e: unknown) => setProblem(String(e)));
  }, []);
  useEffect(() => {
    reload();
  }, [reload, vaultRevision]);

  const reset = () => {
    setAdding(false);
    setEditing(null);
    setKind('fmc');
    setLabel('');
    setHost('');
    setUsername('');
    setSecret('');
  };

  const edit = (c: ManagerConnection) => {
    setEditing(c);
    setAdding(true);
    setKind(c.kind);
    setLabel(c.label);
    setHost(c.host);
    setUsername(c.username);
    setSecret('');
    setProblem('');
    setNote('');
  };

  const save = () => {
    setProblem('');
    setNote('');
    ipc
      .managerConnectionSave({
        ...(editing ? { id: editing.id } : {}),
        kind,
        label: label.trim(),
        host: kind === 'cdfmc' ? host || CDFMC_REGIONS[0]!.host : host.trim(),
        username: kind === 'cdfmc' ? '' : username.trim(),
        secret: secret || undefined,
      })
      .then(() => {
        setNote(t('managers.saved'));
        reset();
        reload();
      })
      .catch((e: unknown) => setProblem(String(e)));
  };

  const remove = (c: ManagerConnection) => {
    ipc.managerConnectionDelete(c.id).then(reload).catch((e: unknown) => setProblem(String(e)));
  };
  const forgetPin = (c: ManagerConnection) => {
    ipc.managerConnectionForgetPin(c.id).then(() => { setNote(t('managers.pinForgotten', { name: c.label })); reload(); }).catch((e: unknown) => setProblem(String(e)));
  };

  if (!isDesktop) return null;
  const kindName = (k: Kind) => t(k === 'fmc' ? 'managers.kindFmc' : k === 'cdfmc' ? 'managers.kindCdfmc' : 'managers.kindIse');
  const howTo = kind === 'fmc' ? t('managers.howToFmc') : kind === 'cdfmc' ? t('managers.howToCdfmc') : t('managers.howToIse');
  const canSave = !!label.trim() && (editing ? true : !!secret) && (kind === 'cdfmc' || (!!host.trim() && !!username.trim()));

  return (
    <section {...section('managers')} className="cv-settings-block" data-region="managers">
      <h2>{t('managers.title')}</h2>
      <p className="cv-help">{t('managers.lead')}</p>
      {problem && <p className="cv-error" role="alert">{problem}</p>}
      {note && <p className="cv-help" role="status">{note}</p>}
      {list.length === 0 ? (
        <p className="cv-help">{t('managers.none')}</p>
      ) : (
        <table className="cv-table" data-region="managers-list">
          <thead>
            <tr><th>{t('managers.name')}</th><th>{t('managers.kind')}</th><th>{t('managers.host')}</th><th>{t('managers.user')}</th><th>{t('managers.certificate')}</th><th /></tr>
          </thead>
          <tbody>
            {list.map((c) => (
              <tr key={c.id}>
                <td>{c.label}</td>
                <td>{kindName(c.kind)}</td>
                <td>{c.host}</td>
                <td>{c.username}</td>
                <td>{c.pinned ? t('managers.pinned') : t('managers.notPinned')}</td>
                <td>
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => edit(c)}>{t('managers.edit')}</button>
                  {c.pinned && <button type="button" className="cv-btn cv-btn-small" title={t('managers.forgetPinHint')} onClick={() => forgetPin(c)}>{t('managers.forgetPin')}</button>}
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => remove(c)}>{t('managers.delete')}</button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {!adding ? (
        <button type="button" className="cv-btn" data-action="managers-add" onClick={() => { reset(); setAdding(true); setProblem(''); setNote(''); }}>{t('managers.add')}</button>
      ) : (
        <div className="cv-settings-form" data-region="managers-form">
          <label className="cv-field cv-field-narrow">
            <span>{t('managers.kind')}</span>
            <select className="cv-input" value={kind} onChange={(e) => { const k = e.target.value as Kind; setKind(k); setHost(k === 'cdfmc' ? CDFMC_REGIONS[0]!.host : ''); }}>
              <option value="fmc">{t('managers.kindFmc')}</option>
              <option value="cdfmc">{t('managers.kindCdfmc')}</option>
              <option value="ise">{t('managers.kindIse')}</option>
            </select>
          </label>
          <HowTo id={kind} text={howTo} />
          <label className="cv-field cv-field-narrow">
            <span>{t('managers.name')}</span>
            <input className="cv-input" value={label} onChange={(e) => setLabel(e.target.value)} />
          </label>
          {kind === 'cdfmc' ? (
            <label className="cv-field cv-field-narrow">
              <span>{t('managers.region')}</span>
              <select className="cv-input" value={host || CDFMC_REGIONS[0]!.host} onChange={(e) => setHost(e.target.value)}>
                {CDFMC_REGIONS.map((r) => <option key={r.host} value={r.host}>{`${r.region.toUpperCase()} (${r.host})`}</option>)}
              </select>
            </label>
          ) : (
            <label className="cv-field cv-field-narrow" title={kind === 'ise' ? t('managers.iseHostHint') : t('managers.fmcHostHint')}>
              <span>{t('managers.host')}</span>
              <input className="cv-input" value={host} autoComplete="off" onChange={(e) => setHost(e.target.value)} />
            </label>
          )}
          {kind !== 'cdfmc' && (
            <label className="cv-field cv-field-narrow">
              <span>{t('managers.user')}</span>
              <input className="cv-input" value={username} autoComplete="off" onChange={(e) => setUsername(e.target.value)} />
            </label>
          )}
          <label className="cv-field cv-field-narrow">
            <span>{kind === 'cdfmc' ? t('managers.token') : t('managers.password')}</span>
            <input className="cv-input" type="password" value={secret} autoComplete="off"
              placeholder={editing ? t('managers.keepSecret') : ''} onChange={(e) => setSecret(e.target.value)} />
          </label>
          <button type="button" className="cv-btn cv-btn-start" data-action="managers-save" disabled={!canSave} onClick={save}>{t('managers.save')}</button>
          <button type="button" className="cv-btn" onClick={reset}>{t('managers.cancel')}</button>
        </div>
      )}
    </section>
  );
}
