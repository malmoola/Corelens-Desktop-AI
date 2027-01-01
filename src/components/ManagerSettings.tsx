import { useTimes } from './useTimes';
import { Fragment, useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type ManagerConnection, type ManagerConnectionTest } from '../lib/ipc';
import { useStore } from '../state/store';
import { IconButton } from './chromeIcons';
import { useSectionShown, useSettingsSection } from './settingsSection';
import { confirmInApp } from '../lib/ask';
import { problemText } from '../lib/problem';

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
 * What a connection test found, under its connection: reachable or where it
 * failed, the certificate and whether it is the one kept, and the sign-in.
 * A new or changed certificate is offered for trust; nothing has been sent
 * with the login until it is.
 */
function TestResult({ r, busy, onTrust }: { r: ManagerConnectionTest; busy: boolean; onTrust: (fingerprint: string) => void }) {
  const times = useTimes();
  const cert = r.certificate;
  return (
    <div className="cv-help" data-hint="managers-test">
      <div data-hint="managers-test-when">{t('managers.testedAt', { when: times.when(r.testedMs) })}</div>
      {r.reachable ? (
        <div data-hint="managers-test-reach">{t('managers.reachable')}</div>
      ) : (
        <div className="cv-error" role="alert" data-hint="managers-test-reach">
          {t('managers.unreachable', { stage: t(`managers.stage.${r.failedAt ?? 'tcp'}`), why: r.reachMessage ?? '' })}
        </div>
      )}
      {cert && (
        <ul data-hint="managers-test-cert">
          {cert.subject && <li>{t('managers.certSubject', { value: cert.subject })}</li>}
          {cert.issuer && <li>{t('managers.certIssuer', { value: cert.issuer })}</li>}
          {cert.validUntil && <li className={cert.expired ? 'cv-warn' : undefined}>{t(cert.expired ? 'managers.certExpired' : 'managers.certValidUntil', { when: cert.validUntil })}</li>}
          {r.certificateState === 'changed' ? (
            <>
              <li className="cv-mono">{t('managers.certWas', { fingerprint: r.keptFingerprint ?? '' })}</li>
              <li className="cv-mono">{t('managers.certNow', { fingerprint: cert.fingerprint })}</li>
            </>
          ) : (
            <li className="cv-mono">{t('managers.certFingerprint', { fingerprint: cert.fingerprint })}</li>
          )}
        </ul>
      )}
      {r.certificateState === 'kept' && <div>{t('managers.certKept')}</div>}
      {r.certificateState === 'public' && <div>{t('managers.certPublic')}</div>}
      {r.certificateState === 'trusted' && <div>{t('managers.certTrusted')}</div>}
      {r.needsTrust && cert && (
        <div className={r.certificateState === 'changed' ? 'cv-warn' : undefined} role={r.certificateState === 'changed' ? 'alert' : undefined} data-hint="managers-test-trust">
          <p>{t(r.certificateState === 'changed' ? 'managers.certChanged' : 'managers.certNew')}</p>
          {r.notes.map((n) => <p key={n}>{n}</p>)}
          <button type="button" className="cv-btn cv-btn-small" data-action="managers-trust" title={t('managers.trustHint')} disabled={busy}
            onClick={() => onTrust(cert.fingerprint)}>{t('managers.trust')}</button>
        </div>
      )}
      {r.signedIn === true && <div data-hint="managers-test-signin">{t('managers.signInOk')}</div>}
      {r.signedIn === false && <div className="cv-error" role="alert" data-hint="managers-test-signin">{t('managers.signInRefused', { why: r.signInMessage ?? '' })}</div>}
      {r.signedIn === null && r.signInMessage && <div className="cv-warn" data-hint="managers-test-signin">{t('managers.signInNotDone', { why: r.signInMessage })}</div>}
      {r.version && <div data-hint="managers-test-version">{t('managers.version', { version: r.version })}</div>}
      {r.domains.length > 0 && <div data-hint="managers-test-domains">{t('managers.domains', { list: r.domains.join(', ') })}</div>}
      {r.node && <div data-hint="managers-test-node">{r.node}</div>}
      {!r.needsTrust && r.notes.map((n) => <div key={n}>{n}</div>)}
    </div>
  );
}

/**
 * The FMCs, cloud-delivered FMCs and ISE nodes the open project reads
 * from, in that project's Settings: each customer's own, and no other
 * project's. The password or token goes to Rust, sealed under the vault's
 * key; the page is never given it back. Connections saved before they
 * were a project's are listed apart, to be copied into this project or
 * deleted; none is given to a project by itself.
 */
