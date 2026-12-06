import { useEffect, useState } from 'react';

import { ipc } from './ipc';

/**
 * Whether this copy's switch (CORELENS_SESSION_ENGINE) lets the Rust
 * session engine be chosen per OS or compared on a run. Off, the default,
 * nothing of it is shown: the Python sidecar carries every session.
 */
export function useSessionEngineSwitch(): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    let live = true;
    void ipc.appInfo().then((i) => { if (live) setOn(i.sessionEngines === true); }).catch(() => { if (live) setOn(false); });
    return () => { live = false; };
  }, []);
  return on;
}
