/**
 * Settings → Known advisories: which online sources a check may offer, and
 * the Cisco API client and NVD key they use. The values are this
 * computer's, kept in the system keychain; each is pasted from the
 * clipboard by Rust and never passes through the page. Every online check
 * still asks first.
 */
import { useEffect, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { ipc, isDesktop, type AdvisoryKey, type AdvisorySettings as Settings, type AdvisoryToggle } from '../lib/ipc';
import { ChromeIcon } from './chromeIcons';

const TOGGLES: AdvisoryToggle[] = ['cisco', 'nvd', 'kev', 'paloAlto'];
const CISCO_STEPS = ['1', '2', '3', '4', '5', '6'] as const;
const NVD_STEPS = ['1', '2', '3', '4'] as const;

/** A numbered how-to behind a help sign, opened on demand. */
function Steps({ id, title, steps, note }: { id: string; title: string; steps: readonly string[]; note?: string }) {
  return (
    <details className="cv-docs-tips cv-advisories-help" data-region={`advisories-help-${id}`}>
      <summary title={title}><ChromeIcon name="help" size={12} /> {title}</summary>
      <ol className="cv-help">
        {steps.map((s) => <li key={s}>{t(`advisories.help.${id}.${s}` as MessageKey)}</li>)}
      </ol>
      {note && <p className="cv-help">{note}</p>}
    </details>
  );
}

export function AdvisorySources() {
  const [s, setS] = useState<Settings | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (!isDesktop) return;
    ipc.advisoriesSettings().then(setS).catch((e: unknown) => setProblem(String(e)));
  }, []);

  const act = (f: () => Promise<Settings>) => {
    setProblem(null);
    f().then(setS).catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  const key = (which: AdvisoryKey, present: boolean) => (
    <div className="cv-field" data-field={`advisories-${which}`} title={t(`advisories.key.${which}Hint` as MessageKey)}>
      <span>{t(`advisories.key.${which}` as MessageKey)}</span>
      <span className="cv-row">
        <span className="cv-help">{t(present ? 'advisories.keySaved' : 'advisories.keyNone')}</span>
        <button type="button" className="cv-btn cv-btn-small" data-action={`advisories-paste-${which}`} disabled={!isDesktop}
          onClick={() => act(() => ipc.advisoriesKeyImport(which))}>{t('advisories.paste')}</button>
        {present && (
          <button type="button" className="cv-btn cv-btn-small" data-action={`advisories-forget-${which}`}
            onClick={() => act(() => ipc.advisoriesKeyForget(which))}>{t('advisories.forget')}</button>
        )}
      </span>
    </div>
  );

  return (
    <div data-region="advisories-settings">
      <h2>{t('settings.section.advisories')}</h2>
      <p className="cv-help">{t('advisories.settingsLead')}</p>
      {!isDesktop && <p className="cv-help">{t('advisories.desktopOnly')}</p>}
      {s?.localOnly && <p className="cv-help cv-update-problem" data-hint="advisories-local-only">{t('advisories.localOnly')}</p>}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
      {s && (
        <>
          <fieldset className="cv-advisories-toggles">
            <legend>{t('advisories.sources')}</legend>
            {TOGGLES.map((k) => (
              <label key={k} className="cv-check cv-switch" title={t(`advisories.toggle.${k}Hint` as MessageKey)}>
                <input type="checkbox" data-field={`advisories-on-${k}`} checked={s[k]} onChange={(e) => act(() => ipc.advisoriesSettingSet(k, e.target.checked))} />
                <span className="cv-switch-track" aria-hidden="true" />
                {t(`advisories.toggle.${k}` as MessageKey)}
              </label>
            ))}
            <p className="cv-help">{t('advisories.builtinAlways')}</p>
          </fieldset>
          <h3>{t('advisories.ciscoTitle')}</h3>
          <Steps id="cisco" title={t('advisories.help.cisco.title')} steps={CISCO_STEPS} note={t('advisories.help.cisco.note')} />
          {key('ciscoClientId', s.ciscoClientId)}
          {key('ciscoClientSecret', s.ciscoClientSecret)}
          <h3>{t('advisories.nvdTitle')}</h3>
          <Steps id="nvd" title={t('advisories.help.nvd.title')} steps={NVD_STEPS} />
          {key('nvdKey', s.nvdKey)}
          <p className="cv-help">{t('advisories.nvdWithout')}</p>
        </>
      )}
    </div>
  );
}
