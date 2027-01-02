mod manuscript;

use bluepencil::{AnalysisConfig, GraphKey, GraphStamp, GraphTransfer, MeasurementRequest};
use manuscript::{BROWSER_INPUT_BYTES, BrowserManuscript, parse_format};
use serde::de::{DeserializeOwned, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer};
use std::marker::PhantomData;
use wasm_bindgen::prelude::*;

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[wasm_bindgen]
pub struct Manuscript {
    inner: BrowserManuscript,
}

#[wasm_bindgen]
impl Manuscript {
    #[wasm_bindgen(constructor)]
    pub fn new(
        #[wasm_bindgen(unchecked_param_type = "string")] source: JsValue,
        format: &str,
    ) -> Result<Manuscript, JsValue> {
        let format = parse_format(format).map_err(js_error)?;
        let inner = BrowserManuscript::new(&session_text(source)?, format, BROWSER_INPUT_BYTES).map_err(js_error)?;
        Ok(Self { inner })
    }

    /// Applies a `bluepencil.toml`; `lists` holds the contents of the files `listFiles` gives, by path.
    pub fn configure(&mut self, config: &str, lists: JsValue) -> Result<(), JsValue> {
        let lists = serde_wasm_bindgen::from_value(lists).map_err(js_error)?;
        self.inner.configure(config, &lists).map_err(js_error)
    }

    pub fn stages(&self) -> usize {
        self.inner.stages()
    }

    pub fn next_stage(&self) -> String {
        self.inner.next_stage().to_string()
    }

    pub fn advance(&mut self) -> Result<(), JsValue> {
        self.inner.advance().map_err(js_error)
    }

    pub fn finished(&self) -> bool {
        self.inner.is_finished()
    }

    pub fn replace(
        &mut self,
        from: f64,
        to: f64,
        #[wasm_bindgen(unchecked_param_type = "string")] replacement: JsValue,
    ) -> Result<(), JsValue> {
        self.inner.replace(valid_index(from)?, valid_index(to)?, &session_text(replacement)?).map_err(js_error)
    }

    pub fn prioritize(&mut self, from: f64, to: f64) -> Result<(), JsValue> {
        self.inner.prioritize(valid_index(from)?, valid_index(to)?).map_err(js_error)
    }

    pub fn summary(&self) -> Result<String, JsValue> {
        serialize(&self.inner.summary().map_err(js_error)?)
    }

    /// While work is pending, total_findings counts raw observations. Once complete,
    /// it matches the summary after review filters and dismissals.
    pub fn progress(&self) -> Result<String, JsValue> {
        serialize(&self.inner.progress())
    }

    pub fn report(&self) -> Result<String, JsValue> {
        if !self.inner.is_finished() {
            return Err(js_error("Analysis is still running."));
        }
        serialize(&self.inner.legacy_analysis())
    }

    /// Passage and finding positions use UTF-16. Graph coverage gaps retain their source byte spans.
    pub fn visible(&self, from: f64, to: f64, enabled: &str) -> Result<String, JsValue> {
        serialize(&self.inner.visible(valid_index(from)?, valid_index(to)?, enabled).map_err(js_error)?)
    }

    pub fn chart(&self, from: f64, to: f64, scope: &str, detail: &str) -> Result<String, JsValue> {
        serialize(&self.inner.chart(valid_index(from)?, valid_index(to)?, scope, detail).map_err(js_error)?)
    }

    /// Each passage of about 500 words, as `{ points }`, to place among the areas `styleReference` gives.
    #[wasm_bindgen(js_name = styleChart)]
    pub fn style_chart(&self) -> Result<String, JsValue> {
        serialize(&serde_json::json!({ "points": self.inner.style_chart().points }))
    }
}

/// The areas of human and AI-written reference stories on each pair of chart measures. It never
/// changes, so a caller fetches it once.
#[wasm_bindgen(js_name = styleReference)]
pub fn style_reference() -> Result<String, JsValue> {
    serialize(&bluepencil::analysis::stylometry::REFERENCE)
}

