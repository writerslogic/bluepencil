// Requires the native addon: `npm run build:debug` first.

const test = require('node:test');
const assert = require('node:assert');

const addon = process.env.BLUEPENCIL_PACKAGE ? require(process.env.BLUEPENCIL_PACKAGE) : require('../index.js');
const skip = false;

const prose =
  '# One\n\n' +
  '"We leave at dawn," Mara said softly. She really felt that the bridge was gone.\n' +
  '"And if the bridge is gone?" Tomas exclaimed.\n' +
  '"Then we swim." Mara shouldered the pack. The river was loud below them. ' +
  'It had rained for three days and the water was brown and fast. The water was very cold.\n\n' +
  '# Two\n\n' +
  'The decision was made by the council at the end of the day. ' +
  'The river was crossed. The river was wide. The river was deep.\n';

test('checkStyle locates adverbs, hedges, filter words, and passives', { skip }, () => {
  const r = addon.checkStyle(prose);
  assert.ok(r.words > 40);
  assert.ok(r.counts.adverbs >= 1, 'softly');
  assert.ok(r.counts.hedges >= 1, 'really/very');
  assert.ok(r.counts.filterWords >= 1, 'felt');
  assert.ok(r.counts.passive >= 1, 'was made');
  assert.strictEqual(r.findings.length, Object.values(r.counts).reduce((a, b) => a + b, 0));
  const f = r.findings[0];
  assert.ok(f.location.line >= 1 && f.location.column >= 1);
  assert.strictEqual(typeof f.location.excerpt, 'string');
  assert.ok(f.location.offset + f.location.length <= Buffer.byteLength(prose));
  assert.strictEqual(r.perThousand.adverbs, (r.counts.adverbs * 1000) / r.words);
});

test('checkStyle honours plain format and custom tics', { skip }, () => {
  assert.throws(() => addon.checkStyle('x', { format: 'rtf' }), /unknown format/);
  const plain = addon.checkStyle('# Not a heading really\n', { format: 'plain', tics: ['heading'] });
  assert.ok(plain.counts.tics >= 1);
  assert.ok(plain.findings.some((f) => f.rule === 'tic' && f.message === 'heading'));
});

test('findEchoes reports the same word reappearing within the window', { skip }, () => {
  const echoes = addon.findEchoes(prose, { window: 30, minLength: 5 });
  assert.ok(echoes.some((e) => e.word === 'river' || e.word === 'water' || e.word === 'bridge'));
  const e = echoes[0];
  assert.ok(e.second.offset > e.first.offset);
  assert.ok(e.distance > 0);
});

test('findRepeats returns recurring phrases with every location', { skip }, () => {
  const repeats = addon.findRepeats(prose, { minWords: 3, maxWords: 3, minCount: 2 });
  const hit = repeats.find((r) => r.phrase === 'the river was');
  assert.ok(hit, JSON.stringify(repeats));
  assert.strictEqual(hit.locations.length, hit.count);
});

test('analyzeRhythm summarises sentence lengths', { skip }, () => {
  const r = addon.analyzeRhythm(prose, { long: 10 });
  assert.strictEqual(r.lengths.length, r.summary.count);
  assert.ok(r.findings.some((f) => f.rule === 'long-sentence'));
  assert.strictEqual(typeof r.variation, 'number');
});

test('sentenceStarters flags runs opening the same way', { skip }, () => {
  const s = addon.sentenceStarters(prose, { run: 3 });
  assert.ok(s.sentence.some((w) => w.word === 'the'));
  assert.ok(s.findings.some((f) => f.rule === 'repeated-starter'));
});

test('analyzeDialogue names speakers from the cast and rejects a shared alias', { skip }, () => {
  const text = '“Come in,” said Lizzy.\n\n“Thank you,” said Jane.';
  const cast = { characters: [{ name: 'Elizabeth Bennet', aliases: ['Lizzy'] }] };
  const [first] = addon.analyzeDialogue(text, { format: 'plain', cast }).attributions;
  assert.strictEqual(first.speaker, 'Elizabeth Bennet');
  assert.strictEqual(typeof first.speakerConfidence, 'number');
  const shared = { characters: [{ name: 'Elizabeth Bennet', aliases: ['Lizzy'] }, { name: 'Jane', aliases: ['Lizzy'] }] };
  assert.throws(() => addon.analyzeDialogue(text, { cast: shared }), /names both/);
});

test('analyzeDialogue classifies tags and measures the ratio', { skip }, () => {
  const d = addon.analyzeDialogue(prose);
  assert.ok(d.ratio.dialogueWords > 0 && d.ratio.ratio > 0 && d.ratio.ratio < 1);
  assert.ok(d.attributions.length >= 3);
  assert.ok(d.plainTags >= 1, 'said');
  assert.ok(d.showyTags >= 1, 'exclaimed');
  assert.ok(d.adverbTags >= 1, 'said softly');
  assert.strictEqual(d.plainTags + d.showyTags + d.untagged, d.attributions.length);
  assert.ok(d.bySection.length >= 1);
});

test('sectionArc profiles each heading', { skip }, () => {
  const arc = addon.sectionArc(prose);
  assert.deepStrictEqual(arc.map((s) => s.section), ['One', 'Two']);
  assert.ok(arc[0].dialogueRatio > arc[1].dialogueRatio);
});

