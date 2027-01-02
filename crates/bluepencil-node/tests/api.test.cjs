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
  assert.strictEqual(r.evidence.speech, 'complete');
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
  const quoted = addon.checkStyle('“Walk slowly,” Mara said. She nodded quietly.', { format: 'plain' });
  assert.strictEqual(quoted.findings.find(f => f.message === 'slowly').inDialogue, true);
  assert.strictEqual(quoted.findings.find(f => f.message === 'quietly').inDialogue, false);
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

test('incomplete name coverage blocks exclusions but preserves mechanical queries', { skip }, () => {
  const section = 1024 * 1024;
  const passage = 'We crossed the bridge and crossed the bridge again.';
  const options = { format: 'plain' };
  for (const bytes of [section - 1, section]) {
    const result = addon.analyzeDialogue(passage.padEnd(bytes), options);
    assert.strictEqual(result.evidence.names, 'complete');
  }
  const long = passage.padEnd(section + 1);
  const { evidence } = addon.analyzeDialogue(long, options);
  assert.strictEqual(evidence.speech, 'partial');
  assert.strictEqual(evidence.names, 'partial');
  assert.strictEqual(evidence.gaps[0].reason, 'boundary_context');
  assert.throws(() => addon.findEchoes(long, options), /incomplete name coverage.*includeNames/);
  const echoes = addon.findEchoes(long, { ...options, includeNames: true });
  assert.ok(echoes.some(e => e.first.excerpt === 'bridge' && e.second.excerpt === 'bridge'));
  assert.ok(addon.findRepeats(long, options).some(r => r.phrase === 'crossed the bridge'));
});

test('native repetition and run bounds reject wrapping and truncation', { skip }, () => {
  const text = 'Every night. Every night.';
  for (const maxWords of [31, 32]) {
    assert.ok(addon.findRepeats(text, { minWords: 1, maxWords, minCount: 2 }).length > 0);
  }
  assert.deepStrictEqual(addon.findRepeats(text, { minWords: 1, minCount: 3 }), []);
  for (const options of [{ minWords: 0 }, { maxWords: 33 }, { minWords: 4, maxWords: 3 }, { minCount: 1 }]) {
    assert.throws(() => addon.findRepeats(text, options), /invalid repetition or run bounds/);
  }
  for (const run of [-1, 1.5, NaN, Infinity, 2 ** 32 + 1]) {
    assert.throws(() => addon.findRepeats(text, { minCount: run }), /unsigned 32-bit integer/);
    assert.throws(() => addon.sentenceStarters(text, { run }), /unsigned 32-bit integer/);
    assert.throws(() => addon.analyzeRhythm(text, { run }), /unsigned 32-bit integer/);
  }
  for (const analyze of [addon.sentenceStarters, addon.analyzeRhythm]) {
    assert.throws(() => analyze(text, { run: 0 }), /invalid repetition or run bounds/);
    for (const run of [1, 2]) assert.ok(Array.isArray(analyze(text, { run }).findings));
  }
});

test('analyzeRhythm summarises sentence lengths', { skip }, () => {
  const r = addon.analyzeRhythm(prose, { long: 10 });
  assert.strictEqual(r.evidence.speech, 'complete');
  assert.strictEqual(r.lengths.length, r.summary.count);
  assert.ok(r.findings.some((f) => f.rule === 'long-sentence'));
  assert.strictEqual(typeof r.variation, 'number');
});

test('sentenceStarters flags runs opening the same way', { skip }, () => {
  const s = addon.sentenceStarters(prose, { run: 3 });
  assert.strictEqual(s.evidence.speech, 'complete');
  assert.ok(s.sentence.some((w) => w.word === 'the'));
  assert.ok(s.findings.some((f) => f.rule === 'repeated-starter'));
});