export function ManagerSettings() {
  const section = useSettingsSection();
  const vaultRevision = useStore((s) => s.vaultRevision);
  const [list, setList] = useState<ManagerConnection[]>([]);
  const [earlier, setEarlier] = useState<ManagerConnection[]>([]);
  const [editing, setEditing] = useState<ManagerConnection | null>(null);
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<Kind>('fmc');
  const [label, setLabel] = useState('');
  const [host, setHost] = useState('');
  const [username, setUsername] = useState('');
  const [secret, setSecret] = useState('');
  const [problem, setProblem] = useState('');
  const [note, setNote] = useState('');
  const [tests, setTests] = useState<Record<string, ManagerConnectionTest>>({});
  const [testing, setTesting] = useState<string | null>(null);

  const reload = useCallback(() => {
    ipc.managerConnections().then(setList).catch((e: unknown) => setProblem(problemText(e)));
    ipc.managerConnectionsBefore().then(setEarlier).catch((e: unknown) => setProblem(problemText(e)));
  }, []);
  const shown = useSectionShown('managers');
  useEffect(() => {
    if (shown) reload();
  }, [reload, vaultRevision, shown]);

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
        setNote(t(kind === 'cdfmc' ? 'managers.saved' : 'managers.savedTest'));
        reset();
        reload();
      })
      .catch((e: unknown) => setProblem(problemText(e)));
  };

  const remove = async (c: ManagerConnection) => {
    if (!(await confirmInApp(t('managers.deleteAsk', { name: c.label }), { yes: t('managers.delete'), no: t('ask.keep'), danger: true }))) return;
    ipc.managerConnectionDelete(c.id).then(reload).catch((e: unknown) => setProblem(problemText(e)));
  };
  const copyHere = (c: ManagerConnection) => {
    setProblem('');
    setNote('');
    ipc.managerConnectionAdopt(c.id).then(() => { setNote(t('managers.adopted', { name: c.label })); reload(); }).catch((e: unknown) => setProblem(problemText(e)));
  };
  const removeEarlier = async (c: ManagerConnection) => {
    if (!(await confirmInApp(t('managers.deleteBeforeAsk', { name: c.label }), { yes: t('managers.deleteBefore'), no: t('ask.keep'), danger: true }))) return;
    setProblem('');
    setNote('');
    ipc.managerConnectionDeleteBefore(c.id).then(reload).catch((e: unknown) => setProblem(problemText(e)));
  };
  const forgetPin = async (c: ManagerConnection) => {
    if (!(await confirmInApp(t('managers.forgetPinAsk', { name: c.label }), { yes: t('managers.forgetPin'), no: t('ask.keep'), danger: true }))) return;
    ipc.managerConnectionForgetPin(c.id).then(() => { setNote(t('managers.pinForgotten', { name: c.label })); reload(); }).catch((e: unknown) => setProblem(problemText(e)));
  };
  const test = (c: ManagerConnection, trust?: string) => {
    setProblem('');
    setNote('');
    setTesting(c.id);
    ipc
      .managerConnectionTest(c.id, trust)
      .then((r) => { setTests((all) => ({ ...all, [c.id]: r })); reload(); })
      .catch((e: unknown) => setProblem(problemText(e)))
      .finally(() => setTesting(null));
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
              <Fragment key={c.id}>
                <tr data-id={c.id}>
                  <td>{c.label}</td>
                  <td>{kindName(c.kind)}</td>
                  <td>{c.host}</td>
                  <td>{c.username}</td>
                  <td>{c.kind === 'cdfmc' ? t('managers.publicCert') : c.pinned ? t('managers.pinned') : t('managers.notPinned')}</td>
                  <td>
                    <button type="button" className="cv-btn cv-btn-small" data-action="managers-test" title={t('managers.testHint')}
                      disabled={testing !== null} onClick={() => test(c)}>{testing === c.id ? t('managers.testing') : t('managers.test')}</button>
                    <button type="button" className="cv-btn cv-btn-small" onClick={() => edit(c)}>{t('managers.edit')}</button>
                    {c.pinned && c.kind !== 'cdfmc' && <button type="button" className="cv-btn cv-btn-small" title={t('managers.forgetPinHint')} onClick={() => void forgetPin(c)}>{t('managers.forgetPin')}</button>}
                    <button type="button" className="cv-btn cv-btn-small" onClick={() => void remove(c)}>{t('managers.delete')}</button>
                  </td>
                </tr>
                {tests[c.id] && (
                  <tr data-region="managers-test-result" data-id={c.id}>
                    <td colSpan={6}>
                      <TestResult r={tests[c.id]!} busy={testing !== null} onTrust={(fp) => test(c, fp)} />
                    </td>
                  </tr>
                )}
              </Fragment>
            ))}
          </tbody>
        </table>
      )}
      {earlier.length > 0 && (
        <div data-region="managers-before">
          <h3>{t('managers.beforeTitle')}</h3>
          <p className="cv-help">{t('managers.beforeLead')}</p>
          <table className="cv-table">
            <thead>
              <tr><th>{t('managers.name')}</th><th>{t('managers.kind')}</th><th>{t('managers.host')}</th><th>{t('managers.user')}</th><th>{t('managers.certificate')}</th><th /></tr>
            </thead>
            <tbody>
              {earlier.map((c) => (
                <tr key={c.id} data-id={c.id}>
                  <td>{c.label}</td>
                  <td>{kindName(c.kind)}</td>
                  <td>{c.host}</td>
                  <td>{c.username}</td>
                  <td>{c.pinned ? t('managers.pinned') : t('managers.notPinned')}</td>
                  <td>
                    <button type="button" className="cv-btn cv-btn-small" data-action="managers-use-here" title={t('managers.useHereHint')}
                      onClick={() => copyHere(c)}>{t('managers.useHere')}</button>
                    <button type="button" className="cv-btn cv-btn-small" data-action="managers-delete-before" title={t('managers.deleteBeforeHint')}
                      onClick={() => void removeEarlier(c)}>{t('managers.deleteBefore')}</button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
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
          <div className="cv-settings-form-actions">
            <button type="button" className="cv-btn cv-btn-start" data-action="managers-save" disabled={!canSave} onClick={save}>{t('managers.save')}</button>
            <button type="button" className="cv-btn" onClick={reset}>{t('managers.cancel')}</button>
          </div>
        </div>
      )}
    </section>
  );
}
