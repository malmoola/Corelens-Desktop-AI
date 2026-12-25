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
 * Whether the section `id` is the one shown. Every section stays in the page
 * while Settings is open, so one that reads a list when it is made read it
 * once, before what the person then did in the section beside it: a list is
 * read again each time its section comes to be shown, by an effect that
 * depends on this.
 */
export function useSectionShown(id: string): boolean {
  const current = useContext(SettingsSectionContext);
  return current === null || current === id;
}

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
