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

test('installed WASM session returns structured incremental results and precise positions', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, AnalysisSession } = await import(browser);
  await init({ module_or_path: await readFile(new URL('./bluepencil_web_bg.wasm', browser)) });
  const session = new AnalysisSession('😀 She moved slowly.', 'plain', { diagnostics: ['adverbs'], depth: 'local' });
  try {
    let delta = session.advance(1);
    while (delta.pending) delta = session.advance(1);
    assert.equal(session.byte_offset(1, 3), 4);
    assert.throws(() => session.byte_offset(1, 2), /UTF-16/);
    assert.throws(() => session.byte_offset(2 ** 32 + 1, 3), /32-bit/);
    const snapshot = session.current_findings();
    assert.equal(typeof snapshot, 'object');
    const span = snapshot.findings[0].finding.span;
    const edit = session.replace(snapshot.revision, span.start, span.end, 'boldly');
    assert.equal(edit.revision, 1);
    session.cancel();
    assert.equal(session.advance(1).cancelled, true);
    session.resume();
    while (session.advance(1).pending) {}
    assert.equal(session.current_findings().findings[0].finding.message, 'boldly');
    assert.throws(() => session.replace(0, 0, 4, 'é'), /obsolete/);
    for (let revision = 1; revision < 8; revision++) {
      session.replace(revision, 0, 4, revision % 2 ? '🧭' : '😀');
    }
    while (session.advance(1).pending) {}
    assert.equal(session.current_findings().revision, 8);
    assert.equal(session.byte_offset(1, 3), 4);
  } finally { session.free(); }
});

test('WASM agreement explanations and repairs use the requested revision', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, AnalysisSession } = await import(browser);
  await init({ module_or_path: await readFile(new URL('./bluepencil_web_bg.wasm', browser)) });
  const session = new AnalysisSession('🗝 She watch him.', 'plain', {
    diagnostics: ['agreement'], depth: 'local', agreement_strategy: 'selective',
  });
  try {
    while (session.advance(1).pending) {}
    const { revision, findings: [finding] } = session.current_findings();
    const explanation = session.explain_agreement(revision, finding.finding.span.start);
    assert.equal(explanation.outcome, 'repair');
    assert.equal(explanation.model_used, true);
    assert.ok(explanation.readings.some(reading => reading.role === 'noun'));
    assert.equal(session.apply_agreement(revision, finding.id).revision, revision + 1);
    assert.throws(() => session.apply_agreement(revision, finding.id), /obsolete/);
    assert.throws(() => session.explain_agreement(revision, finding.finding.span.start), /obsolete/);
    while (session.advance(1).pending) {}
    assert.deepEqual(session.current_findings().findings, []);
  } finally { session.free(); }
});
