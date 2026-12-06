import { useEffect, useRef, useState, type ReactNode } from 'react';

import { VaultSettings } from './VaultSettings';
import { HostKeySettings } from './HostKeySettings';
import { t } from '../i18n';
import { CredentialOverride } from './CredentialOverride';
import { FolderSettings } from './FolderSettings';
import { SharedSettings } from './SharedProjects';
import { AiSettings } from './AiSettings';
import { AuditSettings } from './AuditSettings';
import { DiagnosticBundleButton } from './DiagnosticBundle';
import { MerakiSettings } from './MerakiSettings';
import { LicenceSettings } from './LicenceSettings';
import { SessionEngineSettings } from './SessionEngineSettings';
import { useSessionEngineSwitch } from '../lib/sessionEngineSwitch';
import { ipc, isDesktop, type CredentialSummary } from '../lib/ipc';
import { useStore } from '../state/store';
import { activePage } from '../lib/pages';
import { TIME_FORMATS, isLocalFormat, zoneLabel, type TimeFormat } from '../lib/timeFormat';

/**
 * Settings, in two places by whose they are. The application's — the
 * display, the terminal, updates, the shared folder, the vault's lock,
 * AI's providers — are this computer's whatever project is open, and are
 * reached from the start screen. A project's — its logins, folders, SFTP
 * server, Meraki, saved logins, host keys and its AI record — are on the
 * rail inside that project, and nowhere else.
 */
type AppSection = 'display' | 'terminal' | 'licence' | 'updates' | 'shared' | 'vault' | 'ai' | 'audit' | 'engines' | 'support';
type ProjectSection = 'logins' | 'page' | 'folders' | 'sftp' | 'meraki' | 'credentials' | 'hostkeys' | 'aiproject' | 'audit';

/** The application's sections, on the start screen. */
const APP_SECTIONS: AppSection[] = ['display', 'terminal', 'licence', 'updates', 'shared', 'vault', 'ai', 'audit', 'engines', 'support'];
/** A project's sections, inside the project. */
const PROJECT_SECTIONS: ProjectSection[] = ['logins', 'page', 'folders', 'sftp', 'meraki', 'credentials', 'hostkeys', 'aiproject', 'audit'];

/**
 * Two panes: the sections down the left, the content capped at a reading
 * width on the right, the nav following whichever section is in view.
 * The same frame for the application's settings and for a project's.
 */
function SettingsFrame({ group, sections, region, lead, at, children }: { group: 'application' | 'project'; sections: readonly (AppSection | ProjectSection)[]; region: string; lead?: ReactNode; at?: string; children: ReactNode }) {
  const reduceMotion = useStore((s) => s.settings.reduceMotion);
  const [current, setCurrent] = useState<string>(sections[0] ?? '');
  const mainRef = useRef<HTMLDivElement>(null);
  // A section chosen in the nav stays current while the scroll settles,
  // and after it when the last sections are too short to reach the top.
  const chosenAt = useRef(0);
  // Which section is in view, for the nav: the topmost one that crosses
  // the upper part of the scrolling box.
  useEffect(() => {
    const root = mainRef.current?.closest('.cv-tools-body, .cv-welcome') ?? null;
    const found = [...(mainRef.current?.querySelectorAll<HTMLElement>('[data-settings-section]') ?? [])];
    if (found.length === 0) return;
    const seen = new Map<string, number>();
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const id = (e.target as HTMLElement).dataset.settingsSection ?? '';
          if (e.isIntersecting) seen.set(id, e.boundingClientRect.top);
          else seen.delete(id);
        }
        const top = [...seen.entries()].sort((a, b) => a[1] - b[1])[0];
        if (top && Date.now() - chosenAt.current > 1000) setCurrent(top[0]);
      },
      { root, rootMargin: '0px 0px -60% 0px', threshold: 0 },
    );
    found.forEach((el) => io.observe(el));
    return () => io.disconnect();
    // A section shown later (Session engines, once the switch is read) is observed too.
  }, [sections.length]);
  const goTo = (id: string) => {
    // eslint-disable-next-line react-hooks/purity -- runs from an event handler, not during render
    chosenAt.current = Date.now();
    document.getElementById(`settings-${id}`)?.scrollIntoView({ block: 'start', behavior: reduceMotion ? 'auto' : 'smooth' });
    setCurrent(id);
  };
  // Opened at a section — Updates, from the top bar's notice.
  useEffect(() => {
    if (!at) return;
    chosenAt.current = Date.now();
    document.getElementById(`settings-${at}`)?.scrollIntoView({ block: 'start' });
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setCurrent(at);
  }, [at]);
  return (
    <div className="cv-settings" ref={mainRef} data-settings={group}>
      <nav className="cv-settings-nav" aria-label={t('settings.sections')}>
        <div className="cv-settings-nav-group">
          <span className="cv-settings-nav-title">{t(`settings.group.${group}`)}</span>
          {sections.map((id) => (
            <button key={id} type="button" className={`cv-settings-nav-item${current === id ? ' is-current' : ''}`} aria-current={current === id ? 'true' : undefined}
              onClick={() => goTo(id)}>
              {t(`settings.section.${id}`)}
            </button>
          ))}
        </div>
      </nav>
      <div className="cv-settings-main">
        {!isDesktop && <p className="cv-settings-banner">{t('settings.browserBanner')}</p>}
        <div className="cv-settings-group" data-region={region}>
          <h2 className="cv-settings-group-title">{t(`settings.group.${group}`)}</h2>
          {lead}
          {children}
        </div>
      </div>
    </div>
  );
}

