/**
 * The application's settings, asked for from wherever a message names them.
 *
 * They live on the start screen, so from inside a project the project is
 * saved and closed first. One function does that for every section: the
 * licence notice, the update sign, and the buttons under "AI chat is off"
 * and "No Meraki API key is set".
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { answerQuestion } from '../lib/ask';
import { ipc } from '../lib/ipc';
import { useStore } from './store';

const meta = { id: 'p-settings', name: 'Example project', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const initial = useStore.getState();

afterEach(() => {
  vi.restoreAllMocks();
  useStore.setState(initial, true);
});

/** What closing a project asks of the backend, answered with nothing. */
const quietJobs = () => {
  vi.spyOn(ipc, 'cancelCrawl').mockResolvedValue(undefined as never);
  vi.spyOn(ipc, 'cancelCollection').mockResolvedValue(undefined as never);
  vi.spyOn(ipc, 'cancelBackup').mockResolvedValue(undefined as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
};

describe('opening the application settings at a section', () => {
  it('opens the section at once where no project is open', async () => {
    useStore.setState({ meta: null, appSettings: null });
    await useStore.getState().openAppSettingsFromProject('licence');
    expect(useStore.getState().appSettings).toBe('licence');
  });

  it('closes an open project first, then opens the section asked for', async () => {
    quietJobs();
    for (const section of ['ai', 'merakikey', 'updates']) {
      useStore.setState({ meta, dirty: false, appSettings: null });
      await useStore.getState().openAppSettingsFromProject(section);
      const s = useStore.getState();
      expect(s.meta, section).toBeNull();
      expect(s.appSettings, section).toBe(section);
    }
  });

  it('saves unsaved work on the way', async () => {
    quietJobs();
    const save = vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
    useStore.setState({ meta, dirty: true, appSettings: null });
    await useStore.getState().openAppSettingsFromProject('ai');
    expect(save).toHaveBeenCalledTimes(1);
    expect(useStore.getState().meta).toBeNull();
    expect(useStore.getState().appSettings).toBe('ai');
  });

  it('stays in the project, with Settings shut, when its changes cannot be saved', async () => {
    quietJobs();
    vi.spyOn(ipc, 'saveProject').mockRejectedValue(new Error('the disk is full'));
    useStore.setState({ meta, dirty: true, viewOnly: false, appSettings: null });
    // Whether to close without saving is asked first.
    const opening = useStore.getState().openAppSettingsFromProject('ai');
    await new Promise((r) => setTimeout(r, 5));
    answerQuestion(false);
    await opening;
    const s = useStore.getState();
    expect(s.meta?.id).toBe('p-settings');
    expect(s.appSettings).toBeNull();
    expect(s.statusMessage).toMatch(/could not be saved \(the disk is full\)/);
  });
});
