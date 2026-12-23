/**
 * How the open page is being drawn: as elements, or far (lib/farView.ts).
 * View state: it is not saved, takes no undo step and says nothing about
 * the document.
 */
import { create } from 'zustand';

import type { FarScene } from '../lib/farView';

interface FarViewState {
  /** The page is drawn far: on one canvas, React Flow holding no device or
   *  link of it. Written by the canvas as it draws; read by what works the
   *  pointer and the keys. */
  far: boolean;
  /** The page was drawn far and no longer asks to be, and is kept far
   *  until the view has stopped moving: the elements take it back then,
   *  not in the middle of a zoom. */
  held: boolean;
  /** What a selection box being drawn has caught, marked on the far view
   *  as it is drawn and selected when it is let go. */
  caught: ReadonlySet<string> | null;
  /** The page as the far view draws it now; null while it draws none. */
  scene: FarScene | null;
  setFar: (far: boolean) => void;
  setHeld: (held: boolean) => void;
  setCaught: (caught: ReadonlySet<string> | null) => void;
  setScene: (scene: FarScene | null) => void;
}

export const useFarView = create<FarViewState>((set) => ({
  far: false,
  held: false,
  caught: null,
  scene: null,
  setFar: (far) => set((s) => (s.far === far ? s : { far })),
  setHeld: (held) => set((s) => (s.held === held ? s : { held })),
  setCaught: (caught) => set((s) => (s.caught === caught ? s : { caught })),
  setScene: (scene) => set((s) => (s.scene === scene ? s : { scene })),
}));
