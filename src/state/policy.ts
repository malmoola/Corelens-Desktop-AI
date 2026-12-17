import { create } from 'zustand';
import { normalisePolicy } from '../lib/adminPolicy';
import { ipc, type AdminPolicy } from '../lib/ipc';

/**
 * The administrator's policy, read at start and again whenever Settings
 * opens. Kept apart from the document's store: it belongs to the computer.
 */
interface PolicyState {
  policy: AdminPolicy | null;
  load: () => Promise<AdminPolicy | null>;
}

export const usePolicy = create<PolicyState>((set) => ({
  policy: null,
  async load() {
    try {
      const policy = normalisePolicy(await ipc.adminPolicy());
      set({ policy });
      return policy;
    } catch {
      return null;
    }
  },
}));
