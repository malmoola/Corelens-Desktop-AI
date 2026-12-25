/**
 * The way from a message that says "set this under Settings on the start
 * screen" to that section.
 *
 * The application's settings live on the start screen, so from inside a
 * project the project is saved and closed first; the button's title says
 * so before it is pressed. A save that fails keeps the project open.
 */
import { t } from '../i18n';
import { useStore } from '../state/store';

/** The sections of the application's settings a message can lead to. */
export type AppSettingsTarget = 'ai' | 'merakikey' | 'shared';

/** `fromChat`: the chat shows this button, and is open again with the
 *  project it was pressed in.
 *  `part`: the part of the section the message is about, brought into view. */
export function OpenAppSettings({ section, className = 'cv-btn cv-btn-small', fromChat, part }: { section: AppSettingsTarget; className?: string; fromChat?: boolean; part?: string }) {
  const inProject = useStore((s) => s.meta !== null);
  const name = t(`settings.section.${section}`);
  return (
    <button type="button" className={className} data-action="open-app-settings" data-section={section}
      title={inProject ? t('settings.openSectionHint', { section: name }) : undefined}
      onClick={() => void useStore.getState().openAppSettingsFromProject(section, fromChat, part)}>
      {t('settings.openSection', { section: name })}
    </button>
  );
}
