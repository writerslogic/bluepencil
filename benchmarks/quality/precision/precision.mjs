// Draw, show, and label findings to measure each rule's precision on published novels.
//
//   node precision.mjs sample                       write the samples, keeping labels already given
//   node precision.mjs show SPLIT RULE [COUNT]      print the next unlabeled findings in context
//   node precision.mjs label SPLIT RULE 1:2 2:0h …  label findings by the numbers `show` printed
//   node precision.mjs status                       count what is labeled
//
// Needs the novels that ../fiction.py caches in target/fiction, and the engine the VS Code
// extension bundles (`npm run build:engine` in editors/vscode). README.md says what labels mean.
import { createHash } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";

const at = (path) => new URL(path, import.meta.url);
const require = createRequire(import.meta.url);
const PER_RULE = 100;
const COLUMNS = ["book", "rule", "start", "end", "text", "label"];

export const books = readFileSync(at("../fiction-books.tsv"), "utf8").split("\n")
  .filter((line) => line && !line.startsWith("#"))
  .map((line) => line.split("\t")).map(([number, title, split]) => ({ number, title, split }));

export const novel = (number) => readFileSync(at(`../../../target/fiction/${number}.txt`), "utf8");

/** Every finding in a novel with the default settings. Offsets are UTF-16 units of the pinned text. */
export function review(number) {
  const { Manuscript, ruleNames } = require("../../../editors/vscode/engine/bluepencil_web.js");
  const manuscript = new Manuscript(novel(number), "plain");
  while (!manuscript.finished()) manuscript.advance();
  const rules = JSON.stringify(ruleNames());
  const { length } = JSON.parse(manuscript.progress());
  const found = new Map();
  const visit = (from, to) => {
    const { findings, truncated } = JSON.parse(manuscript.visible(from, to, rules));
    if (truncated) {
      const middle = (from + to) >> 1;
      visit(from, middle);
      visit(middle, to);
    } else for (const finding of findings) found.set(`${finding.rule} ${finding.start} ${finding.end} ${finding.message}`, finding);
  };
  visit(0, length);
  manuscript.free();
  return [...found.values()].sort((a, b) => a.start - b.start || a.end - b.end);
}

/** One item per finding, but one per phrase for repeated phrases: a writer judges the phrase. */
export function items(findings) {
  const phrases = new Map();
  const list = [];
  for (const finding of findings) {
    if (finding.rule !== "repeated-phrase") {
      list.push({ ...finding, uses: [finding] });
      continue;
    }
    const uses = phrases.get(finding.message);
    if (uses) uses.push(finding);
    else {
      phrases.set(finding.message, [finding]);
      list.push({ ...finding, uses: phrases.get(finding.message) });
    }
  }
  return list;
}

const flat = (text) => text.replace(/\s+/g, " ");
const key = ({ book, rule, start, end }) => `${book} ${rule} ${start} ${end}`;
const file = (split) => at(`${split}.tsv`);

export function read(split) {
  if (!existsSync(file(split))) return [];
  return readFileSync(file(split), "utf8").split("\n").slice(1).filter(Boolean)
    .map((line) => Object.fromEntries(line.split("\t").map((value, i) => [COLUMNS[i], value])));
}

function write(split, rows) {
  const lines = rows.map((row) => COLUMNS.map((column) => row[column] ?? "").join("\t"));
  writeFileSync(file(split), [COLUMNS.join("\t"), ...lines, ""].join("\n"));
}

/** Takes findings in an order set by a hash of where they are, one book after another, so that no
 * long book dominates and a changed rule keeps most of its sample. */
function sample() {
  for (const split of ["development", "confirmation"]) {
    const labels = new Map(read(split).map((row) => [key(row), row.label]));
    const queues = new Map();
    const chosen = books.filter((book) => book.split === split);
    for (const { number } of chosen) {
      const text = novel(number);
      for (const item of items(review(number))) {
        const row = { book: number, rule: item.rule, start: item.start, end: item.end };
        row.text = flat(text.slice(item.start, item.end)).slice(0, 60);
        row.order = createHash("sha256").update(`bluepencil ${number} ${item.rule} ${item.rule === "repeated-phrase" ? item.message : item.start}`).digest("hex");
        if (!queues.has(item.rule)) queues.set(item.rule, new Map(chosen.map((book) => [book.number, []])));
        queues.get(item.rule).get(number).push(row);
      }
    }
    const rows = [];
    for (const rule of [...queues.keys()].sort()) {
      const queue = [...queues.get(rule).values()];
      for (const rows of queue) rows.sort((a, b) => (a.order < b.order ? -1 : 1));
      const drawn = [];
      for (let turn = 0; drawn.length < PER_RULE && queue.some((rows) => rows.length > turn); turn++) {
        for (const rows of queue) if (rows.length > turn && drawn.length < PER_RULE) drawn.push(rows[turn]);
      }
      // Shuffled, so that one book's voice does not set the mood for a batch.
      drawn.sort((a, b) => (a.order < b.order ? -1 : 1));
      rows.push(...drawn);
    }
    for (const row of rows) row.label = labels.get(key(row)) ?? "";
    write(split, rows);
  }
}