/**
 * The application's settings, on the start screen: what is this
 * computer's whatever project is open — the display, the terminal,
 * updates, the shared folder, the vault's lock, and AI's providers.
 */
export function AppSettingsView({ at }: { at?: string } = {}) {
  const uiScale = useStore((s) => s.settings.uiScale);
  const settings = useStore((s) => s.settings);
  const terminal = useStore((s) => s.settings.terminal);
  const setTerminal = useStore((s) => s.setTerminalSettings);
  const update = useStore((s) => s.update);
  const edition = useStore((s) => s.edition);
  // Session engines only where the switch is on; off, the default, the
  // sidecar carries every session and nothing of the choice is shown.
  const enginesOn = useSessionEngineSwitch();
  const sections = enginesOn ? APP_SECTIONS : APP_SECTIONS.filter((id) => id !== 'engines');

  /** Where the check for a newer release has got to, in one line. */
  const updateStatus = (() => {
    switch (update.state) {
      case 'checking': return t('settings.updateChecking');
      case 'latest': return t('settings.updateLatest', { version: update.current ?? '' });
      case 'available': return t('settings.updateAvailable', { version: update.version ?? '', current: update.current ?? '' });
      case 'installing': {
        const mb = (n: number) => `${(n / 1_048_576).toFixed(1)} MB`;
        const done = update.total ? `${mb(update.downloaded)} of ${mb(update.total)}` : mb(update.downloaded);
        return t('settings.updateInstalling', { done });
      }
      case 'problem': return t(update.failed === 'install' ? 'settings.updateInstallProblem' : 'settings.updateProblem', { why: update.problem ?? '' });
      default: return '';
    }
  })();
  const updateBusy = update.state === 'checking' || update.state === 'installing';

  return (
    <SettingsFrame group="application" sections={sections} region="settings-application" at={at}
      lead={<p className="cv-help" data-hint="settings-where">{t('settings.appLead')}</p>}>
      <section id="settings-display" data-settings-section="display" className="cv-settings-block" data-region="display">
        <h2>{t('settings.display')}</h2>
        <p className="cv-help">{t('settings.displayHint')}</p>
        <div className="cv-field cv-field-narrow">
          <span>{t('settings.uiScale')}</span>
          <div className="cv-seg" role="group" aria-label={t('settings.uiScale')} data-field="ui-scale">
            {/* Auto follows the window; a size set with Ctrl+Shift + or −
                that is not one of these shows as its own button. */}
            {(['auto', 0.85, 1, 1.15, 1.3, 1.4] as const).concat(typeof uiScale === 'number' && ![0.85, 1, 1.15, 1.3, 1.4].includes(uiScale) ? [uiScale as 1] : []).map((v) => (
              <button key={v} type="button" className={uiScale === v ? 'is-on' : ''} aria-pressed={uiScale === v}
                data-scale={v}
                onClick={() => useStore.getState().setSettings({ uiScale: v })}>
                {v === 'auto' ? t('settings.uiScaleAuto') : `${Math.round(v * 100)} %`}
              </button>
            ))}
          </div>
          <p className="cv-settings-sample" aria-hidden="true">{t('settings.uiSample')}</p>
        </div>
        {/* What the wheel does on the diagram. */}
        <label className="cv-field cv-field-narrow" title={t('settings.wheelHint')}>
          <span>{t('settings.wheel')}</span>
          <select className="cv-input" value={settings.wheel} aria-label={t('settings.wheel')} onChange={(e) => useStore.getState().setSettings({ wheel: e.target.value === 'scroll' ? 'scroll' : 'zoom' })}>
            <option value="zoom">{t('settings.wheelZoom')}</option>
            <option value="scroll">{t('settings.wheelScroll')}</option>
          </select>
        </label>
        {/* The three machine preferences that lived in the top bar. */}
        <label className="cv-check cv-switch" title={t('settings.reduceMotionHint')}>
          <input type="checkbox" checked={settings.reduceMotion} onChange={(e) => useStore.getState().setSettings({ reduceMotion: e.target.checked })} />
          <span className="cv-switch-track" aria-hidden="true" />
          {t('settings.reduceMotion')}
        </label>
        <p className="cv-help cv-settings-under">{t('settings.reduceMotionHint')}</p>
        <label className="cv-check cv-switch" title={t('settings.highContrastHint')}>
          <input type="checkbox" checked={settings.highContrast} onChange={(e) => useStore.getState().setSettings({ highContrast: e.target.checked })} />
          <span className="cv-switch-track" aria-hidden="true" />
          {t('settings.highContrast')}
        </label>
        <p className="cv-help cv-settings-under">{t('settings.highContrastHint')}</p>
        <label className="cv-field cv-field-narrow" title={`Times shown in ${isLocalFormat(settings.timeFormat) ? zoneLabel() : 'Zulu (UTC)'}`}>
          <span>{t('settings.times')}</span>
          <select className="cv-input" value={settings.timeFormat} onChange={(e) => useStore.getState().setSettings({ timeFormat: e.target.value as TimeFormat })}>
            {TIME_FORMATS.map((f) => <option key={f.value} value={f.value}>{f.label}</option>)}
          </select>
        </label>
      </section>
      <section id="settings-terminal" data-settings-section="terminal" className="cv-settings-block">
        <h2>{t('settings.terminal')}</h2>
        <p className="cv-help">{t('settings.terminalHint')}</p>
        <div className="cv-row">
          <label className="cv-field cv-field-narrow">
            <span>{t('settings.openWith')}</span>
            <select className="cv-input" value={terminal.openWith}
              onChange={(e) => setTerminal({ openWith: e.target.value === 'external' ? 'external' : 'panel' })}>
              <option value="panel">{t('settings.openPanel')}</option>
              <option value="external">{t('settings.openExternal')}</option>
            </select>
          </label>
          <label className="cv-field">
            <span>{t('settings.externalCommand')}</span>
            <input className="cv-input cv-mono" value={terminal.externalCommand}
              placeholder="putty -ssh {user}@{host} -P {port}" spellCheck={false}
              onChange={(e) => setTerminal({ externalCommand: e.target.value })} />
          </label>
        </div>
        <p className="cv-help">{t('settings.externalHint')}</p>
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={terminal.logByDefault}
            onChange={(e) => setTerminal({ logByDefault: e.target.checked })} />
          {t('settings.logByDefault')}
        </label>
      </section>
      <LicenceSettings />
      {/* The App Store's copy has no update check: the store updates it. */}
      {edition === 'store' ? (
      <section id="settings-updates" data-settings-section="updates" className="cv-settings-block" data-region="updates-store">
        <h2>{t('settings.updates')}</h2>
        <p className="cv-help">{t('settings.updatesStore')}</p>
      </section>
      ) : (
      /* The one host nobody typed in. Nothing is sent until the button is
         pressed or the tick, off until somebody ticks it, is on. */
      <section id="settings-updates" data-settings-section="updates" className="cv-settings-block" data-region="updates">
        <h2>{t('settings.updates')}</h2>
        <p className="cv-help">{t('settings.updatesHint')}</p>
        <div className="cv-row cv-update-row">
          <button type="button" className="cv-btn" data-action="check-updates" disabled={updateBusy}
            onClick={() => void useStore.getState().checkForUpdate()}>
            {t('settings.checkForUpdates')}
          </button>
          {updateStatus && <span className={update.state === 'problem' ? 'cv-help cv-update-problem' : 'cv-help'} data-hint="updates" role="status">{updateStatus}</span>}
        </div>
        {update.state === 'available' && (
          <div className="cv-update-found" data-region="update-found">
            {update.date && <p className="cv-help">{t('settings.updatePublished', { date: update.date.slice(0, 10) })}</p>}
            {update.notes && (
              <details className="cv-update-notes">
                <summary>{t('settings.updateNotes')}</summary>
                <pre>{update.notes}</pre>
              </details>
            )}
            <button type="button" className="cv-btn cv-btn-start" data-action="install-update"
              onClick={() => void useStore.getState().installUpdate()}>
              {t('settings.updateInstall')}
            </button>
            <p className="cv-help">{t('settings.updateInstallHint')}</p>
          </div>
        )}
        <label className="cv-check" title={t('settings.updateOnStartHint')}>
          <input type="checkbox" data-field="update-on-start" checked={settings.updateCheckOnStart}
            onChange={(e) => void useStore.getState().setUpdateCheckOnStart(e.target.checked)} />
          {t('settings.updateOnStart')}
        </label>
        <p className="cv-help">{t('settings.updateOnStartHint')}</p>
        <p className="cv-help">{t('settings.updateReleases')}</p>
      </section>
      )}
      <SharedSettings />
      <section id="settings-vault" data-settings-section="vault" className="cv-settings-block" data-region="machine-vault">
        {/* The vault's own lock and passphrase. No login is listed: each
            belongs to a project. */}
        <VaultSettings scope="machine" />
      </section>
      <AiSettings scope="app" />
      {/* The ledger: the application's chain, or a workspace's. */}
      <AuditSettings where="app" />
      {/* Which engine carries each OS's sessions, and the runs that
          compared the two. */}
      {enginesOn && <SessionEngineSettings />}
      {/* Logs and crash reports stay on this computer; this is how they
          are passed on, by hand, redacted. */}
      <section id="settings-support" data-settings-section="support" className="cv-settings-block" data-region="support">
        <h2>{t('settings.support')}</h2>
        <p className="cv-help">{t('settings.supportHint')}</p>
        <DiagnosticBundleButton />
      </section>
    </SettingsFrame>
  );
}

