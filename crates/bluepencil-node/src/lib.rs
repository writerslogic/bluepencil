//! Native bindings for the `bluepencil` npm package.
//!
//! Stateless functions accept source text and options. Located results include
//! one-based positions and UTF-8 byte offsets. Retained sessions use byte ranges
//! for edits and expose separate position helpers.

mod session;

use std::sync::Arc;

use bluepencil::analysis::dialogue_tags::{self, TagKind};
use bluepencil::analysis::{
    arc, counts, dialogue, diversity, echoes, frequency, overuse, readability, repetition, rhythm, starters, style,
};
use bluepencil::lexicon::WordSet;
use bluepencil::stats::{Summary, per_thousand};
use bluepencil::text::normalize::visible;
use bluepencil::{AnalysisConfig, Cast, Character, Coverage, Document, Finding, Format, Lexicons, Span};
use napi_derive::napi;
use serde_json::Value;

use session::{error, index};

const EXCERPT_CHARS: usize = 80;

/// Parses the `format` option: `"markdown"` (default), `"plain"`, `"fountain"`,
/// `"html"`, or `"latex"`. Markup is blanked out of the prose so headings and screenplay
/// elements never count as sentences.
fn format_of(f: Option<String>) -> napi::Result<Format> {
    let Some(name) = f else { return Ok(Format::Markdown) };
    Format::from_name(&name).ok_or_else(|| {
        napi::Error::from_reason(format!(
            "unknown format {name:?}: expected \"markdown\", \"plain\", \"fountain\", \"html\", or \"latex\""
        ))
    })
}

/// Where something was found. `offset`/`length` are byte positions in the
/// text as given; `line`/`column` are 1-based.
#[napi(object)]
pub struct Location {
    pub line: u32,
    pub column: u32,
    pub offset: u32,
    pub length: u32,
    /// Single-line excerpt of the span, middle-truncated when long.
    pub excerpt: String,
}

/// A located observation a writer may want to act on.
#[napi(object)]
pub struct StyleFinding {
    /// `adverb`, `filter`, `hedge`, `cliche`,
    /// `cliche-idiom`, `cliche-fiction`, `cliche-essay`, `redundancy`, `ai-prose`, `tic`, `passive`, `nominal`,
    /// `monotony`, `long-sentence`, or `repeated-starter`.
    pub rule: String,
    pub message: String,
    pub location: Location,
    pub in_dialogue: bool,
}

#[napi(object)]
pub struct WordCount {
    pub word: String,
    pub count: u32,
}

#[napi(object)]
pub struct Distribution {
    pub count: u32,
    pub mean: f64,
    pub median: f64,
    pub stdev: f64,
    pub min: u32,
    pub max: u32,
}

#[napi(object)]
pub struct Readability {
    pub flesch_reading_ease: f64,
    pub flesch_kincaid_grade: f64,
    pub gunning_fog: f64,
    pub coleman_liau: f64,
    pub automated_readability: f64,
    pub words: u32,
    pub sentences: u32,
}

#[napi(object)]
pub struct SectionReadability {
    pub title: String,
    pub scores: Readability,
}

#[napi(object)]
pub struct DialogueRatio {
    pub dialogue_words: u32,
    pub narration_words: u32,
    /// Share of words inside quotation marks, 0..1.
    pub ratio: f64,
}

#[napi(object)]
pub struct Counts {
    pub words: u32,
    pub characters: u32,
    pub characters_no_spaces: u32,
    pub sentences: u32,
    pub paragraphs: u32,
    pub reading_minutes: f64,
    pub speaking_minutes: f64,
}

#[napi(object)]
pub struct Diversity {
    pub words: u32,
    pub unique: u32,
    /// Type-token ratio over the whole text.
    pub ttr: f64,
    /// Moving-average type-token ratio, comparable across lengths.
    pub mattr: f64,
    pub window: u32,
}

