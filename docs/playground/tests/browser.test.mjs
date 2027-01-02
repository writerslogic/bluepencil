import { after, afterEach, before, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { chromium, webkit } from "playwright";
import { serve } from "./server.mjs";

let server;
let browser;
let context;
let page;
let errors;
const engine = process.env.BLUEPENCIL_BROWSER === "webkit" ? webkit : chromium;

async function ready(words) {
  await page.waitForFunction((expected) => {
    const stats = document.getElementById("stats").textContent;
    return stats.includes("words") && (!expected || stats.startsWith(expected)) && document.getElementById("viewport-summary").textContent.includes("near this passage");
  }, words === undefined ? "" : `${words.toLocaleString("en")} words`, { timeout: 60_000 });
}

async function open(text, words, name = "manuscript.md") {
  await page.locator("#file-input").setInputFiles({ name, mimeType: "text/plain", buffer: Buffer.from(text) });
  await ready(words);
}

before(async () => {
  server = await serve();
  browser = await engine.launch({ headless: true, executablePath: process.env.BLUEPENCIL_TEST_BROWSER });
});
after(async () => { await browser?.close(); await server?.close(); });
beforeEach(async () => {
  context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, acceptDownloads: true });
  page = await context.newPage();
  page.setDefaultTimeout(15_000);
  errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => { if (message.type() === "error") errors.push(message.text()); });
  await page.goto(server.url);
  await ready(138);
});
afterEach(async () => { await context.close(); assert.deepEqual(errors, []); });

