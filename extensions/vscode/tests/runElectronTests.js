/**
 * runElectronTests.js
 *
 * Launches a VS Code Extension Host for the @vscode/test-electron smoke suite.
 * Run via `npm run test:electron`.
 *
 * Requirements:
 *   - @vscode/test-electron installed (devDependency)
 *   - A display available (Xvfb on headless CI)
 *
 * Usage:
 *   npm run test:electron
 *
 * The restart test needs puml-lsp in bin/ or on PATH. Set VSCODE_EXECUTABLE_PATH
 * to use an installed VS Code instead of downloading one.
 */
'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

async function main() {
  let runTests;
  try {
    ({ runTests } = require('@vscode/test-electron'));
  } catch {
    console.error(
      '[runElectronTests] @vscode/test-electron is not installed.\n' +
      'Run: npm install --save-dev @vscode/test-electron mocha glob\n' +
      'Then: npm run test:electron'
    );
    process.exit(1);
  }

  // Every run gets a fresh profile.
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'puml-vsc-'));
  let failed = false;
  try {
    await runTests({
      vscodeExecutablePath: process.env.VSCODE_EXECUTABLE_PATH,
      // VS Code version to test against. 'stable' downloads the latest stable release.
      version: 'stable',
      extensionDevelopmentPath: path.resolve(__dirname, '..'),
      extensionTestsPath: path.resolve(__dirname, 'suite', 'index'),
      // Suppress VS Code's UI noise in CI
      launchArgs: ['--disable-extensions', `--user-data-dir=${profile}`],
    });
  } catch (err) {
    console.error('Electron test run failed:', err);
    failed = true;
  } finally {
    fs.rmSync(profile, { recursive: true, force: true });
  }
  if (failed) {
    process.exit(1);
  }
}

main();
