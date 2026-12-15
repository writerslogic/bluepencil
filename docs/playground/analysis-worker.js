import init, { Manuscript, styleReference } from "./pkg/bluepencil_web.js";
import { rules } from "./review.js";

let manuscript;
let analysisId;
let epoch = 0;
let scheduled = false;
let pendingEdits = [];
const ready = init();
const tasks = new MessageChannel();

function fail(error) {
  scheduled = false;
  self.postMessage({ type: "error", id: analysisId, message: String(error) });
}
function progress() {
  const summary = manuscript ? JSON.parse(manuscript.progress()) : undefined;
  self.postMessage({ type: "progress", id: analysisId, message: manuscript?.next_stage() || "Reading your manuscript…", completed: summary?.completed || 0, total: Math.max(1, summary?.total || 1), summary });
}
function schedule() {
  if (scheduled || !manuscript || manuscript.finished()) return;
  scheduled = true;
  tasks.port2.postMessage(null);
}
tasks.port1.onmessage = () => {
  if (!scheduled) return;
  scheduled = false;
  try {
    const deadline = performance.now() + 8;
    do { manuscript.advance(); }
    while (!manuscript.finished() && performance.now() < deadline);
    if (manuscript.finished()) self.postMessage({ type: "complete", id: analysisId, summary: JSON.parse(manuscript.summary()) });
    else { progress(); schedule(); }
  } catch (error) { fail(error); }
};
function applyEdits(edits) {
  // Changes in one CodeMirror transaction reference its original document.
  for (let i = edits.length - 1; i >= 0; --i) {
    const { from, to, text } = edits[i];
    if (!Number.isSafeInteger(from) || !Number.isSafeInteger(to) || from < 0 || from > to || typeof text !== "string") throw new Error("Invalid manuscript edit.");
    manuscript.replace(from, to, text);
  }
}

let reference;

self.onmessage = async ({ data }) => {
  if (!Number.isSafeInteger(data?.id)) return;
  if (data.type === "style") {
    if (!manuscript || data.id !== analysisId || !Number.isSafeInteger(data.query)) return;
    try {
      reference ??= JSON.parse(styleReference());
      const { points } = JSON.parse(manuscript.styleChart());
      self.postMessage({ type: "style", id: data.id, query: data.query, result: { reference, points } });
    } catch (error) {
      self.postMessage({ type: "error", request: "style", id: data.id, query: data.query, message: String(error) });
    }
    return;
  }
  if (data.type === "visible" || data.type === "chart") {
    if (!manuscript || data.id !== analysisId || !Number.isSafeInteger(data.query)) return;
    try {
      if (!Number.isSafeInteger(data.from) || !Number.isSafeInteger(data.to) || data.from < 0 || data.to < data.from) throw new Error("Choose a passage within this manuscript.");
      if (data.type === "visible" && (!Array.isArray(data.enabled) || data.enabled.length > Object.keys(rules).length || data.enabled.some(rule => typeof rule !== "string"))) throw new Error("Choose available finding types.");
      if (data.type === "chart" && (!["whole", "visible"].includes(data.scope) || !["auto", "chapter-4", "chapter-8", "chapter-16", "overview-128", "overview-256", "overview-512", "paragraph", "sentence"].includes(data.detail))) throw new Error("Choose a chart scope and detail setting.");
      if (data.type === "visible" && !manuscript.finished()) manuscript.prioritize(data.from, data.to);
      const result = data.type === "visible" ? manuscript.visible(data.from, data.to, JSON.stringify(data.enabled)) : manuscript.chart(data.from, data.to, data.scope, data.detail);
      self.postMessage({ type: data.type, id: data.id, query: data.query, result: JSON.parse(result) });
    } catch (error) {
      self.postMessage({ type: "error", request: data.type, id: data.id, query: data.query, message: String(error) });
    }
    return;
  }
  if (data.type === "edit" && Array.isArray(data.changes)) {
    analysisId = data.id;
    try {
      if (manuscript) applyEdits(data.changes);
      else {
        if (pendingEdits.length >= 128) throw new Error("Editing outpaced manuscript initialization. Run analysis again.");
        pendingEdits.push(data.changes);
      }
      progress(); schedule();
    } catch (error) { fail(error); }
    return;
  }
  if (data.type !== "analyze" || typeof data.text !== "string" || !["plain", "markdown", "fountain", "html", "latex"].includes(data.format)) return;
  const initializing = ++epoch;
  analysisId = data.id;
  pendingEdits = [];
  try {
    progress();
    await ready;
    if (epoch !== initializing) return;
    manuscript?.free();
    manuscript = new Manuscript(data.text, data.format);
    if (data.weaker) manuscript.configure("[review]\nconfidence = 0", {});
    for (const changes of pendingEdits) applyEdits(changes);
    pendingEdits = [];
    schedule();
  } catch (error) { fail(error); }
};
