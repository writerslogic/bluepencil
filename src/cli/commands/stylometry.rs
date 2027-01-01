use anyhow::Result;
use bluepencil::analysis::stylometry::{
    Comparison, Nearer, Options, StyleChart, Stylometry, Units, chart, compare, measure,
};
use bluepencil::{Coverage, EvidenceStatus};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::StylometryArgs;
use crate::context::{Context, parallel};
use crate::output::human::thousands;
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct FileStylometry {
    pub file: String,
    pub style: Stylometry,
    /// Present if this file's names could not be excluded from the comparison.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceStatus>,
}

#[derive(Serialize, JsonSchema)]
pub struct StylometryOutput {
    pub files: Vec<FileStylometry>,
    pub total: Stylometry,
    /// Files, or the sections or windows of a single file, furthest from the rest first.
    pub comparison: Option<Comparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<StyleChart>,
}

pub fn run(ctx: &Context, args: &StylometryArgs) -> Result<()> {
    let docs = ctx.chaptered_documents(&args.input)?;
    let options =
        Options { top: args.top, min_words: args.min_words, window: args.window, features: args.features.into() };
    let (files, total, comparison) = std::thread::scope(|scope| {
        let total = scope.spawn(|| measure(&docs, &ctx.lexicons));
        let comparison = scope.spawn(|| {
            docs.iter().all(|doc| doc.evidence_status().names == Coverage::Complete).then(|| compare(&docs, &options))
        });
        let files = parallel(docs.iter().collect(), |doc| FileStylometry {
            file: doc.name.clone(),
            style: measure(std::slice::from_ref(doc), &ctx.lexicons),
            evidence: (doc.evidence_status().names != Coverage::Complete).then(|| doc.evidence_status().clone()),
        });
        (files, total.join().expect("measuring does not panic"), comparison.join().expect("comparing does not panic"))
    });
    let chart = args.chart.then(|| chart(&docs, &ctx.lexicons));
    if ctx.json {
        return json::print(&StylometryOutput { files, total, comparison, chart });
    }

    let mut rows: Vec<(&str, &Stylometry)> = files.iter().map(|f| (f.file.as_str(), &f.style)).collect();
    if rows.len() > 1 {
        rows.push(("total", &total));
    }
    let percent = |share: f64| format!("{:.1}%", share * 100.0);
    let one = |value: f64| format!("{value:.1}");
    print_table(
        &["words", "letters", "long", "sentence", "varies", "paragraph", "grammar", "mtld", "yule k", "hd-d", "spoken"],
        &rows,
        |s| {
            vec![
                thousands(s.words),
                format!("{:.2}", s.word_length),
                percent(s.long_words),
                one(s.sentence_words.mean),
                format!("{:.2}", s.sentence_variation),
                one(s.paragraph_words.mean),
                percent(s.function_words),
                one(s.mtld),
                one(s.yule_k),
                format!("{:.3}", s.hdd),
                percent(s.dialogue),
            ]
        },
    );
    println!("\nPer 1,000 words:");
    print_table(&["contr", ",", ";", ":", "dash", "...", "?", "!", "( )"], &rows, |s| {
        let p = &s.punctuation;
        [
            s.contractions,
            p.commas,
            p.semicolons,
            p.colons,
            p.dashes,
            p.ellipses,
            p.questions,
            p.exclamations,
            p.parentheses,
        ]
        .map(one)
        .into()
    });
    println!("\nNarration and dialogue (words per sentence, letters per word, contractions per 1,000 words):");
    print_table(&["narr sent", "narr letters", "narr contr", "dlg sent", "dlg letters", "dlg contr"], &rows, |s| {
        let (n, d) = (&s.narration_voice, &s.dialogue_voice);
        vec![
            one(n.sentence_words),
            format!("{:.2}", n.word_length),
            one(n.contractions),
            one(d.sentence_words),
            format!("{:.2}", d.word_length),
            one(d.contractions),
        ]
    });
    println!("\nSentences opening with:");
    print_table(&["pronoun", "article", "and/but", "fronted", "-ing", "-ly", "other"], &rows, |s| {
        let o = &s.openings;
        [o.pronoun, o.article, o.conjunction, o.fronted, o.ing, o.ly, o.other].map(percent).into()
    });
    if let Some(comparison) = &comparison {
        print_comparison(ctx, args, comparison);
    } else {
        println!("\nComparison unavailable because name coverage is incomplete.");
    }
    if let Some(chart) = &chart {
        print_chart(chart);
    }
    println!(
        "\nlong: over six letters. varies: spread of sentence length over its mean. grammar: share of function words.\n\
         mtld: words before vocabulary repeats (higher is richer). yule k: repetitiveness (higher repeats more). hd-d: \
         share of different words in a random 42 (higher is richer). spoken: share of words in quotation marks.\n\
         fronted: a preposition or subordinating word before the subject (when, after, in, as)."
    );
    Ok(())
}

