use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "bluepencil.toml";
pub const TEMPLATE: &str = include_str!("../templates/config.toml");

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub project: Project,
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
    /// Findings to stop reporting.
    pub dismiss: Vec<Dismissal>,
    pub model: Model,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dismissal {
    /// The text as it stands in the manuscript. The findings return when it changes.
    pub passage: String,
    /// Rule names as printed beside each finding. Every rule when empty.
    #[serde(default)]
    pub rules: Vec<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Project {
    pub files: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Echoes {
    pub window: usize,
    pub min_length: usize,
    pub include_names: bool,
    pub ignore: Vec<String>,
}

impl Default for Echoes {
    fn default() -> Self {
        Self { window: 50, min_length: 4, include_names: false, ignore: Vec::new() }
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
        Self { min: 3, max: 6, count: 2 }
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
        Self { run: 4, tolerance: 3, long: 40 }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Starters {
    pub run: usize,
}

impl Default for Starters {
    fn default() -> Self {
        Self { run: 3 }
    }
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Tics {
    pub words: Vec<String>,
}

/// Which parts of the filter-word list to apply. `lexicon.filter` entries always apply.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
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
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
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
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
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

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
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

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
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

/// Additions to and removals from the built-in word lists.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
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

/// The merged configuration, the directory globs resolve against, and the file it was read
/// from when there was one.
pub struct Loaded {
    pub config: Config,
    pub base: PathBuf,
    pub path: Option<PathBuf>,
}

/// Loads the explicit config or the nearest `bluepencil.toml` above the working directory.
pub fn load(explicit: Option<&Path>) -> Result<Loaded> {
    let cwd = std::env::current_dir()?;
    let path = match explicit {
        Some(p) => Some(p.to_path_buf()),
        None => cwd.ancestors().map(|d| d.join(FILE_NAME)).find(|p| p.is_file()),
    };
    let Some(path) = path else {
        return Ok(Loaded { config: Config::default(), base: cwd, path: None });
    };
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let base = path.parent().map_or(cwd, Path::to_path_buf);
    Ok(Loaded { config, base, path: Some(path) })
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
