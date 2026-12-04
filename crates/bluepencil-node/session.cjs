"use strict";
const { Worker } = require('node:worker_threads');
const { EventEmitter } = require('node:events');

/** Owns a retained engine on a dedicated thread. All ranges use UTF-8 bytes. */
class AnalysisSession extends EventEmitter {
  constructor(source, format = 'markdown', config = {}) {
    super();
    this._worker = new Worker(require.resolve('./session-worker.cjs'));
    this._requests = new Map();
    this._next = 0;
    this._generation = 0;
    this._closed = false;
    this._worker.on('message', message => {
      if (message.type === 'delta' && message.generation === this._generation) this.emit('delta', message.value);
      if (message.type === 'failure' && message.generation === this._generation) {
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
    this.ready = this._request('initialize', { source, format, config }, true).catch(error => {
      fail(error);
      this._worker.terminate();
      throw error;
    });
  }
  _request(type, payload, supersede = false) {
    if (this._closed) return Promise.reject(new Error('analysis session is closed'));
    // Bound retained requests even when a caller stops consuming responses.
    if (this._requests.size >= 128) return Promise.reject(new Error('analysis submission queue is full'));
    const id = ++this._next;
    if (supersede) ++this._generation;
    return new Promise((resolve, reject) => {
      this._requests.set(id, { resolve, reject });
      try { this._worker.postMessage({ type, id, generation: this._generation, ...payload }); }
      catch (error) { this._requests.delete(id); if (supersede) --this._generation; reject(error); }
    });
  }
  replace(start, end, replacement) {
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < 0 || end < start || typeof replacement !== 'string') return Promise.reject(new Error('invalid UTF-8 edit range'));
    return this._request('replace', { start, end, replacement }, start !== end || replacement.length !== 0);
  }
  configure(config) { return this._request('configure', { config }, true); }
  setEvidence(revision, evidence) { return this._request('evidence', { revision, evidence }, true); }
  currentFindings(start, end) { return this._request('findings', { start, end }); }
  explainAgreement(revision, byte) { return this._request('explainAgreement', { revision, byte }); }
  applyAgreement(revision, id) { return this._request('applyAgreement', { revision, findingId: id }, true); }
  measurements(readability = false) { return this._request('measurements', { readability }); }
  utf16Position(byte) { return this._request('position', { byte }); }
  byteOffset(line, column) { return this._request('offset', { line, column }); }
  clearCaches() { return this._request('clear', {}, true); }
  cancel() { return this._request('cancel', {}, true); }
  resume() { return this._request('resume', {}, true); }
  async close() {
    this._closed = true;
    for (const request of this._requests.values()) request.reject(new Error('analysis session is closed'));
    this._requests.clear();
    await this._worker.terminate();
  }
}
module.exports = { AnalysisSession };
