/**
 * The session engine tells a person which setting offers a device the
 * older SSH algorithms at once, and it names it by the label the Discover
 * form shows. The label lives in the catalogue of strings, the engine's
 * copy in its own source: this holds the two together, so a label
 * reworded in one place cannot send a person looking for a setting that is
 * called something else.
 */
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { t } from '../i18n';
import { readText } from './sourceText.fixture';

const source = (path: string) => readText(fileURLToPath(new URL(`../../${path}`, import.meta.url)));

describe('the setting that offers the older SSH algorithms at once', () => {
  const label = t('discover.legacySsh');

  it('is named by the Rust session engine as the form labels it', () => {
    const found = /^pub const OLDER_SSH_SETTING: &str = "(.*)";$/m.exec(source('crates/corelens-collect/src/rust_session/mod.rs'));
    expect(found, 'OLDER_SSH_SETTING in rust_session/mod.rs').not.toBeNull();
    expect(found![1]).toBe(label);
  });

  it('is a label, not a sentence that would read oddly inside a message', () => {
    expect(label).not.toMatch(/[".]/);
    expect(label.length).toBeGreaterThan(10);
  });
});