fn u(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn parse(text: String, format: Option<String>) -> napi::Result<Document> {
    Ok(Document::parse("<text>", text, format_of(format)?))
}

fn evidence(doc: &Document) -> napi::Result<Value> {
    serde_json::to_value(doc.evidence_status()).map_err(error)
}

fn excerpt(doc: &Document, span: Span) -> String {
    let flat = visible(span.slice(&doc.prose)).split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= EXCERPT_CHARS {
        return flat;
    }
    let half = (EXCERPT_CHARS - 3) / 2;
    let head: String = chars[..half].iter().collect();
    let tail: String = chars[chars.len() - half..].iter().collect();
    format!("{head}...{tail}")
}

fn location(doc: &Document, span: Span) -> Location {
    let p = doc.position(span.start);
    Location {
        line: u(p.line),
        column: u(p.column),
        offset: u(span.start),
        length: u(span.len()),
        excerpt: excerpt(doc, span),
    }
}

fn finding(doc: &Document, f: &Finding) -> StyleFinding {
    StyleFinding {
        rule: f.rule.to_string(),
        message: f.message.clone(),
        location: location(doc, f.span),
        in_dialogue: doc.in_dialogue(f.span),
    }
}

fn distribution(s: &Summary) -> Distribution {
    Distribution { count: u(s.count), mean: s.mean, median: s.median, stdev: s.stdev, min: u(s.min), max: u(s.max) }
}

fn readability_of(r: &bluepencil::stats::readability::Readability) -> Readability {
    Readability {
        flesch_reading_ease: r.flesch_reading_ease,
        flesch_kincaid_grade: r.flesch_kincaid_grade,
        gunning_fog: r.gunning_fog,
        coleman_liau: r.coleman_liau,
        automated_readability: r.automated_readability,
        words: u(r.words),
        sentences: u(r.sentences),
    }
}

fn dialogue_ratio(d: &dialogue::DialogueRatio) -> DialogueRatio {
    DialogueRatio { dialogue_words: u(d.dialogue_words), narration_words: u(d.narration_words), ratio: d.ratio }
}

fn word_counts(items: Vec<(String, usize)>) -> Vec<WordCount> {
    items.into_iter().map(|(word, count)| WordCount { word, count: u(count) }).collect()
}

#[napi(object)]
pub struct StyleOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    /// Extra words or phrases to flag as personal tics (`rule: "tic"`).
    pub tics: Option<Vec<String>>,
}

#[napi(object)]
pub struct StyleCounts {
    pub adverbs: u32,
    pub filter_words: u32,
    pub hedges: u32,
    pub cliches: u32,
    pub tics: u32,
    pub passive: u32,
    pub nominalizations: u32,
}

#[napi(object)]
pub struct StyleRates {
    pub adverbs: f64,
    pub filter_words: f64,
    pub hedges: f64,
    pub cliches: f64,
    pub tics: f64,
    pub passive: f64,
    pub nominalizations: f64,
}

#[napi(object)]
pub struct StyleReport {
    /// Coverage of the dialogue annotations on findings.
    #[napi(ts_type = "import('./session.js').EvidenceStatus")]
    pub evidence: Value,
    pub words: u32,
    pub counts: StyleCounts,
    /// Each count per 1,000 words, so documents of different lengths compare.
    pub per_thousand: StyleRates,
    /// Every finding in document order.
    pub findings: Vec<StyleFinding>,
}

fn lexicons(tics: Option<Vec<String>>) -> napi::Result<Arc<Lexicons>> {
    let shared = Lexicons::shared();
    let Some(words) = tics else { return Ok(shared) };
    let mut lex = Lexicons::clone(&shared);
    lex.tics.extend(words.iter().map(String::as_str)).map_err(|e| napi::Error::from_reason(e.to_string()))?;
    Ok(Arc::new(lex))
}

