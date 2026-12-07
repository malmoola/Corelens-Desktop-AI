import { createContext, useContext } from 'react';

/**
 * Which section the settings around a block are showing: one at a time,
 * picked in the list down the left. Null outside a settings frame, where a
 * block is always shown.
 */
export const SettingsSectionContext = createContext<string | null>(null);

/** The id, for the list's tab and its section, of one section. */
export const settingsTabId = (id: string) => `settings-tab-${id}`;

/**
 * What a settings section's element carries: its id and data attribute,
 * and, inside a settings frame, its part as the panel of its tab, hidden
 * while another section is the one shown.
 */
export function useSettingsSection() {
  const current = useContext(SettingsSectionContext);
  return (id: string) => ({
    id: `settings-${id}`,
    'data-settings-section': id,
    ...(current === null ? {} : { role: 'tabpanel', 'aria-labelledby': settingsTabId(id), tabIndex: 0, hidden: current !== id }),
  });
}