test('report aggregates everything with sane shapes', { skip }, () => {
  const r = addon.report(prose, { top: 5 });
  assert.strictEqual(r.counts.words, r.readability.words);
  assert.ok(r.readability.fleschKincaidGrade > 0);
  assert.ok(r.diversity.unique <= r.diversity.words);
  assert.ok(r.topWords.length <= 5);
  assert.ok(r.sentenceLengths.max >= r.sentenceLengths.min);
  assert.strictEqual(r.style.adverbs, addon.checkStyle(prose).counts.adverbs);
});

test('empty input is safe everywhere', { skip }, () => {
  assert.strictEqual(addon.checkStyle('').words, 0);
  assert.deepStrictEqual(addon.findEchoes(''), []);
  assert.deepStrictEqual(addon.findRepeats(''), []);
  assert.deepStrictEqual(addon.sectionArc(''), []);
  assert.strictEqual(addon.analyzeDialogue('').attributions.length, 0);
  assert.strictEqual(addon.report('').counts.words, 0);
});

test('retained worker preserves revision, Unicode, cancellation, and local finding identities', async (t) => {
  const source = '😀 She moved slowly.\n\nHe moved quietly.';
  const session = new addon.AnalysisSession(source, 'plain', { diagnostics: ['adverbs'], depth: 'local' });
  t.after(() => session.close());
  function finalized(revision) {
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => { session.off('delta', listener); reject(new Error('analysis did not finalize')); }, 5000);
      const listener = delta => {
        if (delta.revision !== revision || !delta.status.every(s => s.assessment === 'finalized')) return;
        clearTimeout(timeout); session.off('delta', listener); resolve(delta);
      };
      session.on('delta', listener);
    });
  }
  const initial = finalized(0);
  await session.ready;
  await initial;
  const before = await session.currentFindings();
  const retained = before.findings.find(f => f.finding.message === 'quietly').id;
  assert.deepStrictEqual(await session.utf16Position(4), { line: 1, column: 3 });
  assert.strictEqual(await session.byteOffset(1, 3), 4);
  await assert.rejects(session.byteOffset(1, 2), /UTF-16/);
  await session.cancel();
  const at = Buffer.byteLength(source.slice(0, source.indexOf('slowly')));
  const edit = await session.replace(at, at + 6, 'boldly');
  assert.strictEqual(edit.revision, 1);
  assert.ok(edit.removed.length > 0);
  const paused = await session.currentFindings();
  assert.ok(paused.status.some(s => s.assessment !== 'finalized'));
  const resumed = finalized(1);
  await session.resume();
  await resumed;
  const after = await session.currentFindings();
  assert.strictEqual(after.revision, 1);
  assert.ok(after.findings.some(f => f.finding.message === 'boldly'));
  assert.strictEqual(after.findings.find(f => f.finding.message === 'quietly').id, retained);
  await assert.rejects(session.replace(2 ** 32, 2 ** 32, 'x'), /32-bit/);
  await assert.rejects(session.replace(2, 1, 'x'), /invalid UTF-8 edit range/);
  const latest = finalized(13);
  const edits = Array.from({ length: 12 }, (_, index) => session.replace(0, 4, index % 2 ? '😀' : '🧭'));
  const completed = await Promise.all(edits);
  assert.strictEqual(completed.at(-1).revision, 13);
  await latest;
  assert.strictEqual((await session.currentFindings()).revision, 13);
});

test('worker stops at the retained memory budget and resumes after reconfiguration', async (t) => {
  const session = new addon.AnalysisSession('😀 She moved slowly.', 'plain', {
    diagnostics: ['adverbs'], depth: 'local', memory_budget_bytes: 1,
  });
  t.after(() => session.close());
  const limited = new Promise(resolve => session.once('delta', resolve));
  await session.ready;
  assert.ok((await limited).resource_limited);
  const complete = new Promise(resolve => session.once('delta', resolve));
  await session.configure({ diagnostics: ['adverbs'], depth: 'local' });
  assert.strictEqual((await complete).pending, 0);
  assert.strictEqual((await session.currentFindings()).findings[0].finding.message, 'slowly');
});

test('agreement exposes a replacement and its subject in the current revision', async (t) => {
  const source = '🗝 The keys, along with the map, is missing.';
  const session = new addon.AnalysisSession(source, 'plain', {
    diagnostics: ['agreement'], depth: 'local', agreement_strategy: 'lattice',
  });
  t.after(() => session.close());
  const analyzed = new Promise(resolve => session.once('delta', resolve));
  await session.ready;
  const { added: [finding], pending } = await analyzed;
  assert.strictEqual(pending, 0);
  assert.strictEqual(finding.replacement, 'are');
  const bytes = Buffer.from(source);
  const { start, end } = finding.finding.span;
  assert.strictEqual(bytes.subarray(start, end).toString(), 'is');
  assert.strictEqual(bytes.subarray(finding.related.start, finding.related.end).toString(), 'keys');
  const explanation = await session.explainAgreement(0, start);
  assert.strictEqual(explanation.outcome, 'repair');
  assert.strictEqual(explanation.readings[0].subject.relation, 'interrupted');
  assert.ok(explanation.readings.some(reading => reading.replacement === null));
  assert.strictEqual(await session.explainAgreement(0, 0), null);
  const edit = await session.applyAgreement(0, finding.id);
  assert.ok(edit.removed.includes(finding.id));
  await assert.rejects(session.applyAgreement(0, finding.id), /obsolete/);
  await assert.rejects(session.explainAgreement(0, start), /obsolete/);
  assert.deepStrictEqual((await session.currentFindings()).findings, []);
});
