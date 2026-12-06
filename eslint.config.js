import js from '@eslint/js';
import stylistic from '@stylistic/eslint-plugin';
import { defineConfig, globalIgnores } from 'eslint/config';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default defineConfig([
  globalIgnores(['dist', 'node_modules', 'src-tauri']),
  {
    files: ['src/**/*.{ts,tsx}'],
    extends: [
      js.configs.recommended,
      tseslint.configs.recommended,
      // A conditional hook after an early return shipped once and crashed the
      // app on a route change. The compiler cannot see that; this rule can.
      reactHooks.configs.flat['recommended-latest'],
    ],
    languageOptions: {
      ecmaVersion: 'latest',
      sourceType: 'module',
      globals: { ...globals.browser, ...globals.es2021 },
    },
    plugins: { '@stylistic': stylistic },
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      // The rules below keep the checks the previous setup had where the
      // current recommended sets dropped or relaxed them.
      // Every constant loop condition, `while (true)` included.
      'no-constant-condition': ['error', { checkLoops: 'all' }],
      // Function declarations inside blocks, even in strict code.
      'no-inner-declarations': ['error', 'functions', { blockScopedFunctions: 'disallow' }],
      // Formatting rules that left the core for @stylistic.
      '@stylistic/no-extra-semi': 'error',
      '@stylistic/no-mixed-spaces-and-tabs': 'error',
    },
  },
]);
