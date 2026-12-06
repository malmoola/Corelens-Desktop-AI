import { useEffect, useState } from 'react';

import { ipc, type SessionEngineSwitch } from './ipc';

/**
 * The switch that lets the Rust session engine be chosen per OS and
 * compared on a run: "Let me use the Rust session engine" in Settings →
 * Session engines, or the start-up variable CORELENS_SESSION_ENGINE. Off,
 * the default, the Python sidecar carries every session and the Collect
 * form offers no comparison. Every view that shows something of it hears
 * a change made in Settings at once.
 */
const OFF: SessionEngineSwitch = { on: false, setting: false, variable: null };
let current: SessionEngineSwitch = OFF;
const listeners = new Set<(s: SessionEngineSwitch) => void>();

/** Tell every view what the backend now says the switch is. */
export function publishSessionEngineSwitch(s: SessionEngineSwitch): void {
  current = s;
  for (const l of listeners) l(s);
}

/** The switch as the backend last said, asked again when a view shows it. */
export function useSessionEngineSwitchState(): SessionEngineSwitch {
  const [state, setState] = useState<SessionEngineSwitch>(current);
  useEffect(() => {
    listeners.add(setState);
    void ipc.sessionEngineSwitch().then(publishSessionEngineSwitch).catch(() => publishSessionEngineSwitch(OFF));
    return () => { listeners.delete(setState); };
  }, []);
  return state;
}

/** Whether the switch is on, in Settings or by the start-up variable. */
export function useSessionEngineSwitch(): boolean {
  return useSessionEngineSwitchState().on;
}
