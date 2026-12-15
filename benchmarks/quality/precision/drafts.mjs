// Fetch and clean the modern drafts that precision.mjs measures beside the novels.
//
//   node drafts.mjs          write each draft in drafts.tsv to target/drafts and check its digest
//   node drafts.mjs --pin    choose the drafts and their halves again, and rewrite drafts.tsv
//
// They are the human stories in the WritingPrompts part of the Ghostbuster data: Vivek Verma, Eve
// Fleisig, Nicholas Tomlin, and Dan Klein, "Ghostbuster: Detecting Text Ghostwritten by Large
// Language Models", NAACL 2024, CC BY 3.0. Nothing here holds their text.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";

const REPOSITORY = "https://github.com/vivek3141/ghostbuster-data.git";
const COMMIT = "86ebd72590556a81622986fab736ab9227a948af";
const LEAST_WORDS = 200;

const at = (path) => new URL(path, import.meta.url);
const target = (path) => at(`../../../target/drafts/${path}`);
const sha256 = (text) => createHash("sha256").update(text).digest("hex");

function fetch() {
  const repository = target("repository").pathname;
  if (!existsSync(repository)) {
    mkdirSync(target("."), { recursive: true });
    execFileSync("git", ["clone", "--quiet", "--filter=blob:none", "--no-checkout", REPOSITORY, repository]);
    execFileSync("git", ["-C", repository, "sparse-checkout", "set", "--no-cone", "/wp/human/*.txt", "/wp/prompts/*.txt"]);
  }
  execFileSync("git", ["-C", repository, "checkout", "--quiet", COMMIT]);
  return (kind, number) => readFileSync(`${repository}/wp/${kind}/${number}.txt`, "utf8");
}

// What a writer tells the forum is not part of the story.
const LINK = /https?:|www\.|reddit\.com|(^|\W)\/?r\/\w/i;
const NOTE = /^\W*(edit(s|ed)?|update|tl;?dr|note|author'?s note|a\/n|disclaimer)\b\W*(:|-|\d|$)/i;
const ASIDE = /\b(subreddit|up-?votes?|feedback|criti(que|cism)|thanks for reading|prompts?|op|my first (time|post|story|attempt|ever)|first time (posting|writing|poster)|wrote this|writing this|hope you)\b/i;

/** One paragraph per line of the story, without the lines that address the forum. */
export function cleaned(text) {
  const plain = text.replace(/& ?nbsp;/g, " ").replace(/& ?gt;/g, ">").replace(/& ?lt;/g, "<").replace(/& ?amp;/g, "&");
  const lines = plain.split(/\r?\n/).map((line) => line.trim())
    .filter((line) => /\p{L}|\d/u.test(line) && !LINK.test(line) && !NOTE.test(line));
  while (lines.length && lines[0].length < 400 && ASIDE.test(lines[0])) lines.shift();
  while (lines.length && lines.at(-1).length < 400 && ASIDE.test(lines.at(-1))) lines.pop();
  return `${lines.join("\n\n")}\n`;
}

function pin(source) {
  const rows = [];
  const numbers = readdirSync(`${target("repository").pathname}/wp/human`).map((name) => Number(name.replace(".txt", ""))).filter(Boolean);
  for (const number of numbers.sort((a, b) => a - b)) {
    const text = cleaned(source("human", number));
    if (text.split(/\s+/).filter(Boolean).length < LEAST_WORDS) continue;
    // Stories that answer one prompt stay in one half.
    const half = parseInt(sha256(`bluepencil ${source("prompts", number).trim()}`).slice(0, 2), 16) < 128;
    rows.push([number, half ? "drafts-development" : "drafts-confirmation", sha256(text)].join("\t"));
  }
  writeFileSync(at("drafts.tsv"), `${[
    "# Story number in the Ghostbuster data, split, SHA-256 of the text drafts.mjs cleans.",
    "# Tune on the development drafts. Read the confirmation drafts only to report a result.",
    ...rows].join("\n")}\n`);
}

if (process.argv[1]?.endsWith("drafts.mjs")) {
  const source = fetch();
  if (process.argv[2] === "--pin") pin(source);
  const rows = readFileSync(at("drafts.tsv"), "utf8").split("\n").filter((line) => line && !line.startsWith("#"));
  const halves = {};
  for (const row of rows) {
    const [number, split, digest] = row.split("\t");
    const text = cleaned(source("human", number));
    if (sha256(text) !== digest) throw new Error(`draft ${number} is not the text that was pinned`);
    writeFileSync(target(`${number}.txt`), text);
    const half = halves[split] ??= { drafts: 0, words: 0 };
    half.drafts++;
    half.words += text.split(/\s+/).filter(Boolean).length;
  }
  console.log(halves);
}
