/**
 * How much of the canvas's top-left column the breadcrumb takes, in pixels.
 *
 * The breadcrumb is drawn inside React Flow and the legend beside it, in the
 * same corner; the legend starts under the breadcrumb, however many rows it
 * takes, and back at the top when there is none.
 */
import { create } from 'zustand';

export const useCrumbRoom = create<{ height: number }>(() => ({ height: 0 }));

export function setCrumbRoom(height: number): void {
  if (useCrumbRoom.getState().height !== height) useCrumbRoom.setState({ height });
}
