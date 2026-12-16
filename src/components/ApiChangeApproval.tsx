import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type ApiChange, type ApiStep, type ApiTouches } from '../lib/ipc';
import { saveExport, slug } from '../lib/exports';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';

/**
 * Where a change through a vendor's API (the Meraki Dashboard, an FMC, a
 * cloud-delivered FMC) is decided: approved with the name of what it
 * touches typed, downloaded as a document for an administrator to carry
 * out by hand, or denied. A proposal that arrives opens it, as does Open
 * on a fix plan's step. Once approved it follows the change: the state
 * read before, each call, the deployment on an FMC, the read-back; and
 * offers Roll back while what was read before can be put back.
 */
export function ApiChangeApproval() {
  const asked = useStore((s) => s.approvalOpen);
  const openApproval = useStore((s) => s.openApproval);
  const [changes, setChanges] = useState<Record<string, ApiChange>>({});
  const [shown, setShown] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(() => new Set());

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    const apply = (c: ApiChange) => setChanges((all) => ({ ...all, [c.id]: c }));
    void ipc.apiChangeList(50).then((all) => all.forEach(apply)).catch(() => undefined);
    void ipc.onApiChange(apply).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  const toOpen = Object.values(changes)
    .filter((c) => c.status === 'pending' && !dismissed.has(c.id))
    .sort((a, b) => a.createdMs - b.createdMs)[0]?.id ?? null;
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    if (asked && asked.startsWith('api-')) setShown(asked);
    else if (!shown && toOpen) setShown(toOpen);
  }, [asked, toOpen, shown]);

  const change = shown ? changes[shown] : undefined;
  if (!change) return null;
  const close = () => {
    setDismissed(new Set([...dismissed, change.id]));
    setShown(null);
    if (asked === change.id) openApproval(null);
  };
  const update = (c: ApiChange) => setChanges((all) => ({ ...all, [c.id]: c }));
  return <Dialog key={change.id} change={change} onClose={close} onUpdate={update} />;
}

/** The name the engineer types: as Rust's `confirm_name` gives it. */
export function confirmName(c: ApiChange): string {
  const tc = c.proposal.touches;
  const named = [tc.name, tc.object, tc.device, tc.network, tc.organization].find((s) => s && s.trim());
  return named ? named.trim() : c.id;
}

/** The organisation, network, device and object a change touches, each
 *  as a line a person reads; the ones not given are left out. */
export function whereOf(tc: ApiTouches): string[] {
  const out: string[] = [];
  if (tc.organization?.trim()) out.push(t('apiChange.where.organization', { name: tc.organization.trim() }));
  if (tc.network?.trim()) out.push(t('apiChange.where.network', { name: tc.network.trim() }));
  if (tc.device?.trim()) out.push(t('apiChange.where.device', { name: tc.device.trim() }));
  if (tc.object?.trim()) out.push(t('apiChange.where.object', { name: tc.object.trim() }));
  return out;
}

function show(v: unknown): string {
  if (v === undefined) return '—';
  return typeof v === 'string' ? v : JSON.stringify(v);
}

/** A step's body as lines a person reads: each field it sets, with what was read before it where that is known. */
export function bodyLines(step: ApiStep, before: unknown): string[] {
  if (step.method === 'DELETE') return [t('apiChange.deletes')];
  const body = step.body;
  if (!body || typeof body !== 'object' || Array.isArray(body)) return [show(body)];
  const was = before && typeof before === 'object' && !Array.isArray(before) ? (before as Record<string, unknown>) : null;
  return Object.entries(body as Record<string, unknown>).map(([k, v]) =>
    was ? t('apiChange.fieldChange', { name: k, before: show(was[k]), after: show(v) }) : t('apiChange.fieldSet', { name: k, after: show(v) }),
  );
}

function rollbackOf(step: ApiStep): string {
  if (step.method === 'PUT') return t('apiChange.undoPut', { path: step.path });
  if (step.method === 'POST') return t('apiChange.undoPost', { path: step.path });
  return t('apiChange.undoDelete', { path: step.path });
}

