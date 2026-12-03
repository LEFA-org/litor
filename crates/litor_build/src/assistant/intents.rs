//! What the builder asked for, as a closed [`Intent`] — and the seam where a
//! language model can be attached later.
//!
//! A request is a short sentence, English or Korean. [`RuleIntents`] reads it
//! with word lists and nothing else: no network, no model, no key. The seam
//! is [`IntentSource`]: given the text and a compact [`Summary`] of the
//! region it is about, answer with one of the intents below. A model that
//! fills it in cannot ask for anything outside the list; what it may not do
//! is write a change — that is [`super::proposal::Proposal`], and every
//! item of one is checked locally whoever wrote it.
//!
//! # What a summary may hold
//!
//! The summary is what would be sent to a model, so it is built to be
//! shown to the builder first and to hold **nothing that identifies them or
//! the file**: part numbers, colour codes, ids local to the summary, and the
//! kinds and counts of connections. Never a file name, a path, a project or
//! step name, a part's own name or note. The type has no field that could
//! hold one, and a test fails if a value in it looks like one.

use std::collections::{BTreeMap, HashMap, HashSet};

use litor_model::PartInstanceId;
use litor_parts::Catalog;
use serde::{Deserialize, Serialize};

use super::graph::Graph;
use super::plan::Scope;
use crate::Workspace;

/// What a request is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Selection,
    WholeModel,
}

/// What the builder wants, from a closed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "intent", content = "target", rename_all = "snake_case")]
pub enum Intent {
    /// Make it hold better: find the weak spots and strengthen them.
    Sturdier(Target),
    /// Use fewer different parts.
    FewerPartTypes,
    /// Prefer parts that are common. A stand-in for cost until there is
    /// price data: parts with many variants and colours in the library.
    UseCommonParts,
    /// Collisions, colours the library does not know, loose parts.
    FixProblems,
    /// Say how the selection is put together. Changes nothing.
    Explain(Target),
    /// Not understood: the Assistant says what it can do.
    Unknown,
}

/// Where an [`Intent`] comes from. The rules here implement it; a language
/// model may, later, as long as it answers with an [`Intent`].
///
/// `summary` is what the model would be shown of the model being built. It
/// is built before the call, so a caller can show it to the builder and ask
/// before anything is sent.
pub trait IntentSource {
    fn read(&self, text: &str, summary: &Summary) -> Intent;
}

/// The rules: word lists, English and Korean.
#[derive(Debug, Clone, Copy, Default)]
pub struct RuleIntents;

const STURDIER: &[&str] = &[
    "sturd", "strong", "stronger", "robust", "solid", "reinforc", "brace", "bracing", "stiff", "rigid", "secure", "hold together", "holds together",
    "fall apart", "falls apart", "wobbl", "flimsy", "fragile", "weak", "durable", "stay together", "break", "sag", "튼튼", "단단", "보강", "약한", "약해",
    "약하", "흔들", "부서", "부러", "견고", "무너", "떨어지지", "쓰러", "고정해",
];
const FEWER: &[&str] = &[
    "fewer part", "fewer different", "fewer type", "fewer kind", "less variety", "reduce part", "reduce the number of part", "simplif", "consolidat", "unify",
    "part types", "part kinds", "부품 종류", "종류 줄", "종류를 줄", "단순", "통일", "가짓수",
];
const COMMON: &[&str] = &[
    "common part", "common", "cheaper", "cheap", "cost", "price", "budget", "afford", "easy to find", "easier to buy", "easy to buy", "싸게", "저렴", "비용",
    "가격", "흔한", "구하기 쉬", "싼",
];
const FIX: &[&str] = &[
    "fix", "problem", "error", "collision", "collid", "overlap", "unknown colo", "loose part", "floating", "clean up", "repair", "broken", "고쳐", "수정",
    "문제", "오류", "충돌", "겹", "없는 색", "떠 있", "느슨", "정리",
];
const EXPLAIN: &[&str] = &["explain", "why", "what is", "what's", "tell me about", "describe", "설명", "왜", "뭐야", "무엇", "알려"];