test("the WebAssembly session guards supplied Graph reads and measures UTF-8 excerpts without extracting", async () => {
  const source = "😀\uFFFD Zoë said softly, “Go now.”";
  const bytes = Buffer.from(source);
  const span = (text) => {
    const start = bytes.indexOf(text);
    assert.ok(start >= 0);
    return [start, start + Buffer.byteLength(text)];
  };
  const range = { start: bytes.indexOf("Zoë"), end: bytes.length };
  const graph = {
    analysis: { candidates: [], aggregates: [], conflicts: [] },
    characters: [], timeline: [], events: [], knowledge: [],
    mentions: [{ id: "Zoë", kind: "name", span: span("Zoë") }],
    dialogue: {
      unattributed: 0,
      lines: [{
        speaker: "Zoë", supplied: true, confidence: 1, span: span("“Go now.”"),
        spoken_spans: [span("Go now.")], tag_span: span("Zoë said softly"),
      }],
    },
  };
  const result = await page.evaluate(async ({ source, graph, range }) => {
    const { default: init, AnalysisSession } = await import(new URL("./pkg/bluepencil_web.js", location.href).href);
    await init();
    const key = {
      producer: "narrative-graph@0.12.4", schema: 1, format: "plain", language: "en",
      projection: "scene-1", options: "default", context: "initial", segmentation: "plain", scope: "full",
    };
    const full = { kind: "full", document: graph };
    const lean = { kind: "names_and_dialogue", document: { mentions: graph.mentions, dialogue: graph.dialogue } };
    const rejects = (expected, call) => {
      try { call(); } catch (error) {
        if (expected.test(String(error))) return;
        throw new Error(`Expected ${expected}, received ${error}`);
      }
      throw new Error(`Expected rejection matching ${expected}`);
    };
    const invalidSurrogates = ["\uD800", "\uDFFF"];
    for (const unit of invalidSurrogates) {
      const malformed = source.replace("\uFFFD", unit);
      rejects(/UTF-16/, () => new AnalysisSession(malformed, "plain", {}));
      rejects(/UTF-16/, () => AnalysisSession.with_blocks(malformed, [], {}));
    }
    const prefix = "😀\uFFFD";
    const prefixEnd = new TextEncoder().encode(prefix).length;
    function editorBlocks() {
      const middle = "Zoë moved slowly.";
      const text = `${source}\n${middle}\nShe nodded quietly.`;
      const first = range.end + 1;
      const second = first + new TextEncoder().encode(middle).length + 1;
      const visible = { start: first, end: second - 1 };
      const config = { diagnostics: ["adverbs"], extract_evidence: false, visible };
      const open = (starts) => AnalysisSession.with_blocks(text, starts, config);
      for (const starts of [
        null, [0], [first - 1], [first + 1], [first, first], [second, first], [first + 0.5],
        [-1], [NaN], [Infinity], [2 ** 32 + first], [String(first)], [BigInt(first)],
      ]) {
        rejects(/editor block start/, () => open(starts));
      }
      rejects(/viewport/, () => AnalysisSession.with_blocks(text, [], { visible: { start: 1, end: 4 } }));
      const editor = open([second]);
      const measure = (book) => book.selected_measurements({ paragraphs: true, editor: true });
      const findings = (book) => book.current_findings(visible.start, visible.end).findings.map(item => item.finding);
      try {
        editor.replace_blocks(0, 0, prefixEnd, prefix, []);
        const original = measure(editor);
        const blockKey = { ...key, projection: "editor-blocks" };
        const guard = editor.expect_graph(editor.graph_stamp(), blockKey).graph_stamp;
        editor.cancel();
        const replaceBreak = (starts) => editor.replace_blocks(guard.revision, first - 1, first, "\n", starts);
        rejects(/editor block start/, () => replaceBreak([first]));
        rejects(/editor block start/, () => replaceBreak([1, 1]));
        rejects(/editor block start/, () => replaceBreak([1.5]));
        rejects(/UTF-8/, () => editor.replace_blocks(guard.revision, 1, 4, "", []));
        for (const unit of invalidSurrogates) {
          rejects(/UTF-16/, () => editor.replace_blocks(guard.revision, 4, prefixEnd, unit, []));
        }
        const unchanged = editor.graph_stamp();
        const cancelled = editor.advance(1).cancelled;
        const change = replaceBreak([1]);
        rejects(/obsolete/, () => replaceBreak([]));
        rejects(/obsolete/, () => editor.supply_graph(guard, blockKey, text, full));
        const resumed = editor.advance(32);
        const fresh = open([first, second]);
        try {
          fresh.advance(32);
          return {
            original, guard, unchanged, cancelled, change, resumed, updated: measure(editor),
            expected: measure(fresh), visible: findings(editor), expectedVisible: findings(fresh),
          };
        } finally {
          fresh.free();
        }
      } finally {
        editor.free();
      }
    }
    const session = new AnalysisSession(source, "plain", {
      diagnostics: ["adverbs", "dialogue-tags", "unclear-speaker"], extract_evidence: false,
    });
    try {
      session.replace(0, 0, prefixEnd, prefix);
      const initial = session.graph_stamp();
      const local = session.advance(32);
      const waiting = session.selected_measurements({ findings: true, speech: true });
      const request = session.expect_graph(initial, key);
      rejects(/obsolete/, () => session.supply_graph(initial, key, source, full));
      rejects(/full Graph/, () => session.supply_graph(request.graph_stamp, key, source, lean));
      const installed = session.supply_graph(request.graph_stamp, key, source, full);
      const stamp = installed.graph_stamp;
      const selection = { range, words: true, readability: "lens", speech: true, findings: true };
      const view = session.selected_measurements(selection);
      const before = session.current_findings();
      rejects(/obsolete/, () => session.clear_graph(request.graph_stamp));
      rejects(/obsolete/, () => session.clear_graph({ ...stamp, revision: Number.MAX_SAFE_INTEGER }));
      for (const field of ["revision", "generation"]) {
        for (const value of [-1, 0.5, Number.MAX_SAFE_INTEGER + 1]) {
          rejects(/invalid Graph stamp|safe integer/, () => session.clear_graph({ ...stamp, [field]: value }));
        }
        rejects(/safe integer/, () => session.clear_graph({ ...stamp, [field]: 9007199254740992n }));
      }
      rejects(/invalid Graph stamp/, () => session.clear_graph({ ...stamp, extra: true }));
      rejects(/invalid Graph key/, () => session.expect_graph(stamp, { ...key, extra: true }));
      rejects(/incompatible/, () => session.expect_graph(stamp, { ...key, producer: "narrative-graph@0.12.3" }));
      rejects(/invalid Graph transfer/, () => session.supply_graph(stamp, key, source, { ...full, extra: true }));
      rejects(/invalid measurement request/, () => session.selected_measurements({ extra: true }));
      rejects(/UTF-8/, () => session.current_findings(1, 4));
      rejects(/range/, () => session.selected_measurements({ range: { start: 1, end: 4 } }));
      rejects(/source/, () => session.supply_graph(stamp, key, source.replace("Go", "No"), full));
      for (const unit of invalidSurrogates) {
        rejects(/UTF-16/, () => session.replace(stamp.revision, 4, prefixEnd, unit));
        rejects(/UTF-16/, () => session.supply_graph(stamp, key, source.replace("\uFFFD", unit), full));
      }
      const broken = { ...graph, mentions: [{ ...graph.mentions[0], span: [1, 4] }] };
      rejects(/mention/, () => session.supply_graph(stamp, key, source, { kind: "full", document: broken }));
      const gap = { span: [0, 4], reason: "split_token" };
      const transfer = { kind: "partial", document: graph, gaps: [gap] };
      for (const invalid of [{ ...gap, reason: "failed" }, { ...gap, extra: true }]) {
        rejects(/invalid Graph transfer/, () => session.supply_graph(stamp, key, source, { ...transfer, gaps: [invalid] }));
      }
      const after = session.current_findings();
      const retained = session.selected_measurements(selection);
      const partial = session.supply_graph(stamp, key, source, transfer);
      const incomplete = session.selected_measurements({ speech: true });
      const cleared = session.clear_graph(partial.graph_stamp);
      rejects(/obsolete/, () => session.supply_graph(partial.graph_stamp, key, source, full));
      const leanKey = { ...key, scope: "names_and_dialogue" };
      const next = session.expect_graph(cleared.graph_stamp, leanKey);
      const names = session.supply_graph(next.graph_stamp, leanKey, source, lean);
      return { local, waiting, stamp, view, before, after, retained, incomplete, cleared, names, blocks: editorBlocks() };
    } finally {
      session.free();
    }
  }, { source, graph, range });
  const { local, waiting, stamp, view, before, after, incomplete, cleared, names } = result;
  assert.equal(local.work.evidence_extractions, 0);
  assert.equal(waiting.evidence.speech, "pending");
  assert.equal(waiting.speech, undefined);
  const adverb = waiting.findings.find((item) => item.finding.message === "softly");
  assert.ok(adverb && view.findings.some((item) => item.id === adverb.id));
  assert.deepEqual(view.graph_stamp, stamp);
  assert.deepEqual(view.range, range);
  const slice = ({ start, end }) => bytes.subarray(start, end).toString();
  assert.deepEqual(view.words.map(slice), ["Zoë", "said", "softly", "Go", "now"]);
  assert.equal(view.readability.method, "lens");
  assert.equal(view.evidence.speakers, "complete");
  assert.equal(view.speech.dialogue_words, 2);
  assert.equal(view.attributions[0].speaker, "Zoë");
  assert.equal(slice(view.attributions[0].dialogue), "Go now.");
  assert.deepEqual(after, before);
  assert.deepEqual(result.retained, view);
  assert.equal(incomplete.evidence.speech, "partial");
  assert.deepEqual(incomplete.evidence.gaps, [{ span: { start: 0, end: 4 }, reason: "split_token" }]);
  assert.equal(incomplete.speech, undefined);
  assert.equal(cleared.evidence.names, "pending");
  assert.equal(names.evidence.speech, "complete");
  assert.equal(names.evidence.speakers, "pending");
  assert.equal(names.work.evidence_extractions, 0);
  const { blocks } = result;
  assert.equal(blocks.original.editor.paragraphs, 2);
  assert.deepEqual(blocks.unchanged, blocks.guard);
  assert.equal(blocks.cancelled, true);
  assert.equal(blocks.change.revision, blocks.guard.revision + 1);
  assert.ok(blocks.change.graph_stamp.generation > blocks.guard.generation);
  assert.equal(blocks.resumed.cancelled, false);
  assert.equal(blocks.updated.editor.paragraphs, 3);
  assert.deepEqual(blocks.updated.editor, blocks.expected.editor);
  assert.deepEqual(blocks.updated.paragraphs, blocks.expected.paragraphs);
  assert.deepEqual(blocks.visible, blocks.expectedVisible);
  assert.deepEqual(blocks.visible.map(finding => finding.message), ["slowly"]);
});

