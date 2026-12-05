import { readFileSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

/**
 * The job that proves the cloud signing command, held to what it is for: it
 * signs one small program by hand and says who signed it. It holds the
 * signing account's credentials while it runs, so what it may do with them
 * is written down here and not left to the next edit.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
// LF line ends however the checkout wrote them, so the scans below match.
const workflow = readFileSync(join(root, '.github/workflows/windows-signing-check.yml'), 'utf8').replace(/\r\n/g, '\n');

/** The workflow without its comments. */
const code = workflow
  .split('\n')
  .filter((l) => !l.trim().startsWith('#'))
  .join('\n');

/** A step's text, from its name to the next step. */
function step(name: string): string {
  const from = code.indexOf(`- name: ${name}`);
  expect(from, name).toBeGreaterThan(-1);
  const next = code.indexOf('\n      - name: ', from + 1);
  return code.slice(from, next === -1 ? undefined : next);
}

describe('the Windows signing check', () => {
  it('runs only when somebody starts it', () => {
    const on = code.slice(code.indexOf('\non:'), code.indexOf('\npermissions:'));
    expect(on).toContain('workflow_dispatch');
    expect(on).not.toMatch(/push|pull_request|schedule|workflow_run|release/);
  });

  it('may read the repository and nothing more', () => {
    expect(code).toMatch(/\npermissions:\n {2}contents: read\n/);
    expect(code).not.toMatch(/contents: write|id-token|packages: write/);
  });

  it('publishes and uploads nothing', () => {
    expect(code).not.toMatch(/upload-artifact|gh release|softprops|tauri|npm (ci|run)|actions\/checkout/);
  });

  it('fetches the signing library at one exact version and checks whose it is', () => {
    expect(code).toMatch(/DLIB_VERSION: \d+\.\d+\.\d+\n/);
    const fetch = step('Fetch the signing library');
    expect(fetch).toContain('-Version $env:DLIB_VERSION');
    expect(fetch).toContain('Get-AuthenticodeSignature');
    expect(fetch).toContain('O=Microsoft Corporation');
  });

  it('gives the credentials to the signing step alone, and never on a command line', () => {
    const secrets = ['AZURE_TENANT_ID', 'AZURE_CLIENT_ID', 'AZURE_CLIENT_SECRET'];
    const sign = step('Sign it');
    for (const name of secrets) {
      expect(sign).toContain(`${name}: \${{ secrets.${name} }}`);
    }
    // Everywhere else a secret is only asked whether it is set.
    const elsewhere = code.replace(sign, '');
    for (const use of elsewhere.matchAll(/\$\{\{\s*secrets\.([A-Z_]+)([^}]*)\}\}/g)) {
      expect(use[2]?.trim(), use[0]).toBe("!= ''");
    }
    // The library reads them from the environment: the run block names none.
    const run = sign.slice(sign.indexOf('run: |'));
    for (const name of secrets) {
      expect(run, name).not.toContain(name);
    }
    expect(run).not.toMatch(/\$\{\{/);
  });

  it('signs with a timestamp, with SHA-256, through the library', () => {
    const sign = step('Sign it');
    expect(code).toContain('TIMESTAMP_URL: http://timestamp.acs.microsoft.com');
    expect(sign).toMatch(/sign \/v \/fd SHA256 \/tr \$env:TIMESTAMP_URL \/td SHA256 \/dlib \$env:DLIB \/dmdf \$meta \$env:TARGET/);
    // Only the environment's credentials are tried.
    expect(sign).toContain('ExcludeCredentials');
    expect(sign).not.toContain('"EnvironmentCredential"');
  });

  it('fails unless Windows trusts the signature, it is a public one and it is timestamped', () => {
    const who = step('Who Windows says signed it');
    expect(who).toContain('$sig.Status -ne "Valid"');
    expect(who).toContain("1.3.6.1.4.1.311.97.1.0");
    expect(who).toContain('TimeStamperCertificate');
    expect(who).toContain('WINDOWS_SIGNER_SUBJECT');
    expect(who).toContain('WINDOWS_SIGNER_EKU');
  });
});
