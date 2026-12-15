use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

const LONG_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), env!("BLUEPENCIL_GIT_HASH"));

#[derive(Parser)]
#[command(name = "bluepencil", version, long_version = LONG_VERSION, about = "Prose analysis for writers", propagate_version = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
    #[command(flatten)]
    pub global: Global,
}

#[derive(Args)]
pub struct Global {
    /// Print machine-readable JSON
    #[arg(long, global = true)]
    pub json: bool,
    /// Use this config file instead of searching for bluepencil.toml
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,
    /// Treat input as this format regardless of file extension
    #[arg(long = "as", global = true, value_enum, value_name = "FORMAT")]
    pub input_format: Option<InputFormat>,
    /// Show at most this many rows in ranked lists
    #[arg(long, short = 'n', global = true, default_value_t = 25)]
    pub limit: usize,
    /// Ask a language model for an editor's note on each finding (needs an API key; see [model] in bluepencil.toml)
    #[arg(long, global = true)]
    #[cfg(feature = "explain")]
    pub explain: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum InputFormat {
    Plain,
    Markdown,
    Fountain,
    Html,
    Latex,
    Docx,
    Epub,
    Odt,
    Rtf,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Genre {
    Novel,
    Essay,
    Screenplay,
}

#[derive(Args, Clone)]
pub struct Input {
    /// Files or glob patterns; `-` reads stdin. Defaults to `project.files` in bluepencil.toml
    pub files: Vec<String>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Words, characters, sentences, paragraphs, and reading time
    Count(Input),
    /// Heading tree with word counts per section
    Outline(Input),
    /// Sentence and paragraph length distributions
    Histogram(HistogramArgs),
    /// Sentence length flow, monotonous runs, and overlong sentences
    Rhythm(RhythmArgs),
    /// Word frequency across all inputs
    Freq(FreqArgs),
    /// Lexical diversity (TTR and MATTR)
    Unique(UniqueArgs),
    /// Habits of style: word and sentence length, punctuation, vocabulary, and which chapter differs
    Stylometry(StylometryArgs),
    /// Chart values per sentence, paragraph, or section: lexical diversity, sentence length, reading ease, modifiers, and pauses
    Profile(ProfileArgs),
    /// Words used exactly once
    Hapax(Input),
    /// Repeated phrases
    Repeats(RepeatsArgs),
    /// The same word reappearing too soon
    Echoes(EchoesArgs),
    /// Sentence and paragraph openers, and runs of the same opener
    Starters(StartersArgs),
    /// Your personal crutch words from bluepencil.toml
    Tics(ListArgs),
    /// Filter words that distance the reader (felt, saw, noticed)
    Filter(ListArgs),
    /// Hedges and intensifiers (just, really, very)
    Hedges(ListArgs),
    /// -ly adverbs
    Adverbs(ListArgs),
    /// Stock phrases and cliches
    Cliches(ListArgs),
    /// Passive voice constructions (be-verb + past participle)
    Passive(ListArgs),
    /// Finite subject–verb agreement with minimal replacements
    Agreement(AgreementArgs),
    /// Words used far more than in general English usage
    Overused(OverusedArgs),
    /// Readability scores for each document and section
    Readability(Input),
    /// Dialogue versus narration
    Dialogue(Input),
    /// Character names that may be the same person spelled inconsistently, across all inputs
    Continuity(Input),
    /// Character name mentions per section, across all inputs
    Cast(Input),
    /// Nominalizations, such as "make a decision" where a verb would be stronger
    Nominal(ListArgs),
    /// Dialogue tags, separating said/asked from showier verbs and adverb-modified tags
    Tags(ListArgs),
    /// Who speaks and how much, where attribution can be inferred
    Speakers(Input),
    /// Passages that drift from the document's dominant tense
    Tense(TenseArgs),
    /// Passages that drift from the document's dominant point of view
    Pov(PovArgs),
    /// Pacing profile per section: word count, dialogue ratio, sentence rhythm, style density
    Arc(Input),
    /// Everything at a glance
    Report(ReportArgs),
    /// The findings the editors show: the ones most worth a writer's time, in reading order
    Review(ReviewArgs),
    /// Fail when configured thresholds are exceeded (for CI and hooks)
    Check(CheckArgs),
    /// Write a starter bluepencil.toml
    Init {
        /// Overwrite an existing file
        #[arg(long)]
        force: bool,
        /// Start from a genre-tuned preset instead of the generic template
        #[arg(long, value_enum)]
        genre: Option<Genre>,
    },
    /// Show the effective configuration and which bluepencil.toml it came from
    Config,
    /// Print shell completions
    Completions { shell: Shell },
    /// Print the JSON Schema for a command's --json output
    Schema {
        /// The command to print a schema for (currently: count)
        command: String,
    },
    /// Word-level diff between two versions of the same text
    Wdiff(WdiffArgs),
    /// Split a manuscript into one file per heading
    Split(SplitArgs),
    /// Concatenate manuscript files into one
    Join(JoinArgs),
    /// Word count change per file since a git commit or date
    Progress(ProgressArgs),
}

#[derive(Args)]
pub struct AgreementArgs {
    #[command(flatten)]
    pub input: Input,
    /// Assess dialogue and quoted passages using the same agreement standard
    #[arg(long)]
    pub include_quotes: bool,
    /// How to rank agreement readings
    #[arg(long, value_enum)]
    pub strategy: Option<bluepencil::AgreementStrategy>,
    /// Minimum score advantage for a suggested repair (1–32)
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=32))]
    pub min_margin: Option<u8>,
    /// Include the possible readings at a UTF-8 byte offset in the JSON output
    #[arg(long)]
    pub explain_byte: Option<usize>,
}