#[wasm_bindgen]
pub fn analyze(
    #[wasm_bindgen(unchecked_param_type = "string")] source: JsValue,
    format: &str,
) -> Result<String, JsValue> {
    analyze_with_limit(&session_text(source)?, format, BROWSER_INPUT_BYTES)
}

#[wasm_bindgen]
pub fn analyze_full(
    #[wasm_bindgen(unchecked_param_type = "string")] source: JsValue,
    format: &str,
) -> Result<String, JsValue> {
    analyze_with_limit(&session_text(source)?, format, 1024 * 1024)
}

fn analyze_with_limit(source: &str, format: &str, max_bytes: usize) -> Result<String, JsValue> {
    let format = parse_format(format).map_err(js_error)?;
    let mut manuscript = BrowserManuscript::new(source, format, max_bytes).map_err(js_error)?;
    while !manuscript.is_finished() {
        manuscript.advance().map_err(js_error)?;
    }
    serialize(&manuscript.legacy_analysis())
}

/// The word-list files a `bluepencil.toml` names, relative to it.
#[wasm_bindgen(js_name = listFiles)]
pub fn list_files(config: &str) -> Result<Vec<String>, JsValue> {
    manuscript::list_files(config).map_err(js_error)
}

/// What to append to the text of a `bluepencil.toml` to dismiss `rule` for `passage`.
#[wasm_bindgen(js_name = dismissalAddition)]
pub fn dismissal_addition(config: &str, passage: &str, rule: &str) -> Result<String, JsValue> {
    bluepencil::config::dismissal_addition(config, passage, rule).map_err(js_error)
}

/// Every rule name that `Manuscript::visible` can be asked for.
#[wasm_bindgen(js_name = ruleNames)]
pub fn rule_names() -> Vec<String> {
    manuscript::rule_names().map(str::to_owned).collect()
}

/// The label and explanation for a rule name, or nothing for an unknown one.
#[wasm_bindgen(js_name = ruleNote)]
pub fn rule_note(rule: &str) -> Option<Vec<String>> {
    bluepencil::rules::describe(rule).map(|(label, why)| vec![label.to_owned(), why.to_owned()])
}

fn serialize(value: &impl serde::Serialize) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|_| js_error("Could not prepare the analysis results."))
}

fn js_error(message: impl ToString) -> JsValue {
    JsValue::from_str(&message.to_string())
}

#[wasm_bindgen(typescript_custom_section)]
const ANALYSIS_TYPES: &str = include_str!("../../bluepencil-node/analysis.d.ts");

/// Retained engine for browser/editor workers. Ranges and edits use UTF-8 bytes;
/// position helpers convert the browser's UTF-16 coordinates without JSON strings.
#[wasm_bindgen]
pub struct AnalysisSession {
    engine: bluepencil::AnalysisEngine,
    cancellation: bluepencil::CancellationToken,
}

#[wasm_bindgen]
impl AnalysisSession {
    #[wasm_bindgen(constructor)]
    pub fn new(
        #[wasm_bindgen(unchecked_param_type = "string")] source: JsValue,
        #[wasm_bindgen(unchecked_param_type = "SourceFormat")] format: &str,
        #[wasm_bindgen(unchecked_optional_param_type = "AnalysisConfig | null | undefined")] config: JsValue,
    ) -> Result<AnalysisSession, JsValue> {
        let source = session_text(source)?;
        let config = initial_config(config)?;
        let engine = bluepencil::AnalysisEngine::new(
            "<session>",
            source,
            parse_format(format).map_err(js_error)?,
            config,
            bluepencil::Lexicons::shared(),
        )
        .map_err(js_error)?;
        Ok(Self { engine, cancellation: Default::default() })
    }

