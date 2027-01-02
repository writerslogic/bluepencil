//! `textDocument/codeAction` quick fixes: the library's edit for a finding, and dismissing it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use bluepencil::engine::FindingRef;
use bluepencil::{Document, dismiss, fixes};
use serde::{Deserialize, Serialize};
use tower_lsp::lsp_types::{
    CodeAction, CodeActionContext, CodeActionKind, CodeActionOrCommand, Command, Diagnostic, DocumentChanges, OneOf,
    OptionalVersionedTextDocumentIdentifier, Range, TextDocumentEdit, TextEdit, Url, WorkspaceEdit,
};

use crate::diagnostics::range;

pub const DISMISS: &str = "bluepencil.dismiss";

/// The argument of the [`DISMISS`] command.
#[derive(Debug, Serialize, Deserialize)]
pub struct DismissRequest {
    pub uri: Url,
    pub passage: String,
    pub rule: String,
    pub publication: String,
}

struct Edit {
    title: String,
    edit: TextEdit,
    correction: bool,
}

/// What a writer can do about one published diagnostic, in the positions of its version.
pub struct Choices {
    diagnostic: Diagnostic,
    edit: Option<Edit>,
    rule: &'static str,
    passage: String,
}

impl Choices {
    pub fn new(doc: &Document, finding: &FindingRef<'_>, diagnostic: &Diagnostic) -> Self {
        let edit = fixes::fix(doc, finding).map(|fix| Edit {
            title: fix.title,
            edit: TextEdit { range: range(doc, fix.span), new_text: fix.text },
            correction: fix.correction,
        });
        let passage = dismiss::passage(doc, finding.span);
        Self { diagnostic: diagnostic.clone(), edit, rule: finding.rule, passage }
    }
}

pub struct Published {
    version: i32,
    publication: String,
    choices: Vec<Choices>,
}

impl Published {
    pub fn new(version: i32, choices: Vec<Choices>) -> Self {
        // Document versions can repeat after reopening. Coverage can also change at one version.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { version, publication: NEXT.fetch_add(1, Ordering::Relaxed).to_string(), choices }
    }

    pub fn offers(&self, request: &DismissRequest) -> bool {
        self.publication == request.publication
            && !request.passage.is_empty()
            && self.choices.iter().any(|choice| choice.rule == request.rule && choice.passage == request.passage)
    }

    /// The actions that touch `at`, or none when the client asks for another kind of action.
    pub fn actions(
        &self,
        uri: &Url,
        at: Range,
        context: &CodeActionContext,
        versioned: bool,
    ) -> Vec<CodeActionOrCommand> {
        let wanted = |kind: &CodeActionKind| ["", "quickfix"].contains(&kind.as_str());
        if context.only.as_ref().is_some_and(|only| !only.iter().any(wanted)) {
            return Vec::new();
        }
        let touched =
            |choices: &&Choices| choices.diagnostic.range.start <= at.end && at.start <= choices.diagnostic.range.end;
        let touched: Vec<_> = self.choices.iter().filter(touched).collect();
        let edits = touched.iter().filter_map(|choices| {
            let edit = choices.edit.as_ref()?;
            Some(CodeAction {
                title: edit.title.clone(),
                edit: Some(workspace_edit(uri, self.version, edit.edit.clone(), versioned)),
                is_preferred: edit.correction.then_some(true),
                ..action(choices)
            })
        });
        let dismissals = touched.iter().filter(|choices| !choices.passage.is_empty()).map(|choices| {
            let label = bluepencil::rules::describe(choices.rule).map_or(choices.rule, |(label, _)| label);
            let title = format!("Dismiss “{label}” in this sentence");
            let request = DismissRequest {
                uri: uri.clone(),
                passage: choices.passage.clone(),
                rule: choices.rule.to_owned(),
                publication: self.publication.clone(),
            };
            let request = serde_json::to_value(request).expect("a request is plain data");
            let command = Command::new(title.clone(), DISMISS.to_owned(), Some(vec![request]));
            CodeAction { title, command: Some(command), ..action(choices) }
        });
        edits.chain(dismissals).map(CodeActionOrCommand::CodeAction).collect()
    }
}

fn action(choices: &Choices) -> CodeAction {
    CodeAction {
        kind: Some(CodeActionKind::QUICKFIX),
        diagnostics: Some(vec![choices.diagnostic.clone()]),
        ..Default::default()
    }
}

/// A versioned edit lets the client refuse it once the text has moved on.
fn workspace_edit(uri: &Url, version: i32, edit: TextEdit, versioned: bool) -> WorkspaceEdit {
    if !versioned {
        return WorkspaceEdit { changes: Some(HashMap::from([(uri.clone(), vec![edit])])), ..Default::default() };
    }
    WorkspaceEdit {
        document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier { uri: uri.clone(), version: Some(version) },
            edits: vec![OneOf::Left(edit)],
        }])),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_answer_only_for_their_range_and_kind() {
        let place =
            |a, b| Range::new(tower_lsp::lsp_types::Position::new(0, a), tower_lsp::lsp_types::Position::new(0, b));
        let diagnostic = Diagnostic { range: place(4, 10), ..Default::default() };
        let edit = TextEdit { range: place(4, 11), new_text: String::new() };
        let edit = Some(Edit { title: "Remove “really”".into(), edit, correction: false });
        let choices = Choices { diagnostic, edit, rule: "intensifier", passage: "It was really heavy.".into() };
        let fixes = Published::new(7, vec![choices]);
        let uri = Url::parse("file:///t.md").unwrap();
        let any = CodeActionContext::default();
        assert_eq!(fixes.actions(&uri, place(6, 6), &any, true).len(), 2);
        assert!(fixes.actions(&uri, place(11, 12), &any, true).is_empty());
        let refactor = CodeActionContext { only: Some(vec![CodeActionKind::REFACTOR]), ..Default::default() };
        assert!(fixes.actions(&uri, place(6, 6), &refactor, true).is_empty());
        let sent = serde_json::to_value(fixes.actions(&uri, place(6, 6), &any, true)).unwrap();
        assert_eq!(sent[0]["edit"]["documentChanges"][0]["textDocument"]["version"], 7);
        assert_eq!(sent[1]["command"]["command"], DISMISS);
        assert_eq!(sent[1]["command"]["arguments"][0]["rule"], "intensifier");
        let plain = serde_json::to_value(fixes.actions(&uri, place(6, 6), &any, false)).unwrap();
        assert!(plain[0]["edit"]["changes"][uri.as_str()].is_array());
    }
}
