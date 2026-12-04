"use strict";
const { parentPort } = require('node:worker_threads');
const { NativeAnalysisSession } = require('./index.js');
let session;
let generation = 0;
let scheduled;
let paused = false;

function schedule() {
  if (scheduled || paused || !session) return;
  scheduled = setImmediate(() => {
    scheduled = undefined;
    try {
      const value = session.advance(32, 8);
      parentPort.postMessage({ type: 'delta', generation, value });
      if (value.pending && !value.resource_limited) schedule();
    } catch (error) {
      paused = true;
      parentPort.postMessage({ type: 'failure', generation, error: String(error) });
    }
  });
}
parentPort.on('message', request => {
  let value;
  try {
    if (request.generation !== generation) {
      generation = request.generation;
      if (scheduled) clearImmediate(scheduled);
      scheduled = undefined;
    }
    switch (request.type) {
      case 'initialize': session = new NativeAnalysisSession(request.source, request.format, request.config); value = session.advance(0, 0); break;
      case 'replace': value = session.replace(request.start, request.end, request.replacement); break;
      case 'configure': value = session.configure(request.config); break;
      case 'evidence': value = session.setEvidence(request.revision, request.evidence); break;
      case 'findings': value = session.currentFindings(request.start, request.end); break;
      case 'explainAgreement': value = session.explainAgreement(request.revision, request.byte) ?? null; break;
      case 'applyAgreement': value = session.applyAgreement(request.revision, request.findingId); break;
      case 'measurements': value = session.measurements(request.readability); break;
      case 'position': value = session.utf16Position(request.byte); break;
      case 'offset': value = session.byteOffset(request.line, request.column); break;
      case 'clear': value = session.clearCaches(); break;
      case 'cancel': paused = true; break;
      case 'resume': paused = false; break;
      default: throw new Error('unknown analysis request');
    }
    parentPort.postMessage({ type: 'response', id: request.id, value });
    schedule();
  } catch (error) {
    parentPort.postMessage({ type: 'response', id: request.id, error: String(error) });
    schedule();
  }
});