#[derive(Args)]
pub struct SplitArgs {
    /// The manuscript to split
    pub path: String,
    /// Heading level to split at (1 = #, 2 = ##, ...)
    #[arg(long, default_value_t = 1)]
    pub level: u8,
    /// Directory to write the split files into (defaults to a directory named after the input file)
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Args)]
pub struct JoinArgs {
    #[command(flatten)]
    pub input: Input,
    /// Write to this file instead of stdout
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Args)]
pub struct ProgressArgs {
    #[command(flatten)]
    pub input: Input,
    /// Earlier commit, tag, or date (e.g. `HEAD~10`, `2026-09-01`) to compare from
    #[arg(long)]
    pub since: String,
    /// Later commit to compare to; defaults to the current working tree
    #[arg(long)]
    pub until: Option<String>,
}

#[derive(Args)]
pub struct WdiffArgs {
    /// The earlier version; `-` reads stdin
    pub old: String,
    /// The later version; `-` reads stdin
    pub new: String,
}

#[derive(Args)]
pub struct HistogramArgs {
    #[command(flatten)]
    pub input: Input,
    /// What to measure
    #[arg(long, value_enum, default_value_t = HistogramKind::Sentences)]
    pub of: HistogramKind,
    /// Bucket width
    #[arg(long, default_value_t = 5)]
    pub width: usize,
    /// Values at or above this share the last bucket
    #[arg(long, default_value_t = 50)]
    pub cap: usize,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum HistogramKind {
    /// Words per sentence
    Sentences,
    /// Words per paragraph
    Paragraphs,
    /// Sentences per paragraph
    ParagraphSentences,
}

#[derive(Args)]
pub struct RhythmArgs {
    #[command(flatten)]
    pub input: Input,
    /// Flag runs of at least this many similar-length sentences
    #[arg(long)]
    pub run: Option<usize>,
    /// Maximum spread in words for a run to count as monotonous
    #[arg(long)]
    pub tolerance: Option<usize>,
    /// Flag sentences longer than this
    #[arg(long)]
    pub long: Option<usize>,
    /// Show every sentence length as a bar
    #[arg(long)]
    pub bars: bool,
}

#[derive(Args)]
pub struct FreqArgs {
    #[command(flatten)]
    pub input: Input,
    /// Include common function words
    #[arg(long)]
    pub all: bool,
    /// Ignore words shorter than this
    #[arg(long, default_value_t = 1)]
    pub min_length: usize,
}

#[derive(Args)]
pub struct CheckArgs {
    #[command(flatten)]
    pub input: Input,
    /// Only evaluate line-scoped rules (echoes, adverbs, filter, hedges, tics, passive,
    /// cliches, repeated openers, monotonous runs, long sentences) against lines changed
    /// since this git ref; whole-document rules (overused, grade, mattr, dialogue ratio)
    /// are skipped rather than evaluated against the whole file under a diff-scoped name.
    #[arg(long, value_name = "GIT_REF")]
    pub since: Option<String>,
}

#[derive(Args)]
pub struct OverusedArgs {
    #[command(flatten)]
    pub input: Input,
    /// Reference text or glob from the same author. Repeat for independent reference samples.
    #[arg(long)]
    pub author_reference: Vec<String>,
    /// Flag a word once it's used at least this many times more than baseline
    #[arg(long, default_value_t = 3.0)]
    pub min_ratio: f64,
    /// Ignore words seen fewer than this many times
    #[arg(long, default_value_t = 3)]
    pub min_count: usize,
}

#[derive(Args)]
pub struct StylometryArgs {
    #[command(flatten)]
    pub input: Input,
    /// Number of most frequent words to compare habits on
    #[arg(long, default_value_t = 100)]
    pub top: usize,
    /// Leave files, sections, or windows shorter than this out of the comparison
    #[arg(long, default_value_t = 1000)]
    pub min_words: usize,
    /// Compare runs of about this many words instead of sections
    #[arg(long)]
    pub window: Option<usize>,
    /// What to compare: frequent words, character sequences, or both
    #[arg(long, value_enum, default_value = "both")]
    pub features: StyleFeatures,
    /// Place each 500-word passage on a chart of human and AI-written reference stories
    #[arg(long)]
    pub chart: bool,
}

#[derive(Args)]
pub struct ProfileArgs {
    #[command(flatten)]
    pub input: Input,
    /// The unit of each point
    #[arg(long, value_enum, default_value = "paragraph")]
    pub by: ProfileGrain,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ProfileGrain {
    Sentence,
    Paragraph,
    Section,
    File,
}

impl From<ProfileGrain> for bluepencil::analysis::profile::Grain {
    fn from(grain: ProfileGrain) -> Self {
        match grain {
            ProfileGrain::Sentence => Self::Sentence,
            ProfileGrain::Paragraph => Self::Paragraph,
            ProfileGrain::Section => Self::Section,
            ProfileGrain::File => Self::Document,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum StyleFeatures {
    Words,
    Characters,
    Both,
}

impl From<StyleFeatures> for bluepencil::analysis::stylometry::Features {
    fn from(features: StyleFeatures) -> Self {
        match features {
            StyleFeatures::Words => Self::Words,
            StyleFeatures::Characters => Self::Characters,
            StyleFeatures::Both => Self::Both,
        }
    }
}

#[derive(Args)]
pub struct UniqueArgs {
    #[command(flatten)]
    pub input: Input,
    /// MATTR window size in words
    #[arg(long, default_value_t = 50)]
    pub window: usize,
}

#[derive(Args)]
pub struct RepeatsArgs {
    #[command(flatten)]
    pub input: Input,
    /// Shortest phrase length in words
    #[arg(long)]
    pub min: Option<usize>,
    /// Longest phrase length in words
    #[arg(long)]
    pub max: Option<usize>,
    /// Minimum occurrences to report
    #[arg(long)]
    pub count: Option<usize>,
    /// List every location
    #[arg(long, short)]
    pub locations: bool,
}

#[derive(Args)]
pub struct EchoesArgs {
    #[command(flatten)]
    pub input: Input,
    /// Words between uses that still count as an echo
    #[arg(long, short)]
    pub window: Option<usize>,
    /// Ignore words shorter than this
    #[arg(long)]
    pub min_length: Option<usize>,
    /// Include names and other always-capitalized words
    #[arg(long)]
    pub names: bool,
    /// Show a summary by word instead of each location
    #[arg(long)]
    pub summary: bool,
}

#[derive(Args)]
pub struct StartersArgs {
    #[command(flatten)]
    pub input: Input,
    /// Flag runs of at least this many sentences with the same opener
    #[arg(long)]
    pub run: Option<usize>,
}

#[derive(Args)]
pub struct TenseArgs {
    #[command(flatten)]
    pub input: Input,
    /// Flag runs of at least this many consecutive sentences in the non-dominant tense
    #[arg(long, default_value_t = 3)]
    pub run: usize,
}

#[derive(Args)]
pub struct PovArgs {
    #[command(flatten)]
    pub input: Input,
    /// Flag runs of at least this many consecutive sentences in a non-dominant point of view
    #[arg(long, default_value_t = 3)]
    pub run: usize,
}

#[derive(Args)]
pub struct ListArgs {
    #[command(flatten)]
    pub input: Input,
    /// Show a summary by word instead of each location
    #[arg(long)]
    pub summary: bool,
}

#[derive(Args)]
pub struct ReviewArgs {
    #[command(flatten)]
    pub list: ListArgs,
    /// Show every finding, however weak
    #[arg(long)]
    pub all: bool,
}

#[derive(Args)]
pub struct ReportArgs {
    #[command(flatten)]
    pub input: Input,
    /// Also write a standalone HTML report
    #[arg(long, value_name = "PATH")]
    pub html: Option<PathBuf>,
    /// Add a word-count and style trend chart to the HTML report, sampled from git history
    /// since this commit, tag, or date (requires --html)
    #[arg(long, value_name = "GIT_REF")]
    pub trend_since: Option<String>,
    /// Number of points to sample between --trend-since and HEAD
    #[arg(long, default_value_t = 8)]
    pub trend_points: usize,
    /// Accepted for older scripts; reports are no longer cached
    #[arg(long, hide = true)]
    pub no_cache: bool,
}