test('analyzeDialogue names speakers from the cast and rejects a shared alias', { skip }, () => {
  const text = '“Come in,” said Lizzy.\n\n“Thank you,” said Jane.';
  const cast = { characters: [{ name: 'Elizabeth Bennet', aliases: ['Lizzy'] }] };
  const [first] = addon.analyzeDialogue(text, { format: 'plain', cast }).attributions;
  assert.strictEqual(first.speaker, 'Elizabeth Bennet');
  assert.strictEqual(typeof first.speakerConfidence, 'number');
  assert.strictEqual(first.supplied, false);
  const slice = ({ offset, length }) => Buffer.from(text).subarray(offset, offset + length).toString();
  assert.match(slice(first.dialogue), /Come in/);
  assert.ok(slice(first.turn).includes(slice(first.dialogue)));
  assert.match(slice(first.reporting), /said/);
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
  assert.ok(arc.every(row => row.speechCoverage === 'complete'));
});

test('report aggregates everything with sane shapes', { skip }, () => {
  const r = addon.report(prose, { top: 5 });
  assert.deepStrictEqual(r.evidence, { names: 'complete', speech: 'complete', speakers: 'complete', gaps: [] });
  assert.strictEqual(r.readabilityMethod, 'blue_pencil');
  assert.strictEqual(r.readabilityAvailability, 'complete');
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
  const empty = addon.report('');
  assert.strictEqual(empty.counts.words, 0);
  assert.strictEqual(empty.readability.fleschKincaidGrade, 0);
  assert.strictEqual(empty.readabilityAvailability, 'insufficient_sample');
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
  const second = before.findings.find(f => f.finding.message === 'quietly');
  const retained = second.id;
  assert.deepStrictEqual(await session.utf16Position(4), { line: 1, column: 3 });
  assert.strictEqual(await session.byteOffset(1, 3), 4);
  await assert.rejects(session.byteOffset(1, 2), /UTF-16/);
  await session.cancel();
  const at = Buffer.byteLength(source.slice(0, source.indexOf('slowly')));
  const edit = await session.replace(at, at + 6, 'boldly now');
  assert.strictEqual(edit.revision, 1);
  assert.deepStrictEqual(edit.suffix_shift, { from_byte: at + 6, shift: 4 });
  assert.deepStrictEqual(edit.relocated, []);
  assert.ok(edit.removed.length > 0);
  const paused = await session.currentFindings();
  assert.ok(paused.status.some(s => s.assessment !== 'finalized'));
  const resumed = finalized(1);
  await session.resume();
  await resumed;
  const after = await session.currentFindings();
  assert.strictEqual(after.revision, 1);
  assert.ok(after.findings.some(f => f.finding.message === 'boldly'));
  const shifted = after.findings.find(f => f.finding.message === 'quietly');
  assert.strictEqual(shifted.id, retained);
  assert.strictEqual(shifted.finding.span.start, second.finding.span.start + edit.suffix_shift.shift);
  await assert.rejects(session.replace(2 ** 32, 2 ** 32, 'x'), /32-bit/);
  await assert.rejects(session.replace(2, 1, 'x'), /invalid UTF-8 edit range/);
  const latest = finalized(13);
  const edits = Array.from({ length: 12 }, (_, index) => session.replace(0, 4, index % 2 ? '😀' : '🧭'));
  const completed = await Promise.all(edits);
  assert.strictEqual(completed.at(-1).revision, 13);
  await latest;
  assert.strictEqual((await session.currentFindings()).revision, 13);
});