const clip = (text, from, to) => flat(text.slice(Math.max(0, from), Math.max(0, to)));
const words = (text) => text.split(/\s+/).filter(Boolean);

/** What a labeler reads: the finding in brackets, with what the rule compares it to. */
function view(text, item) {
  const { rule, start, end, related, fix, uses } = item;
  const around = (from, to, before, after) => `${clip(text, from - before, from)}[${clip(text, from, to)}]${clip(text, to, to + after)}`;
  const change = fix ? `  {${fix.correction ? `-> ${fix.text}` : "removable"}}` : "";
  switch (rule) {
    case "repeated-phrase":
      return `${item.message} | ${uses.slice(0, 2).map((use) => around(use.start, use.end, 45, 35)).join(" | ")}`;
    case "echo": {
      if (!related) return around(start, end, 120, 40);
      const first = `${clip(text, related.start - 50, related.start)}[${clip(text, related.start, related.end)}]`;
      const gap = words(text.slice(related.end, start)).length;
      return start - related.end < 130 ? `${first}${clip(text, related.end, start)}[${clip(text, start, end)}]${clip(text, end, end + 40)}`
        : `${first}${clip(text, related.end, related.end + 40)} <${gap} words> ${around(start, end, 50, 40)}`;
    }
    case "long-sentence": {
      const all = words(text.slice(start, end));
      return `${all.length} words: ${all.slice(0, 45).join(" ")}${all.length > 45 ? " …" : ""}`;
    }
    case "monotony":
    case "repeated-starter": {
      const sentences = flat(text.slice(start, end)).split(/(?<=[.!?]["”’_]*) (?=["“‘_]*[A-Z])/);
      return `${sentences.length} sentences: ${sentences.slice(0, 5).map((sentence) => words(sentence).slice(0, 14).join(" ")).join(" / ")}`;
    }
    case "pov-drift":
    case "tense-drift":
      return clip(text, start, Math.min(end, start + 330));
    case "dialogue-tag":
    case "dialogue-beat":
    case "adverbial-tag":
      return around(start, end, 90, 50);
    case "subject-verb-agreement":
      return around(start, end, 110, 50) + change;
    default:
      return around(start, end, 85, 60) + change;
  }
}

function show(split, rule, count = 50) {
  const cache = new Map();
  const rows = read(split).filter((row) => row.rule === rule);
  let left = Number(count);
  for (const [i, row] of rows.entries()) {
    if (row.label || left-- <= 0) continue;
    if (!cache.has(row.book)) {
      cache.set(row.book, { text: novel(row.book), found: new Map(items(review(row.book)).map((item) => [key({ book: row.book, ...item }), item])) });
    }
    const { text, found } = cache.get(row.book);
    const item = found.get(key(row)) ?? { ...row, start: Number(row.start), end: Number(row.end), message: row.text, uses: [] };
    console.log(`${i + 1} ${view(text, item)}`);
  }
}

function label(split, rule, given) {
  const rows = read(split);
  const mine = rows.filter((row) => row.rule === rule);
  for (const pair of given) {
    const [number, value] = pair.split(":");
    if (!/^[012]h?$/.test(value ?? "") || !mine[number - 1]) throw new Error(`cannot use ${pair}`);
    mine[number - 1].label = value;
  }
  write(split, rows);
  console.log(`${split} ${rule}: ${mine.filter((row) => row.label).length} of ${mine.length} labeled`);
}

function status() {
  for (const split of ["development", "confirmation"]) {
    const counts = new Map();
    for (const row of read(split)) {
      const [done, all] = counts.get(row.rule) ?? [0, 0];
      counts.set(row.rule, [done + (row.label ? 1 : 0), all + 1]);
    }
    console.log(`${split}: ${[...counts].map(([rule, [done, all]]) => `${rule} ${done}/${all}`).join(", ")}`);
  }
}

if (process.argv[1]?.endsWith("precision.mjs")) {
  const [command, split, rule, ...rest] = process.argv.slice(2);
  if (command === "sample") sample();
  else if (command === "show") show(split, rule, ...rest);
  else if (command === "label") label(split, rule, rest);
  else status();
}
