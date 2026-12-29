import { useEffect, useState } from 'react';
import { DEVICE_WAIT_CHOICES, DEVICE_WAIT_DEFAULT, loadDeviceWait, setDeviceWait, useDeviceWait } from '../lib/deviceWait';
import { t } from '../i18n';

/** How long a slow device is waited for: one choice, shown in Settings and
 *  in Discover, the same in both. */
export function DeviceWait({ disabled }: { disabled?: boolean }) {
  const wait = useDeviceWait();
  const [problem, setProblem] = useState('');
  useEffect(() => { void loadDeviceWait().catch(() => {}); }, []);
  return (
    <div data-region="device-wait">
      <label className="cv-field cv-field-narrow" title={t('deviceWait.hint')}>
        <span>{t('deviceWait.label')}</span>
        <select className="cv-input" value={wait} disabled={disabled} data-field="device-wait"
          onChange={(e) => {
            setProblem('');
            void setDeviceWait(Number(e.target.value)).catch((err: unknown) => setProblem(err instanceof Error ? err.message : String(err)));
          }}>
          {DEVICE_WAIT_CHOICES.map((n) => (
            <option key={n} value={n}>{t(n === DEVICE_WAIT_DEFAULT ? 'deviceWait.usual' : 'deviceWait.seconds', { count: n })}</option>
          ))}
        </select>
      </label>
      <p className="cv-help">{t('deviceWait.hint')}</p>
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}
