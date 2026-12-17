import { useEffect, useState } from 'react';

import { ipc, type OsEngine, type SessionEngineSwitch } from './ipc';

/**
 * The switch that lets the session engine be chosen per OS (the Python
 * sidecar instead of the Rust default) and the two engines compared on a
 * run: "Let me use the Python sidecar" in Settings → Session engines, or
 * the start-up variable CORELENS_SESSION_ENGINE. Off, the default, each
 * OS's sessions go through the engine its catalog names (the Rust session
 * engine for every OS it drives, which is every OS as shipped), a choice
 * made in Settings is not applied and the Collect form offers no
 * comparison. Every view that shows something of it hears a change made
 * in Settings at once.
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

/** Which engines a collection's sessions go through, over every OS. */
export type EnginesInUse = {
  /** At least one OS is on the Rust session engine. */
  anyRust: boolean;
  /** Every OS is, so nothing goes through the Python sidecar. */
  everyRust: boolean;
};

/** What a collection's sessions go through until the backend has said:
 *  the default, the Rust engine for every OS. */
export const DEFAULT_ENGINES: EnginesInUse = { anyRust: true, everyRust: true };
let inUse: EnginesInUse = DEFAULT_ENGINES;

/** What the backend's list of each OS and its engine comes to. An empty
 *  list, which no backend sends, claims no engine at all. */
export function enginesInUse(rows: readonly Pick<OsEngine, 'engine'>[]): EnginesInUse {
  return {
    anyRust: rows.some((r) => r.engine === 'rust'),
    everyRust: rows.length > 0 && rows.every((r) => r.engine === 'rust'),
  };
}

/**
 * The engines in use as the backend has each OS now: its catalog's, or a
 * person's choice where the switch applies one. Asked when a view shows it
 * and again when the switch (`switchOn`) changes, since that decides
 * whether Settings' choices count. Until the backend has answered, and if
 * it cannot, the last answer stands.
 */
export function useEnginesInUse(switchOn: boolean): EnginesInUse {
  const [state, setState] = useState<EnginesInUse>(inUse);
  useEffect(() => {
    let gone = false;
    void ipc.sessionEngines()
      .then((rows) => {
        inUse = enginesInUse(rows);
        if (!gone) setState(inUse);
      })
      .catch(() => {});
    return () => { gone = true; };
  }, [switchOn]);
  return state;
}