/// Totals of style findings, and the same per 1,000 words.
fn style_totals(findings: &[Finding], words: usize) -> (StyleCounts, StyleRates) {
    let counts = style::counts(findings);
    let n = |i: usize| u(counts[i]);
    let rate = |i: usize| per_thousand(counts[i], words);
    (
        StyleCounts {
            adverbs: n(0),
            filter_words: n(1),
            hedges: n(2),
            cliches: n(3),
            tics: n(4),
            passive: n(5),
            nominalizations: n(6),
        },
        StyleRates {
            adverbs: rate(0),
            filter_words: rate(1),
            hedges: rate(2),
            cliches: rate(3),
            tics: rate(4),
            passive: rate(5),
            nominalizations: rate(6),
        },
    )
}

/// Flag adverbs, filter words, hedges and intensifiers, clichés, personal
/// tics, passive constructions, and nominalizations, each with its location.
#[napi]
pub fn check_style(text: String, options: Option<StyleOptions>) -> napi::Result<StyleReport> {
    let options = options.unwrap_or(StyleOptions { format: None, tics: None });
    let doc = parse(text, options.format)?;
    let lex = lexicons(options.tics)?;
    let mut all = style::find(&doc, &lex, &style::LOCAL_DIAGNOSTICS);
    let words = doc.word_count();
    let (counts, per_thousand) = style_totals(&all, words);
    all.sort_by_key(|f| (f.span.start, f.span.end));
    let findings = all.iter().map(|f| finding(&doc, f)).collect();
    Ok(StyleReport { evidence: evidence(&doc)?, words: u(words), counts, per_thousand, findings })
}

#[napi(object)]
pub struct EchoOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    /// Max words between two uses for them to count as an echo. Default 50.
    pub window: Option<f64>,
    /// Shortest word (in characters) to consider. Default 4.
    pub min_length: Option<f64>,
    /// Count capitalized names too. Default false.
    pub include_names: Option<bool>,
    /// Words never to report.
    pub ignore: Option<Vec<String>>,
}

#[napi(object)]
pub struct Echo {
    pub word: String,
    pub first: Location,
    pub second: Location,
    /// Words between the two uses.
    pub distance: u32,
}

/// The same word reappearing within a window of words.
/// Excluding names requires complete name coverage. Set `includeNames` to skip that exclusion.
#[napi]
pub fn find_echoes(text: String, options: Option<EchoOptions>) -> napi::Result<Vec<Echo>> {
    let o = options.unwrap_or(EchoOptions {
        format: None,
        window: None,
        min_length: None,
        include_names: None,
        ignore: None,
    });
    let window = index(o.window.unwrap_or(50.0))?;
    let min_length = index(o.min_length.unwrap_or(4.0))?;
    let include_names = o.include_names.unwrap_or(false);
    let doc = if include_names {
        Document::mechanical("<text>", text, format_of(o.format)?)
    } else {
        let doc = parse(text, o.format)?;
        if doc.evidence_status().names != Coverage::Complete {
            return Err(error("incomplete name coverage: use includeNames to find echoes without excluding names"));
        }
        doc
    };
    let lex = Lexicons::shared();
    let ignore = WordSet::from_list(o.ignore.as_deref().unwrap_or_default().iter().map(String::as_str));
    Ok(echoes::echoes(&doc, &lex, window, min_length, &ignore, include_names)
        .into_iter()
        .map(|e| Echo {
            word: e.word,
            first: location(&doc, e.first),
            second: location(&doc, e.second),
            distance: u(e.distance),
        })
        .collect())
}

#[napi(object)]
pub struct RepeatOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    /// Shortest phrase length in words, at least 1. Default 3.
    pub min_words: Option<f64>,
    /// Longest phrase length in words, at most 32. Default 6.
    pub max_words: Option<f64>,
    /// Fewest occurrences to report, at least 2. Default 2.
    pub min_count: Option<f64>,
}

#[napi(object)]
pub struct Repeat {
    pub phrase: String,
    pub words: u32,
    pub count: u32,
    pub locations: Vec<Location>,
}

