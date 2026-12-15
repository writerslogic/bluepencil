// Draw, show, and label findings to measure each rule's precision on published novels and drafts.
//
//   node precision.mjs sample SPLIT                 write the sample, keeping labels already given
//   node precision.mjs show SPLIT RULE [COUNT]      print the next unlabeled findings in context
//   node precision.mjs label SPLIT RULE 1:2 2:0h …  label findings by the numbers `show` printed
//   node precision.mjs status                       count what is labeled
//   node precision.mjs measure SPLIT …              print what the labels say of each rule and score
//
// A SPLIT is development or confirmation (novels), or drafts-development or drafts-confirmation.
//
// Needs the novels that ../fiction.py caches in target/fiction, the drafts that drafts.mjs writes to
// target/drafts, and the engine the VS Code extension bundles: run `npm run build:engine` in
// editors/vscode after any change to the rules, or this measures the old ones. README.md says what
// labels mean.
import { createHash } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";

const at = (path) => new URL(path, import.meta.url);
const require = createRequire(import.meta.url);
/** The confidence at which `review` shows a finding: `CONFIDENCE` in src/review.rs. */
const SHOWN = 20;
/** How many findings of each rule to draw: the development half was drawn before there was a score. */
const HALVES = [["shown", 60], ["hidden", 40]];
const DRAWN = { development: [["any", 100]], confirmation: HALVES, "drafts-development": HALVES, "drafts-confirmation": HALVES };
const COLUMNS = ["book", "rule", "start", "end", "text", "label"];

const table = (path) => readFileSync(at(path), "utf8").split("\n")
  .filter((line) => line && !line.startsWith("#")).map((line) => line.split("\t"));
/** The novels by Project Gutenberg number, and the drafts as `wp` and their number. */
export const books = [
  ...table("../fiction-books.tsv").map(([number, , split]) => ({ number, split })),
  ...table("drafts.tsv").map(([number, split]) => ({ number: `wp${number}`, split })),
];
const isDraft = (number) => number.startsWith("wp");

export const novel = (number) =>
  readFileSync(at(`../../../target/${isDraft(number) ? `drafts/${number.slice(2)}` : `fiction/${number}`}.txt`), "utf8");

