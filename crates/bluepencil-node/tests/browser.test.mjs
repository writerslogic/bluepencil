import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
test('installed browser WASM analyzes prose', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, analyze, analyze_full, Manuscript } = await import(browser);
  const bytes = await readFile(new URL('./bluepencil_web_bg.wasm', browser));
  await init({ module_or_path: bytes });
  assert.ok(JSON.parse(analyze('The river was very cold.', 'plain')));
  for (const read of [analyze, analyze_full]) assert.throws(() => read('bad\uD800', 'plain'), /UTF-16/);
  assert.throws(() => new Manuscript('bad\uDC00', 'plain'), /UTF-16/);
  const book = new Manuscript('😀\uFFFD She walked very slowly.', 'plain');
  try {
    while (!book.finished()) book.advance();
    const before = book.summary();
    for (const offset of [-1, 0.5, NaN, Infinity, 2 ** 32, 2 ** 32 + 2]) {
      assert.throws(() => book.replace(offset, offset, 'bad'), /32-bit/);
      assert.throws(() => book.prioritize(0, offset), /32-bit/);
      assert.throws(() => book.visible(offset, offset, '[]'), /32-bit/);
      assert.throws(() => book.chart(0, offset, 'whole', 'auto'), /32-bit/);
    }
    assert.throws(() => book.replace(1, 2, 'bad'), /UTF-16/);
    assert.throws(() => book.replace(2, 3, '\uD800'), /UTF-16/);
    assert.equal(book.summary(), before);
    book.replace(2, 3, '🧭');
    assert.equal(JSON.parse(book.progress()).length, JSON.parse(before).length + 1);
  } finally { book.free(); }
});

test('installed WASM session returns structured incremental results and precise positions', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, AnalysisSession } = await import(browser);
  await init({ module_or_path: await readFile(new URL('./bluepencil_web_bg.wasm', browser)) });
  const badViewport = { visible: { start: 1, end: 4 } };
  assert.throws(() => new AnalysisSession('😀', 'plain', badViewport), /viewport/);
  assert.throws(() => AnalysisSession.with_blocks('😀', [], badViewport), /viewport/);
  const session = new AnalysisSession('😀 She moved slowly.', 'plain', { diagnostics: ['adverbs'], depth: 'local' });
  try {
    let delta = session.advance(1);
    while (delta.pending) delta = session.advance(1);
    assert.equal(session.byte_offset(1, 3), 4);
    assert.throws(() => session.byte_offset(1, 2), /UTF-16/);
    assert.throws(() => session.byte_offset(2 ** 32 + 1, 3), /32-bit/);
    const snapshot = session.current_findings();
    assert.equal(typeof snapshot, 'object');
    assert.throws(() => session.configure(badViewport), /viewport/);
    assert.throws(() => session.configure([]), /request object/);
    assert.deepEqual(session.current_findings(), snapshot);
    const span = snapshot.findings[0].finding.span;
    const edit = session.replace(snapshot.revision, span.start, span.end, 'boldly now');
    assert.equal(edit.revision, 1);
    assert.deepEqual(edit.suffix_shift, { from_byte: span.end, shift: 4 });
    assert.deepEqual(edit.relocated, []);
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

test('WASM grammar returns clipped UTF-8 findings without advancing the session', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, AnalysisSession } = await import(browser);
  await init({ module_or_path: await readFile(new URL('./bluepencil_web_bg.wasm', browser)) });
  const text = '😀 They recieved  it.';
  const bytes = Buffer.from(text);
  const session = new AnalysisSession(text, 'plain', { diagnostics: ['adverbs'], extract_evidence: false });
  try {
    const before = session.current_findings();
    const result = session.selected_grammar({ limit: 1 });
    assert.equal(result.revision, before.revision);
    assert.equal(result.sequence, before.sequence);
    assert.equal(result.limited, true);
    assert.equal(result.findings.length, 1);
    const [typo] = result.findings;
    assert.equal(typo.kind, 'spelling');
    assert.equal(bytes.subarray(typo.span.start, typo.span.end).toString(), 'recieved');
    assert.equal(typo.replacements[0], 'received');
    const spaces = session.selected_grammar({ limit: 65536, selection: { spelling: false } });
    assert.equal(spaces.limited, false);
    assert.deepEqual(spaces.findings.map(hit => hit.kind), ['whitespace']);
    assert.deepEqual(spaces.findings[0].replacements, ['']);
    for (const limit of [0, 65537]) assert.throws(() => session.selected_grammar({ limit }), /finding limit/);
    for (const request of [
      [], {}, { limit: 1.5 }, { limit: 1, extra: true },
      { limit: 1, selection: [] }, { limit: 1, selection: { typo: true } },
    ]) {
      assert.throws(() => session.selected_grammar(request), /request/);
    }
    const split = { span: { start: 1, end: 4 }, upos: 'SYM', deprel: 'dep' };
    assert.throws(() => session.selected_grammar({ limit: 1, parse: [split] }), /parsed word/);
    session.cancel();
    assert.throws(() => session.selected_grammar({ limit: 1 }), /cancelled/);
    session.resume();
    assert.deepEqual(session.current_findings(), before);
  } finally { session.free(); }
});