    /// Open a plain-text editor document. Each start is a UTF-8 byte offset immediately
    /// after a separator LF. Other line feeds are hard breaks within the same block.
    pub fn with_blocks(
        #[wasm_bindgen(unchecked_param_type = "string")] source: JsValue,
        #[wasm_bindgen(unchecked_param_type = "readonly number[]")] starts: JsValue,
        #[wasm_bindgen(unchecked_optional_param_type = "AnalysisConfig | null | undefined")] config: JsValue,
    ) -> Result<AnalysisSession, JsValue> {
        let source = session_text(source)?;
        let config = initial_config(config)?;
        let starts = block_starts(starts, source.len())?;
        let engine = bluepencil::AnalysisEngine::with_blocks(
            "<session>",
            source,
            starts,
            config,
            bluepencil::Lexicons::shared(),
        )
        .map_err(js_error)?;
        Ok(Self { engine, cancellation: Default::default() })
    }

    pub fn revision(&self) -> f64 {
        self.engine.revision() as f64
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn replace(
        &mut self,
        revision: f64,
        start: f64,
        end: f64,
        #[wasm_bindgen(unchecked_param_type = "string")] replacement: JsValue,
    ) -> Result<JsValue, JsValue> {
        let revision = valid_revision(revision)?;
        let span = edit_span(start, end)?;
        let replacement = session_text(replacement)?;
        let delta = self.engine.replace(revision, span, &replacement).map_err(js_error)?;
        self.cancellation = Default::default();
        to_js(&delta)
    }

    /// Replace a UTF-8 byte range. Block starts are relative to the replacement text.
    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn replace_blocks(
        &mut self,
        revision: f64,
        start: f64,
        end: f64,
        #[wasm_bindgen(unchecked_param_type = "string")] replacement: JsValue,
        #[wasm_bindgen(unchecked_param_type = "readonly number[]")] starts: JsValue,
    ) -> Result<JsValue, JsValue> {
        let revision = valid_revision(revision)?;
        let span = edit_span(start, end)?;
        let replacement = session_text(replacement)?;
        let starts = block_starts(starts, replacement.len())?;
        let delta = self.engine.replace_blocks(revision, span, &replacement, &starts).map_err(js_error)?;
        self.cancellation = Default::default();
        to_js(&delta)
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn configure(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "AnalysisConfig")] config: JsValue,
    ) -> Result<JsValue, JsValue> {
        let config = session_config(config)?;
        let delta = self.engine.configure(config).map_err(js_error)?;
        to_js(&delta)
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn set_evidence(
        &mut self,
        revision: f64,
        #[wasm_bindgen(unchecked_param_type = "unknown")] evidence: JsValue,
    ) -> Result<JsValue, JsValue> {
        let revision = valid_revision(revision)?;
        let evidence = serde_wasm_bindgen::from_value(evidence).map_err(|_| js_error("invalid Graph evidence"))?;
        let delta = self.engine.set_evidence(revision, std::sync::Arc::new(evidence)).map_err(js_error)?;
        to_js(&delta)
    }

    /// Guard for the current text and Graph inputs, including same-text corrections.
    #[wasm_bindgen(unchecked_return_type = "GraphStamp")]
    pub fn graph_stamp(&self) -> Result<JsValue, JsValue> {
        to_js(&self.engine.graph_stamp())
    }

    /// Register the extraction inputs. Use the returned graph_stamp when supplying the read.
    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn expect_graph(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "GraphStamp")] stamp: JsValue,
        #[wasm_bindgen(unchecked_param_type = "GraphKey")] key: JsValue,
    ) -> Result<JsValue, JsValue> {
        let stamp = parse_stamp(stamp)?;
        let key: GraphKey = request_object(key, "invalid Graph key")?;
        let delta = self.engine.expect_graph(stamp, key).map_err(js_error)?;
        to_js(&delta)
    }

    /// Supply a full, partial or names-and-dialogue read of the exact projected prose.
    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn supply_graph(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "GraphStamp")] stamp: JsValue,
        #[wasm_bindgen(unchecked_param_type = "GraphKey")] key: JsValue,
        #[wasm_bindgen(unchecked_param_type = "string")] prose: JsValue,
        #[wasm_bindgen(unchecked_param_type = "GraphTransfer")] input: JsValue,
    ) -> Result<JsValue, JsValue> {
        let stamp = parse_stamp(stamp)?;
        let key: GraphKey = request_object(key, "invalid Graph key")?;
        let prose = session_text(prose)?;
        let transfer: GraphTransfer =
            serde_wasm_bindgen::from_value(input).map_err(|_| js_error("invalid Graph transfer"))?;
        let input = transfer.into_input().map_err(js_error)?;
        let delta = self.engine.supply_graph(stamp, &key, &prose, input).map_err(js_error)?;
        to_js(&delta)
    }

    /// Revoke only the read identified by the current stamp.
    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn clear_graph(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "GraphStamp")] stamp: JsValue,
    ) -> Result<JsValue, JsValue> {
        let delta = self.engine.clear_graph(parse_stamp(stamp)?).map_err(js_error)?;
        to_js(&delta)
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn advance(&mut self, max_jobs: f64) -> Result<JsValue, JsValue> {
        to_js(&self.engine.advance(valid_index(max_jobs)?, &self.cancellation))
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
    }
    pub fn resume(&mut self) {
        self.cancellation = Default::default();
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisSnapshot<undefined>")]
    pub fn current_findings(&self, start: Option<f64>, end: Option<f64>) -> Result<JsValue, JsValue> {
        let visible = match (start.map(valid_index).transpose()?, end.map(valid_index).transpose()?) {
            (None, None) => None,
            (Some(a), Some(b)) if self.engine.document().source.get(a..b).is_some() => {
                Some(bluepencil::Span::new(a, b))
            }
            _ => return Err(js_error("viewport must be a UTF-8 byte range in the current revision")),
        };
        to_js(&self.engine.snapshot(visible))
    }

    #[wasm_bindgen(unchecked_return_type = "AgreementExplanation<undefined> | undefined")]
    pub fn explain_agreement(&self, revision: f64, byte: f64) -> Result<JsValue, JsValue> {
        to_js(&self.engine.explain_agreement(valid_revision(revision)?, valid_index(byte)?).map_err(js_error)?)
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn apply_agreement(&mut self, revision: f64, id: f64) -> Result<JsValue, JsValue> {
        let delta = self.engine.apply_agreement(valid_revision(revision)?, valid_revision(id)?).map_err(js_error)?;
        self.cancellation = Default::default();
        to_js(&delta)
    }

    #[wasm_bindgen(unchecked_return_type = "Measurements")]
    pub fn measurements(&self, readability: Option<bool>) -> Result<JsValue, JsValue> {
        to_js(&self.engine.measurements(readability.unwrap_or(false)))
    }

    /// Request selected measures for the whole document or a half-open UTF-8 byte range.
    #[wasm_bindgen(unchecked_return_type = "SelectedMeasurements<undefined>")]
    pub fn selected_measurements(
        &self,
        #[wasm_bindgen(unchecked_param_type = "MeasurementRequest")] request: JsValue,
    ) -> Result<JsValue, JsValue> {
        let request: MeasurementRequest = request_object(request, "invalid measurement request")?;
        to_js(&self.engine.selected_measurements(&request).map_err(js_error)?)
    }

    #[wasm_bindgen(unchecked_return_type = "Utf16Position")]
    pub fn utf16_position(&self, byte: f64) -> Result<JsValue, JsValue> {
        let doc = self.engine.document();
        let byte = valid_index(byte)?;
        if byte > doc.source.len() || !doc.source.is_char_boundary(byte) {
            return Err(js_error("invalid UTF-8 position"));
        }
        to_js(&doc.utf16_position(byte))
    }

    pub fn byte_offset(&self, line: f64, utf16_column: f64) -> Result<usize, JsValue> {
        self.engine
            .document()
            .byte_offset(valid_index(line)?, valid_index(utf16_column)?)
            .ok_or_else(|| js_error("invalid UTF-16 position"))
    }

    #[wasm_bindgen(unchecked_return_type = "AnalysisDelta<undefined>")]
    pub fn clear_caches(&mut self) -> Result<JsValue, JsValue> {
        to_js(&self.engine.clear_caches())
    }
}

fn session_text(value: JsValue) -> Result<String, JsValue> {
    let text = value.as_string().ok_or_else(|| js_error("expected a UTF-16 string"))?;
    // JS encodes unpaired surrogates as U+FFFD. A literal U+FFFD survives a round trip.
    if text.contains(char::REPLACEMENT_CHARACTER) && JsValue::from_str(&text) != value {
        return Err(js_error("unpaired UTF-16 surrogate"));
    }
    Ok(text)
}

fn initial_config(value: JsValue) -> Result<AnalysisConfig, JsValue> {
    if value.is_null() || value.is_undefined() { Ok(AnalysisConfig::default()) } else { session_config(value) }
}

fn session_config(value: JsValue) -> Result<AnalysisConfig, JsValue> {
    if !value.is_object() || value.is_array() {
        return Err(js_error("expected a request object"));
    }
    serde_wasm_bindgen::from_value(value).map_err(js_error)
}

fn edit_span(start: f64, end: f64) -> Result<bluepencil::Span, JsValue> {
    // The engine rejects reversed ranges. Span::new would panic on one in debug builds.
    Ok(bluepencil::Span { start: valid_index(start)?, end: valid_index(end)? })
}

fn block_starts(value: JsValue, bytes: usize) -> Result<Vec<usize>, JsValue> {
    if !value.is_array() {
        return Err(js_error("expected an array of editor block starts"));
    }
    struct Starts(usize);
    impl<'de> Visitor<'de> for Starts {
        type Value = Vec<usize>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of unsigned byte offsets")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut offsets: A) -> Result<Self::Value, A::Error> {
            let mut starts = Vec::new();
            while let Some(offset) = offsets.next_element::<u32>()? {
                if starts.len() == self.0 {
                    return Err(serde::de::Error::custom("too many editor block starts"));
                }
                starts.push(offset as usize);
            }
            Ok(starts)
        }
    }
    let input = serde_wasm_bindgen::Deserializer::from(value);
    serde::Deserializer::deserialize_seq(input, Starts(bytes)).map_err(|_| js_error("invalid editor block starts"))
}

fn request_object<T: DeserializeOwned>(value: JsValue, message: &'static str) -> Result<T, JsValue> {
    // serde-wasm-bindgen probes only known struct fields. Preserve all keys for deny_unknown_fields.
    struct Object<T>(PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a request object")
        }

        fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(fields))
        }
    }
    let input = serde_wasm_bindgen::Deserializer::from(value);
    serde::Deserializer::deserialize_any(input, Object::<T>(PhantomData)).map_err(|_| js_error(message))
}