function Dialog({ change, onClose, onUpdate }: { change: ApiChange; onClose: () => void; onUpdate: (c: ApiChange) => void }) {
  const [typed, setTyped] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const p = change.proposal;
  const name = confirmName(change);
  const pending = change.status === 'pending';
  const canRollBack = change.applied > 0 && ['verified', 'rollbackFailed', 'interrupted'].includes(change.status);
  const typedOk = typed.trim() === name;
  // Where the change lands, beyond the one name typed: the organisation
  // and network on the Dashboard, the device or object on an FMC.
  const where = whereOf(p.touches);

  const act = async (what: () => Promise<ApiChange>) => {
    setBusy(true);
    setProblem(null);
    try {
      onUpdate(await what());
      setTyped('');
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const download = async (format: 'md' | 'pdf') => {
    setBusy(true);
    setProblem(null);
    try {
      const bytes = await ipc.proposalDownload(change.id, format);
      await saveExport(`${slug(projectName)}-proposal-${change.id}.${format}`, bytes, format === 'md' ? 'text/markdown' : 'application/pdf');
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog" role="dialog" aria-modal="true" aria-label={t('apiChange.title')} data-region="api-change-approval" data-change={change.id} data-status={change.status}>
        <div className="cv-change-head">
          <h2>{t('apiChange.title')}</h2>
        </div>
        <p className="cv-change-reason" data-field="api-change-title"><strong>{p.title}</strong></p>
        <p className="cv-change-reason" data-field="api-change-why"><strong>{t('changes.reason')}</strong> {p.why}</p>
        <p className="cv-help">{t('apiChange.from', { proposer: change.proposer, id: change.id })}</p>
        <p className="cv-help" data-hint="api-change-target">{t(`apiChange.target.${p.target}`)}{p.host ? ` · ${p.host}` : ''} · {t('apiChange.touches', { name })}</p>
        {where.length > 0 && <p className="cv-help" data-hint="api-change-where">{where.join(' · ')}</p>}
        {!pending && <p className={`cv-change-status is-${change.status}`} data-hint="api-change-status">{t(`apiChange.status.${change.status}`)}{change.note ? ` — ${change.note}` : ''}</p>}
        {change.downloads.length > 0 && <p className="cv-help" data-hint="api-change-downloaded">{t('apiChange.downloaded', { count: change.downloads.length })}</p>}

        {p.evidence.length > 0 && (
          <details open>
            <summary>{t('apiChange.evidence')}</summary>
            <ul>{p.evidence.map((e, i) => <li key={i}>{e}</li>)}</ul>
          </details>
        )}
        {(p.risk || p.blastRadius) && (
          <p data-hint="api-change-risk">
            {p.risk && <><em>{t('apiChange.risk')}</em> {p.risk} </>}
            {p.blastRadius && <><em>{t('apiChange.reaches')}</em> {p.blastRadius}</>}
          </p>
        )}
        {p.settings.length > 0 && (
          <table className="cv-table" data-region="api-change-settings">
            <thead><tr><th>{t('apiChange.setting')}</th><th>{t('apiChange.before')}</th><th>{t('apiChange.after')}</th></tr></thead>
            <tbody>{p.settings.map((s, i) => <tr key={i}><td>{s.name}</td><td>{s.before}</td><td>{s.after}</td></tr>)}</tbody>
          </table>
        )}

        <h3>{t('apiChange.steps')}</h3>
        <ol className="cv-api-steps" data-region="api-change-steps">
          {p.steps.map((s, i) => (
            <li key={i} data-step={i}>
              <code>{s.method} {s.path}</code>{s.what ? ` — ${s.what}` : ''}
              <pre className="cv-mono">{bodyLines(s, change.before.find((b) => b.step === i)?.body).join('\n')}</pre>
            </li>
          ))}
        </ol>
        {(p.target === 'fmc' || p.target === 'cdfmc') && (
          <p data-hint="api-change-deploy">
            <em>{t('apiChange.deploy')}</em> {p.deployTo.length > 0 ? p.deployTo.map((d) => d.name).join(', ') : t('apiChange.deployNone')}
          </p>
        )}
        <details>
          <summary>{t('apiChange.rollback')}</summary>
          <ul>{[...p.steps].reverse().map((s, i) => <li key={i}>{rollbackOf(s)}</li>)}</ul>
          {p.undoSteps.length > 0 && <><p>{t('apiChange.undoByHand')}</p><ol>{p.undoSteps.map((u, i) => <li key={i}>{u}</li>)}</ol></>}
        </details>
        {p.manualSteps.length > 0 && (
          <details>
            <summary>{t(`apiChange.manual.${p.target}`)}</summary>
            <ol>{p.manualSteps.map((m, i) => <li key={i}>{m}</li>)}</ol>
          </details>
        )}

        {change.exchanges.length > 0 && (
          <details open={!pending}>
            <summary>{t('apiChange.calls')}</summary>
            <ul className="cv-mono" data-region="api-change-calls">
              {change.exchanges.map((x, i) => <li key={i} className={x.ok ? '' : 'is-failed'}>{x.phase} · {x.method} {x.path} · {x.said}</li>)}
            </ul>
          </details>
        )}
        {change.deployment && <p data-hint="api-change-deployment">{change.deployment.said}</p>}
        {change.verification.length > 0 && (
          <ul data-region="api-change-verification">
            {change.verification.map((v, i) => <li key={i} className={v.ok ? '' : 'is-failed'}>{v.path}{v.pointer}: {show(v.found)} {v.ok ? '=' : '≠'} {show(v.expected)}</li>)}
          </ul>
        )}

        {(pending || canRollBack) && (
          <label className="cv-field">
            <span>{t(pending ? 'apiChange.typeToApprove' : 'apiChange.typeToRollBack', { name })}</span>
            <input type="text" value={typed} data-field="api-change-typed" autoComplete="off" spellCheck={false} onChange={(e) => setTyped(e.target.value)} />
          </label>
        )}
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="api-change-download-md" disabled={busy} title={t('apiChange.downloadHint')} onClick={() => void download('md')}>
            {t('apiChange.downloadMd')}
          </button>
          <button type="button" className="cv-btn" data-action="api-change-download-pdf" disabled={busy} title={t('apiChange.downloadHint')} onClick={() => void download('pdf')}>
            {t('apiChange.downloadPdf')}
          </button>
          {pending ? (
            <>
              <button type="button" className="cv-btn is-danger" data-action="api-change-deny" disabled={busy} onClick={() => void act(() => ipc.apiChangeDecide(change.id, false, null, t('changes.deniedNote')))}>
                {t('changes.deny')}
              </button>
              <button type="button" className="cv-btn cv-btn-primary" data-action="api-change-approve" disabled={busy || !typedOk} onClick={() => void act(() => ipc.apiChangeDecide(change.id, true, typed))}>
                {t('changes.approve')}
              </button>
            </>
          ) : (
            <>
              {canRollBack && (
                <button type="button" className="cv-btn is-danger" data-action="api-change-rollback" disabled={busy || !typedOk} onClick={() => void act(() => ipc.apiChangeRollback(change.id, typed))}>
                  {t('apiChange.rollBack')}
                </button>
              )}
              <button type="button" className="cv-btn" data-action="api-change-close" onClick={onClose}>
                {t('changes.close')}
              </button>
            </>
          )}
          {pending && (
            <button type="button" className="cv-btn" data-action="api-change-later" onClick={onClose}>
              {t('apiChange.later')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