const WHOLE: &[&str] = &["whole", "entire", "everything", "overall", "all of", "all the", "model", "전체", "모든", "전부", "통째", "모델"];
const THIS: &[&str] = &["this", "these", "selected", "selection", "here", "that part", "이 부분", "이 부품", "이거", "이것", "선택", "여기", "이 "];

fn hits(text: &str, words: &[&str]) -> usize {
    words.iter().filter(|w| text.contains(**w)).count()
}

impl IntentSource for RuleIntents {
    fn read(&self, text: &str, summary: &Summary) -> Intent {
        let text = text.to_lowercase();
        let target = if hits(&text, WHOLE) > 0 && hits(&text, THIS) == 0 {
            Target::WholeModel
        } else if hits(&text, THIS) > 0 || summary.selected {
            Target::Selection
        } else {
            Target::WholeModel
        };
        // Ties go to the more specific ask.
        let scored = [
            (hits(&text, EXPLAIN), Intent::Explain(target)),
            (hits(&text, FEWER), Intent::FewerPartTypes),
            (hits(&text, COMMON), Intent::UseCommonParts),
            (hits(&text, FIX), Intent::FixProblems),
            (hits(&text, STURDIER), Intent::Sturdier(target)),
        ];
        let best = scored.iter().map(|(n, _)| *n).max().unwrap_or(0);
        if best == 0 {
            return Intent::Unknown;
        }
        scored.into_iter().find(|(n, _)| *n == best).map_or(Intent::Unknown, |(_, i)| i)
    }
}

/// How many parts a summary holds at most. A bigger region is cut, and says so.
pub const SUMMARY_PARTS: usize = 300;

/// One part, as a summary says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SummaryPart {
    /// Local to this summary: 0, 1, 2 …, not the model's own ids.
    pub id: u32,
    /// The LDraw part number, or `"custom"` when the part is not a library
    /// part (a part a file brought with it can be named after the file).
    pub part: String,
    /// LDraw colour code.
    pub colour: u16,
}

/// What joins two parts: connector kinds and how many of each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SummaryLink {
    pub a: u32,
    pub b: u32,
    /// `("stud", 4)`: the kind of the protruding connector, and how many.
    pub kinds: Vec<(String, u32)>,
}

/// The region a request is about, with nothing in it that names the file.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Summary {
    /// The request is about the selection.
    pub selected: bool,
    /// Parts in the whole model.
    pub model_parts: u32,
    /// The region was cut to [`SUMMARY_PARTS`].
    pub truncated: bool,
    pub parts: Vec<SummaryPart>,
    pub links: Vec<SummaryLink>,
}