test("inline colors open details, preserve editing, and support keyboard inspection", async () => {
  assert.equal(await page.locator("#findings").count(), 0);
  assert.equal(await page.locator(".finding-group").count(), 6);
  await page.locator('.cm-finding[data-rule="cliche-fiction"]').first().click();
  await page.waitForFunction(() => document.getElementById("finding-panel").dataset.open === "true");
  assert.match(await page.locator("#finding-explanation").textContent(), /stock way/i);
  await page.locator("#close-finding").click();
  const content = page.locator(".cm-content");
  await content.focus();
  await page.keyboard.press("ControlOrMeta+A");
  await page.keyboard.insertText("🌊 She moved very slowly.");
  await ready(4);
  await page.locator("#inspect-finding").click();
  assert.equal(await page.locator("#finding-panel").getAttribute("data-open"), "true");
  await page.locator("#jump-to-finding").click();
  const selection = await page.evaluate(() => getSelection().toString());
  assert.ok(selection === "very" || selection === "slowly");
  await page.keyboard.press("Escape");
  assert.equal(await page.locator("#finding-panel").getAttribute("data-open"), "false");
  await page.keyboard.press("Alt+Enter");
  assert.equal(await page.locator("#finding-panel").getAttribute("data-open"), "true");
});

test("only the strongest findings are listed until weaker ones are asked for", async () => {
  assert.equal(await page.locator('.cm-finding[data-rule="echo"]').count(), 0);
  assert.ok(await page.locator('.cm-finding[data-rule="subject-verb-agreement"]').count() > 0);
  await page.locator("#weaker").check();
  await page.waitForFunction(() => document.querySelector('.cm-finding[data-rule="echo"]'));
  assert.ok(await page.locator('.cm-finding[data-rule="subject-verb-agreement"]').count() > 0);
  await page.locator("#weaker").uncheck();
  await page.waitForFunction(() => document.querySelector(".cm-finding") && !document.querySelector('.cm-finding[data-rule="echo"]'));
});

