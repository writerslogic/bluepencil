//! `bluepencil.toml`: the settings, word lists, and dismissals every interface applies.
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dismiss::{Dismissal, Dismissals};
use crate::lexicon::{ClicheList, FilterKind, HedgeKind, Lexicons, TagRegister, user};
use crate::{AnalysisConfig, Cast};

pub const FILE_NAME: &str = "bluepencil.toml";
pub const TEMPLATE: &str = include_str!("templates/config.toml");

/// What is wrong with a configuration, worded for the person who wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(String);

impl ConfigError {
    fn at(place: impl Display, cause: impl Display) -> Self {
        Self(format!("{place}: {cause}"))
    }
}

impl Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub project: ProjectFiles,
    pub echoes: Echoes,
    pub repeats: Repeats,
    pub rhythm: Rhythm,
    pub starters: Starters,
    pub tics: Tics,
    pub filter: Filter,
    pub hedges: Hedges,
    pub cliches: Cliches,
    pub tags: Tags,
    pub lexicon: Lexicon,
    pub check: Check,
    pub continuity: Continuity,
    pub review: Review,
    /// Findings to stop reporting.
    pub dismiss: Vec<Dismissal>,
    /// The characters, so that their names are known and their lines attributed to them.
    pub cast: Cast,
    pub model: Model,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectFiles {
    pub files: Vec<String>,
    /// The prose's language as a BCP 47 tag; English when unset.
    pub language: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Echoes {
    pub window: usize,
    pub min_length: usize,
    pub include_names: bool,
    pub include_dialogue: bool,
    pub character_echoes: bool,
    pub ignore: Vec<String>,
}

impl Default for Echoes {
    fn default() -> Self {
        let engine = AnalysisConfig::default();
        Self {
            window: engine.echo_window,
            min_length: engine.echo_min_length,
            include_names: engine.include_names,
            include_dialogue: engine.echo_dialogue,
            character_echoes: engine.character_echoes,
            ignore: engine.echo_ignore,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Repeats {
    pub min: usize,
    pub max: usize,
    pub count: usize,
}

impl Default for Repeats {
    fn default() -> Self {
        let engine = AnalysisConfig::default();
        Self { min: engine.repeat_min, max: engine.repeat_max, count: engine.repeat_count }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Rhythm {
    pub run: usize,
    pub tolerance: usize,
    pub long: usize,
}

impl Default for Rhythm {
    fn default() -> Self {
        let engine = AnalysisConfig::default();
        Self { run: engine.rhythm_run, tolerance: engine.rhythm_tolerance, long: engine.long_sentence }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Starters {
    pub run: usize,
}

impl Default for Starters {
    fn default() -> Self {
        let engine = AnalysisConfig::default();
        Self { run: engine.starter_run }
    }
}

#[derive(Debug, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Tics {
    pub words: Vec<String>,
}

/// Which parts of the filter-word list to apply. `lexicon.filter` entries always apply.
#[derive(Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    pub sensory: bool,
    pub cognitive: bool,
    pub distancing: bool,
    /// Report filter words inside quotation marks too; they are natural in speech.
    pub in_quotes: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self { sensory: true, cognitive: true, distancing: true, in_quotes: false }
    }
}

/// Which parts of the hedge list to apply. `lexicon.hedges` entries count as hedges.
#[derive(Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Hedges {
    pub hedges: bool,
    pub filler: bool,
    pub intensifiers: bool,
    pub pacing: bool,
    /// Report hedges inside quotation marks too; speech is full of them.
    pub in_quotes: bool,
}

impl Default for Hedges {
    fn default() -> Self {
        Self { hedges: true, filler: true, intensifiers: true, pacing: true, in_quotes: false }
    }
}

/// Which stock-phrase lists to apply. `lexicon.cliches` entries always apply.
#[derive(Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Cliches {
    pub idioms: bool,
    pub fiction: bool,
    pub essay_corporate: bool,
    pub redundancies: bool,
    pub ai_slop: bool,
    /// Report idioms inside quotation marks too; characters naturally speak in them.
    pub idioms_in_quotes: bool,
}

impl Default for Cliches {
    fn default() -> Self {
        Self {
            idioms: true,
            fiction: true,
            essay_corporate: true,
            redundancies: true,
            ai_slop: true,
            idioms_in_quotes: false,
        }
    }
}

#[derive(Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Tags {
    /// Registers of speech verb to report as showy, beyond the said-bookisms.
    pub flag: Vec<Register>,
    /// Report the milder said-bookisms ("announced", "pleaded").
    pub mild_bookisms: bool,
}

impl Default for Tags {
    fn default() -> Self {
        Self { flag: Vec::new(), mild_bookisms: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Register {
    Core,
    Neutral,
    Delivery,
    Emotion,
    Phrasal,
}

/// Names to exclude from `continuity`'s spelling-drift clustering, for a pair of genuinely
/// distinct characters it happens to flag as likely variants of each other.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Continuity {
    pub ignore: Vec<String>,
}

/// What `review` and the editors show.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Review {
    /// The least confidence, from 0 to 100, a finding needs to be shown. 0 shows every finding.
    #[schemars(range(max = 100))]
    pub confidence: u8,
}

impl Default for Review {
    fn default() -> Self {
        Self { confidence: crate::review::CONFIDENCE }
    }
}

/// Additions to and removals from the built-in word lists.
#[derive(Debug, PartialEq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Lexicon {
    pub stopwords: Vec<String>,
    pub filter: Vec<String>,
    pub hedges: Vec<String>,
    pub cliches: Vec<String>,
    pub not_adverbs: Vec<String>,
    /// Removed from every list.
    pub ignore: Vec<String>,
    /// Extra list files, keyed by list name.
    pub files: std::collections::BTreeMap<String, Vec<PathBuf>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModelProvider {
    #[default]
    Anthropic,
    Openai,
    Openrouter,
    Compatible,
}

/// Settings for the model-backed features: optional `--explain`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub provider: ModelProvider,
    /// Model ID sent to the selected provider.
    pub model: String,
    /// Anthropic reasoning effort: `low`, `medium`, `high`, `xhigh`, or `max`.
    pub effort: String,
    /// Environment variable holding the API key.
    pub api_key_env: String,
    /// `--explain` sends at most this many findings per run; the rest are reported without notes.
    pub max_findings: usize,
    /// Request timeout in seconds.
    pub timeout_secs: u64,
    /// Let Anthropic retry on a fallback model when a safety classifier declines the request.
    pub fallback: bool,
    /// API endpoint; override for proxies and tests.
    pub base_url: String,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            provider: ModelProvider::Anthropic,
            model: String::new(),
            effort: "medium".into(),
            api_key_env: String::new(),
            max_findings: 40,
            timeout_secs: 300,
            fallback: true,
            base_url: String::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Check {
    pub max_echoes_per_1k: Option<f64>,
    pub max_adverbs_per_1k: Option<f64>,
    pub max_filter_per_1k: Option<f64>,
    pub max_hedges_per_1k: Option<f64>,
    pub max_tics_per_1k: Option<f64>,
    pub max_passive_per_1k: Option<f64>,
    pub max_nominal_per_1k: Option<f64>,
    pub max_overused: Option<usize>,
    pub max_cliches: Option<usize>,
    pub max_repeated_starter_runs: Option<usize>,
    pub max_monotonous_runs: Option<usize>,
    pub max_sentence_words: Option<usize>,
    pub min_mattr: Option<f64>,
    pub max_grade: Option<f64>,
    pub min_dialogue_ratio: Option<f64>,
    pub max_dialogue_ratio: Option<f64>,
    /// Per-rule override, keyed by the short rule name (`echoes`, `adverbs`, `mattr`, ...).
    /// A rule not listed here is `error`.
    pub severity: std::collections::BTreeMap<String, Severity>,
}

impl Check {
    pub fn severity_of(&self, key: &str) -> Severity {
        self.severity.get(key).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    #[default]
    Error,
    Warn,
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|err| ConfigError(err.to_string()))?;
        config.cast.validate().map_err(|err| ConfigError::at("[cast]", err))?;
        Ok(config)
    }

    /// The engine settings every interface runs with.
    pub fn analysis(&self) -> AnalysisConfig {
        AnalysisConfig {
            echo_window: self.echoes.window,
            echo_min_length: self.echoes.min_length,
            include_names: self.echoes.include_names,
            echo_dialogue: self.echoes.include_dialogue,
            character_echoes: self.echoes.character_echoes,
            echo_ignore: self.echoes.ignore.clone(),
            repeat_min: self.repeats.min,
            repeat_max: self.repeats.max,
            repeat_count: self.repeats.count,
            long_sentence: self.rhythm.long,
            rhythm_run: self.rhythm.run,
            rhythm_tolerance: self.rhythm.tolerance,
            starter_run: self.starters.run,
            cast: self.cast.clone(),
            language: self.project.language.clone().unwrap_or_else(|| AnalysisConfig::default().language),
            ..Default::default()
        }
    }

    /// Builds the word lists. `read` supplies each file named under `[lexicon.files]`.
    pub fn lexicons(&self, mut read: impl FnMut(&Path) -> io::Result<String>) -> Result<Lexicons, ConfigError> {
        let mut lex = Lexicons::default();
        let l = &self.lexicon;
        lex.stopwords.extend(strs(&l.stopwords));
        lex.not_adverbs.extend(strs(&l.not_adverbs));
        lex.filter.extend(strs(&l.filter)).map_err(|err| ConfigError::at("lexicon.filter", err))?;
        lex.hedges.extend(strs(&l.hedges)).map_err(|err| ConfigError::at("lexicon.hedges", err))?;
        lex.cliches.extend(strs(&l.cliches)).map_err(|err| ConfigError::at("lexicon.cliches", err))?;
        lex.tics.extend(strs(&self.tics.words)).map_err(|err| ConfigError::at("tics.words", err))?;

        let f = &self.filter;
        for (kind, enabled) in [
            (FilterKind::Sensory, f.sensory),
            (FilterKind::Cognitive, f.cognitive),
            (FilterKind::Distancing, f.distancing),
        ] {
            lex.filter.enable(kind, enabled);
        }
        lex.filter.in_quotes = f.in_quotes;
        let h = &self.hedges;
        for (kind, enabled) in [
            (HedgeKind::Hedge, h.hedges),
            (HedgeKind::Filler, h.filler),
            (HedgeKind::Intensifier, h.intensifiers),
            (HedgeKind::Pacing, h.pacing),
        ] {
            lex.hedges.enable(kind, enabled);
        }
        lex.hedges.in_quotes = h.in_quotes;
        let c = &self.cliches;
        for (list, enabled) in [
            (ClicheList::Idioms, c.idioms),
            (ClicheList::Fiction, c.fiction),
            (ClicheList::EssayCorporate, c.essay_corporate),
            (ClicheList::Redundancies, c.redundancies),
            (ClicheList::AiSlop, c.ai_slop),
        ] {
            lex.cliches.enable(list, enabled);
        }
        lex.cliches.idioms_in_quotes = c.idioms_in_quotes;
        let registers: Vec<TagRegister> = self
            .tags
            .flag
            .iter()
            .map(|register| match register {
                Register::Core => TagRegister::Core,
                Register::Neutral => TagRegister::Neutral,
                Register::Delivery => TagRegister::Delivery,
                Register::Emotion => TagRegister::Emotion,
                Register::Phrasal => TagRegister::Phrasal,
            })
            .collect();
        lex.tags.flag(&registers);
        lex.tags.mild_bookisms = self.tags.mild_bookisms;

        for (name, paths) in &l.files {
            for path in paths {
                let failed = |err: &dyn Display| ConfigError::at(format!("reading {}", path.display()), err);
                let words = user::parse_list(&read(path).map_err(|err| failed(&err))?);
                let words = strs(&words);
                match name.as_str() {
                    "stopwords" => lex.stopwords.extend(words),
                    "not_adverbs" => lex.not_adverbs.extend(words),
                    "filter" => lex.filter.extend(words).map_err(|err| failed(&err))?,
                    "hedges" => lex.hedges.extend(words).map_err(|err| failed(&err))?,
                    "cliches" => lex.cliches.extend(words).map_err(|err| failed(&err))?,
                    "tics" => lex.tics.extend(words).map_err(|err| failed(&err))?,
                    other => return Err(ConfigError(format!("unknown list `{other}` in lexicon.files"))),
                }
            }
        }

        let ignore = strs(&l.ignore);
        lex.filter.remove_all(ignore.iter().copied());
        lex.hedges.remove_all(ignore.iter().copied());
        lex.cliches.remove_all(ignore.iter().copied());
        lex.tics.remove_all(ignore.iter().copied());
        lex.not_adverbs.extend(ignore.iter().copied());
        Ok(lex)
    }
}

impl Config {
    /// Whether nothing that shapes the word lists differs. Lists kept in files may have changed
    /// without a trace here.
    fn shares_lists(&self, other: &Self) -> bool {
        self.lexicon.files.is_empty()
            && (&self.tics, &self.filter, &self.hedges, &self.cliches, &self.tags, &self.lexicon)
                == (&other.tics, &other.filter, &other.hedges, &other.cliches, &other.tags, &other.lexicon)
    }
}

/// A configuration with its word lists and dismissals ready to use.
#[derive(Debug)]
pub struct Project {
    pub config: Config,
    pub lexicons: Arc<Lexicons>,
    pub dismissals: Dismissals,
    /// Where relative paths and globs start.
    pub base: PathBuf,
    /// The file the configuration was read from, when there was one.
    pub path: Option<PathBuf>,
}

impl Project {
    pub fn new(config: Config, read: impl FnMut(&Path) -> io::Result<String>) -> Result<Self, ConfigError> {
        // Most projects change no list, and building the lists takes longer than reading a chapter.
        static USUAL: OnceLock<Arc<Lexicons>> = OnceLock::new();
        let usual = Config::default();
        let lexicons = if config.shares_lists(&usual) {
            USUAL.get_or_init(|| Arc::new(usual.lexicons(read).expect("the default lists are valid"))).clone()
        } else {
            Arc::new(config.lexicons(read)?)
        };
        let dismissals = Dismissals::new(&config.dismiss).map_err(ConfigError)?;
        if config.review.confidence > 100 {
            return Err(ConfigError::at("review.confidence", "must be between 0 and 100"));
        }
        Ok(Self { config, lexicons, dismissals, base: PathBuf::new(), path: None })
    }

    /// Shares `previous`'s word lists when nothing that shapes them changed, so that an engine using
    /// them keeps its findings.
    pub fn share_lexicons(&mut self, previous: &Self) {
        if self.config.shares_lists(&previous.config) {
            self.lexicons = previous.lexicons.clone();
        }
    }

    /// The nearest `bluepencil.toml` in `dir` or a directory above it.
    pub fn locate(dir: &Path) -> Option<PathBuf> {
        dir.ancestors().map(|dir| dir.join(FILE_NAME)).find(|path| path.is_file())
    }

    /// Reads `path`, or uses the defaults from `dir` when there is none.
    pub fn load(path: Option<&Path>, dir: &Path) -> Result<Self, ConfigError> {
        let Some(path) = path else {
            let project = Self::new(Config::default(), |_| Err(io::ErrorKind::NotFound.into()))?;
            return Ok(Self { base: dir.to_path_buf(), ..project });
        };
        let text = std::fs::read_to_string(path).map_err(|err| ConfigError::at(path.display(), err))?;
        let config = Config::parse(&text).map_err(|err| ConfigError::at(path.display(), err))?;
        let base = path.parent().unwrap_or(dir).to_path_buf();
        let project = Self::new(config, |list| std::fs::read_to_string(base.join(list)))
            .map_err(|err| ConfigError::at(path.display(), err))?;
        Ok(Self { base, path: Some(path.to_path_buf()), ..project })
    }
}

/// The `[[dismiss]]` entry that keeps `rule` quiet while `passage` reads as it does now.
pub fn dismissal_entry(passage: &str, rule: &str) -> String {
    let quoted = |text: &str| toml::Value::String(text.to_owned());
    format!("[[dismiss]]\npassage = {}\nrules = [{}]\n", quoted(passage), quoted(rule))
}

/// What to append to the configuration `text` to dismiss `rule` for `passage`.
pub fn dismissal_addition(text: &str, passage: &str, rule: &str) -> Result<String, ConfigError> {
    let gap = if text.is_empty() || text.ends_with("\n\n") {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let added = format!("{gap}{}", dismissal_entry(passage, rule));
    // An inline `dismiss = [...]` cannot be extended this way.
    let config = Config::parse(&format!("{text}{added}"))?;
    Dismissals::new(&config.dismiss).map_err(ConfigError)?;
    Ok(added)
}

/// Adds a dismissal to the configuration at `path`, creating it if needed.
pub fn add_dismissal(path: &Path, passage: &str, rule: &str) -> Result<(), ConfigError> {
    let failed = |err: &dyn Display| ConfigError::at(path.display(), err);
    let text = match std::fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|err| failed(&err))?,
    };
    let added = dismissal_addition(&text, passage, rule).map_err(|err| failed(&err))?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|err| failed(&err))?;
    io::Write::write_all(&mut file, added.as_bytes()).map_err(|err| failed(&err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_config_round_trips_through_toml() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.echoes.window, Config::default().echoes.window);
        assert_eq!(back.model.model, Config::default().model.model);
    }

    #[test]
    fn rule_without_an_override_defaults_to_error() {
        let check = Check::default();
        assert_eq!(check.severity_of("adverbs"), Severity::Error);
    }

    #[test]
    fn check_severity_table_parses_from_toml() {
        let config: Config = toml::from_str(
            r#"
            [check]
            max_adverbs_per_1k = 15.0

            [check.severity]
            adverbs = "warn"
            "#,
        )
        .unwrap();
        assert_eq!(config.check.severity_of("adverbs"), Severity::Warn);
        assert_eq!(config.check.severity_of("filter"), Severity::Error);
    }
}
