//! Low-level bridge used inside the package's dedicated analysis worker.
use bluepencil::{
    AnalysisConfig, AnalysisEngine, CancellationToken, Format, GraphKey, GraphStamp, GraphTransfer, Lexicons,
    MeasurementRequest, Span,
};
use napi::{JsString, bindgen_prelude::Array};
use napi_derive::napi;
use serde_json::Value;

pub(super) fn error(message: impl ToString) -> napi::Error {
    napi::Error::from_reason(message.to_string())
}

pub(super) fn index(value: f64) -> napi::Result<usize> {
    if value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&value) {
        Ok(value as usize)
    } else {
        Err(error("expected an unsigned 32-bit integer"))
    }
}

fn safe_integer(value: f64) -> napi::Result<u64> {
    if value.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&value) {
        Ok(value as u64)
    } else {
        Err(error("expected a nonnegative safe integer"))
    }
}

fn session_text(value: JsString<'_>) -> napi::Result<String> {
    let text = value.into_utf8()?.into_owned()?;
    // N-API replaces unpaired surrogates with U+FFFD. Inspect the original only on a possible loss.
    if text.contains(char::REPLACEMENT_CHARACTER)
        && char::decode_utf16(value.into_utf16()?.as_slice().iter().copied()).any(|c| c.is_err())
    {
        return Err(error("unpaired UTF-16 surrogate"));
    }
    Ok(text)
}

fn block_offsets(text: &str, starts: Array<'_>) -> napi::Result<Vec<usize>> {
    // Bound sparse JS arrays before allocating for their declared length.
    if starts.len() as usize > text.len() {
        return Err(error("invalid editor block starts"));
    }
    (0..starts.len())
        .map(|i| index(starts.get::<f64>(i)?.ok_or_else(|| error("missing editor block start"))?))
        .collect()
}

// Serde also accepts positional arrays for structs. Session requests require named fields.
fn request_object(value: Value) -> napi::Result<Value> {
    value.is_object().then_some(value).ok_or_else(|| error("expected a request object"))
}

fn session_config(value: Value) -> napi::Result<AnalysisConfig> {
    serde_json::from_value(request_object(value)?).map_err(error)
}

fn graph_stamp(value: Value) -> napi::Result<GraphStamp> {
    let stamp: GraphStamp = serde_json::from_value(request_object(value)?).map_err(|_| error("invalid Graph stamp"))?;
    if stamp.revision > 9_007_199_254_740_991 || stamp.generation > 9_007_199_254_740_991 {
        return Err(error("invalid Graph stamp"));
    }
    Ok(stamp)
}

fn graph_key(value: Value) -> napi::Result<GraphKey> {
    serde_json::from_value(request_object(value)?).map_err(|_| error("invalid Graph key"))
}

#[napi]
pub struct NativeAnalysisSession {
    engine: AnalysisEngine,
}

