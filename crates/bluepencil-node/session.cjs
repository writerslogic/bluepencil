"use strict";
const { Worker } = require('node:worker_threads');
const { EventEmitter } = require('node:events');

function validEdit(start, end, replacement) {
  return Number.isSafeInteger(start) && Number.isSafeInteger(end) && start >= 0 && end >= start && typeof replacement === 'string';
}

function validBlockArray(text, starts) {
  return typeof text === 'string' && Array.isArray(starts) && starts.length <= text.length;
}

/** Owns a retained engine on a dedicated thread. All ranges use UTF-8 bytes. */
class AnalysisSession extends EventEmitter {
  constructor(source, format = 'markdown', config = {}, blockStarts) {
    super();
    this._worker = new Worker(require.resolve('./session-worker.cjs'));
    this._requests = new Map();
    this._next = 0;
    this._closed = false;
    this._worker.on('message', message => {
      if (this._closed) return;
      // The worker posts progress and mutation responses in order. A pending edit
      // can fail or retain IDs first introduced by a delta already in flight.
      if (message.type === 'delta') this.emit('delta', message.value);
      if (message.type === 'failure') {
        const error = new Error(message.error);
        this.emit('analysisError', error);
        if (this.listenerCount('error')) this.emit('error', error);
      }
      if (message.type === 'response') {
        const request = this._requests.get(message.id);
        if (!request) return;
        this._requests.delete(message.id);
        message.error ? request.reject(new Error(message.error)) : request.resolve(message.value);
      }
    });
    const fail = error => {
      for (const request of this._requests.values()) request.reject(error);
      this._requests.clear();
      this._closed = true;
      if (this.listenerCount('error')) this.emit('error', error);
    };
    this._worker.on('error', fail);
    this._worker.on('exit', code => { if (!this._closed) fail(new Error(`analysis worker exited (${code})`)); });
    const initialize = blockStarts === undefined || validBlockArray(source, blockStarts)
      ? this._request('initialize', { source, format, config, blockStarts })
      : Promise.reject(new Error('invalid editor block starts'));
    this.ready = initialize.catch(error => {
      fail(error);
      this._worker.terminate();
      throw error;
    });
  }
  _request(type, payload) {
    if (this._closed) return Promise.reject(new Error('analysis session is closed'));
    // Bound retained requests even when a caller stops consuming responses.
    if (this._requests.size >= 128) return Promise.reject(new Error('analysis submission queue is full'));
    const id = ++this._next;
    return new Promise((resolve, reject) => {
      this._requests.set(id, { resolve, reject });
      try { this._worker.postMessage({ type, id, ...payload }); }
      catch (error) { this._requests.delete(id); reject(error); }
    });
  }
  replace(start, end, replacement) {
    if (!validEdit(start, end, replacement)) return Promise.reject(new Error('invalid UTF-8 edit range'));
    return this._request('replace', { start, end, replacement });
  }
  replaceBlocks(revision, start, end, replacement, blockStarts) {
    if (!Number.isSafeInteger(revision) || revision < 0) return Promise.reject(new Error('invalid edit revision'));
    if (!validEdit(start, end, replacement)) return Promise.reject(new Error('invalid UTF-8 edit range'));
    if (!validBlockArray(replacement, blockStarts)) return Promise.reject(new Error('invalid editor block starts'));
    return this._request('replaceBlocks', { revision, start, end, replacement, blockStarts });
  }
  configure(config) { return this._request('configure', { config }); }
  setEvidence(revision, evidence) { return this._request('evidence', { revision, evidence }); }
  expectGraph(stamp, key) { return this._request('expectGraph', { stamp, key }); }
  supplyGraph(stamp, key, prose, input) { return this._request('supplyGraph', { stamp, key, prose, input }); }
  clearGraph(stamp) { return this._request('clearGraph', { stamp }); }
  currentFindings(start, end) { return this._request('findings', { start, end }); }
  explainAgreement(revision, byte) { return this._request('explainAgreement', { revision, byte }); }
  applyAgreement(revision, id) { return this._request('applyAgreement', { revision, findingId: id }); }
  measurements(readability = false) { return this._request('measurements', { readability }); }
  selectedMeasurements(selection = {}) { return this._request('selectedMeasurements', { selection }); }
  selectedGrammar(grammar) { return this._request('selectedGrammar', { grammar }); }
  utf16Position(byte) { return this._request('position', { byte }); }
  byteOffset(line, column) { return this._request('offset', { line, column }); }
  clearCaches() { return this._request('clear', {}); }
  cancel() { return this._request('cancel', {}); }
  resume() { return this._request('resume', {}); }
  async close() {
    this._closed = true;
    for (const request of this._requests.values()) request.reject(new Error('analysis session is closed'));
    this._requests.clear();
    await this._worker.terminate();
  }
}
module.exports = { AnalysisSession };
