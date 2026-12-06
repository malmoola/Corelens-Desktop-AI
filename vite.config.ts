/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

/** The day this build was made, as an ISO date. Reproducible enough:
 *  it is what About shows beside the version, so "which build is this" has an
 *  answer that does not need a git checkout. */
const BUILT_ON = new Date().toISOString().slice(0, 10);

export default defineConfig({
  plugins: [react()],
  define: {
    __BUILT_ON__: JSON.stringify(BUILT_ON),
  },
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // The Rust build writes tens of thousands of files into target/ and deletes
    // them again mid-build; watching it makes the dev server fall over with
    // ENOENT on a fingerprint file. Nothing in there is a frontend source.
    watch: { ignored: ['**/target/**', '**/src-tauri/gen/**'] },
  },
  envPrefix: ['VITE_', 'TAURI_'],
  build: {
    target: 'chrome110',
    // None, ever: a map beside the page is the source back again.
    // scripts/check-release-bundle.mjs refuses a build that has one.
    sourcemap: false,
  },
  test: {
    // The time one test or hook may take before it is failed as hung: a guard
    // against a hang only, never a measure of speed. The default of five
    // seconds for a test is one a starved machine reaches with ordinary work
    // (reading the source tree, rendering every icon, loading a large
    // library), as when CI runners share a machine with each other and with
    // a build. A test that holds code to a speed says so in an assertion of
    // its own, measured in processor time or by a count of the work done.
    testTimeout: 60_000,
    hookTimeout: 60_000,
  },
});