#[napi]
impl NativeAnalysisSession {
    #[napi(
        constructor,
        ts_args_type = "source: string, format: string, config?: import('./session.js').AnalysisConfig | null, blockStarts?: readonly number[]"
    )]
    pub fn new(
        source: JsString<'_>,
        format: String,
        config: Option<Value>,
        block_starts: Option<Array<'_>>,
    ) -> napi::Result<Self> {
        let source = session_text(source)?;
        let config = config.map(session_config).transpose()?.unwrap_or_default();
        let format = super::format_of(Some(format))?;
        let engine = if let Some(starts) = block_starts {
            if format != Format::Plain {
                return Err(error("editor blocks require plain format"));
            }
            let starts = block_offsets(&source, starts)?;
            AnalysisEngine::with_blocks("<session>", source, starts, config, Lexicons::shared())
        } else {
            AnalysisEngine::new("<session>", source, format, config, Lexicons::shared())
        };
        Ok(Self { engine: engine.map_err(error)? })
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn replace(
        &mut self,
        start: f64,
        end: f64,
        #[napi(ts_arg_type = "string")] replacement: JsString<'_>,
    ) -> napi::Result<Value> {
        let replacement = session_text(replacement)?;
        // The engine rejects a reversed range; `Span::new` would panic on one in debug builds.
        let span = Span { start: index(start)?, end: index(end)? };
        let delta = self.engine.replace(self.engine.revision(), span, &replacement).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn replace_blocks(
        &mut self,
        revision: f64,
        start: f64,
        end: f64,
        #[napi(ts_arg_type = "string")] replacement: JsString<'_>,
        #[napi(ts_arg_type = "readonly number[]")] block_starts: Array<'_>,
    ) -> napi::Result<Value> {
        let revision = safe_integer(revision)?;
        let span = Span { start: index(start)?, end: index(end)? };
        let replacement = session_text(replacement)?;
        let starts = block_offsets(&replacement, block_starts)?;
        let delta = self.engine.replace_blocks(revision, span, &replacement, &starts).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn configure(
        &mut self,
        #[napi(ts_arg_type = "import('./session.js').AnalysisConfig")] config: Value,
    ) -> napi::Result<Value> {
        serde_json::to_value(self.engine.configure(session_config(config)?).map_err(error)?).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn advance(&mut self, jobs: f64, milliseconds: f64) -> napi::Result<Value> {
        serde_json::to_value(self.engine.advance_for(
            index(jobs)?,
            index(milliseconds)? as u64,
            &CancellationToken::default(),
        ))
        .map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisSnapshot")]
    pub fn current_findings(&self, start: Option<f64>, end: Option<f64>) -> napi::Result<Value> {
        let visible = match (start.map(index).transpose()?, end.map(index).transpose()?) {
            (None, None) => None,
            (Some(a), Some(b)) if self.engine.document().source.get(a..b).is_some() => Some(Span::new(a, b)),
            _ => return Err(error("viewport must be a UTF-8 byte range in the current revision")),
        };
        serde_json::to_value(self.engine.snapshot(visible)).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AgreementExplanation | null")]
    pub fn explain_agreement(&self, revision: f64, byte: f64) -> napi::Result<Value> {
        let explanation = self.engine.explain_agreement(safe_integer(revision)?, index(byte)?).map_err(error)?;
        serde_json::to_value(explanation).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn apply_agreement(&mut self, revision: f64, id: f64) -> napi::Result<Value> {
        let delta = self.engine.apply_agreement(safe_integer(revision)?, safe_integer(id)?).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').Measurements")]
    pub fn measurements(&self, readability: Option<bool>) -> napi::Result<Value> {
        serde_json::to_value(self.engine.measurements(readability.unwrap_or(false))).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').SelectedMeasurements")]
    pub fn selected_measurements(
        &self,
        #[napi(ts_arg_type = "import('./session.js').MeasurementRequest")] request: Value,
    ) -> napi::Result<Value> {
        let request: MeasurementRequest =
            serde_json::from_value(request_object(request)?).map_err(|_| error("invalid measurement request"))?;
        serde_json::to_value(self.engine.selected_measurements(&request).map_err(error)?).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').SelectedGrammar")]
    pub fn selected_grammar(
        &self,
        #[napi(ts_arg_type = "import('./session.js').GrammarRequest")] request: Value,
    ) -> napi::Result<Value> {
        let request = serde_json::from_value(request_object(request)?).map_err(|_| error("invalid grammar request"))?;
        let report = self.engine.selected_grammar(&request, &CancellationToken::default()).map_err(error)?;
        serde_json::to_value(report).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').Utf16Position")]
    pub fn utf16_position(&self, byte: f64) -> napi::Result<Value> {
        let doc = self.engine.document();
        let byte = index(byte)?;
        if byte > doc.source.len() || !doc.source.is_char_boundary(byte) {
            return Err(error("invalid UTF-8 position"));
        }
        serde_json::to_value(doc.utf16_position(byte)).map_err(error)
    }

    #[napi]
    pub fn byte_offset(&self, line: f64, utf16_column: f64) -> napi::Result<u32> {
        self.engine
            .document()
            .byte_offset(index(line)?, index(utf16_column)?)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| error("invalid UTF-16 position"))
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn set_evidence(
        &mut self,
        revision: f64,
        #[napi(ts_arg_type = "unknown")] evidence: Value,
    ) -> napi::Result<Value> {
        let revision = safe_integer(revision).map_err(|_| error("invalid evidence revision"))?;
        let evidence = serde_json::from_value(evidence).map_err(error)?;
        let delta = self.engine.set_evidence(revision, std::sync::Arc::new(evidence)).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn expect_graph(
        &mut self,
        #[napi(ts_arg_type = "import('./session.js').GraphStamp")] stamp: Value,
        #[napi(ts_arg_type = "import('./session.js').GraphKey")] key: Value,
    ) -> napi::Result<Value> {
        let delta = self.engine.expect_graph(graph_stamp(stamp)?, graph_key(key)?).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn supply_graph(
        &mut self,
        #[napi(ts_arg_type = "import('./session.js').GraphStamp")] stamp: Value,
        #[napi(ts_arg_type = "import('./session.js').GraphKey")] key: Value,
        #[napi(ts_arg_type = "string")] prose: JsString<'_>,
        #[napi(ts_arg_type = "import('./session.js').GraphTransfer")] input: Value,
    ) -> napi::Result<Value> {
        let prose = session_text(prose)?;
        let stamp = graph_stamp(stamp)?;
        let key = graph_key(key)?;
        let transfer: GraphTransfer = serde_json::from_value(input).map_err(|_| error("invalid Graph transfer"))?;
        let input = transfer.into_input().map_err(error)?;
        let delta = self.engine.supply_graph(stamp, &key, &prose, input).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn clear_graph(
        &mut self,
        #[napi(ts_arg_type = "import('./session.js').GraphStamp")] stamp: Value,
    ) -> napi::Result<Value> {
        let delta = self.engine.clear_graph(graph_stamp(stamp)?).map_err(error)?;
        serde_json::to_value(delta).map_err(error)
    }

    #[napi(ts_return_type = "import('./session.js').AnalysisDelta")]
    pub fn clear_caches(&mut self) -> napi::Result<Value> {
        serde_json::to_value(self.engine.clear_caches()).map_err(error)
    }
}