/**
 * A project's settings, inside the project: its logins, folders, SFTP
 * server, Meraki, saved logins, host keys and what AI did in it. The
 * application's own are on the start screen.
 *
 * "Global" logins here are global to this project, and to nothing else:
 * `credentialDefaults` lives on the document, and only what this project
 * refers to is shown. The rest of the vault is one disclosure away and
 * says plainly that it is the whole machine.
 */
export function SettingsView() {
  const foldParallel = useStore((s) => activePage(s.doc).canvas.foldParallel === true);
  const settings = useStore((s) => s.settings);
  const projectDefaults = useStore((s) => s.doc.credentialDefaults);
  const vaultRevision = useStore((s) => s.vaultRevision);
  const [saved, setSaved] = useState<CredentialSummary[]>([]);
  const [pruned, setPruned] = useState(0);
  const [elsewhere, setElsewhere] = useState(0);

  useEffect(() => {
    void ipc
      .listCredentials()
      .then((all) => {
        setSaved(all);
        // A project that refers to a credential the vault no longer
        // holds used to fail a whole crawl with "That saved credential no
        // longer exists", from wherever the run happened to touch it. The
        // reference is dropped here, once, where it can be explained.
        const gone = useStore.getState().pruneStaleCredentials(all);
        if (gone) setPruned(gone);
        // In a project kept in a company folder they are not forgotten:
        // they are another engineer's, on another computer.
        setElsewhere(useStore.getState().loginsHeldElsewhere(all));
      })
      .catch(() => setSaved([]));
  }, [vaultRevision]);

  // Every login the project keeps, in the order a crawl tries them.
  const sshIds = [projectDefaults?.ssh, ...(projectDefaults?.sshMore ?? [])].filter((id): id is string => !!id);
  const snmpIds = projectDefaults?.snmp ?? [];
  const named = (id: string | undefined) => (id ? saved.find((c) => c.id === id)?.label : undefined);

  /** One of the SFTP server's settings: kept in the store for the screen,
   *  and written to the project's settings as the folders are. */
  const keepSftp = (key: 'sftpHost' | 'sftpPort' | 'sftpFolder' | 'sftpCredentialId', value: string) => {
    useStore.getState().setSettings({ [key]: value });
    void ipc.setSetting(key, value.trim() || null).catch(() => {});
  };

  return (
    <SettingsFrame group="project" sections={PROJECT_SECTIONS} region="settings-project"
      lead={<p className="cv-help" data-hint="settings-where">{t('settings.projectLead')}</p>}>
      <section id="settings-logins" data-settings-section="logins" className="cv-settings-block">
        <h2>{t('settings.globalLogins')}</h2>
        <p className="cv-help">{t('settings.globalHint')}</p>
        {!isDesktop ? (
          <p className="cv-help">{t('cred.desktopOnly')}</p>
        ) : (
          <div className="cv-settings-creds" data-region="project-logins">
            {/* The same control the inspector uses on a device —
                type it, Save, Replace, Wipe — pointed at the project instead
                of at one switch. One form, one set of words, two scopes.
                One block per login the project keeps, in the order a
                crawl tries them, and an empty one to add the next. */}
            {sshIds.map((id, i) => (
              <CredentialOverride
                key={id}
                kind="ssh"
                scope="project"
                device={sshIds.length > 1 ? t('settings.thisProjectNth', { n: i + 1 }) : t('settings.thisProject')}
                credentialId={id}
                onChange={(next) => useStore.getState().replaceProjectCredential('ssh', id, next)}
              />
            ))}
            {sshIds.length > 0 && <p className="cv-help cv-settings-another">{t('settings.anotherSsh')}</p>}
            <CredentialOverride
              key={`ssh-new-${sshIds.length}`}
              kind="ssh"
              scope="project"
              device={t('settings.thisProject')}
              credentialId={undefined}
              onChange={(id) => {
                if (id) useStore.getState().addProjectSsh(id);
              }}
            />
            {snmpIds.map((id, i) => (
              <CredentialOverride
                key={id}
                kind="snmp"
                scope="project"
                device={snmpIds.length > 1 ? t('settings.thisProjectNth', { n: i + 1 }) : t('settings.thisProject')}
                credentialId={id}
                onChange={(next) => useStore.getState().replaceProjectCredential('snmp', id, next)}
              />
            ))}
            {snmpIds.length > 0 && <p className="cv-help cv-settings-another">{t('settings.anotherSnmp')}</p>}
            <CredentialOverride
              key={`snmp-new-${snmpIds.length}`}
              kind="snmp"
              scope="project"
              device={t('settings.thisProject')}
              credentialId={undefined}
              onChange={(id) => {
                if (id) useStore.getState().rememberCredential('snmp', id);
              }}
            />
          </div>
        )}
        <p className="cv-help">
          {sshIds.length || snmpIds.length
            ? t('settings.inUse', {
                ssh: sshIds.map((id) => named(id) ?? '?').join(', ') || t('settings.none'),
                snmp: snmpIds.map((id) => named(id) ?? '?').join(', ') || t('settings.none'),
              })
            : t('settings.noneYet')}
        </p>
        {pruned > 0 && <p className="cv-help cv-settings-pruned">{t('settings.pruned', { count: pruned })}</p>}
        {elsewhere > 0 && <p className="cv-help cv-settings-pruned" data-hint="logins-elsewhere">{t('settings.loginsElsewhere', { count: elsewhere })}</p>}
      </section>

      {/* How the page being drawn is drawn: a page's own, saved with it. */}
      <section id="settings-page" data-settings-section="page" className="cv-settings-block" data-region="page-drawing">
        <h2>{t('settings.page')}</h2>
        <label className="cv-check cv-switch" title={t('settings.foldParallelHint')}>
          <input type="checkbox" data-field="fold-parallel" checked={foldParallel}
            onChange={(e) => useStore.getState().setCanvas({ foldParallel: e.target.checked })} />
          <span>{t('settings.foldParallel')}</span>
        </label>
        <p className="cv-help">{t('settings.foldParallelHint')}</p>
      </section>

      {/* This project's folders, chosen where the project is open. */}
      <section id="settings-folders" data-settings-section="folders" className="cv-settings-block" data-region="project-folders">
        <FolderSettings />
      </section>

      {/* The server a Cisco device sends its configuration to when a backup
          is asked for over SNMP, and the login it is given. A project's,
          like the folders. The tick itself is on the Backups tab. */}
      <section id="settings-sftp" data-settings-section="sftp" className="cv-settings-block" data-region="snmp-backup">
        <h2>{t('settings.sftp')}</h2>
        <p className="cv-help">{t('settings.sftpHint')}</p>
        <div className="cv-row">
          <label className="cv-field">
            <span>{t('settings.sftpHost')}</span>
            <input className="cv-input cv-mono" value={settings.sftpHost} placeholder="files.example.net" spellCheck={false}
              data-field="sftp-host" aria-label={t('settings.sftpHost')} onChange={(e) => keepSftp('sftpHost', e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>{t('settings.sftpPort')}</span>
            <input className="cv-input" inputMode="numeric" value={settings.sftpPort} placeholder="22"
              data-field="sftp-port" aria-label={t('settings.sftpPort')}
              onChange={(e) => keepSftp('sftpPort', e.target.value.replace(/[^0-9]/g, '').slice(0, 5))} />
          </label>
          <label className="cv-field">
            <span>{t('settings.sftpFolder')}</span>
            <input className="cv-input cv-mono" value={settings.sftpFolder} placeholder="/configs" spellCheck={false}
              data-field="sftp-folder" aria-label={t('settings.sftpFolder')} onChange={(e) => keepSftp('sftpFolder', e.target.value)} />
          </label>
        </div>
        <CredentialOverride
          kind="sftp"
          scope="project"
          device={t('settings.sftpDevice')}
          credentialId={settings.sftpCredentialId || undefined}
          onChange={(id) => keepSftp('sftpCredentialId', id ?? '')}
        />
      </section>

      {/* "make sure it goes to the settings at the top menu with
          options to select the customers and networks". */}
      <section id="settings-meraki" data-settings-section="meraki" className="cv-settings-block" data-region="meraki">
        <MerakiSettings credentials={saved} />
      </section>

      <section id="settings-credentials" data-settings-section="credentials" className="cv-settings-block" data-region="project-credentials">
        <h2>{t('settings.projectCredentials')}</h2>
        <p className="cv-help">{t('settings.projectCredentialsHint')}</p>
        {/* This project's logins and no other's: named, never shown. */}
        <VaultSettings scope="project" />
      </section>

      <section id="settings-hostkeys" data-settings-section="hostkeys" className="cv-settings-block" data-region="project-hostkeys">
        <HostKeySettings />
      </section>
      <AiSettings scope="project" />
      {/* The ledger: this project's chain, its workspace's, or the application's. */}
      <AuditSettings where="project" />
    </SettingsFrame>
  );
}