test('WASM Graph requests and selected measurements track the same editor revision', async () => {
  const root = process.env.BLUEPENCIL_PACKAGE || resolve(import.meta.dirname, '..');
  const browser = pathToFileURL(resolve(root, 'browser/bluepencil_web.js'));
  const { default: init, AnalysisSession } = await import(browser);
  await init({ module_or_path: await readFile(new URL('./bluepencil_web_bg.wasm', browser)) });
  const text = '🌊\nZoë waits.';
  const session = AnalysisSession.with_blocks(text, [5], { extract_evidence: false });
  try {
    const key = {
      producer: 'narrative-graph@0.12.3', schema: 1, format: 'plain', language: 'en',
      projection: 'blocks-1', options: 'default', context: 'initial', segmentation: 'plain', scope: 'names_and_dialogue',
    };
    const input = { kind: key.scope, document: { mentions: [], dialogue: { lines: [], unattributed: 0 } } };
    const stamp = session.graph_stamp();
    assert.throws(() => session.expect_graph(stamp, Object.values(key)), /Graph key/);
    assert.throws(() => session.selected_measurements([]), /measurement/);
    const request = session.expect_graph(stamp, key);
    const installed = session.supply_graph(request.graph_stamp, key, text, input);
    assert.throws(() => session.clear_graph(Object.values(installed.graph_stamp)), /Graph stamp/);
    const previous = { ...key, producer: 'narrative-graph@0.12.2' };
    assert.throws(() => session.expect_graph(installed.graph_stamp, previous), /incompatible/);
    const before = session.selected_measurements({ editor: true, words: true, speech: true });
    assert.deepEqual(before.graph_stamp, installed.graph_stamp);
    assert.equal(before.evidence.speakers, 'pending');
    assert.equal(before.speech.dialogue_words, 0);
    assert.equal(before.editor.paragraphs, 2);
    assert.deepEqual(before.words.at(-1), { start: 10, end: 15 });
    const joined = session.replace_blocks(before.revision, 4, 5, '\n', []);
    assert.equal(joined.revision, before.revision + 1);
    assert.throws(() => session.supply_graph(installed.graph_stamp, key, text, input), /obsolete/);
    const after = session.selected_measurements({ editor: true, speech: true });
    assert.deepEqual(after.graph_stamp, joined.graph_stamp);
    assert.equal(after.editor.paragraphs, 1);
    assert.equal(after.speech, undefined);

    const end = Buffer.byteLength(text);
    const suffix = '\n42.\n“Go!” Élodie said.';
    session.replace_blocks(after.revision, end, end, suffix, [1, 5]);
    const edited = session.selected_measurements({ editor: true, sentences: true });
    assert.equal(edited.editor.paragraphs, 3);
    assert.equal(edited.editor.sentences, 3);
    assert.deepEqual(edited.sentences, [
      { start: 0, end }, { start: end + 5, end: end + Buffer.byteLength(suffix) },
    ]);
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
