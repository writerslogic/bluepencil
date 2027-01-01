const assert = require('node:assert/strict');
const { on } = require('node:events');
const { mkdtempSync, readFileSync, rmSync, writeFileSync } = require('node:fs');
const { tmpdir } = require('node:os');
const { join } = require('node:path');
const { test } = require('node:test');
const { Worker } = require('node:worker_threads');

test('a dismissal belongs to a displayed finding, edit and project configuration', { timeout: 15000 }, async t => {
  const root = mkdtempSync(join(tmpdir(), 'bluepencil-editor-'));
  const config = join(root, 'bluepencil.toml');
  const worker = new Worker(join(__dirname, '../out/analysis-worker.js'));
  const replies = on(worker, 'message', { signal: t.signal });
  t.after(async () => {
    await worker.terminate();
    rmSync(root, { recursive: true });
  });
  let shown;
  async function until(type) {
    for (;;) {
      const { value: [reply] } = await replies.next();
      if (reply.type === 'error') assert.fail(reply.message);
      if (reply.type === 'findings') shown = reply;
      if (reply.type === type) return reply;
    }
  }
  async function analyze(message) {
    worker.postMessage(message);
    worker.postMessage({ type: 'report', id: 1 });
    const { version, generation, configuration, analysis } = await until('report');
    assert.equal(analysis.evidence.speech, 'complete');
    assert.deepEqual([shown.version, shown.generation, shown.configuration], [version, generation, configuration]);
    const hit = shown.findings.find(f => f.rule === 'subject-verb-agreement');
    return hit && { type: 'dismiss', root, version, generation, configuration, passage: hit.passage, rule: hit.rule };
  }
  async function dismiss(request) {
    worker.postMessage(request);
    return (await until('dismissed')).error;
  }
  const text = '🦊 A sign.\n\nThe box of nails were heavy.';
  const viewport = { from: 0, to: text.length };
  const file = join(root, 'draft.txt');
  const words = join(root, 'stopwords.txt');
  const settings = '[review]\nconfidence = 0\n[lexicon.files]\nstopwords = ["stopwords.txt"]\n';
  writeFileSync(words, 'lantern\n');
  writeFileSync(config, settings);
  const first = await analyze({ type: 'initialize', file, text, format: 'plain', version: 1, generation: 0, viewport });
  assert.ok(first);
  const moved = await analyze({
    type: 'edit', version: 2, generation: 1, viewport, changes: [{ from: 0, to: 2, text: '🌊' }],
  });
  assert.ok(moved);
  assert.equal(first.passage, moved.passage);
  assert.match(await dismiss(first), /no longer current/);
  assert.match(await dismiss({ ...moved, rule: 'passive' }), /no longer current/);
  assert.match(await dismiss({ ...moved, root: join(root, 'elsewhere') }), /workspace folder/);
  writeFileSync(words, 'willow\n');
  assert.match(await dismiss(moved), /project changed/);
  assert.equal(readFileSync(config, 'utf8'), settings);
  const reloaded = await analyze({ type: 'configure' });
  assert.notEqual(reloaded.configuration, moved.configuration);
  const revised = settings.replace('0', '1');
  writeFileSync(config, revised);
  assert.match(await dismiss(reloaded), /project changed/);
  const current = await analyze({ type: 'configure' });
  assert.notEqual(current.configuration, reloaded.configuration);
  assert.match(await dismiss(reloaded), /no longer current/);
  assert.equal(readFileSync(config, 'utf8'), revised);
  assert.equal(await dismiss(current), undefined);
  assert.equal(await analyze({ type: 'configure' }), undefined);
  assert.match(await dismiss(current), /no longer current/);
  assert.equal(readFileSync(config, 'utf8').match(/\[\[dismiss\]\]/g).length, 1);
});