test('queued requests preserve in-flight additions in worker order', { timeout: 10000 }, async (t) => {
  const prefix = 'She moved slowly.\n';
  const source = prefix + 'He waited.';
  const config = { diagnostics: ['adverbs'], depth: 'local', extract_evidence: false };
  const session = new addon.AnalysisSession(source, 'plain', config, [prefix.length]);
  t.after(() => session.close());
  const progress = [];
  const finished = new Promise(resolve => {
    session.on('delta', delta => {
      progress.push(delta);
      if (delta.revision === 1 && !delta.pending) resolve();
    });
  });
  const queued = new Promise(resolve => {
    // Submit before the session's listener handles an actual addition, without racing a timer.
    function submit(message) {
      if (message.type !== 'delta' || !message.value.added.length) return;
      session._worker.off('message', submit);
      resolve(Promise.all([
        assert.rejects(session.replaceBlocks(1, 0, 3, 'She', []), /obsolete/),
        assert.rejects(session.configure({ ...config, repeat_max: 0 }), /invalid repetition/),
        session.replaceBlocks(0, 0, 3, 'She', []),
        session.configure(config),
      ]));
    }
    session._worker.prependListener('message', submit);
  });
  await session.ready;
  const [, , unchanged, configured] = await queued;
  const additions = progress.flatMap(delta => delta.added);
  assert.deepStrictEqual(additions.map(hit => hit.finding.message), ['slowly']);
  assert.strictEqual(unchanged.revision, 0);
  assert.ok(progress[0].sequence < unchanged.sequence && unchanged.sequence < configured.sequence);
  const edit = await session.replaceBlocks(0, prefix.length, source.length, 'He waited quietly.', []);
  const earlier = progress.length;
  await finished;
  await session.cancel();
  assert.ok(progress.length > earlier);
  assert.ok(progress.slice(earlier).every(delta => delta.revision === edit.revision && delta.sequence > edit.sequence));
  const snapshot = await session.currentFindings();
  assert.ok(snapshot.findings.some(hit => hit.id === additions[0].id));
  assert.ok(snapshot.findings.some(hit => hit.finding.message === 'quietly'));
});

test('worker rejects unpaired surrogates before they can change the source', async (t) => {
  assert.throws(() => new addon.NativeAnalysisSession('bad\uDC00', 'plain'), /UTF-16/);
  const invalid = new addon.AnalysisSession('bad\uD800', 'plain');
  t.after(() => invalid.close());
  await assert.rejects(invalid.ready, /UTF-16/);
  const session = new addon.AnalysisSession('😀\uFFFD', 'plain', { extract_evidence: false });
  t.after(() => session.close());
  await session.ready;
  await session.cancel();
  const before = await session.currentFindings();
  await assert.rejects(session.replace(4, 7, '\uDC00'), /UTF-16/);
  assert.deepStrictEqual(await session.currentFindings(), before);
  const edit = await session.replace(4, 7, '🧭');
  assert.strictEqual(edit.revision, before.revision + 1);
  assert.strictEqual(await session.byteOffset(1, 5), 8);
});

test('editor separators and hard breaks can change without changing the UTF-8 source', async (t) => {
  const source = '“Zoë\nwaits\nOutside.';
  const first = Buffer.byteLength('“Zoë\n');
  const second = Buffer.byteLength('“Zoë\nwaits\n');
  const config = { extract_evidence: false, diagnostics: ['adverbs'] };
  const session = new addon.AnalysisSession(source, 'plain', config, Object.freeze([second]));
  t.after(() => session.close());
  const initial = await session.ready;
  await session.cancel();
  const measure = () => session.selectedMeasurements({ editor: true, paragraphs: true });
  const before = await measure();
  assert.strictEqual(before.editor.words, 3);
  assert.strictEqual(before.editor.paragraphs, 2);
  assert.strictEqual(before.editor.dialogue_words, 2);
  assert.deepStrictEqual(before.paragraphs, [
    { start: 0, end: second - 1 }, { start: second, end: Buffer.byteLength(source) },
  ]);

  const split = await session.replaceBlocks(initial.revision, first - 1, first, '\n', [1]);
  assert.strictEqual(split.revision, initial.revision + 1);
  assert.ok(split.graph_stamp.generation > initial.graph_stamp.generation);
  const after = await measure();
  assert.strictEqual(after.editor.paragraphs, 3);
  assert.strictEqual(after.editor.dialogue_words, 1);
  assert.deepStrictEqual(after.paragraphs[1], { start: first, end: second - 1 });
  await assert.rejects(session.replaceBlocks(initial.revision, first - 1, first, '\n', []), /obsolete/);
  await assert.rejects(session.replaceBlocks(2 ** 53, 0, 0, '', []), /revision/);
  await assert.rejects(session.replaceBlocks(split.revision, 1, 2, '', []), /UTF-8/);
  await assert.rejects(session.replaceBlocks(split.revision, 0, 0, '\uD800', []), /UTF-16/);
  await assert.rejects(session.replaceBlocks(split.revision, 0, 2 ** 32, '', []), /32-bit/);
  const replacement = '🧭\nA\n';
  for (const starts of [null, undefined, '5', new Uint32Array([5]), new Array(1), ['5'], [0], [-1], [1.5],
    [NaN], [Infinity], [2 ** 32], [3], [4], [5, 5], [7, 5], [8]]) {
    await assert.rejects(session.replaceBlocks(split.revision, 0, first, replacement, starts));
  }
  assert.deepStrictEqual(await measure(), after);

  const joined = await session.replaceBlocks(split.revision, first - 1, first, '\n', []);
  assert.strictEqual(joined.revision, split.revision + 1);
  assert.deepStrictEqual((await measure()).editor, before.editor);
  const edit = await session.replaceBlocks(joined.revision, second, second, replacement, [5, 7]);
  assert.strictEqual(edit.revision, joined.revision + 1);
  assert.strictEqual((await measure()).editor.paragraphs, 4);
});

