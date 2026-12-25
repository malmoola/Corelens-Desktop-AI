/**
 * A table the last reading of a device came back without is shown as an
 * earlier reading left it, and says when that was. Rendered to markup,
 * without a DOM.
 */
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { InventorySection } from './InventorySection';
import { timesNow } from '../useTimes';
import type { DeviceInventory } from '../../types/domain';

const READ_ROUTES = Date.UTC(2026, 0, 12, 9, 30);
const READ_PORTS = Date.UTC(2026, 0, 2, 14, 5);

const inventory = (over: Partial<DeviceInventory> = {}): DeviceInventory => ({
  collectedAt: READ_ROUTES,
  ports: [{ port: 'Gi0/1', status: 'connected' }],
  vlans: [{ id: 10, name: 'users' }],
  routes: [{ family: 4, prefix: '198.51.100.0/24', protocol: 'static', nextHops: ['192.0.2.254'] }],
  spanningTree: [],
  ...over,
});

describe('the tables a device holds, in the inspector', () => {
  it('dates a table an earlier reading left by when that reading was, beside the table', () => {
    const html = renderToStaticMarkup(<InventorySection inventory={inventory({ tableAt: { ports: READ_PORTS, vlans: READ_PORTS } })} />);
    const earlier = timesNow().when(READ_PORTS, false);
    expect(timesNow().when(READ_ROUTES, false)).not.toBe(earlier);
    expect(html).toContain(`Read ${timesNow().when(READ_ROUTES, false)}`);
    for (const table of ['ports', 'vlans']) expect(html).toMatch(new RegExp(`data-table-read="${table}"[^>]*>read ${earlier.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}<`));
    // The routes are the reading's own: the time above the tables is theirs.
    expect(html).not.toContain('data-table-read="routes"');
  });

  it('says nothing beside the tables of a reading that brought them all', () => {
    expect(renderToStaticMarkup(<InventorySection inventory={inventory()} />)).not.toContain('data-table-read');
  });
});