test("type switches only remove the chosen highlights", async () => {
  await page.locator("#weaker").check();
  await page.waitForFunction(() => document.querySelector('.cm-finding[data-rule="hedge"]'));
  await page.locator('[data-group="style"] > summary').click();
  await page.locator('input[data-rule="hedge"]').uncheck();
  await page.locator("#desk-title").click();
  await page.waitForFunction(() => !document.querySelector('.cm-finding[data-rule="hedge"]'));
  assert.ok(await page.locator('.cm-finding[data-rule="echo"]').count() > 0);
  await page.locator('[data-group="style"] > summary').click();
  await page.locator('input[data-rule="hedge"]').check();
  await page.locator("#desk-title").click();
  await page.waitForFunction(() => document.querySelector('.cm-finding[data-rule="hedge"]'));
});

test("a complete manuscript stays responsive and scrolls to findings beyond the old limit", { timeout: 90_000 }, async () => {
  const body = "The lantern stood beside the window. She crossed the silent room.\n\n".repeat(17_000);
  const text = `# Arrival\n\nThe news came out of the blue.\n\n${body}# Departure\n\nShe had to make a decision before dawn.`;
  assert.ok(Buffer.byteLength(text) > 1_000_000);
  await open(text, 187_015);
  assert.equal(await page.locator('.cm-finding[data-rule="nominal"]').count(), 0);
  await page.locator('.cm-finding[data-rule="cliche-idiom"]').first().click();
  const pinned = await page.locator("#finding-heading").textContent();
  await page.locator(".cm-scroller").evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await page.waitForFunction(() => document.querySelector('.cm-finding[data-rule="nominal"]'));
  assert.equal(await page.locator('.cm-finding[data-rule="cliche-idiom"]').count(), 0);
  assert.equal(await page.locator("#finding-heading").textContent(), pinned);
  await page.locator('.cm-finding[data-rule="nominal"]').click();
  assert.match(await page.locator("#finding-heading").textContent(), /make a decision/);
  assert.match(await page.locator("#finding-category").textContent(), /line 34,/);
  assert.ok(await page.locator(".cm-line").count() < 200);
});

