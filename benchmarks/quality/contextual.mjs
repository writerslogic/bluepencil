// Test controlled cases and the unchanged IteraTeR human document test split.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { NativeAnalysisSession } = require(process.env.BLUEPENCIL_PACKAGE || '../../crates/bluepencil-node/index.js');

const cases = [
  ['echoes', 'echo', true, 'She dropped the lantern lantern and reached for the latch.'],
  ['echoes', 'echo', true, 'The lantern glowed against the wall. A lantern cast light into her eyes.'],
  ['echoes', 'echo', false, '“Please, please,” she whispered.'],
  ['echoes', 'echo', false, '“Really?” he asked. “Really,” she answered.'],
  ['echoes', 'echo', false, 'We remember winter. We remember exile. We remember home.'],
  ['echoes', 'echo', false, '“Reckon I am,” he said. “Reckon so,” she replied.'],
  ['echoes', 'echo', false, 'She shut the window. The lantern went out.'],
  ['starters', 'repeated-starter', true, 'She crossed the yard. She opened the gate. She turned the key.'],
  ['starters', 'repeated-starter', false, 'We remember winter. We remember exile. We remember home.'],
  ['starters', 'repeated-starter', false, 'The yard lay empty. She opened the gate. Inside, three lights flickered.'],
  ['rhythm', 'monotony', true, 'The lamp went dark. A mouse ran out. The cat looked up. She held her breath.'],
  ['rhythm', 'monotony', false, 'We remember winter. We remember exile. We remember home. We remember joy.'],
  ['rhythm', 'monotony', false, 'She stopped. Across a wide courtyard, someone in a blue coat waved a brass key over his head. Nobody moved. Then a crow called.'],
  ['cliches', 'cliche-idiom', true, 'Solving it would be a piece of cake.'],
  ['cliches', 'cliche-idiom', false, 'She cut a piece of cake.'],
  ['cliches', 'cliche-idiom', false, '“It’s a piece of cake,” she said.'],
  ['cliches', 'cliche-fiction', true, 'Her heart was hammering wildly against her ribs.'],
  ['cliches', 'cliche-fiction', false, 'The carpenter hammered at the ribs of the hull.'],
  ['cliches', 'cliche-fiction', true, 'She felt a sudden pang of regret.'],
  ['cliches', 'ai-prose', true, 'His face held a strange mix of pride and fear.'],
  ['cliches', 'ai-prose', false, 'She poured the mix of flour and salt into a bowl that held a pint.'],
  ['repetition', 'repeated-phrase', true, 'Open the long black gate. She opened the long black gate. He opened the long black gate.'],
  ['repetition', 'repeated-phrase', false, 'Open the long black gate. She opened the long green gate. He opened the short red gate.'],
];

function findings(text, diagnostics) {
  const session = new NativeAnalysisSession(text, 'plain', { diagnostics, include_names: true });
  let delta;
  do {
    delta = session.advance(32, 100);
    assert.ok(!delta.resource_limited);
  } while (delta.pending);
  return session.currentFindings().findings.map(f => f.finding);
}

function ratio(numerator, denominator) {
  return denominator ? numerator / denominator : null;
}

const controlled = {};
for (const [diagnostic, rule, expected, text] of cases) {
  const hits = findings(text, [diagnostic]).filter(f => f.rule === rule);
  const score = controlled[rule] ||= { tp: 0, fp: 0, tn: 0, fn: 0 };
  score[expected ? hits.length ? 'tp' : 'fn' : hits.length ? 'fp' : 'tn']++;
}
for (const score of Object.values(controlled)) {
  score.precision = ratio(score.tp, score.tp + score.fp);
  score.recall = ratio(score.tp, score.tp + score.fn);
  score.control_alert_rate = ratio(score.fp, score.fp + score.tn);
}
const output = { controlled };

if (process.argv[2]) {
  const input = readFileSync(process.argv[2]);
  const hash = createHash('sha256').update(input).digest('hex');
  assert.equal(hash, 'b3f371261389662eebd8395f8b78020eef84a85218c03b2df6823d2c7f551b4b');
  const rows = input.toString().trim().split('\n').map(line => JSON.parse(line));
  const results = {};
  const echoProxy = { annotated_edits: 0, detected: 0 };
  const diagnostics = ['adverbs', 'filter', 'hedges', 'cliches', 'passive', 'nominalizations', 'rhythm', 'starters', 'echoes', 'repetition'];
  for (const row of rows) {
    const { before_revision: before, after_revision: after } = row;
    const beforeFindings = findings(before, diagnostics);
    const afterFindings = findings(after, diagnostics);
    const scalars = [...before];
    const edits = row.edit_actions.flatMap(action => {
      const { start_char_pos: start, end_char_pos: end } = action;
      const text = scalars.slice(start, end).join('');
      if (!text || text !== action.before || !['clarity', 'fluency', 'style'].includes(action.major_intent)) return [];
      const byte = Buffer.byteLength(scalars.slice(0, start).join(''));
      return [{ start: byte, end: byte + Buffer.byteLength(text), action }];
    });
    for (const f of beforeFindings) {
      const count = results[f.rule] ||= { before: 0, after: 0, overlaps_human_edit: 0 };
      count.before++;
      count.overlaps_human_edit += Number(edits.some(edit => edit.start < f.span.end && f.span.start < edit.end));
    }
    for (const f of afterFindings) {
      const count = results[f.rule] ||= { before: 0, after: 0, overlaps_human_edit: 0 };
      count.after++;
    }
    for (const edit of edits) {
      const word = edit.action.before.trim().toLowerCase();
      if (edit.action.major_intent !== 'fluency' || !/^\p{L}{4,}$/u.test(word)
          || edit.action.after.trim().toLowerCase().includes(word)) continue;
      const earlier = Buffer.from(before).subarray(0, edit.start).toString().toLowerCase().match(/\p{L}+/gu) || [];
      if (!earlier.slice(-50).includes(word)) continue;
      echoProxy.annotated_edits++;
      echoProxy.detected += Number(beforeFindings.some(f => f.rule === 'echo' && f.span.start < edit.end && edit.start < f.span.end));
    }
  }
  output.human_annotated_test = { documents: rows.length, input_sha256: hash, rules: results, echo_edit_proxy: echoProxy };
}
console.log(JSON.stringify(output, null, 2));
