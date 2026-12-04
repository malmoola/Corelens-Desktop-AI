import { t } from '../i18n';
import { ageParts, reachedObjects, unknownsOf } from '../lib/changes';
import type { ChangeBlastRadius, ChangeCited, ChangeTarget, ChangeUnknownReach } from '../lib/ipc';

/** Why a reach cannot be assessed, in words. */
function unknownWhy(u: ChangeUnknownReach | null | undefined): string {
  switch (u?.reason) {
    case 'not_mapped':
      return t('changes.reach.why.not_mapped');
    case 'not_collected':
      return t('changes.reach.why.not_collected', { table: u.table ?? '' });
    case 'not_in_run':
      return t('changes.reach.why.not_in_run');
    case 'no_run':
      return t('changes.reach.why.no_run');
    default:
      return t('changes.reach.why.other');
  }
}

function verdictWords(verdict: string | undefined): string {
  switch (verdict) {
    case 'unchanged':
    case 'changed':
    case 'stops':
      return t(`changes.reach.verdict.${verdict}`);
    default:
      return t('changes.reach.verdict.unknown');
  }
}

function raiseWords(code: string): string {
  switch (code) {
    case 'reachesDevices':
    case 'adjacency':
    case 'fhrpPeer':
    case 'flow':
    case 'unknown':
      return t(`changes.reach.raise.${code}`);
    default:
      return code;
  }
}

function classWords(c: string): string {
  return c === 'low' || c === 'medium' || c === 'high' ? t(`changes.reach.class.${c}`) : c;
}

function when(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { dateStyle: 'short', timeStyle: 'medium' });
}

/**
 * A string read from a device or a diagram: shown in a box of its own and
 * never built into a sentence, so text a device sent cannot read as the
 * application's.
 */
function Quoted({ children }: { children: string }) {
  return (
    <code className="cv-mono cv-quoted" data-origin="device">
      {children}
    </code>
  );
}

function Citation({ cite }: { cite: ChangeCited }) {
  return (
    <span className="cv-help" data-hint="reach-cite">
      {t('changes.reach.readFrom')} <Quoted>{cite.command}</Quoted> {t('changes.reach.citedOn')} <Quoted>{cite.device}</Quoted> {t('changes.reach.citedAt', { time: when(cite.ranMs) })}
    </span>
  );
}

function RunLine({ b }: { b: ChangeBlastRadius }) {
  if (!b.run) return <p className="cv-change-message is-warn" data-hint="reach-run">{t('changes.reach.noRun')}</p>;
  const age = ageParts(b.run.ageMs);
  return (
    <>
      <p className="cv-help" data-hint="reach-run">
        {t('changes.reach.run')} <Quoted>{b.run.id}</Quoted> {t('changes.reach.runFinished', { when: when(b.run.finishedMs) })}
      </p>
      <p className="cv-help" data-hint="reach-age">{t('changes.reach.runAge', { count: age.count, unit: t(`changes.reach.unit.${age.unit}`, { count: age.count }) })}</p>
    </>
  );
}

function Staleness({ b }: { b: ChangeBlastRadius }) {
  const s = b.staleness;
  switch (s.state) {
    case 'stale':
      return <p className="cv-change-message is-warn" data-hint="reach-stale" data-state="stale">{t('changes.reach.stale', { count: s.lines })}</p>;
    case 'current':
      return <p className="cv-help" data-hint="reach-stale" data-state="current">{t('changes.reach.current')}</p>;
    case 'notKept':
      return <p className="cv-change-message is-warn" data-hint="reach-stale" data-state="notKept">{t('changes.reach.notKept')}</p>;
    case 'notInRun':
      return <p className="cv-change-message is-warn" data-hint="reach-stale" data-state="notInRun">{t('changes.reach.notInRun')}</p>;
    default:
      return null;
  }
}

/**
 * What a change reaches, before it is approved: the class it ended in and
 * why, the run it was worked out from and whether that run still describes
 * the device, what each object it touches reaches with the device, command
 * and time each claim was read at, what cannot be assessed (stated, never
 * left out), the devices that will be logged in to and at which address,
 * and the devices reached and not read. Anything read from a device is in
 * a quoted box.
 */