test("chart lines toggle, follow scrolling when zoomed, and navigate back into the text", async () => {
  const paragraph = "She moved very slowly through the hall. The lantern stood beside the window.\n\n";
  const text = paragraph.repeat(400);
  await open(text, 5200);
  await page.locator("#toggle-chart").click();
  await page.waitForFunction(() => document.querySelectorAll(".chart-line").length === 3);
  for (const count of [128, 256, 512]) {
    await page.locator("#chart-detail").selectOption(`overview-${count}`);
    await page.waitForFunction((expected) => document.getElementById("analysis-chart").dataset.points === String(expected) && !document.querySelector(".chart-content.is-loading"), count);
  }
  const whole = await page.locator('.chart-line[data-series="sentence_length"]').getAttribute("d");
  await page.locator('[data-series="paragraph_length"][aria-pressed]').click();
  assert.equal(await page.locator('.chart-line[data-series="paragraph_length"]').count(), 0);
  await page.locator("#chart-scope").selectOption("visible");
  await page.waitForFunction((before) => document.querySelector('.chart-line[data-series="sentence_length"]')?.getAttribute("d") !== before, whole);
  const beforeScroll = await page.locator("#chart-tooltip").textContent();
  await page.locator(".cm-scroller").evaluate((element) => { element.scrollTop = element.scrollHeight * .65; });
  await page.waitForFunction((before) => document.getElementById("chart-tooltip").textContent !== before, beforeScroll);
  await page.locator("#chart-scope").selectOption("whole");
  await page.waitForFunction(() => document.querySelector(".chart-band"));
  await page.locator("#chart-cursor").focus();
  await page.locator("#chart-cursor").press("Home");
  await page.locator("#chart-jump").click();
  await page.waitForFunction(() => document.querySelector(".cm-scroller").scrollTop < 1000);
  assert.doesNotMatch(await page.locator("#analysis-chart").innerHTML(), /NaN|Infinity/);
});