/** Every finding in a novel or draft, however weak. Offsets are UTF-16 units of the pinned text. */
export function review(number) {
  const { Manuscript, ruleNames } = require("../../../editors/vscode/engine/bluepencil_web.js");
  const manuscript = new Manuscript(novel(number), isDraft(number) ? "markdown" : "plain");
  manuscript.configure("[review]\nconfidence = 0", {});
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

/** Takes findings in an order set by a hash of where they are, so that a changed rule keeps most of
 * its sample: one novel after another, so that no long book dominates, but the drafts all at once. */
function sample(split) {
  const labels = new Map(read(split).map((row) => [key(row), row.label]));
  const queues = new Map();
  const chosen = books.filter((book) => book.split === split);
  const queue = (number) => (isDraft(number) ? "drafts" : number);
  for (const { number } of chosen) {
    const text = novel(number);
    for (const item of items(review(number))) {
      const row = { book: number, rule: item.rule, start: item.start, end: item.end };
      row.text = flat(text.slice(item.start, item.end)).slice(0, 60);
      row.order = createHash("sha256").update(`bluepencil ${number} ${item.rule} ${item.rule === "repeated-phrase" ? item.message : item.start}`).digest("hex");
      const groups = DRAWN[split].map(([group]) => group);
      const group = groups.includes("any") ? "any" : item.priority >= SHOWN ? "shown" : "hidden";
      if (!queues.has(item.rule)) {
        queues.set(item.rule, new Map(groups.map((group) => [group, new Map(chosen.map((book) => [queue(book.number), []]))])));
      }
      queues.get(item.rule).get(group).get(queue(number)).push(row);
    }
  }
  const rows = [];
  for (const rule of [...queues.keys()].sort()) {
    const drawn = [];
    for (const [group, most] of DRAWN[split]) {
      const queue = [...queues.get(rule).get(group).values()];
      for (const rows of queue) rows.sort((a, b) => (a.order < b.order ? -1 : 1));
      const taken = [];
      for (let i = 0; taken.length < most && queue.some((rows) => rows[i]); i++) {
        for (const rows of queue) if (rows[i] && taken.length < most) taken.push(rows[i]);
      }
      drawn.push(...taken);
    }
    // The order must not tell a labeler which findings are shown.
    rows.push(...drawn.sort((a, b) => (a.order < b.order ? -1 : 1)));
  }
  for (const row of rows) row.label = labels.get(key(row)) ?? "";
  write(split, rows);
}

/** Rules that report mistakes, which published novels hardly have: being right is worth something. */
const MISTAKES = new Set(["pov-drift", "tense-drift", "subject-verb-agreement"]);

const useful = (label) => label[0] === "2";
const right = (label) => label[0] !== "0";
const harmful = (label) => label.endsWith("h");

/** What the labels say of each rule at each confidence, and of what is shown and hidden. */
function measure(splits) {
  const labels = new Map(splits.flatMap(read).filter((row) => row.label).map((row) => [key(row), row.label]));
  const kinds = new Map();
  let total = 0;
  let matched = 0;
  for (const { number } of books.filter((book) => splits.includes(book.split))) {
    total += words(novel(number)).length;
    for (const item of items(review(number))) {
      const id = `${item.rule} ${String(item.priority).padStart(3, "0")}`;
      if (!kinds.has(id)) kinds.set(id, { rule: item.rule, confidence: item.priority, found: 0, labels: [], good: 0, bad: 0 });
      const kind = kinds.get(id);
      kind.found += item.uses.length;
      const given = labels.get(key({ book: number, ...item }));
      if (!given) continue;
      // An edit judged harmful counts only while it is still offered.
      const label = item.fix ? given : given[0];
      const mistake = MISTAKES.has(item.rule) && !isDraft(number);
      kind.labels.push(label);
      kind.good += mistake ? right(label) : useful(label);
      kind.bad += mistake ? !right(label) : harmful(label);
      matched++;
    }
  }
  const share = (kind, test) => kind.labels.filter(test).length / Math.max(1, kind.labels.length);
  const percent = (value) => `${Math.round(100 * value)}%`.padStart(5);
  const rate = (count) => (1000 * count / total).toFixed(2).padStart(7);
  console.log(`${splits.join(" and ")}: ${total} words; ${matched} of ${labels.size} labels are of findings still reported\n`);
  console.log("rule                    confidence  /1,000w  labels useful right harmful  measured");
  for (const [, kind] of [...kinds].sort(([a], [b]) => (a < b ? -1 : 1))) {
    const n = kind.labels.length;
    const measured = n ? Math.max(0, Math.round(100 * (kind.good - kind.bad + 5 * 0.12) / (n + 5))) : "-";
    console.log(`${kind.rule.padEnd(24)}${String(kind.confidence).padStart(10)} ${rate(kind.found)} ${String(n).padStart(7)}  ${percent(share(kind, useful))} ${percent(share(kind, right))}   ${percent(share(kind, harmful))} ${String(measured).padStart(9)}`);
  }
  console.log("\nEach kind weighted by how often it is reported:");
  const all = [...kinds.values()].filter((kind) => kind.labels.length);
  const weigh = (list, test) => list.reduce((sum, kind) => sum + kind.found * share(kind, test), 0);
  for (const [name, list] of [["shown", all.filter((kind) => kind.confidence >= SHOWN)], ["hidden", all.filter((kind) => kind.confidence < SHOWN)], ["all", all]]) {
    const found = list.reduce((sum, kind) => sum + kind.found, 0);
    const part = (test) => percent(weigh(list, test) / found);
    console.log(`${name.padEnd(7)}${rate(found)} per 1,000 words, ${part(useful)} useful, ${part(right)} right, ${part(harmful)} with a harmful edit, ${percent(weigh(list, useful) / weigh(all, useful))} of the useful ones`);
  }
  const unlabeled = [...kinds.values()].filter((kind) => !kind.labels.length);
  if (unlabeled.length) console.log(`no labels: ${unlabeled.map((kind) => `${kind.rule} at ${kind.confidence} (${kind.found})`).join(", ")}`);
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
      return `${item.message.split(" appears ")[0]} | ${uses.slice(0, 2).map((use) => around(use.start, use.end, 45, 35)).join(" | ")}`;
    case "echo": {
      if (!related) return around(start, end, 120, 40);
      const first = `${clip(text, related.start - 50, related.start)}[${clip(text, related.start, related.end)}]`;
      const gap = words(text.slice(related.end, start)).length;
      return start - related.end < 130 ? `${first}${clip(text, related.end, start)}[${clip(text, start, end)}]${clip(text, end, end + 40)}`
        : `${first}${clip(text, related.end, related.end + 40)} <${gap} words> ${around(start, end, 50, 40)}`;
    }
    case "long-sentence": {
      const all = words(text.slice(start, end));
      return `${all.slice(0, 45).join(" ")}${all.length > 45 ? " …" : ""}`;
    }
    case "monotony":
    case "repeated-starter": {
      const sentences = flat(text.slice(start, end)).split(/(?<=[.!?]["”’_]*) (?=["“‘_]*[A-Z])/);
      return `${sentences.slice(0, 5).map((sentence) => words(sentence).slice(0, 14).join(" ")).join(" / ")}`;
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
  for (const split of Object.keys(DRAWN)) {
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
  if (command === "sample") sample(split);
  else if (command === "measure") measure([split, rule, ...rest].filter(Boolean));
  else if (command === "show") show(split, rule, ...rest);
  else if (command === "label") label(split, rule, rest);
  else status();
}