/// Multi-word phrases that recur anywhere in the text, most frequent first.
#[napi]
pub fn find_repeats(text: String, options: Option<RepeatOptions>) -> napi::Result<Vec<Repeat>> {
    let o = options.unwrap_or(RepeatOptions { format: None, min_words: None, max_words: None, min_count: None });
    let config = AnalysisConfig {
        repeat_min: index(o.min_words.unwrap_or(3.0))?,
        repeat_max: index(o.max_words.unwrap_or(6.0))?,
        repeat_count: index(o.min_count.unwrap_or(2.0))?,
        ..AnalysisConfig::default()
    };
    config.validate().map_err(error)?;
    let doc = Document::mechanical("<text>", text, format_of(o.format)?);
    let lex = Lexicons::shared();
    Ok(repetition::repeats(&doc, &lex, config.repeat_min, config.repeat_max, config.repeat_count)
        .into_iter()
        .map(|r| Repeat {
            phrase: r.phrase,
            words: u(r.words),
            count: u(r.count),
            locations: r.spans.iter().map(|s| location(&doc, *s)).collect(),
        })
        .collect())
}

#[napi(object)]
pub struct RhythmOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    /// Consecutive sentences of similar length that count as monotonous. Default 4.
    pub run: Option<f64>,
    /// Word-count difference still considered "similar". Default 3.
    pub tolerance: Option<f64>,
    /// Sentence length (words) flagged as overlong. Default 40.
    pub long: Option<f64>,
}

#[napi(object)]
pub struct RhythmReport {
    #[napi(ts_type = "import('./session.js').EvidenceStatus")]
    pub evidence: Value,
    /// Word count of every sentence, in order.
    pub lengths: Vec<u32>,
    pub summary: Distribution,
    /// Stdev over mean; low values read as monotonous.
    pub variation: f64,
    /// `monotony` runs and `long-sentence` findings.
    pub findings: Vec<StyleFinding>,
}

/// Sentence-length flow: monotonous runs and overlong sentences.
#[napi]
pub fn analyze_rhythm(text: String, options: Option<RhythmOptions>) -> napi::Result<RhythmReport> {
    let o = options.unwrap_or(RhythmOptions { format: None, run: None, tolerance: None, long: None });
    let config = AnalysisConfig {
        rhythm_run: index(o.run.unwrap_or(4.0))?,
        rhythm_tolerance: index(o.tolerance.unwrap_or(3.0))?,
        long_sentence: index(o.long.unwrap_or(40.0))?,
        ..AnalysisConfig::default()
    };
    config.validate().map_err(error)?;
    let doc = parse(text, o.format)?;
    let r = rhythm::rhythm(&doc, config.rhythm_run, config.rhythm_tolerance, config.long_sentence);
    Ok(RhythmReport {
        evidence: evidence(&doc)?,
        lengths: r.lengths.iter().map(|&n| u(n)).collect(),
        summary: distribution(&r.summary),
        variation: r.variation,
        findings: r.findings.iter().map(|f| finding(&doc, f)).collect(),
    })
}

#[napi(object)]
pub struct StarterOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    /// Consecutive sentences opening with the same word to flag. Default 3.
    pub run: Option<f64>,
}

#[napi(object)]
pub struct StarterReport {
    #[napi(ts_type = "import('./session.js').EvidenceStatus")]
    pub evidence: Value,
    /// Most common sentence-opening words.
    pub sentence: Vec<WordCount>,
    /// Most common paragraph-opening words.
    pub paragraph: Vec<WordCount>,
    /// `repeated-starter` runs.
    pub findings: Vec<StyleFinding>,
}

/// How sentences and paragraphs open, and runs that open the same way.
#[napi]
pub fn sentence_starters(text: String, options: Option<StarterOptions>) -> napi::Result<StarterReport> {
    let o = options.unwrap_or(StarterOptions { format: None, run: None });
    let config = AnalysisConfig { starter_run: index(o.run.unwrap_or(3.0))?, ..AnalysisConfig::default() };
    config.validate().map_err(error)?;
    let doc = parse(text, o.format)?;
    let s = starters::starters(&doc, config.starter_run);
    Ok(StarterReport {
        evidence: evidence(&doc)?,
        sentence: word_counts(s.sentence),
        paragraph: word_counts(s.paragraph),
        findings: s.findings.iter().map(|f| finding(&doc, f)).collect(),
    })
}