test("chapter detail and sentence or paragraph zoom use distinct samples on aligned tracks", async () => {
  const chapter = Array.from({ length: 32 }, (_, index) => index % 2
    ? 'She waited beside the door. "Come inside," he said.'
    : "Rain fell. The storm shook the narrow house.").join("\n\n");
  const text = ["One", "Two", "Three"].map((name) => `Chapter ${name}\n\n${chapter}`).join("\n\n");
  await open(text, 822);
  await page.locator("#toggle-chart").click();
  await page.waitForFunction(() => document.getElementById("analysis-chart").dataset.points === "24");
  assert.match(await page.locator("#chart-resolution").textContent(), /8 samples \/ chapter/);
  assert.ok(await page.locator(".chart-chapter-label").count() > 0);
  for (const [detail, count] of [["chapter-4", 12], ["chapter-16", 48]]) {
    await page.locator("#chart-detail").selectOption(detail);
    await page.waitForFunction((expected) => document.getElementById("analysis-chart").dataset.points === String(expected), count);
  }
  for (const metric of ["finding_density", "sentence_variation"]) await page.locator(`#chart-series [data-series="${metric}"]`).click();
  assert.equal(await page.locator(".chart-track-label").count(), 5);
  await page.waitForFunction(() => {
    const tracks = [...document.querySelectorAll(".chart-line")].map((line) => line.getBBox());
    return tracks.length === 5 && tracks.every((track, index) => index === 0 || track.y > tracks[index - 1].y + tracks[index - 1].height);
  });
  await page.locator('#chart-layout [data-layout="overlay"]').click();
  assert.equal(await page.locator("#chart-plot").getAttribute("data-layout"), "overlay");
  assert.equal(await page.locator(".chart-line").count(), 5);
  await page.locator('#chart-layout [data-layout="tracks"]').click();
  await page.locator("#chart-scope").selectOption("visible");
  await page.waitForFunction(() => document.getElementById("analysis-chart").dataset.resolution === "sentence" && !document.querySelector(".chart-content.is-loading"));
  const sentences = Number(await page.locator("#analysis-chart").getAttribute("data-points"));
  await page.locator("#chart-detail").selectOption("paragraph");
  await page.waitForFunction(() => document.getElementById("analysis-chart").dataset.resolution === "paragraph" && !document.querySelector(".chart-content.is-loading"));
  const paragraphs = Number(await page.locator("#analysis-chart").getAttribute("data-points"));
  assert.ok(paragraphs > 5 && paragraphs < sentences);
  await page.locator("#chart-scope").selectOption("whole");
  assert.equal(await page.locator("#chart-detail").inputValue(), "chapter-16");
  await page.waitForFunction(() => document.getElementById("analysis-chart").dataset.points === "48");
  await page.locator("#chart-scope").selectOption("visible");
  assert.equal(await page.locator("#chart-detail").inputValue(), "paragraph");
  await page.waitForFunction(() => document.getElementById("analysis-chart").dataset.resolution === "paragraph");
  await page.locator("#chart-cursor").focus();
  await page.locator("#chart-cursor").press("End");
  assert.match(await page.locator("#chart-cursor").getAttribute("aria-valuetext"), /Sentence length:.*words\/sentence.*Sentence variation:/);
  assert.doesNotMatch(await page.locator("#analysis-chart").innerHTML(), /NaN|Infinity/);
});

test("the editor uses more reading width on wide viewports", async () => {
  const widths = [];
  for (const width of [1280, 1920, 2560]) {
    await page.setViewportSize({ width, height: 1080 });
    widths.push(await page.locator(".cm-content").evaluate((element) => {
      const style = getComputedStyle(element);
      return element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    }));
  }
  assert.ok(widths[1] > widths[0] + 400);
  assert.ok(widths[2] >= widths[1]);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
});

test("pasting a multi-megabyte manuscript analyzes its ending", { timeout: 90_000 }, async () => {
  const body = "The lantern stood beside the window. She crossed the silent room.\n\n".repeat(34_000);
  const text = `${body}She had to make a decision before dawn.`;
  assert.ok(Buffer.byteLength(text) > 2_000_000);
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ControlOrMeta+A");
  await page.evaluate((text) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    document.querySelector(".cm-content").dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);
  await ready(374_008);
  await page.locator(".cm-scroller").evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await page.waitForFunction(() => document.querySelector('.cm-finding[data-rule="nominal"]'));
  await page.locator('.cm-finding[data-rule="nominal"]').click();
  assert.match(await page.locator("#finding-heading").textContent(), /make a decision/);
});

test("viewport coordinates follow centered text as the drawers resize it", async () => {
  for (const paragraphs of [100, 8]) {
    const text = Array.from({ length: paragraphs }, (_, index) => `Paragraph ${index + 1}. She moved very slowly.`).join("\n\n");
    await open(text, paragraphs * 5);
    await page.locator('.cm-finding[data-rule="intensifier"]').first().click();
    if (await page.locator("#chart-panel").getAttribute("data-open") !== "true") await page.locator("#toggle-chart").click();
    await page.waitForFunction(() => document.querySelector(".chart-line"));
    for (const ratio of [0, .45]) {
      await page.locator(".cm-scroller").evaluate((element, ratio) => { element.scrollTop = element.scrollHeight * ratio; }, ratio);
      await page.waitForFunction(() => {
        const viewport = document.querySelector(".cm-scroller").getBoundingClientRect();
        const visible = [...document.querySelectorAll(".cm-line")].flatMap((line) => {
          const rect = line.getBoundingClientRect();
          const match = line.textContent.match(/^Paragraph (\d+)/);
          return match && rect.bottom > viewport.top && rect.top < viewport.bottom ? [Number(match[1]) * 2 - 1] : [];
        });
        const shown = document.getElementById("viewport-summary").textContent.match(/lines ([\d,]+)–([\d,]+)/);
        if (!shown || !visible.length) return false;
        const first = Number(shown[1].replaceAll(",", ""));
        const last = Number(shown[2].replaceAll(",", ""));
        return Math.abs(first - Math.min(...visible)) <= 2 && Math.abs(last - Math.max(...visible)) <= 2;
      });
    }
  }
});

