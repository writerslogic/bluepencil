"use strict";
const { parentPort } = require('node:worker_threads');
const { NativeAnalysisSession } = require('./index.js');
let session;
let scheduled;
let paused = false;

function schedule() {
  if (scheduled || paused || !session) return;
  scheduled = setImmediate(() => {
    scheduled = undefined;
    if (paused) return;
    try {
      const value = session.advance(32, 8);
      parentPort.postMessage({ type: 'delta', value });
      if (value.pending && !value.resource_limited) schedule();
    } catch (error) {
      paused = true;
      parentPort.postMessage({ type: 'failure', error: String(error) });
    }
  });
}
parentPort.on('message', request => {
  let value;
  try {
    switch (request.type) {
      case 'initialize':
        session = new NativeAnalysisSession(request.source, request.format, request.config, request.blockStarts);
        value = session.advance(0, 0);
        break;
      case 'replace': value = session.replace(request.start, request.end, request.replacement); break;
      case 'replaceBlocks':
        value = session.replaceBlocks(request.revision, request.start, request.end, request.replacement, request.blockStarts);
        break;
      case 'configure': value = session.configure(request.config); break;
      case 'evidence': value = session.setEvidence(request.revision, request.evidence); break;
      case 'expectGraph': value = session.expectGraph(request.stamp, request.key); break;
      case 'supplyGraph': value = session.supplyGraph(request.stamp, request.key, request.prose, request.input); break;
      case 'clearGraph': value = session.clearGraph(request.stamp); break;
      case 'findings': value = session.currentFindings(request.start, request.end); break;
      case 'explainAgreement': value = session.explainAgreement(request.revision, request.byte) ?? null; break;
      case 'applyAgreement': value = session.applyAgreement(request.revision, request.findingId); break;
      case 'measurements': value = session.measurements(request.readability); break;
      case 'selectedMeasurements': value = session.selectedMeasurements(request.selection); break;
      case 'selectedGrammar': value = session.selectedGrammar(request.grammar); break;
      case 'position': value = session.utf16Position(request.byte); break;
      case 'offset': value = session.byteOffset(request.line, request.column); break;
      case 'clear': value = session.clearCaches(); break;
      case 'cancel': paused = true; break;
      case 'resume': paused = false; break;
      default: throw new Error('unknown analysis request');
    }
    parentPort.postMessage({ type: 'response', id: request.id, value });
    // Only initialization and mutations return deltas. A delta listener can query
    // the session without scheduling another advance after it drains or hits its budget.
    if (request.type === 'resume' || value?.pending !== undefined) schedule();
  } catch (error) {
    parentPort.postMessage({ type: 'response', id: request.id, error: String(error) });
  }
});