test('editor layout requires an explicit array on a plain session', async (t) => {
  for (const [format, starts] of [['markdown', []], ['plain', null], ['plain', [2]]]) {
    const invalid = new addon.AnalysisSession('é\nx', format, {}, starts);
    t.after(() => invalid.close());
    await assert.rejects(invalid.ready, /editor block/);
  }
  const ordinary = new addon.AnalysisSession('a\nb', 'plain');
  t.after(() => ordinary.close());
  await ordinary.ready;
  await assert.rejects(ordinary.replaceBlocks(0, 1, 2, '\n', [1]), /editor blocks/);
  const explicit = new addon.AnalysisSession('Café.\nnext. 42.', 'plain', { extract_evidence: false }, []);
  t.after(() => explicit.close());
  await explicit.ready;
  const view = await explicit.selectedMeasurements({ editor: true, sentences: true });
  assert.strictEqual(view.editor.paragraphs, 1);
  assert.strictEqual(view.editor.sentences, 3);
  assert.deepStrictEqual(view.sentences, [{ start: 0, end: 6 }, { start: 7, end: 12 }]);
});

test('worker stops at the retained memory budget and resumes after reconfiguration', async (t) => {
  const session = new addon.AnalysisSession('😀 She moved slowly.', 'plain', {
    diagnostics: ['adverbs'], depth: 'local', memory_budget_bytes: 1,
  });
  t.after(() => session.close());
  let lastSequence;
  session.on('delta', delta => { lastSequence = delta.sequence; });
  async function readWithoutAdvancing(sequence) {
    assert.strictEqual((await session.currentFindings()).sequence, sequence);
    assert.strictEqual((await session.measurements()).sequence, sequence);
    assert.strictEqual((await session.selectedMeasurements({ words: true })).sequence, sequence);
    const { line, column } = await session.utf16Position(4);
    assert.strictEqual(await session.byteOffset(line, column), 4);
    assert.strictEqual((await session.currentFindings()).sequence, sequence);
    assert.strictEqual(lastSequence, sequence);
  }
  const limited = new Promise(resolve => session.once('delta', resolve));
  await session.ready;
  const paused = await limited;
  assert.ok(paused.resource_limited);
  await readWithoutAdvancing(paused.sequence);
  const complete = new Promise(resolve => session.once('delta', resolve));
  await session.configure({ diagnostics: ['adverbs'], depth: 'local' });
  const settled = await complete;
  assert.strictEqual(settled.pending, 0);
  await readWithoutAdvancing(settled.sequence);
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

test('worker binds Graph reads to the source and generation without losing local findings', { timeout: 10000 }, async (t) => {
  const passage = '😀 Zoë said softly, “Go now.” ';
  const source = passage + '\uFFFD';
  const bytes = Buffer.from(source);
  const span = text => {
    const start = bytes.indexOf(text);
    assert.ok(start >= 0);
    return [start, start + Buffer.byteLength(text)];
  };
  const session = new addon.AnalysisSession(source, 'plain', {
    diagnostics: ['adverbs', 'dialogue-tags', 'unclear-speaker'], extract_evidence: false,
  });
  t.after(() => session.close());
  const delivered = [];
  const local = new Promise(resolve => {
    session.on('delta', delta => {
      delivered.push(...delta.added);
      if (!delta.pending) resolve();
    });
  });
  const key = {
    producer: 'narrative-graph@0.12.3', schema: 1, format: 'plain', language: 'en',
    projection: 'scene-1', options: 'default', context: 'initial', segmentation: 'plain', scope: 'full',
  };
  const line = {
    speaker: 'Zoë', supplied: true, confidence: 1, span: span('“Go now.”'),
    spoken_spans: [span('Go now.')], tag_span: span('Zoë said softly'),
  };
  const mentions = [{ id: 'Zoë', kind: 'name', span: span('Zoë') }];
  const dialogue = { lines: [line], unattributed: 0 };
  const lean = { kind: 'names_and_dialogue', document: { mentions, dialogue } };
  const document = {
    mentions, dialogue, characters: [], timeline: [], events: [], knowledge: [],
    analysis: { candidates: [], aggregates: [], conflicts: [] },
  };
  const full = { kind: 'full', document };
  const initial = await session.ready;
  await assert.rejects(session.expectGraph(initial.graph_stamp, { ...key, schema: 2 }), /incompatible/);
  await local;
  await session.cancel();
  const adverb = delivered.find(f => f.finding.message === 'softly');
  assert.ok(adverb);
  const request = await session.expectGraph(initial.graph_stamp, key);
  assert.strictEqual(request.revision, initial.revision);
  assert.ok(request.graph_stamp.generation > initial.graph_stamp.generation);
  assert.strictEqual(request.evidence.speech, 'pending');
  await assert.rejects(session.supplyGraph(initial.graph_stamp, key, source, full), /obsolete/);
  await assert.rejects(session.supplyGraph(request.graph_stamp, key, source, lean), /full Graph/);
  const installed = await session.supplyGraph(request.graph_stamp, key, source, full);
  assert.strictEqual(installed.evidence.speakers, 'complete');
  assert.strictEqual(installed.work.evidence_extractions, 0);
  const measured = await session.selectedMeasurements({ speech: true });
  assert.deepStrictEqual(measured.graph_stamp, installed.graph_stamp);
  assert.strictEqual(measured.speech.dialogue_words, 2);
  assert.strictEqual(measured.attributions[0].speaker, 'Zoë');
  assert.strictEqual(measured.attributions[0].supplied, true);
  assert.deepStrictEqual(measured.attributions[0].turn, { start: line.span[0], end: line.span[1] });
  assert.deepStrictEqual(measured.attributions[0].reporting, { start: line.tag_span[0], end: line.tag_span[1] });
  const { start, end } = measured.attributions[0].dialogue;
  assert.strictEqual(bytes.subarray(start, end).toString(), 'Go now.');
  const before = await session.currentFindings();
  assert.ok(before.findings.some(f => f.id === adverb.id));
  const stamp = before.graph_stamp;
  await assert.rejects(session.clearGraph([stamp.revision, stamp.generation]), /request object/);
  await assert.rejects(session.expectGraph(stamp, Object.values(key)), /request object/);
  await assert.rejects(session.expectGraph(stamp, { ...key, producer: 'narrative-graph@0.12.2' }), /incompatible/);
  await assert.rejects(session.clearGraph(request.graph_stamp), /obsolete/);
  const unpaired = passage + '\uD800';
  assert.notStrictEqual(unpaired, source);
  assert.deepStrictEqual(Buffer.from(unpaired), bytes);
  await assert.rejects(session.supplyGraph(stamp, key, unpaired, full), /UTF-16/);
  await assert.rejects(session.supplyGraph(stamp, key, source.replace('Go', 'No'), full), /source/);
  await assert.rejects(session.supplyGraph(stamp, { ...key, context: 'changed' }, source, full), /inputs/);
  const broken = { ...document, mentions: [{ ...mentions[0], span: [1, 4] }] };
  await assert.rejects(session.supplyGraph(stamp, key, source, { kind: 'full', document: broken }), /mention/);
  const gap = { span: [0, 4], reason: 'split_token' };
  const partial = { kind: 'partial', document, gaps: [gap] };
  await assert.rejects(session.supplyGraph(stamp, key, source, { ...partial, gaps: [] }), /gap/);
  for (const invalid of [{ ...gap, reason: 'failed' }, { ...gap, extra: true }]) {
    await assert.rejects(session.supplyGraph(stamp, key, source, { ...partial, gaps: [invalid] }), /invalid Graph transfer/);
  }
  assert.deepStrictEqual(await session.currentFindings(), before);
  assert.deepStrictEqual(await session.selectedMeasurements({ speech: true }), measured);
  const incomplete = await session.supplyGraph(stamp, key, source, partial);
  assert.strictEqual(incomplete.evidence.speech, 'partial');
  assert.deepStrictEqual(incomplete.evidence.gaps, [{ span: { start: 0, end: 4 }, reason: 'split_token' }]);
  assert.strictEqual((await session.selectedMeasurements({ speech: true })).speech, undefined);
  const cleared = await session.clearGraph(incomplete.graph_stamp);
  assert.strictEqual(cleared.evidence.names, 'pending');
  await assert.rejects(session.supplyGraph(incomplete.graph_stamp, key, source, partial), /obsolete/);
  const nextKey = { ...key, scope: 'names_and_dialogue' };
  const next = await session.expectGraph(cleared.graph_stamp, nextKey);
  const names = await session.supplyGraph(next.graph_stamp, nextKey, source, lean);
  assert.strictEqual(names.evidence.speech, 'complete');
  assert.strictEqual(names.evidence.speakers, 'pending');
  assert.strictEqual(names.work.evidence_extractions, 0);
});

test('worker grammar applies the dictionary before clipping without advancing diagnostics', { timeout: 10000 }, async (t) => {
  const text = '😀 They recieved it. She held the the letter.';
  const bytes = Buffer.from(text);
  const session = new addon.AnalysisSession(text, 'plain', { diagnostics: [], extract_evidence: false });
  t.after(() => session.close());
  const analyzed = new Promise(resolve => session.once('delta', resolve));
  await session.ready;
  assert.strictEqual((await analyzed).pending, 0);
  const before = await session.currentFindings();
  const result = await session.selectedGrammar({ limit: 1 });
  assert.strictEqual(result.revision, before.revision);
  assert.strictEqual(result.sequence, before.sequence);
  assert.strictEqual(result.language, 'en');
  assert.strictEqual(result.limited, true);
  assert.strictEqual(result.findings.length, 1);
  const [typo] = result.findings;
  assert.strictEqual(typo.kind, 'spelling');
  assert.strictEqual(bytes.subarray(typo.span.start, typo.span.end).toString(), 'recieved');
  assert.strictEqual(typo.replacements[0], 'received');
  const muted = await session.selectedGrammar({ limit: 1, selection: { dictionary: ['Recieved'] } });
  assert.strictEqual(muted.limited, false);
  assert.deepStrictEqual(muted.findings.map(hit => hit.kind), ['repetition']);
  assert.strictEqual(muted.findings[0].span.start, bytes.lastIndexOf('the'));
  for (const limit of [65535, 65536]) {
    const all = await session.selectedGrammar({ limit });
    assert.deepStrictEqual(all.findings, [typo, ...muted.findings]);
    assert.strictEqual(all.limited, false);
  }
  for (const limit of [0, 65537]) await assert.rejects(session.selectedGrammar({ limit }), /finding limit/);
  for (const request of [
    [], {}, { limit: 1.5 }, { limit: 1, extra: true },
    { limit: 1, selection: [] }, { limit: 1, selection: { typo: true } },
  ]) {
    await assert.rejects(session.selectedGrammar(request), /request/);
  }
  await assert.rejects(session.selectedGrammar({ limit: 1, selection: { dictionary: [' '] } }), /grammar request/);
  const split = { span: { start: 1, end: 4 }, upos: 'SYM', deprel: 'dep' };
  await assert.rejects(session.selectedGrammar({ limit: 1, parse: [split] }), /parsed word/);
  assert.deepStrictEqual(await session.currentFindings(), before);
});

test('worker repetition outside English requires a parse with matching roles', async (t) => {
  const session = new addon.AnalysisSession('Vio el el perro.', 'plain', {
    language: 'es', diagnostics: [], extract_evidence: false,
  });
  t.after(() => session.close());
  await session.ready;
  const request = { limit: 1, selection: { spelling: false } };
  await assert.rejects(session.selectedGrammar({ limit: 1 }), /spelling/);
  await assert.rejects(session.selectedGrammar(request), /parse/);
  const parse = [
    { span: { start: 0, end: 3 }, upos: 'VERB', head: null, deprel: 'root' },
    { span: { start: 4, end: 6 }, upos: 'DET', head: 3, deprel: 'det' },
    { span: { start: 7, end: 9 }, upos: 'DET', head: 3, deprel: 'det:art' },
    { span: { start: 10, end: 15 }, upos: 'NOUN', head: 0, deprel: 'obj' },
  ];
  const result = await session.selectedGrammar({ ...request, parse });
  assert.strictEqual(result.language, 'es');
  assert.deepStrictEqual(result.findings.map(hit => hit.span), [parse[2].span]);
  parse[2].head = 0;
  assert.deepStrictEqual((await session.selectedGrammar({ ...request, parse })).findings, []);
});

test('worker measurements retain absolute UTF-8 coordinates and the legacy aggregate contract', async (t) => {
  const text = '😀 Outside.\n\nZoë moved slowly. The gate opened.';
  const bytes = Buffer.from(text);
  const session = new addon.AnalysisSession(text, 'plain', { diagnostics: ['adverbs'], extract_evidence: false });
  t.after(() => session.close());
  await session.ready;
  await session.cancel();
  const whole = await session.selectedMeasurements();
  assert.strictEqual(whole.schema, 1);
  assert.deepStrictEqual(whole.range, { start: 0, end: bytes.length });
  assert.strictEqual(whole.readability, undefined);
  assert.strictEqual(whole.words, undefined);
  const legacy = await session.measurements(true);
  assert.deepStrictEqual(whole.counts, legacy.counts);
  assert.deepStrictEqual((await session.selectedMeasurements({ readability: 'blue_pencil' })).readability.scores, legacy.readability);
  const range = { start: bytes.indexOf('Zoë'), end: bytes.length };
  const view = await session.selectedMeasurements({
    range, words: true, sentences: true, paragraphs: true, editor: true, readability: 'lens',
    repetition: true, nearby_window: 20, lens_echoes: true, rhythm: true, findings: true,
  });
  const slice = ({ start, end }) => bytes.subarray(start, end).toString();
  assert.deepStrictEqual(view.range, range);
  assert.deepStrictEqual(view.words.map(slice), ['Zoë', 'moved', 'slowly', 'The', 'gate', 'opened']);
  assert.deepStrictEqual(view.sentences.map(slice), ['Zoë moved slowly.', 'The gate opened.']);
  assert.deepStrictEqual(view.paragraphs, [range]);
  assert.strictEqual(view.editor.words, 6);
  assert.strictEqual(view.readability.method, 'lens');
  assert.strictEqual(view.readability.smog.availability, 'insufficient_sample');
  assert.strictEqual(view.repetition_status, 'finalized');
  assert.deepStrictEqual(view.rhythm.lengths, [3, 3]);
  assert.deepStrictEqual(view.status, (await session.currentFindings()).status);
  await assert.rejects(session.configure([]), /request object/);
  await assert.rejects(session.selectedMeasurements([]), /request object/);
  await assert.rejects(session.currentFindings(1, 4), /UTF-8/);
  await assert.rejects(session.selectedMeasurements({ range: { start: 1, end: 4 } }), /range/);
  await assert.rejects(session.selectedMeasurements({ nearby_window: 1 }), /repetition/);
  await assert.rejects(session.selectedMeasurements({ repetition: true, nearby_window: 0 }), /positive/);
  await assert.rejects(session.selectedMeasurements({ words: 'yes' }), /measurement/);
  assert.deepStrictEqual(await session.selectedMeasurements(), whole);
});