#[napi(object)]
pub struct FormatOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    /// The characters, so that their names are known and their lines attributed to them.
    pub cast: Option<CastOptions>,
}

#[napi(object)]
pub struct CastOptions {
    pub characters: Vec<CastCharacter>,
    /// Whether `characters` lists everyone who speaks, so that dialogue is given only to them.
    pub complete: Option<bool>,
}

#[napi(object)]
pub struct CastCharacter {
    /// The name to show, such as "Elizabeth Bennet".
    pub name: String,
    /// Other names the text uses for the character, such as "Lizzy" or "Miss Bennet".
    pub aliases: Option<Vec<String>>,
    /// The character who tells the story as "I".
    pub narrator: Option<bool>,
}

fn cast_of(options: Option<CastOptions>) -> napi::Result<Cast> {
    let Some(options) = options else { return Ok(Cast::default()) };
    let cast = Cast {
        characters: options
            .characters
            .into_iter()
            .map(|c| Character {
                name: c.name,
                aliases: c.aliases.unwrap_or_default(),
                narrator: c.narrator.unwrap_or(false),
            })
            .collect(),
        complete: options.complete.unwrap_or(false),
    };
    cast.validate().map_err(napi::Error::from_reason)?;
    Ok(cast)
}

/// Parses with the cast in `options`, which it returns for naming speakers.
fn parse_with(text: String, options: Option<FormatOptions>) -> napi::Result<(Document, Cast)> {
    let (format, cast) = options.map_or((None, None), |o| (o.format, o.cast));
    let cast = cast_of(cast)?;
    Ok((Document::parse_with_cast("<text>", text, format_of(format)?, cast.clone()), cast))
}

#[napi(object)]
pub struct Attribution {
    /// This spoken piece, excluding any intervening narration.
    pub dialogue: Location,
    /// The enclosing turn, including interruptions.
    pub turn: Location,
    /// Narrative Graph's reporting span, independent of the nearby tag verb.
    pub reporting: Option<Location>,
    /// Whether the reader used a supplied speaker correction.
    pub supplied: bool,
    pub tag: Option<Location>,
    /// `plain` (said/asked), `showy` (exclaimed, snapped), `thought` (wondered),
    /// `beat` (an action punctuated as speech: "“Fine,” she shrugged"), or null when untagged.
    pub kind: Option<String>,
    /// Whether the tag carries an adverb ("she said softly").
    pub adverb: bool,
    /// The cast name of a listed character, or Narrative Graph's ID for anyone else.
    pub speaker: Option<String>,
    /// Narrative Graph's confidence for the line, from 0 to 1 when measured.
    /// It can be present even when the evidence leaves `speaker` unresolved.
    pub speaker_confidence: Option<f64>,
}

#[napi(object)]
pub struct DialogueReport {
    #[napi(ts_type = "import('./session.js').EvidenceStatus")]
    pub evidence: Value,
    pub ratio: DialogueRatio,
    pub by_section: Vec<SectionDialogue>,
    pub attributions: Vec<Attribution>,
    pub plain_tags: u32,
    pub showy_tags: u32,
    pub adverb_tags: u32,
    pub untagged: u32,
}

#[napi(object)]
pub struct SectionDialogue {
    pub section: String,
    pub ratio: DialogueRatio,
}