export function BlastRadius({ target }: { target: ChangeTarget }) {
  const b = target.blastRadius;
  if (!b) return null;
  const logins = target.checkPlan?.neighbours ?? b.neighbours.filter((n) => n.read && n.address).map((n) => ({ device: n.device, address: n.address ?? '', steps: n.steps }));
  const notRead = b.neighbours.filter((n) => !n.read);
  const reached = reachedObjects(b);
  const unknowns = unknownsOf(b);
  const cls = target.assessment.class;
  return (
    <div className="cv-change-plan cv-blast" data-region="change-reach" data-class={cls} data-raised={b.raised.join(' ')}>
      <h3>{t('changes.reach.title')}</h3>
      <p className="cv-help">{t('changes.reach.hint')}</p>
      <p data-hint="reach-class">
        {t('changes.reach.class')}: <span className={`cv-change-rating is-${cls}`}>{classWords(cls)}</span>{' '}
        <span className="cv-help">{t('changes.reach.classByText', { class: classWords(b.classByText) })}</span>
      </p>
      {b.raised.length > 0 && (
        <div data-region="change-reach-raised">
          <p>{t('changes.reach.raised')}</p>
          <ul className="cv-change-verify">
            {b.raised.map((r) => (
              <li key={r} data-raise={r}>{raiseWords(r)}</li>
            ))}
          </ul>
        </div>
      )}
      <RunLine b={b} />
      <Staleness b={b} />
      {reached.length > 0 && (
        <details open className="cv-change-readback" data-region="change-reach-dependents">
          <summary>{t('changes.reach.dependents', { count: reached.length })}</summary>
          {reached.map((o, i) => (
            <div key={i} data-region="change-reach-object">
              <p>
                {t('changes.reach.objectChange', { change: o.change })} <Quoted>{JSON.stringify(o.object)}</Quoted>
              </p>
              <ul className="cv-change-verify">
                {o.dependents.map((d, j) => (
                  <li key={j} data-kind={d.kind} data-because={d.because}>
                    <Quoted>{d.device}</Quoted> <Quoted>{`${d.kind} ${d.subject}`}</Quoted> <Citation cite={d.cite} />
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </details>
      )}
      {unknowns.length > 0 && (
        <div data-region="change-reach-unknown" role="note">
          <h4>{t('changes.reach.unknownTitle')}</h4>
          <p className="cv-help">{t('changes.reach.unknownHint')}</p>
          <ul className="cv-change-verify">
            {unknowns.map((u, i) => (
              <li key={i} data-unknown={u.kind} className="is-warn">
                <Quoted>{u.what}</Quoted> {t(u.kind === 'line' ? 'changes.reach.unknownLine' : 'changes.reach.unknownObject', { why: unknownWhy(u.unknown) })}
              </li>
            ))}
          </ul>
        </div>
      )}
      {logins.length > 0 && (
        <div data-region="change-reach-logins">
          <h4>{t('changes.reach.loginsTitle')}</h4>
          <ul className="cv-change-verify">
            {logins.map((n, i) => (
              <li key={i} data-device={n.device} data-address={n.address}>
                <Quoted>{n.device}</Quoted> <Quoted>{n.address}</Quoted> <span className="cv-help">{t('changes.reach.login')}</span>{' '}
                {n.steps.map((s, j) => (
                  <Quoted key={j}>{s.command}</Quoted>
                ))}
              </li>
            ))}
          </ul>
        </div>
      )}
      {notRead.length > 0 && (
        <div data-region="change-reach-not-read">
          <h4>{t('changes.reach.notReadTitle')}</h4>
          <ul className="cv-change-verify">
            {notRead.map((n, i) => (
              <li key={i} data-device={n.device}>
                <Quoted>{n.device}</Quoted> <span className="cv-help">{t('changes.reach.notRead')}</span> {n.why ?? ''}
              </li>
            ))}
          </ul>
        </div>
      )}
      {b.flows.length > 0 && (
        <div data-region="change-reach-flows">
          <h4>{t('changes.reach.flowsTitle')}</h4>
          <ul className="cv-change-verify">
            {b.flows.map((f, i) => (
              <li key={i} data-verdict={f.verdict ?? 'unknown'}>
                <Quoted>{f.flow?.from ?? ''}</Quoted> <Quoted>{f.flow?.to ?? ''}</Quoted> {verdictWords(f.verdict)}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