fn parse_stamp(value: JsValue) -> Result<GraphStamp, JsValue> {
    checked_stamp(request_object(value, "invalid Graph stamp")?).map_err(js_error)
}

fn checked_stamp(stamp: GraphStamp) -> Result<GraphStamp, &'static str> {
    if stamp.revision > MAX_SAFE_INTEGER || stamp.generation > MAX_SAFE_INTEGER {
        return Err("Graph revision and generation must be nonnegative safe integers");
    }
    Ok(stamp)
}

fn valid_revision(revision: f64) -> Result<u64, JsValue> {
    if !revision.is_finite() || revision < 0.0 || revision.fract() != 0.0 || revision > MAX_SAFE_INTEGER as f64 {
        Err(js_error("revision must be a nonnegative safe integer"))
    } else {
        Ok(revision as u64)
    }
}

fn valid_index(value: f64) -> Result<usize, JsValue> {
    if value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&value) {
        Ok(value as usize)
    } else {
        Err(js_error("expected an unsigned 32-bit integer"))
    }
}

fn to_js(value: &impl serde::Serialize) -> Result<JsValue, JsValue> {
    serde_wasm_bindgen::to_value(value).map_err(js_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_graph_stamp_fields_must_round_trip_as_js_numbers() {
        for value in [0, MAX_SAFE_INTEGER - 1, MAX_SAFE_INTEGER, MAX_SAFE_INTEGER + 1, u64::MAX] {
            for stamp in [GraphStamp { revision: value, generation: 0 }, GraphStamp { revision: 0, generation: value }]
            {
                assert_eq!(checked_stamp(stamp).is_ok(), value <= MAX_SAFE_INTEGER);
            }
        }
    }
}