/// Dialogue versus narration, overall and per section, plus every quoted line
/// with its tag classified.
#[napi]
pub fn analyze_dialogue(text: String, options: Option<FormatOptions>) -> napi::Result<DialogueReport> {
    let (doc, cast) = parse_with(text, options)?;
    let lex = Lexicons::shared();
    let attributions: Vec<Attribution> = dialogue_tags::attributions(&doc, &lex)
        .into_iter()
        .map(|a| Attribution {
            dialogue: location(&doc, a.dialogue),
            turn: location(&doc, a.turn),
            reporting: a.reporting.map(|s| location(&doc, s)),
            supplied: a.supplied,
            tag: a.tag.map(|s| location(&doc, s)),
            kind: a.kind.map(|k| match k {
                TagKind::Plain => "plain".to_string(),
                TagKind::Showy => "showy".to_string(),
                TagKind::Thought => "thought".to_string(),
                TagKind::Beat => "beat".to_string(),
            }),
            adverb: a.adverb,
            speaker: a.speaker.map(|id| cast.name_of(&id).map_or(id, str::to_owned)),
            speaker_confidence: a.speaker_confidence.map(f64::from),
        })
        .collect();
    let plain_tags = u(attributions.iter().filter(|a| a.kind.as_deref() == Some("plain")).count());
    let showy_tags = u(attributions.iter().filter(|a| a.kind.as_deref() == Some("showy")).count());
    let adverb_tags = u(attributions.iter().filter(|a| a.adverb).count());
    let untagged = u(attributions.iter().filter(|a| a.tag.is_none()).count());
    Ok(DialogueReport {
        evidence: evidence(&doc)?,
        ratio: dialogue_ratio(&dialogue::ratio(&doc)),
        by_section: dialogue::by_section(&doc)
            .into_iter()
            .map(|(section, r)| SectionDialogue { section, ratio: dialogue_ratio(&r) })
            .collect(),
        attributions,
        plain_tags,
        showy_tags,
        adverb_tags,
        untagged,
    })
}

#[napi(object)]
pub struct SectionArc {
    pub section: String,
    pub words: u32,
    /// Document-wide speech coverage for the dialogue ratios.
    #[napi(ts_type = "import('./session.js').Coverage")]
    pub speech_coverage: Value,
    pub dialogue_ratio: f64,
    pub sentence_words_mean: f64,
    pub adverbs: u32,
    pub adverbs_per_1k: f64,
    pub passive: u32,
    pub passive_per_1k: f64,
}

/// Pacing profile per section (heading): length, dialogue share, sentence
/// rhythm, and style density.
#[napi]
pub fn section_arc(text: String, options: Option<FormatOptions>) -> napi::Result<Vec<SectionArc>> {
    let (doc, _) = parse_with(text, options)?;
    let speech_coverage = serde_json::to_value(doc.evidence_status().speech).map_err(error)?;
    let lex = Lexicons::shared();
    Ok(arc::arc(&doc, &lex)
        .into_iter()
        .map(|s| SectionArc {
            section: s.section,
            words: u(s.words),
            speech_coverage: speech_coverage.clone(),
            dialogue_ratio: s.dialogue_ratio,
            sentence_words_mean: s.sentence_words_mean,
            adverbs: u(s.adverbs),
            adverbs_per_1k: s.adverbs_per_1k,
            passive: u(s.passive),
            passive_per_1k: s.passive_per_1k,
        })
        .collect())
}

#[napi(object)]
pub struct Overused {
    pub word: String,
    pub count: u32,
    pub document_per_million: f64,
    pub baseline_per_million: f64,
    /// Document rate over baseline English rate.
    pub ratio: f64,
}

#[napi(object)]
pub struct ReportOptions {
    /// `"markdown"` (default), `"plain"`, `"fountain"`, `"html"`, or `"latex"`.
    pub format: Option<String>,
    pub tics: Option<Vec<String>>,
    /// How many top words, repeats, and overused words to include. Default 15.
    pub top: Option<f64>,
}

#[napi(object)]
pub struct Report {
    /// Coverage of name exclusions and dialogue measurements.
    #[napi(ts_type = "import('./session.js').EvidenceStatus")]
    pub evidence: Value,
    pub counts: Counts,
    #[napi(ts_type = "import('./session.js').ReadabilityMethod")]
    pub readability_method: Value,
    /// When the sample is insufficient, the legacy numeric fields retain their zero defaults.
    #[napi(ts_type = "import('./session.js').Availability")]
    pub readability_availability: Value,
    pub readability: Readability,
    pub readability_by_section: Vec<SectionReadability>,
    pub diversity: Diversity,
    pub dialogue: DialogueRatio,
    pub sentence_lengths: Distribution,
    pub style: StyleCounts,
    pub style_per_thousand: StyleRates,
    pub echoes: u32,
    pub echoes_per_thousand: f64,
    pub repeated_starter_runs: u32,
    pub monotonous_runs: u32,
    pub long_sentences: u32,
    pub top_words: Vec<WordCount>,
    pub top_repeats: Vec<WordCount>,
    pub top_starters: Vec<WordCount>,
    pub overused: Vec<Overused>,
}