fn print_comparison(ctx: &Context, args: &StylometryArgs, comparison: &Comparison) {
    let kind = match comparison.units {
        Units::Files => "files",
        Units::Sections => "sections",
        Units::Windows => "windows",
    };
    let distances = &comparison.distances;
    if distances.is_empty() {
        println!("\nComparing habits needs at least three {kind} of {} words or more.", thousands(args.min_words));
    } else {
        println!("\nDistance from the habits of the other {kind}, furthest first:");
        for d in distances.iter().take(ctx.limit) {
            let habits: Vec<_> =
                d.habits.iter().take(3).map(|h| format!("{} {:.1} (usually {:.1})", h.word, h.here, h.usual)).collect();
            let mark = if d.stands_out { "*" } else { " " };
            println!("{mark} {:.3}  {} ({} words): {}", d.delta, d.name, thousands(d.words), habits.join(", "));
        }
        if distances.iter().any(|d| d.stands_out) {
            println!(
                "* Stands out: {:.1} or more standard deviations further than the rest, which chance alone \
                 rarely reaches among {} {kind}.",
                comparison.threshold,
                distances.len()
            );
        } else {
            println!("None stands out from the rest by more than chance would explain.");
        }
        if distances.iter().any(|d| d.words < 3000) {
            println!("Under about 3,000 words, the distance reflects the scene as much as the style.");
        }
    }
}

fn print_table(columns: &[&str], rows: &[(&str, &Stylometry)], cells: impl Fn(&Stylometry) -> Vec<String>) {
    let mut headings = vec![("file", Align::Left)];
    headings.extend(columns.iter().map(|column| (*column, Align::Right)));
    let mut table = Table::new(&headings);
    for (name, style) in rows {
        let mut row = vec![name.to_string()];
        row.extend(cells(style));
        table.row(row);
    }
    table.print();
}

fn print_chart(chart: &StyleChart) {
    let reference = chart.reference;
    let r = &reference.pairs[reference.default];
    let count = |nearer| chart.points.iter().filter(|p| p.nearer[reference.default] == nearer).count();
    println!(
        "\nAgainst stories by people on r/WritingPrompts and by ChatGPT (2023), {} passages of about 500 words:",
        chart.points.len()
    );
    println!(
        "  {} nearer the human stories, {} nearer the ChatGPT stories, {} outside both.",
        count(Nearer::Human),
        count(Nearer::Ai),
        count(Nearer::Neither)
    );
    println!(
        "  On these measures ({} and {}), a held-out ChatGPT story lay nearer the ChatGPT stories than a held-out \
         human story did {:.0}% of the time, and a Claude story, which the areas were not fitted on, {:.0}%. {:.0}% of passages from published novels fall nearer the ChatGPT \
         stories, and up to {:.0}% in one novel. This describes style; it cannot show who or what wrote a text. \
         Reference stories: Ghostbuster WritingPrompts data (Verma et al. 2024), CC BY 3.0.",
        reference.measures[r.axes[0]].measure.trim_start_matches('/'),
        reference.measures[r.axes[1]].measure.trim_start_matches('/'),
        r.auc * 100.0,
        r.auc_unseen * 100.0,
        r.novels_closer * 100.0,
        r.novels_closer_most * 100.0
    );
}