test("a manuscript at the 16 MiB boundary retains its ending and chart", { timeout: 120_000 }, async () => {
  const bytes = 16 * 1024 * 1024;
  const line = "The lantern stood beside the window. She crossed the silent room.\n\n";
  const ending = "\n\n# Departure\n\nShe had to make a decision before dawn.";
  const repeats = Math.floor((bytes - ending.length) / line.length);
  const text = line.repeat(repeats) + " ".repeat(bytes - ending.length - repeats * line.length) + ending;
  assert.equal(Buffer.byteLength(text), bytes);
  await open(text, repeats * 11 + 8);
  await page.locator(".cm-scroller").evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await page.waitForFunction(() => document.querySelector('.cm-finding[data-rule="nominal"]'));
  await page.locator("#toggle-chart").click();
  await page.waitForFunction(() => document.querySelectorAll(".chart-line").length === 3);
  assert.equal(await page.locator("#analysis-chart").getAttribute("data-points"), "256");
  assert.ok(await page.locator(".chart-node").count() <= 768);
});

test("cancellation and edits cannot publish stale manuscript results", async () => {
  const text = "The lantern stood beside the window. She crossed the silent room.\n\n".repeat(17_000);
  await page.locator("#file-input").setInputFiles({ name: "novel.txt", mimeType: "text/plain", buffer: Buffer.from(text) });
  await page.locator("#cancel-analysis").waitFor({ state: "visible" });
  await page.locator("#cancel-analysis").click();
  assert.match(await page.locator("#viewport-summary").textContent(), /cancelled/);
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ControlOrMeta+A");
  await page.keyboard.insertText("She moved very slowly.");
  await ready(4);
  assert.match(await page.locator("#stats").textContent(), /^4 words/);
  assert.equal(await page.locator('.cm-finding[data-rule="nominal"]').count(), 0);
});

test("mobile import errors remain visible and charts fit the editor", async () => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator("#file-input").setInputFiles({ name: "too-large.txt", mimeType: "text/plain", buffer: Buffer.alloc(16 * 1024 * 1024 + 1, 97) });
  assert.equal(await page.locator("#analysis-notice").isVisible(), true);
  assert.match(await page.locator("#analysis-message").textContent(), /16 MiB/);
  await page.locator("#file-input").setInputFiles({ name: "invalid.txt", mimeType: "text/plain", buffer: Buffer.from([255]) });
  await page.waitForFunction(() => document.getElementById("analysis-message").textContent.includes("UTF-8"));
  assert.match(await page.locator("#stats").textContent(), /^138 words/);
  await page.locator("#toggle-chart").click();
  await page.waitForFunction(() => document.querySelector(".chart-line"));
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
  assert.equal(overflow, false);
  assert.ok(await page.locator(".cm-scroller").evaluate((element) => element.clientHeight) > 150);
  for (const size of [{ width: 320, height: 568 }, { width: 844, height: 390 }]) {
    await page.setViewportSize(size);
    await page.waitForFunction(() => document.getElementById("chart-panel").getBoundingClientRect().bottom <= document.querySelector(".writing-desk").getBoundingClientRect().bottom + 2);
    assert.ok(await page.locator(".cm-scroller").evaluate((element) => element.clientHeight) >= 70);
  }
});

