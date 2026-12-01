import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
test('installed browser WASM analyzes prose', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, analyze } = await import(browser);
  const bytes = await readFile(new URL('./bluepencil_web_bg.wasm', browser));
  await init({ module_or_path: bytes });
  assert.ok(JSON.parse(analyze('The river was very cold.', 'plain')));
});
