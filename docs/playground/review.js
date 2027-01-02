export const MAX_INPUT_BYTES = 16 * 1024 * 1024;

export const rules = {
  homonym: { label: "Possible word mix-up", plural: "Word mix-ups", why: "Check whether a similar-sounding word fits the sentence." },
  numeral: { label: "Number style", plural: "Number styles", why: "The surrounding prose usually spells out counts of this size." },
  "transition": { label: "Consecutive transitions", plural: "Consecutive transitions", why: "Two sentences open with transitions. Check whether the connection is already clear." },
  "pronoun-opening": { label: "Pronoun opening", plural: "Pronoun openings", why: "Several sentences begin with pronouns. A different opening may help the rhythm." },
  "alliteration": { label: "Alliteration", plural: "Alliteration", why: "Several nearby words begin with the same sound. Read the passage aloud to hear the effect." },
  "vague": { label: "Vague word", plural: "Vague words", why: "A more specific word may help readers picture the scene." },
  "sticky-sentence": { label: "Connecting words", plural: "Connecting words", why: "Common connecting words make up most of this sentence. Check whether a shorter phrasing works." },
  "unclear-speaker": { label: "Unclear speaker", plural: "Unclear speakers", why: "A reader may have trouble following who speaks here. A name or action can help." },
  "subject-verb-agreement": { label: "Subject–verb agreement", plural: "Agreement", why: "The verb form can be adjusted to agree with its subject." },
  "repeated-phrase": { label: "Repeated phrase", plural: "Repeated phrases", why: "A phrase of four to six words appears at least three times. Check whether it is a deliberate refrain or a habit." },
  "repeated-starter": { label: "Repeated opening", plural: "Repeated openings", why: "Several narration sentences begin the same way. Repetition can create emphasis; keep it when the rhythm is intentional." },
  echo: { label: "Word echo", plural: "Word echoes", why: "A content word returns within 50 words. Names and common function words are excluded; close repetition can still be intentional." },
  nominal: { label: "Wordy construction", plural: "Wordy constructions", why: "A verb and noun may have a shorter verb equivalent. Consider the alternative only if it fits the voice and meaning." },
  "tense-drift": { label: "Possible tense shift", plural: "Tense shifts", why: "At least three classified narration sentences differ from a strong manuscript-wide tense baseline. Flashbacks and deliberate shifts may be right." },
  "pov-drift": { label: "Possible person shift", plural: "Person shifts", why: "Narration pronouns change person for at least three classified sentences. This is a heuristic cue, not a judgment about viewpoint or head-hopping." },
  "dialogue-tag": { label: "Expressive dialogue tag", plural: "Dialogue tags", why: "An expressive verb is used near dialogue. Consider whether the spoken words and surrounding action already convey the delivery." },
  "dialogue-beat": { label: "Action punctuated as speech", plural: "Action beats", why: "Nobody can speak by shrugging. End the quotation with a period and start a new sentence." },
  "adverbial-tag": { label: "Modified dialogue tag", plural: "Modified tags", why: "An adverb modifies the nearby speech tag. It may add useful meaning, or repeat what the line already communicates." },
  "cliche-idiom": { label: "Idiom", plural: "Idioms", why: "A stock idiom outside quotation marks. Keep it if the narrator would say it; otherwise use an image of your own." },
  "cliche-fiction": { label: "Fiction cliché", plural: "Fiction clichés", why: "A stock way to show emotion or suspense. A detail specific to this character and moment will do more." },
  "cliche-essay": { label: "Essay or business cliché", plural: "Essay clichés", why: "Readers skim past this phrase. Say the specific thing, or cut it." },
  redundancy: { label: "Redundant phrase", plural: "Redundancies", why: "One of these words already contains the other’s meaning." },
  "ai-prose": { label: "Generic phrasing", plural: "Generic phrasing", why: "This phrase is common in machine-written prose. Replace it with something concrete." },
  "long-sentence": { label: "Long sentence", plural: "Long sentences", why: "This sentence exceeds 40 words. Read it for clarity and breath; length alone is not a problem." },
  monotony: { label: "Similar sentence lengths", plural: "Sentence rhythm", why: "At least four narration sentences stay within three words of the same length. A measured rhythm can be deliberate." },
  passive: { label: "Possible passive", plural: "Passive constructions", why: "A form of “be” is followed by a possible participle. This lightweight pattern can also match a description of a state." },
  filter: { label: "Perception or thought", plural: "Perception and thought", why: "A perception or thought word may put distance between the reader and the scene. Keep it when the act of noticing or thinking matters." },
  hedge: { label: "Hedge", plural: "Hedges", why: "This softens the statement. Keep it when the uncertainty is real or belongs to the voice." },
  filler: { label: "Filler", plural: "Filler", why: "The sentence usually says the same thing without this." },
  intensifier: { label: "Intensifier", plural: "Intensifiers", why: "A stronger word often does more than a boosted one." },
  pacing: { label: "Pacing crutch", plural: "Pacing crutches", why: "Announcing suddenness slows it down. Let the event arrive without warning." },
  adverb: { label: "Adverb", plural: "Adverbs", why: "An “-ly” adverb may duplicate the verb or add a useful distinction. Decide from the sentence, not the word alone." },
  habit: { label: "Word habit", plural: "Word habits", why: "You use this word more often than nearly all of 24 published novels do. This marks its first use; keep the uses that earn their place." },
};

export const groups = [
  { id: "grammar", label: "Grammar", color: "#a1d5cd", rules: ["subject-verb-agreement", "homonym"] },
  { id: "repetition", label: "Repetition", color: "#9bbfff", rules: ["habit", "echo", "repeated-phrase", "repeated-starter"] },
  { id: "style", label: "Style", color: "#e2ba75", rules: ["transition", "pronoun-opening", "alliteration", "vague", "sticky-sentence", "numeral", "nominal", "cliche-idiom", "cliche-fiction", "cliche-essay", "redundancy", "ai-prose", "passive", "filter", "hedge", "filler", "intensifier", "pacing", "adverb"] },
  { id: "rhythm", label: "Rhythm", color: "#7dcfb2", rules: ["long-sentence", "monotony"] },
  { id: "dialogue", label: "Dialogue", color: "#e3a3c5", rules: ["unclear-speaker", "dialogue-tag", "dialogue-beat", "adverbial-tag"] },
  { id: "narrative", label: "Narrative", color: "#c5a4f4", rules: ["tense-drift", "pov-drift"] },
];

export function groupFor(rule) {
  return groups.find((group) => group.rules.includes(rule));
}
