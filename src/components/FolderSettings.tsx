import { useState } from 'react';

import { useStore } from '../state/store';
import { isDesktop } from '../lib/ipc';
import { t } from '../i18n';
import { OpenAppSettings } from './OpenAppSettings';
import { problemText } from '../lib/problem';

/**
 * Where Corelens writes things, chosen once and remembered.
 *
 * The two folders are deliberately separate and the copy says so. A running
 * configuration contains SNMP communities, hashed local passwords and ACLs;
 * an export is a diagram meant to be shared. Writing them to the same place is
 * how a backup ends up attached to an email.
 */
export function FolderSettings() {
  const settings = useStore((s) => s.settings);
  const { backupFolder, exportFolder, projectFolder, sharedProjectsFolder } = settings;
  const [sharedProblem, setSharedProblem] = useState<string | null>(null);
  const sharedAct = (run: () => Promise<unknown>) => {
    setSharedProblem(null);
    void run().catch((e: unknown) => setSharedProblem(problemText(e)));
  };
  // Both folders are a project's; with none open there is
  // nothing to keep them in, and the backend refuses the save.
  const project = useStore((s) => s.meta);
  const [problem, setProblem] = useState<{ which: 'backupFolder' | 'exportFolder'; text: string } | null>(null);
  const act = (which: 'backupFolder' | 'exportFolder', run: () => Promise<unknown>) => {
    setProblem(null);
    void run().catch((e: unknown) => setProblem({ which, text: problemText(e) }));
  };

  if (!isDesktop) {
    return (
      <section className="cv-folders">
        <h2>{t('folderSettings.folders')}</h2>
        <p className="cv-help">
          {t('folderSettings.choosingFoldersNeedsThe')}
        </p>
      </section>
    );
  }

  if (!project) {
    return (
      <section className="cv-folders">
        <h2>{t('folderSettings.folders')}</h2>
        <p className="cv-help">{t('folderSettings.perProject')}</p>
      </section>
    );
  }

  const row = (
    which: 'backupFolder' | 'exportFolder',
    title: string,
    value: string | null,
    unsetHint: string,
    note: string,
  ) => (
    <div className="cv-folder-row">
      <div className="cv-folder-head">
        <span className="cv-folder-title">{title}</span>
        <span className="cv-folder-actions">
          <button type="button" className="cv-btn cv-btn-small" onClick={() => act(which, () => useStore.getState().chooseFolder(which))}>
            {value ? 'Change' : 'Choose folder'}
          </button>
          {value && (
            <button type="button" className="cv-btn cv-btn-small" onClick={() => act(which, () => useStore.getState().clearFolder(which))}>
              Clear
            </button>
          )}
        </span>
      </div>
      <code className={value ? 'cv-folder-path' : 'cv-folder-path is-unset'}>
        {value ?? unsetHint}
      </code>
      <p className="cv-help">{note}</p>
      {problem?.which === which && <p className="cv-error cv-folder-problem">{t('folderSettings.notKept', { reason: problem.text })}</p>}
    </div>
  );

  return (
    <section className="cv-folders">
      <h2>{t('folderSettings.folders')}</h2>
      {row(
        'backupFolder',
        'Configuration backups',
        backupFolder,
        'Not chosen yet',
        'Device configurations are written here, one folder per device. Nothing else writes ' +
          'into it — exporting a project never touches this folder, so a configuration cannot ' +
          'leave inside a diagram you share.',
      )}
      {row(
        'exportFolder',
        'Exports',
        exportFolder,
        'Ask me each time',
        'Diagrams, reports and project packages are saved straight here. Leave it unset to be ' +
          'asked where to put each one.',
      )}
      {/* The shared copy: this project's place in the company folder, where
          other engineers open it from. The folder itself is chosen once
          under Settings → Application. */}
      <div className="cv-folder-row" data-region="shared-copy">
        <div className="cv-folder-head">
          <span className="cv-folder-title">{t('folderSettings.sharedCopy')}</span>
          <span className="cv-folder-actions">
            {projectFolder ? (
              <button type="button" className="cv-btn cv-btn-small" onClick={() => sharedAct(() => useStore.getState().stopKeepingShared())}>
                {t('folderSettings.stopKeeping')}
              </button>
            ) : (
              <button type="button" className="cv-btn cv-btn-small" disabled={!sharedProjectsFolder}
                title={sharedProjectsFolder ? undefined : t('folderSettings.needsSharedFolder')}
                onClick={() => sharedAct(() => useStore.getState().keepInSharedFolder())}>
                {t('folderSettings.keepShared')}
              </button>
            )}
          </span>
        </div>
        <code className={projectFolder ? 'cv-folder-path' : 'cv-folder-path is-unset'}>
          {projectFolder ?? (sharedProjectsFolder ? t('folderSettings.notKeptShared') : t('folderSettings.needsSharedFolder'))}
        </code>
        {!projectFolder && !sharedProjectsFolder && <p className="cv-open-settings"><OpenAppSettings section="shared" /></p>}
        <p className="cv-help">{t('folderSettings.sharedNote')}</p>
        {sharedProblem && <p className="cv-error cv-folder-problem">{t('folderSettings.notKeptWhy', { reason: sharedProblem })}</p>}
      </div>
    </section>
  );
}
