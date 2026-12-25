import { timesNow } from './useTimes';
import { t } from '../i18n';
import { ageParts, reachedObjects, unknownsOf } from '../lib/changes';
import { placeText } from '../lib/devicePort';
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

// Read when it is drawn: the Times setting is the application's, changed
// only on the start screen, never while this is on the screen.
function when(ms: number): string {
  return timesNow().when(ms);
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

type Reached = ChangeBlastRadius['objects'][number];

/** An object the lines touch, by what it is called; the values, which come
 *  from the device or the lines, each in a box of its own. */
function ObjectName({ object }: { object: Reached['object'] }) {
  const of = (field: string) => String(object[field] ?? '');
  const kind = of('kind');
  const value = (v: string) => (v ? <Quoted>{v}</Quoted> : null);
  switch (kind) {
    case 'interface':
    case 'acl':
    case 'policy':
    case 'lag':
    case 'vrf':
      return <>{t(`changes.reach.object.${kind}`)} {value(of('name'))}</>;
    case 'interface_range':
      return <>{t('changes.reach.object.interface_range')} {value(Array.isArray(object.names) ? object.names.join(', ') : '')}</>;
    case 'vlan':
      return <>{t('changes.reach.object.vlan')} {value(of('vlan'))}</>;
    case 'trunk_vlan':
      return <>{t('changes.reach.object.trunk_vlan')} {value(of('vlan'))} {t('changes.reach.object.trunk_vlanOn')} {value(of('interface'))}</>;
    case 'route':
      return <>{t('changes.reach.object.route')} {value(`${of('prefix')}/${of('mask')}`)}{of('vrf') && <> {t('changes.reach.object.inVrf')} {value(of('vrf'))}</>}</>;
    case 'routing_process':
      return <>{t('changes.reach.object.routing_process')} {value(`${of('proto')} ${of('id')}`.trim())}</>;
    case 'nat_rule':
      return <>{t('changes.reach.object.nat_rule')} {value(of('seq'))}</>;
    case 'fhrp_group':
      return <>{t('changes.reach.object.fhrp_group')} {value(of('group'))} {t('changes.reach.object.fhrp_groupOn')} {value(of('interface'))}</>;
    case 'management_plane':
      return <>{t('changes.reach.object.management_plane')}</>;
    default:
      // A kind this build has no name for: its values, never its raw form.
      return <>{kind.replace(/_/g, ' ')} {value(Object.entries(object).filter(([k]) => k !== 'kind').map(([, v]) => String(v)).join(' '))}</>;
  }
}

/** What becomes of an object, and that something depends on it. */
function changeWords(change: string): string {
  return t(change === 'down' || change === 'removed' ? `changes.reach.change.${change}` : 'changes.reach.change.changed');
}

function dependentWords(kind: string): string {
  switch (kind) {
    case 'neighbor':
    case 'adjacency':
    case 'route':
    case 'bundle':
    case 'fhrp_peer':
    case 'trunk_peer':
    case 'binding':
    case 'vrf_member':
      return t(`changes.reach.kind.${kind}`);
    default:
      return kind.replace(/_/g, ' ');
  }
}

/** What an object's change reaches, each device once with all of it. */
function byDevice(dependents: Reached['dependents']): { device: string; on: Reached['dependents'] }[] {
  const out: { device: string; on: Reached['dependents'] }[] = [];
  for (const d of dependents) {
    const same = out.find((x) => x.device === d.device);
    if (same) same.on.push(d);
    else out.push({ device: d.device, on: [d] });
  }
  return out;
}

/** The devices logged in to, each address and port once with every command:
 *  two boxes can answer on one address, each on its own port. */
function loginsOnce(list: { device: string; address: string; port?: number | null; steps: { command: string }[] }[]): { device: string; address: string; port?: number | null; commands: string[] }[] {
  const out: { device: string; address: string; port?: number | null; commands: string[] }[] = [];
  for (const n of list) {
    let same = out.find((x) => x.device === n.device && x.address === n.address && (x.port ?? null) === (n.port ?? null));
    if (!same) out.push((same = { device: n.device, address: n.address, port: n.port, commands: [] }));
    for (const s of n.steps) if (!same.commands.includes(s.command)) same.commands.push(s.command);
  }
  return out;
}

function RunLine({ b }: { b: ChangeBlastRadius }) {
  if (!b.run) return <p className="cv-change-message is-warn" data-hint="reach-run">{t('changes.reach.noRun')}</p>;
  const age = ageParts(b.run.ageMs);
  return (
    <>
      <p className="cv-help" data-hint="reach-run" data-run={b.run.id}>{t('changes.reach.run', { when: when(b.run.finishedMs) })}</p>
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
  const logins = loginsOnce(target.checkPlan?.neighbours ?? b.neighbours.filter((n) => n.read && n.address).map((n) => ({ device: n.device, address: n.address ?? '', port: n.port, steps: n.steps })));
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
          <p>{t(b.classByText === cls ? 'changes.reach.alsoCounts' : 'changes.reach.raised')}</p>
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
                <ObjectName object={o.object} /> {changeWords(o.change)}
              </p>
              <ul className="cv-change-verify">
                {byDevice(o.dependents).map((r) => (
                  <li key={r.device} data-device={r.device}>
                    <Quoted>{r.device}</Quoted>
                    {r.on.map((d, j) => (
                      <div key={j} data-kind={d.kind} data-because={d.because}>
                        {dependentWords(d.kind)} <Quoted>{d.subject}</Quoted> <Citation cite={d.cite} />
                      </div>
                    ))}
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
                <Quoted>{n.device}</Quoted> <Quoted>{placeText(n.address, n.port)}</Quoted> <span className="cv-help">{t('changes.reach.login')}</span>{' '}
                {n.commands.map((c) => (
                  <Quoted key={c}>{c}</Quoted>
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
