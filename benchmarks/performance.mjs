// Use the same native package and corpus for fresh and retained trials.
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { performance, monitorEventLoopDelay } from 'node:perf_hooks';
const require = createRequire(import.meta.url);
const { AnalysisSession } = require(process.env.BLUEPENCIL_PACKAGE || '../crates/bluepencil-node/index.js');
const requested = Number(process.argv[2] || 100_000);
const edits = Number(process.argv[3] || 20);
const trials = Number(process.argv[4] || 5);
const mode = process.argv[5] || 'retained';
if (![requested, edits, trials].every(n => Number.isSafeInteger(n) && n > 0) || !['fresh', 'retained'].includes(mode)) {
  throw new Error('expected positive words, edits, trials and a fresh or retained mode');
}
const sentence = 'She moved very slowly beneath the window. The lantern was quietly extinguished. ';
const paragraph = `${sentence.repeat(32)}\n\n`;
let source = process.env.BLUEPENCIL_BENCH_SOURCE
  ? readFileSync(process.env.BLUEPENCIL_BENCH_SOURCE, 'utf8')
  : paragraph.repeat(Math.ceil(requested / (sentence.trim().split(/\s+/).length * 32)));
const character = source.indexOf('slowly');
if (character < 0) throw new Error('benchmark corpus has no edit anchor');
const byte = Buffer.byteLength(source.slice(0, character));
const config = { extract_evidence: !process.env.BLUEPENCIL_BENCH_WITHOUT_EXTRACTION };
const summary = items => {
  const sorted = [...items].sort((a, b) => a - b);
  const at = p => sorted[Math.ceil((sorted.length - 1) * p)] ?? null;
  return { count: sorted.length, p50_ms: at(.5), p95_ms: at(.95), p99_ms: at(.99) };
};
const histogram = monitorEventLoopDelay({ resolution: 1 });
histogram.enable();
const full = [], first = [], submit = [], accepted = [], useful = [], completed = [], unchanged = [], cancellation = [];
let session;
function completion(revision, started, firstUseful) {
  return new Promise((resolve, reject) => {
    let sawUseful = false;
    const timeout = setTimeout(() => done(new Error('analysis exceeded measurement timeout')), 180_000);
    const done = (error, delta) => {
      clearTimeout(timeout);
      session.off('delta', listener);
      session.off('analysisError', fail);
      error ? reject(error) : resolve(delta);
    };
    const fail = error => done(error);
    const listener = delta => {
      if (delta.revision !== revision) return;
      if (!sawUseful && delta.added.length) {
        sawUseful = true;
        firstUseful.push(performance.now() - started);
      }
      if (delta.resource_limited) return done(new Error('configured retained-memory budget reached'));
      if (!delta.pending) done(undefined, delta);
    };
    session.on('delta', listener);
    session.on('analysisError', fail);
  });
}
let final;
let metrics;
try {
  for (let trial = 0; trial < trials; trial++) {
    const start = performance.now();
    session = new AnalysisSession(source, 'plain', config);
    const finished = completion(0, start, first);
    [final] = await Promise.all([finished, session.ready]);
    metrics = await session.measurements(true);
    full.push(performance.now() - start);
    if (trial < trials - 1 || mode === 'fresh') {
      await session.close();
      session = undefined;
    }
  }
  const before = final.work;
  let revision = final.revision;
  for (let edit = 0; edit < edits; edit++) {
    const replacement = edit % 2 ? 'slowly' : 'calmly';
    source = source.slice(0, character) + replacement + source.slice(character + 6);
    const start = performance.now();
    let finished, request;
    if (mode === 'retained') {
      finished = completion(revision + 1, start, useful);
      request = session.replace(byte, byte + 6, replacement);
    } else {
      session = new AnalysisSession(source, 'plain', config);
      finished = completion(0, start, useful);
      request = session.ready;
    }
    submit.push(performance.now() - start);
    const markAcknowledged = request.then(delta => {
      accepted.push(performance.now() - start);
      revision = delta.revision;
    });
    [final] = await Promise.all([finished, markAcknowledged]);
    metrics = await session.measurements(true);
    completed.push(performance.now() - start);
    if (mode === 'retained') {
      const same = performance.now();
      await session.replace(0, 0, '');
      unchanged.push(performance.now() - same);
    } else {
      await session.close();
      session = undefined;
    }
  }
  const peak = process.resourceUsage().maxRSS;
  if (mode === 'retained') {
    await session.close();
    for (let trial = 0; trial < trials; trial++) {
      session = new AnalysisSession(source, 'plain', { diagnostics: ['echoes'], include_names: true });
      await session.ready;
      await new Promise(resolve => setTimeout(resolve, 1));
      const start = performance.now();
      await session.cancel();
      cancellation.push(performance.now() - start);
      await session.close();
    }
    session = undefined;
  }
  histogram.disable();
  process.stdout.write(`${JSON.stringify({
    node: process.version, mode, words: metrics.counts.words, full: summary(full), first_useful: summary(first),
    interactive_submission: summary(submit), edit_acknowledged: summary(accepted), localized_useful: summary(useful),
    incremental_complete: summary(completed), unchanged: summary(unchanged), cancellation: summary(cancellation),
    event_loop: { p50_ms: histogram.percentile(50) / 1e6, p95_ms: histogram.percentile(95) / 1e6, p99_ms: histogram.percentile(99) / 1e6 },
    words_per_second: metrics.counts.words / (full.reduce((a, b) => a + b, 0) / full.length / 1000),
    peak_rss_kib: peak, retained_bytes_estimate: final.retained_bytes,
    allocation_volume_bytes: null, work_before_edits: before, work_after_edits: final.work,
  })}\n`);
} finally {
  histogram.disable();
  await session?.close();
}
