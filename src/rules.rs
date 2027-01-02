//! What each rule name means to a writer, for editors and other interfaces.

/// `(rule, label, why it was flagged)` for every finding the analysis engine reports.
pub const RULES: &[(&str, &str, &str)] = &[
    ("homonym", "Possible word mix-up", "Check whether a similar-sounding word fits the sentence."),
    ("numeral", "Number style", "The surrounding prose usually spells out counts of this size."),
    (
        "transition",
        "Consecutive transitions",
        "Two sentences open with transitions. Check whether the connection is already clear.",
    ),
    (
        "pronoun-opening",
        "Pronoun opening",
        "Several sentences begin with pronouns. A different opening may help the rhythm.",
    ),
    (
        "alliteration",
        "Alliteration",
        "Several nearby words begin with the same sound. Read the passage aloud to hear the effect.",
    ),
    ("vague", "Vague word", "A more specific word may help readers picture the scene."),
    (
        "sticky-sentence",
        "Connecting words",
        "Common connecting words make up most of this sentence. Check whether a shorter phrasing works.",
    ),
    (
        "unclear-speaker",
        "Unclear speaker",
        "A reader may have trouble following who speaks here. A name or action can help.",
    ),
    ("subject-verb-agreement", "Subject–verb agreement", "The verb form can be adjusted to agree with its subject."),
    (
        "repeated-phrase",
        "Repeated phrase",
        "The same phrase appears several times. Check whether it is a deliberate refrain or a habit.",
    ),
    (
        "repeated-starter",
        "Repeated opening",
        "Several sentences in a row begin the same way. Keep it when the emphasis is intentional.",
    ),
    ("echo", "Word echo", "The same word returns close by. Close repetition can still be intentional."),
    (
        "nominal",
        "Wordy construction",
        "A weak verb and a noun may have a shorter verb equivalent. Use it only if it fits the voice.",
    ),
    (
        "tense-drift",
        "Possible tense shift",
        "Several narration sentences differ from the manuscript's main tense. Flashbacks and deliberate shifts may be right.",
    ),
    ("pov-drift", "Possible person shift", "The narration's pronouns change person for several sentences."),
    (
        "dialogue-tag",
        "Expressive dialogue tag",
        "Consider whether the spoken words and surrounding action already convey the delivery.",
    ),
    (
        "dialogue-beat",
        "Action punctuated as speech",
        "Nobody can speak by shrugging. End the quotation with a period and start a new sentence.",
    ),
    (
        "adverbial-tag",
        "Modified dialogue tag",
        "An adverb modifies the speech tag. It may repeat what the line already communicates.",
    ),
    ("cliche", "Familiar phrase", "This phrase is on your list of clichés."),
    (
        "cliche-idiom",
        "Idiom",
        "A stock idiom. Keep it if the narrator would say it; otherwise use an image of your own.",
    ),
    (
        "cliche-fiction",
        "Fiction cliché",
        "A stock way to show emotion or suspense. A detail specific to this character and moment will do more.",
    ),
    ("cliche-essay", "Essay or business cliché", "Readers skim past this phrase. Say the specific thing, or cut it."),
    ("redundancy", "Redundant phrase", "One of these words already contains the other's meaning."),
    (
        "ai-prose",
        "Generic phrasing",
        "This phrase is common in machine-written prose. Replace it with something concrete.",
    ),
    ("long-sentence", "Long sentence", "Read it for clarity and breath; length alone is not a problem."),
    (
        "monotony",
        "Similar sentence lengths",
        "Several sentences run to nearly the same length. A measured rhythm can be deliberate.",
    ),
    (
        "passive",
        "Possible passive",
        "Check whether the sentence should name who acts. Passives are right when the receiver matters more.",
    ),
    (
        "filter",
        "Perception or thought",
        "Describing what is perceived, instead of the act of perceiving, can bring the reader closer.",
    ),
    ("hedge", "Hedge", "This softens the statement. Keep it when the uncertainty is real or belongs to the voice."),
    ("filler", "Filler", "The sentence usually says the same thing without this."),
    ("intensifier", "Intensifier", "A stronger word often does more than a boosted one."),
    ("pacing", "Pacing crutch", "Announcing suddenness slows it down. Let the event arrive without warning."),
    ("adverb", "Adverb", "An “-ly” adverb may duplicate the verb or add a useful distinction."),
    ("tic", "Personal tic", "This is on your list of words to watch."),
    (
        "habit",
        "Word habit",
        "You use this word more often than nearly all of 24 published novels do. This marks its first use; keep the uses that earn their place.",
    ),
];

/// The label and reason for a rule name.
pub fn describe(rule: &str) -> Option<(&'static str, &'static str)> {
    RULES.iter().find(|(name, ..)| *name == rule).map(|&(_, label, why)| (label, why))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_belongs_to_one_diagnostic() {
        let mut claimed: Vec<_> = crate::Diagnostic::ALL.iter().flat_map(|d| d.rules()).copied().collect();
        let mut described: Vec<_> = RULES.iter().map(|(rule, ..)| *rule).collect();
        claimed.sort_unstable();
        described.sort_unstable();
        assert_eq!(claimed, described);
    }

    #[test]
    fn the_browser_explains_every_rule_it_can_receive() {
        // The playground keeps wording specific to its fixed settings; its rule names must match.
        let Ok(browser) = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/playground/review.js"))
        else {
            return;
        };
        let names: std::collections::HashSet<&str> = browser.split(['"', ' ', ':', ',', '[', ']']).collect();
        for (rule, ..) in RULES.iter().filter(|(rule, ..)| !matches!(*rule, "tic" | "cliche")) {
            assert!(names.contains(rule), "{rule} is missing from review.js");
        }
    }
}
