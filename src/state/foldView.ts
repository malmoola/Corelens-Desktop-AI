/**
 * Which folds of parallel links have been opened by hand. View state: it is
 * not saved, takes no undo step and says nothing about the document.
 */
import { create } from 'zustand';

interface FoldView {
  open: ReadonlySet<string>;
  openFold: (id: string) => void;
  closeFold: (id: string) => void;
}

export const useFoldView = create<FoldView>((set) => ({
  open: new Set(),
  openFold: (id) => set((s) => (s.open.has(id) ? s : { open: new Set([...s.open, id]) })),
  closeFold: (id) =>
    set((s) => {
      if (!s.open.has(id)) return s;
      const next = new Set(s.open);
      next.delete(id);
      return { open: next };
    }),
}));
