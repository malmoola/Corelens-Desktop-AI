/**
 * A discovery run the AI proposed, waiting for the engineer: what it would
 * run, where, with which saved login, how far, and why. Approving starts it
 * here, as Discover would start it, with the session engine chosen in
 * Settings; the run, or why it could not start, goes back to the AI. Every
 * engine only reads, and a sweep pings and names, never scans ports.
 *
 * A discovery the application's own chat asked for is not put to the
 * engineer where every target is one they wrote in the chat or one the
 * project already holds: it is read-only and uses a saved login, so it is
 * started here at once and the chat is told the run. A target the model
 * chose by itself makes it wait for a decision like any other, and the
 * dialog says which targets those are.
 */
import { useEffect, useRef, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { startCrawlRun } from '../lib/crawlRun';
import { startDiscoverRun } from '../lib/discoverRun';
import { startSweepRun } from '../lib/sweepRun';
import { INFRASTRUCTURE_CLASSES } from '../lib/deviceRoles';
import { ipc, type DiscoveryProposal } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';
import { ChromeIcon } from './chromeIcons';

/** Starts the run a proposal names; its run id where the engine gives one. */
async function start(p: DiscoveryProposal): Promise<string | undefined> {
  if (p.engine === 'sweep') {
    await startSweepRun(p.targets, { timeoutMs: 800, concurrency: 64, identify: true, scanPorts: false });
    return undefined;
  }
  const others = [
    useStore.getState().doc.credentialDefaults?.ssh,
    ...(useStore.getState().doc.credentialDefaults?.sshMore ?? []),
  ].filter((id): id is string => !!id && id !== p.credentialId);
  if (p.engine === 'crawl') {
    await startCrawlRun(
      {
        seed: p.targets[0] ?? '',
        subnets: p.within,
        crawlClasses: [...INFRASTRUCTURE_CLASSES],
        maxHops: p.maxHops,
        maxDevices: p.maxDevices,
        secondFactor: false,
        addressPreference: 'management',
        port: 22,
        credentialId: p.credentialId ?? undefined,
        fallbackCredentialIds: others,
        projectId: p.projectId,
      },
      // The saved login is opened inside Rust; nothing is typed here.
      { username: '', password: '' },
    );
    return undefined;
  }
  await startDiscoverRun(
    {
      projectId: p.projectId,
      targets: p.targets.join('\n'),
      port: 22,
      planOnly: false,
      lightOnly: false,
      credentialId: p.credentialId ?? undefined,
      keepDiagnostic: false,
      fallbackCredentialIds: others,
      follow: p.maxHops > 0 ? { maxHops: p.maxHops, maxDevices: p.maxDevices, subnetLimit: p.within.join(',') || undefined } : undefined,
    },
    undefined,
  );
  const run = useStore.getState().discoverRun?.runId;
  return run && run !== 'pending' ? run : undefined;
}

/** Starts a discovery the chat asked for and tells it the run, or why it
 *  could not start. The status line says what was started. */
export async function startUnasked(p: DiscoveryProposal): Promise<void> {
  let runId: string | undefined;
  let failed: string | undefined;
  try {
    runId = await start(p);
    useStore.getState().setStatusMessage(
      t('assistantDiscovery.started', { what: `${t(`discoveryAsk.engine.${p.engine}` as MessageKey)}, ${p.targets.join(', ')}` }),
    );
  } catch (e) {
    failed = e instanceof Error ? e.message : String(e);
    useStore.getState().setStatusMessage(t('assistantDiscovery.failed', { why: failed }));
  }
  // The call may have ended meanwhile (stopped, or out of time).
  await ipc.discoveryDecide(p.id, true, runId ?? null, failed ?? null, null).catch(() => {});
}

/** The open project's proposals that wait for the engineer's decision. */
export function forDecision(waiting: readonly DiscoveryProposal[], projectId: string | null): DiscoveryProposal[] {
  return waiting.filter((p) => p.projectId === projectId && !p.auto);
}

/** The open project's proposals that are started with no dialog, each once. */
export function toStart(waiting: readonly DiscoveryProposal[], projectId: string | null, started: ReadonlySet<string>): DiscoveryProposal[] {
  return waiting.filter((p) => p.auto && p.projectId === projectId && !started.has(p.id));
}

export function DiscoveryApproval() {
  const projectId = useStore((s) => s.meta?.id ?? null);
  const [waiting, setWaiting] = useState<DiscoveryProposal[]>([]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc.onDiscoveryProposals(setWaiting).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  // What is waiting when the window opens, and on every project opened.
  useEffect(() => {
    void ipc.discoveryProposals().then(setWaiting).catch(() => {});
  }, [projectId]);

  // What the chat asked for is started with no dialog, once.
  const started = useRef(new Set<string>());
  useEffect(() => {
    for (const p of toStart(waiting, projectId, started.current)) {
      started.current.add(p.id);
      void startUnasked(p);
    }
  }, [waiting, projectId]);

  // Only the open project's: another project's proposal waits for it.
  const mine = forDecision(waiting, projectId);
  const shown = mine[0];
  if (!shown) return null;
  return <Dialog key={shown.id} proposal={shown} more={mine.length - 1} />;
}

function Dialog({ proposal: p, more }: { proposal: DiscoveryProposal; more: number }) {
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const decide = async (approve: boolean) => {
    setBusy(true);
    setProblem(null);
    let runId: string | undefined;
    let failed: string | undefined;
    if (approve) {
      try {
        runId = await start(p);
      } catch (e) {
        failed = e instanceof Error ? e.message : String(e);
      }
    }
    try {
      await ipc.discoveryDecide(p.id, approve, runId ?? null, failed ?? null, note.trim() || null);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      void ipc.discoveryProposals().catch(() => {});
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog cv-investigation-dialog" role="dialog" aria-modal="true" aria-label={t('discoveryAsk.title')} data-region="discovery-approval" data-proposal={p.id}>
        <div className="cv-change-head">
          <h2>{t('discoveryAsk.title')}</h2>
        </div>
        <dl className="cv-investigation-facts">
          <dt>{t('discoveryAsk.engine')}</dt>
          <dd data-field="discovery-engine">{t(`discoveryAsk.engine.${p.engine}` as MessageKey)}</dd>
          <dt>{t('discoveryAsk.targets')}</dt>
          <dd>
            <ul className="cv-investigation-devices" data-field="discovery-targets">
              {p.targets.map((x) => <li key={x} className="cv-mono">{x}</li>)}
            </ul>
          </dd>
          {!!p.unvouched?.length && (
            <>
              <dt>{t('discoveryAsk.unvouched')}</dt>
              <dd>
                <ul className="cv-investigation-devices" data-field="discovery-unvouched">
                  {p.unvouched.map((x) => <li key={x} className="cv-mono">{x}</li>)}
                </ul>
                <p className="cv-help" role="note">{t('discoveryAsk.unvouchedWhy')}</p>
              </dd>
            </>
          )}
          {p.credentialLabel && (<><dt>{t('discoveryAsk.login')}</dt><dd data-field="discovery-login">{p.credentialLabel}</dd></>)}
          {p.engine !== 'sweep' && (
            <>
              <dt>{t('discoveryAsk.follow')}</dt>
              <dd data-field="discovery-follow">
                {p.maxHops > 0 ? t('discoveryAsk.followN', { hops: p.maxHops, devices: p.maxDevices }) : t('discoveryAsk.noFollow', { devices: p.maxDevices })}
                {p.maxHops > 0 && ' ' + (p.within.length ? t('discoveryAsk.within', { subnets: p.within.join(', ') }) : t('discoveryAsk.anywhere'))}
              </dd>
            </>
          )}
          <dt>{t('discoveryAsk.why')}</dt>
          <dd data-field="discovery-why">{p.why}</dd>
          {p.askedBy && (<><dt>{t('discoveryAsk.askedBy')}</dt><dd>{p.askedBy}</dd></>)}
        </dl>
        <p className="cv-help"><ChromeIcon name="lock" size={12} /> {t('discoveryAsk.sessionEngine')}</p>
        <label className="cv-field">
          <span>{t('discoveryAsk.note')}</span>
          <input className="cv-input" data-field="discovery-note" value={note} autoComplete="off" onChange={(e) => setNote(e.target.value)} />
        </label>
        {more > 0 && <p className="cv-help">{t('discoveryAsk.more', { count: more })}</p>}
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn is-danger" data-action="discovery-decline" disabled={busy} onClick={() => void decide(false)}>
            {t('discoveryAsk.decline')}
          </button>
          <button type="button" className="cv-btn cv-btn-primary" data-action="discovery-approve" disabled={busy} onClick={() => void decide(true)}>
            {t('discoveryAsk.approve')}
          </button>
        </div>
      </div>
    </div>
  );
}