test("download preserves the document and replacing a sample can be undone", async () => {
  const download = page.waitForEvent("download");
  await page.locator("#save-file").click();
  const file = await download;
  const stream = await file.createReadStream();
  const chunks = [];
  for await (const chunk of stream) chunks.push(chunk);
  assert.match(Buffer.concat(chunks).toString("utf8"), /Mara crossed the hotel lobby/);
  await page.locator('[data-sample="screenplay"]').click();
  await ready(93);
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ControlOrMeta+Z");
  await page.locator("#format").selectOption("markdown");
  await ready(138);
});

test("editing sends no document requests", async () => {
  const requests = [];
  page.on("request", (request) => requests.push({ url: request.url(), method: request.method() }));
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ControlOrMeta+A");
  await page.keyboard.insertText("She moved very slowly.");
  await ready(4);
  assert.ok(requests.every((request) => request.method === "GET" && request.url.startsWith(server.url)));
});

test("versioned assets avoid mixed builds and the legacy entry preserves an existing draft", async () => {
  assert.match(await page.locator('script[type="module"]').getAttribute("src"), /playground-[A-Z0-9]+\.js$/);
  assert.match(await page.locator('link[rel="stylesheet"]').getAttribute("href"), /style-[a-f0-9]+\.css$/);
  const legacy = await context.newPage();
  await legacy.route(`${server.url}/legacy.html`, (route) => route.fulfill({
    contentType: "text/html",
    body: '<textarea id="source">UNSAVED MANUSCRIPT</textarea><div id="finding-toggles"></div><p id="status">Loading</p><script type="module" src="./playground.js"></script>',
  }));
  await legacy.goto(`${server.url}/legacy.html`);
  await legacy.getByRole("link", { name: "Open the updated editor" }).waitFor();
  assert.equal(await legacy.locator("#source").inputValue(), "UNSAVED MANUSCRIPT");
  assert.equal(new URL(legacy.url()).pathname, "/legacy.html");
  await legacy.close();
});

test("legacy command links land on the matching guide section", async () => {
  for (const [route, section] of [["commands/readability", "readability"], ["docs/commands/voice", "retired-commands"]]) {
    await page.goto(`${server.url}/${route}.html`);
    await page.waitForURL(`${server.url}/docs/commands.html#${section}`);
    await page.locator(`#${section}`).waitFor();
  }
});

test("the style layout places passages among the reference stories", async () => {
  const content = page.locator(".cm-content");
  await content.focus();
  await page.keyboard.press("ControlOrMeta+A");
  const sentences = ["Mara crossed the lobby with the letter.", "The clerk looked up, then down again, as if the paper weighed something.", "Rain hit the windows.", "She waited."];
  await page.keyboard.insertText(Array.from({ length: 24 }, (_, i) => `${sentences.join(" ")} Hour ${i + 1} passed.`).join("\n\n"));
  await page.waitForFunction(() => !document.getElementById("stats").textContent.startsWith("138 words"));
  await ready();
  await page.locator("#toggle-chart").click();
  await page.locator('#chart-layout button[data-layout="style"]').click();
  await page.waitForFunction(() => document.querySelectorAll("#style-view circle.point").length > 0);
  const view = page.locator("#style-view");
  assert.ok(await view.isVisible());
  assert.equal(await page.locator("#chart-plot").isVisible(), false);
  assert.ok(await page.locator("#style-view g.human rect").count() > 20);
  assert.ok(await page.locator("#style-view g.ai rect").count() > 20);
  assert.match(await view.textContent(), /passages of about 500 words: \d+ nearer the human stories/);
  assert.match(await view.textContent(), /CC BY 3\.0/);
  const across = page.getByLabel("Measure across");
  const up = page.getByLabel("Measure up");
  const before = await up.inputValue();
  await across.selectOption({ label: "Commas per 1,000 words" });
  assert.match(await page.locator("#style-view svg title").first().textContent(), /^Commas per 1,000 words against /);
  assert.ok(await page.locator("#style-view circle.point").count() > 0);
  await up.selectOption(await across.inputValue());
  assert.notEqual(await across.inputValue(), await up.inputValue());
  assert.equal(await across.inputValue(), before);
  await page.locator('#chart-layout button[data-layout="tracks"]').click();
  assert.ok(await page.locator("#chart-plot").isVisible());
});