/// Whether a designation is a library part number and nothing more: letters
/// and digits, short. A name a file chose for a part it carries is not.
pub(crate) fn plain_number(designation: &str) -> bool {
    !designation.is_empty() && designation.len() <= 16 && designation.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Summary {
    /// The summary of `scope`: the selection and the parts joined to it, or
    /// the whole model, cut to [`SUMMARY_PARTS`].
    pub fn of(workspace: &Workspace, catalog: &Catalog, scope: &Scope) -> Self {
        let model = workspace.model();
        let graph = Graph::raw(workspace);
        let mut chosen: Vec<PartInstanceId> = match scope {
            Scope::Whole => model.iter().map(|i| i.id).collect(),
            Scope::Selection(ids) => {
                let mut set: HashSet<PartInstanceId> = ids.iter().copied().collect();
                for id in ids {
                    set.extend(graph.neighbours(*id));
                }
                set.into_iter().collect()
            }
        };
        chosen.sort_unstable();
        let truncated = chosen.len() > SUMMARY_PARTS;
        chosen.truncate(SUMMARY_PARTS);
        let local: HashMap<PartInstanceId, u32> = chosen.iter().enumerate().map(|(i, id)| (*id, i as u32)).collect();
        let parts = chosen
            .iter()
            .filter_map(|id| model.get(*id))
            .map(|inst| {
                let d = catalog.designation(inst.part);
                SummaryPart { id: local[&inst.id], part: if plain_number(d) { d.to_owned() } else { "custom".to_owned() }, colour: inst.color }
            })
            .collect();
        let mut links: Vec<SummaryLink> = Vec::new();
        for edge in graph.edges() {
            let (Some(&a), Some(&b)) = (local.get(&edge.parts.0), local.get(&edge.parts.1)) else { continue };
            let mut kinds: BTreeMap<String, u32> = BTreeMap::new();
            for m in &edge.mates {
                *kinds.entry(m.male.1.label().to_lowercase()).or_default() += 1;
            }
            links.push(SummaryLink { a, b, kinds: kinds.into_iter().collect() });
        }
        links.sort_by_key(|l| (l.a, l.b));
        Summary { selected: matches!(scope, Scope::Selection(_)), model_parts: model.len() as u32, truncated, parts, links }
    }

    /// Exactly what would be sent, as the builder would read it.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, selected: bool) -> Intent {
        RuleIntents.read(text, &Summary { selected, ..Default::default() })
    }

    #[test]
    fn english_requests_become_closed_intents() {
        assert_eq!(read("make this part sturdier", true), Intent::Sturdier(Target::Selection));
        assert_eq!(read("Make the whole model stronger", true), Intent::Sturdier(Target::WholeModel));
        assert_eq!(read("it falls apart when I lift it", false), Intent::Sturdier(Target::WholeModel));
        assert_eq!(read("use fewer different parts", false), Intent::FewerPartTypes);
        assert_eq!(read("fewer part types please", true), Intent::FewerPartTypes);
        assert_eq!(read("make it cheaper", false), Intent::UseCommonParts);
        assert_eq!(read("use more common parts", false), Intent::UseCommonParts);
        assert_eq!(read("fix the problems", false), Intent::FixProblems);
        assert_eq!(read("why is this weak?", true), Intent::Explain(Target::Selection));
        assert_eq!(read("explain this", true), Intent::Explain(Target::Selection));
    }

    #[test]
    fn korean_requests_become_the_same_intents() {
        assert_eq!(read("이 부분 더 튼튼하게", true), Intent::Sturdier(Target::Selection));
        assert_eq!(read("모델 전체를 더 튼튼하게 해줘", true), Intent::Sturdier(Target::WholeModel));
        assert_eq!(read("약한 곳 찾아줘", false), Intent::Sturdier(Target::WholeModel));
        assert_eq!(read("부품 종류 줄여줘", false), Intent::FewerPartTypes);
        assert_eq!(read("더 싸게 만들어줘", false), Intent::UseCommonParts);
        assert_eq!(read("흔한 부품으로 바꿔줘", false), Intent::UseCommonParts);
        assert_eq!(read("문제 고쳐줘", false), Intent::FixProblems);
        assert_eq!(read("이게 왜 약해?", true), Intent::Explain(Target::Selection));
    }

    #[test]
    fn what_is_not_understood_is_unknown_not_guessed() {
        assert_eq!(read("paint it purple and make me a sandwich", false), Intent::Unknown);
        assert_eq!(read("", true), Intent::Unknown);
    }

    #[test]
    fn with_a_selection_and_no_other_word_the_target_is_the_selection() {
        assert_eq!(read("sturdier", true), Intent::Sturdier(Target::Selection));
        assert_eq!(read("sturdier", false), Intent::Sturdier(Target::WholeModel));
    }

    #[test]
    fn an_intent_is_plain_data() {
        let json = serde_json::to_string(&Intent::Sturdier(Target::Selection)).unwrap();
        assert_eq!(serde_json::from_str::<Intent>(&json).unwrap(), Intent::Sturdier(Target::Selection));
        let json = serde_json::to_string(&Intent::FixProblems).unwrap();
        assert_eq!(serde_json::from_str::<Intent>(&json).unwrap(), Intent::FixProblems);
    }

    #[test]
    fn a_part_a_file_named_is_not_a_part_number() {
        assert!(plain_number("3001"));
        assert!(plain_number("3069b"));
        assert!(plain_number("970c00"));
        assert!(!plain_number("my model.ldr"));
        assert!(!plain_number("C:\\Users\\me\\x"));
        assert!(!plain_number("/tmp/x.dat"));
        assert!(!plain_number(""));
    }
}