/// Everything at a glance for one text, matching `bluepencil report` with
/// default settings.
#[napi]
pub fn report(text: String, options: Option<ReportOptions>) -> napi::Result<Report> {
    let o = options.unwrap_or(ReportOptions { format: None, tics: None, top: None });
    let top = index(o.top.unwrap_or(15.0))?;
    let doc = parse(text, o.format)?;
    let lex = lexicons(o.tics)?;
    let words = doc.word_count();
    let rate = |n: usize| per_thousand(n, words);

    let (style, style_per_thousand) = style_totals(&style::find(&doc, &lex, &style::LOCAL_DIAGNOSTICS), words);

    let echo_count = echoes::echoes(&doc, &lex, 50, 4, &WordSet::from_list([]), false).len();
    let st = starters::starters(&doc, 3);
    let rh = rhythm::rhythm(&doc, 4, 3, 40);
    let lowered: Vec<&str> = doc.words().map(|w| w.lower.as_str()).collect();
    let lengths: Vec<usize> = doc.sentences().map(|s| s.words.len()).collect();
    let docs = std::slice::from_ref(&doc);
    let c = counts::Counts::of(&doc);
    let dv = diversity::diversity(&lowered, 50);
    let measured = readability::measure(&doc, readability::ReadabilityMethod::BluePencil, true);

    Ok(Report {
        evidence: evidence(&doc)?,
        counts: Counts {
            words: u(c.words),
            characters: u(c.characters),
            characters_no_spaces: u(c.characters_no_spaces),
            sentences: u(c.sentences),
            paragraphs: u(c.paragraphs),
            reading_minutes: c.reading_minutes,
            speaking_minutes: c.speaking_minutes,
        },
        readability_method: serde_json::to_value(measured.method).map_err(error)?,
        readability_availability: serde_json::to_value(measured.availability).map_err(error)?,
        readability: readability_of(&measured.scores.unwrap_or_default()),
        readability_by_section: readability::sections(&doc)
            .into_iter()
            .map(|s| SectionReadability { title: s.title, scores: readability_of(&s.scores) })
            .collect(),
        diversity: Diversity {
            words: u(dv.words),
            unique: u(dv.unique),
            ttr: dv.ttr,
            mattr: dv.mattr,
            window: u(dv.window),
        },
        dialogue: dialogue_ratio(&dialogue::ratio(&doc)),
        sentence_lengths: distribution(&Summary::of(&lengths)),
        style,
        style_per_thousand,
        echoes: u(echo_count),
        echoes_per_thousand: rate(echo_count),
        repeated_starter_runs: u(st.findings.len()),
        monotonous_runs: u(rh.findings.iter().filter(|f| f.rule == "monotony").count()),
        long_sentences: u(rh.findings.iter().filter(|f| f.rule == "long-sentence").count()),
        top_words: word_counts(frequency::top(docs, &lex, false, 3, top)),
        top_repeats: word_counts(
            repetition::repeats(&doc, &lex, 3, 6, 2).into_iter().map(|r| (r.phrase, r.count)).take(top).collect(),
        ),
        top_starters: word_counts(st.sentence.into_iter().take(top).collect()),
        overused: overuse::overused(docs, &lex, 3.0, 3)
            .into_iter()
            .take(top)
            .map(|o| Overused {
                word: o.word,
                count: u(o.count),
                document_per_million: o.document_per_million,
                baseline_per_million: o.baseline_per_million,
                ratio: o.ratio,
            })
            .collect(),
    })
}
