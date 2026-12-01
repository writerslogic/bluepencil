// Run only during final verification, against the built/packed native artifact.
import { createRequire } from 'node:module';
import { performance, monitorEventLoopDelay } from 'node:perf_hooks';
const require = createRequire(import.meta.url);
const { AnalysisSession } = require(process.env.BLUEPENCIL_PACKAGE || '../crates/bluepencil-node/index.js');
const requested = Number(process.argv[2] || 10_000);
const edits = Number(process.argv[3] || 100);
const trials = Number(process.argv[4] || 5);
if (![requested, edits, trials].every(n => Number.isSafeInteger(n) && n > 0)) throw new Error('expected positive words, edits, trials');
const sentence = 'She moved very slowly beneath the window. The lantern was quietly extinguished. ';
const paragraph = `${sentence.repeat(32)}\n\n`;
const source = paragraph.repeat(Math.ceil(requested / (sentence.trim().split(/\s+/).length * 32)));
const percentile = (items, p) => [...items].sort((a,b) => a-b)[Math.ceil((items.length-1)*p)];
const summary = items => ({ count: items.length, p50_ms: percentile(items,.5), p95_ms: percentile(items,.95), p99_ms: percentile(items,.99) });
const histogram = monitorEventLoopDelay({ resolution: 1 });
histogram.enable();
const full = [], first = [], submit = [], accepted = [], useful = [], completed = [], unchanged = [];
let session;
function completion(revision, started, firstUseful) {
  return new Promise((resolve,reject) => {
    let sawUseful = false;
    const timeout = setTimeout(() => done(new Error('analysis exceeded measurement timeout')), 180_000);
    const done = (error, delta) => {
      clearTimeout(timeout); session.off('delta', listener); session.off('analysisError', fail);
      error ? reject(error) : resolve(delta);
    };
    const fail = error => done(error);
    const listener = delta => {
      if (delta.revision !== revision) return;
      if (!sawUseful && delta.added.length) { sawUseful = true; firstUseful.push(performance.now()-started); }
      if (delta.resource_limited) return done(new Error('configured retained-memory budget reached'));
      if (!delta.pending) done(undefined,delta);
    };
    session.on('delta', listener); session.on('analysisError', fail);
  });
}
let final;
try {
  for (let trial = 0; trial < trials; trial++) {
    const start = performance.now();
    session = new AnalysisSession(source, 'plain');
    const finished = completion(0,start,first);
    await session.ready;
    final = await finished;
    await session.measurements(true);
    full.push(performance.now()-start);
    if (trial < trials-1) { await session.close(); session = undefined; }
  }
  const before = final.work;
  let revision = final.revision;
  const byte = Buffer.byteLength(source.slice(0,source.indexOf('slowly')));
  for (let edit = 0; edit < edits; edit++) {
    const start = performance.now();
    const finished = completion(revision+1,start,useful);
    const request = session.replace(byte,byte+6,edit%2 ? 'slowly' : 'calmly');
    submit.push(performance.now()-start);
    const mutation = await request;
    accepted.push(performance.now()-start);
    final = await finished;
    revision = mutation.revision;
    completed.push(performance.now()-start);
    const same = performance.now();
    await session.replace(0,0,'');
    unchanged.push(performance.now()-same);
  }
  const metrics = await session.measurements(true);
  histogram.disable();
  process.stdout.write(`${JSON.stringify({ node: process.version, words: metrics.counts.words,
    full: summary(full), first_useful: summary(first), interactive_submission: summary(submit),
    edit_acknowledged: summary(accepted), localized_useful: summary(useful), incremental_complete: summary(completed), unchanged: summary(unchanged),
    event_loop: { p50_ms: histogram.percentile(50)/1e6, p95_ms: histogram.percentile(95)/1e6, p99_ms: histogram.percentile(99)/1e6, max_ms: histogram.max/1e6 },
    words_per_second: metrics.counts.words/(full.reduce((a,b) => a+b,0)/full.length/1000),
    peak_rss_kib: process.resourceUsage().maxRSS, retained_bytes_estimate: final.retained_bytes,
    allocation_volume_bytes: null, work_before_edits: before, work_after_edits: final.work,
  })}\n`);
} finally { histogram.disable(); await session?.close(); }
