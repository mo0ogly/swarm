//! What the observer learned, and the model dedicated to it.
//!
//! Learning is supervised: a reader rates a sheet or an AI answer and may write
//! the right explanation; an administrator accepts, corrects or refuses it. Only
//! an accepted lesson is shown to readers and given to the AI. Nothing is
//! accepted automatically, and a lesson never changes a verdict.
use crate::{
    diagnosis::{Sheet, Subject},
    mechanisms::{known_codes, Verdict},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, error::Error, fmt};

/// Longest text of a comment or lesson: one screen of reading, not a document.
const MAX_TEXT: usize = 1500;
/// Lessons joined to one sheet; the closest ones come first.
const MAX_LESSONS: usize = 5;
/// Longest rated answer: three lists of the answer contract.
const MAX_ANSWER: usize = 3 * crate::advice::MAX_ITEMS * crate::advice::MAX_TEXT;

/// Connection and model reserved for the observer. The roles of Swarm missions
/// never read it, and it never follows their choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DedicatedModel {
    /// Name of a configured API connection, `api-…`.
    pub connection: String,
    /// Model asked on that connection; `None` keeps the connection's own.
    pub model: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Useful,
    Wrong,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonStatus {
    /// Waiting for an administrator; used nowhere.
    Pending,
    Accepted,
    Refused,
    /// Accepted once, then taken out of use; kept as history.
    Withdrawn,
}

/// What was in front of the reader. Filled by the engine from the sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Situation {
    pub subject: Subject,
    pub mechanism: Option<String>,
    pub codes: Vec<String>,
    pub verdict: Verdict,
    /// Swarm version that produced the sheet.
    pub build: String,
}

/// One rating and, possibly, the lesson drawn from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    /// `L1`, `L2`… also the reference the AI may cite.
    pub id: String,
    /// Browser or CLI gesture; repeating it changes nothing.
    pub event_id: String,
    pub at: String,
    pub by: String,
    pub situation: Situation,
    pub rating: Rating,
    /// Model that answered, as reported by the reader; absent for a sheet.
    pub model: Option<String>,
    pub language: String,
    pub question: String,
    /// Rated answer as the reader's browser returned it, or empty for a sheet.
    /// The engine keeps no copy of answers, so it cannot confirm this one.
    pub answer: String,
    pub comment: String,
    /// Proposed explanation, then the text kept by the administrator.
    pub lesson: String,
    pub status: LessonStatus,
    pub decided_by: String,
    pub decided_at: String,
    pub reason: String,
}

/// Saved document, replaced as a whole under its revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knowledge {
    pub schema_version: i64,
    pub revision: i64,
    pub model: Option<DedicatedModel>,
    pub feedback: Vec<Feedback>,
}
impl Default for Knowledge {
    fn default() -> Self {
        Self { schema_version: 1, revision: 0, model: None, feedback: Vec::new() }
    }
}

/// One administrator action. Each names the revision it was prepared on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
pub enum Change {
    /// `model: null` removes the dedicated model.
    SetModel {
        schema_version: i64,
        expected_revision: i64,
        /// Required key: forgetting it must not remove the model.
        #[serde(deserialize_with = "explicit")]
        model: Option<DedicatedModel>,
    },
    /// `status` is `accepted`, `refused` or `withdrawn`.
    Decide { schema_version: i64, expected_revision: i64, id: String, status: LessonStatus, lesson: String, reason: String },
}

fn explicit<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<DedicatedModel>, D::Error> {
    Option::deserialize(input)
}

/// A lesson joined to a sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lesson {
    pub id: String,
    pub text: String,
    pub language: String,
    /// True when a refusal code matches; otherwise only the mechanism does.
    pub same_code: bool,
    pub decided_at: String,
    /// Version on which the lesson was observed.
    pub build: String,
}

/// Two counts any reader may see; the texts stay behind the settings right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LearningCounts {
    pub pending: usize,
    pub accepted: usize,
}

/// Counts for the administrator, computed from the entries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Insight {
    pub useful: usize,
    pub wrong: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Insights {
    pub pending: usize,
    pub accepted: usize,
    /// Accepted lessons whose codes no longer exist: not used until reviewed.
    pub outdated: Vec<String>,
    pub by_mechanism: BTreeMap<String, Insight>,
    /// `engine` stands for sheets rated without any AI answer.
    pub by_model: BTreeMap<String, Insight>,
}

/// Refusal with a stable code; the refused text is never copied.
#[derive(Debug, PartialEq, Eq)]
pub struct KnowledgeError {
    code: &'static str,
}
impl KnowledgeError {
    /// Stable code, safe to display.
    pub fn code(&self) -> &'static str {
        self.code
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn encoding() -> Self {
        Self { code: "observer-knowledge-encoding" }
    }
}
impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)
    }
}
impl Error for KnowledgeError {}
fn need(ok: bool, code: &'static str) -> Result<(), KnowledgeError> {
    if ok { Ok(()) } else { Err(KnowledgeError { code }) }
}
/// Bounded text without control characters other than line breaks.
fn text(value: &str, max: usize) -> Result<String, KnowledgeError> {
    let value = value.trim();
    need(value.chars().count() <= max && !value.chars().any(|c| c.is_control() && c != '\n'), "observer-text-invalid")?;
    Ok(value.to_owned())
}

/// A reader's rating before it is recorded.
#[derive(Clone, Debug)]
pub struct NewFeedback {
    pub event_id: String,
    pub at: String,
    pub by: String,
    pub rating: Rating,
    pub model: Option<String>,
    pub language: String,
    pub question: String,
    pub answer: String,
    pub comment: String,
    pub lesson: String,
}

impl Situation {
    /// Facts of the rated sheet; never supplied by the browser.
    pub fn of(sheet: &Sheet, build: &str) -> Self {
        Self {
            subject: sheet.subject, mechanism: sheet.mechanism.map(|f| f.id.clone()),
            codes: sheet.codes.iter().map(|c| c.code.clone()).collect(), verdict: sheet.verdict, build: build.to_owned(),
        }
    }
}

impl Knowledge {
    /// Decode a saved document; an absent one is empty, a damaged one refuses.
    pub fn parse(raw: Option<&[u8]>) -> Result<Self, KnowledgeError> {
        let Some(raw) = raw else { return Ok(Self::default()) };
        let saved: Self = serde_json::from_slice(raw).map_err(|_| KnowledgeError { code: "observer-knowledge-invalid" })?;
        need(saved.schema_version == 1 && saved.revision >= 0, "observer-knowledge-invalid")?;
        Ok(saved)
    }

    /// Add a rating. The same gesture is recorded once. A rating without a
    /// lesson counts in the statistics and asks nothing of the administrator.
    pub fn record(&mut self, situation: Situation, new: NewFeedback) -> Result<(), KnowledgeError> {
        need(!new.event_id.is_empty(), "observer-text-invalid")?;
        if self.feedback.iter().any(|f| f.event_id == new.event_id) {
            return Ok(());
        }
        let lesson = text(&new.lesson, MAX_TEXT)?;
        let model = new.model.map(|m| text(&m, 200)).transpose()?;
        self.feedback.push(Feedback {
            id: format!("L{}", self.feedback.len() + 1), event_id: new.event_id, at: new.at, by: new.by, situation, rating: new.rating,
            model, language: new.language, question: text(&new.question, MAX_TEXT)?, answer: text(&new.answer, MAX_ANSWER)?, comment: text(&new.comment, MAX_TEXT)?, lesson,
            status: LessonStatus::Pending, decided_by: String::new(), decided_at: String::new(), reason: String::new(),
        });
        self.revision += 1;
        Ok(())
    }

    /// Apply one administrator action on the revision it was prepared on.
    ///
    /// A pending entry may be accepted or refused, an accepted one withdrawn or
    /// reworded; a decision needs a reason, and an accepted lesson needs a text.
    pub fn apply(&mut self, change: Change, by: &str, at: &str) -> Result<(), KnowledgeError> {
        let (Change::SetModel { schema_version, expected_revision, .. } | Change::Decide { schema_version, expected_revision, .. }) = &change;
        need(*schema_version == 1, "observer-change-invalid")?;
        need(*expected_revision == self.revision, "observer-knowledge-revision-conflict")?;
        match change {
            Change::SetModel { model, .. } => {
                let word = |v: &str| !v.trim().is_empty() && v.len() <= 200 && !v.chars().any(|c| c.is_control() || c.is_whitespace());
                need(model.as_ref().is_none_or(|m| m.connection.starts_with("api-") && word(&m.connection) && m.model.as_deref().is_none_or(word)), "observer-model-invalid")?;
                self.model = model;
            }
            Change::Decide { id, status, lesson, reason, .. } => {
                let (lesson, reason) = (text(&lesson, MAX_TEXT)?, text(&reason, MAX_TEXT)?);
                need(!reason.is_empty(), "observer-decision-reason-required")?;
                let entry = self.feedback.iter_mut().find(|f| f.id == id).ok_or(KnowledgeError { code: "observer-feedback-unknown" })?;
                use LessonStatus as S;
                need(matches!((entry.status, status), (S::Pending, S::Accepted | S::Refused) | (S::Accepted, S::Accepted | S::Withdrawn)), "observer-decision-invalid")?;
                if status == S::Accepted {
                    need(!lesson.is_empty(), "observer-lesson-required")?;
                    entry.lesson = lesson;
                }
                (entry.status, entry.reason, entry.decided_by, entry.decided_at) = (status, reason, by.to_owned(), at.to_owned());
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Accepted lessons close to a sheet: same refusal code first, then same
    /// mechanism with the same verdict, newest first. An outdated one is left out.
    pub fn lessons(&self, sheet: &Sheet) -> Vec<Lesson> {
        let mechanism = sheet.mechanism.map(|f| f.id.as_str());
        let mut found: Vec<_> = self
            .feedback
            .iter()
            .filter(|f| f.status == LessonStatus::Accepted && !outdated(f))
            .filter_map(|f| {
                let same_code = f.situation.codes.iter().any(|code| sheet.codes.iter().any(|c| &c.code == code));
                // A lesson about one refusal code says nothing about another.
                let same_case = f.situation.codes.is_empty() && mechanism.is_some() && f.situation.mechanism.as_deref() == mechanism && f.situation.verdict == sheet.verdict;
                (same_code || same_case).then(|| Lesson {
                    id: f.id.clone(), text: f.lesson.clone(), language: f.language.clone(), same_code, decided_at: f.decided_at.clone(), build: f.situation.build.clone(),
                })
            })
            .collect();
        found.reverse();
        found.sort_by_key(|l| !l.same_code);
        found.truncate(MAX_LESSONS);
        found
    }

    /// Figures for the administrator.
    pub fn insights(&self) -> Insights {
        let mut out = Insights::default();
        for f in &self.feedback {
            match f.status {
                LessonStatus::Pending if !f.lesson.is_empty() || f.rating == Rating::Wrong => out.pending += 1,
                LessonStatus::Accepted => {
                    out.accepted += 1;
                    if outdated(f) {
                        out.outdated.push(f.id.clone());
                    }
                }
                _ => {}
            }
            let model = f.model.clone().unwrap_or_else(|| "engine".into());
            let mechanism = f.situation.mechanism.clone().unwrap_or_else(|| "none".into());
            for count in [out.by_model.entry(model).or_default(), out.by_mechanism.entry(mechanism).or_default()] {
                match f.rating {
                    Rating::Useful => count.useful += 1,
                    Rating::Wrong => count.wrong += 1,
                }
            }
        }
        out
    }
}

/// A lesson tied to codes that this version no longer contains.
fn outdated(f: &Feedback) -> bool {
    !f.situation.codes.is_empty() && !f.situation.codes.iter().any(|c| known_codes().contains_key(c.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{diagnose, Observation, TaskFacts};

    const CODE: &str = "agent-execution-context-stale";
    fn sheet(blocker: &str) -> Sheet {
        let task = TaskFacts { id: "T".into(), status: "blocked".into(), blocker: blocker.into(), ..Default::default() };
        diagnose(&Observation { work: "w".into(), tasks: vec![task], ..Default::default() }, None, &[]).unwrap().sheets.remove(1)
    }
    fn rate(k: &mut Knowledge, sheet: &Sheet, event: &str, rating: Rating, lesson: &str) {
        let new = NewFeedback { event_id: event.into(), at: "t".into(), by: "u".into(), rating, model: None, language: "fr".into(),
            question: String::new(), answer: String::new(), comment: String::new(), lesson: lesson.into() };
        k.record(Situation::of(sheet, "v1"), new).unwrap();
    }
    fn decide(k: &mut Knowledge, id: &str, status: LessonStatus, lesson: &str) -> Result<(), &'static str> {
        let change = Change::Decide { schema_version: 1, expected_revision: k.revision, id: id.into(), status, lesson: lesson.into(), reason: "relu".into() };
        k.apply(change, "admin", "t2").map_err(|e| e.code())
    }

    /// The loop: proposed, invisible, accepted, used, withdrawn, unused.
    #[test]
    fn a_lesson_is_used_only_while_an_administrator_accepts_it() {
        let (mut k, s) = (Knowledge::default(), sheet(CODE));
        rate(&mut k, &s, "e1", Rating::Wrong, "Relancer après synchronisation.");
        assert!(k.lessons(&s).is_empty());
        decide(&mut k, "L1", LessonStatus::Accepted, "Relire la tâche, puis relancer.").unwrap();
        let used = k.lessons(&s);
        assert_eq!((used[0].text.as_str(), used[0].same_code), ("Relire la tâche, puis relancer.", true));
        // Same mechanism, other code: the lesson does not apply.
        assert!(k.lessons(&sheet("agent-storage-busy")).is_empty());
        decide(&mut k, "L1", LessonStatus::Withdrawn, "").unwrap();
        assert!(k.lessons(&s).is_empty());
        assert_eq!(k.feedback[0].lesson, "Relire la tâche, puis relancer.", "history is kept");
        let saved = serde_json::to_vec(&k).unwrap();
        assert_eq!(Knowledge::parse(Some(&saved)).unwrap(), k);
    }

    #[test]
    fn decisions_are_refused_without_change() {
        let (mut k, s) = (Knowledge::default(), sheet(CODE));
        rate(&mut k, &s, "e1", Rating::Wrong, "x");
        let before = k.clone();
        assert_eq!(decide(&mut k, "L9", LessonStatus::Accepted, "x"), Err("observer-feedback-unknown"));
        assert_eq!(decide(&mut k, "L1", LessonStatus::Accepted, " "), Err("observer-lesson-required"));
        assert_eq!(decide(&mut k, "L1", LessonStatus::Withdrawn, "x"), Err("observer-decision-invalid"));
        let stale = Change::Decide { schema_version: 1, expected_revision: 0, id: "L1".into(), status: LessonStatus::Refused, lesson: String::new(), reason: "r".into() };
        assert_eq!(k.apply(stale, "a", "t").unwrap_err().code(), "observer-knowledge-revision-conflict");
        assert_eq!(k, before);
        decide(&mut k, "L1", LessonStatus::Refused, "").unwrap();
        assert_eq!(decide(&mut k, "L1", LessonStatus::Accepted, "x"), Err("observer-decision-invalid"));
    }

    #[test]
    fn one_gesture_is_recorded_once_and_counts_by_model_and_mechanism() {
        let (mut k, s) = (Knowledge::default(), sheet(CODE));
        rate(&mut k, &s, "e1", Rating::Useful, "");
        rate(&mut k, &s, "e1", Rating::Wrong, "");
        rate(&mut k, &s, "e2", Rating::Wrong, "");
        assert_eq!((k.feedback.len(), k.revision), (2, 2));
        let i = k.insights();
        assert_eq!((i.by_model["engine"].clone(), i.by_mechanism["agent"].clone()), (Insight { useful: 1, wrong: 1 }, Insight { useful: 1, wrong: 1 }));
        assert_eq!(i.pending, 1, "a plain useful rating asks nothing");
    }

    #[test]
    fn a_lesson_about_a_removed_code_is_flagged_and_unused() {
        let (mut k, s) = (Knowledge::default(), sheet(CODE));
        rate(&mut k, &s, "e1", Rating::Wrong, "x");
        decide(&mut k, "L1", LessonStatus::Accepted, "x").unwrap();
        k.feedback[0].situation.codes = vec!["code-removed-from-swarm".into()];
        assert_eq!(k.insights().outdated, ["L1"]);
        assert!(k.lessons(&s).is_empty());
    }

    #[test]
    fn dedicated_model_is_set_replaced_and_removed() {
        let mut k = Knowledge::default();
        let mut set = |connection: &str, model: Option<&str>| {
            let model = Some(DedicatedModel { connection: connection.into(), model: model.map(str::to_owned) });
            k.apply(Change::SetModel { schema_version: 1, expected_revision: k.revision, model }, "a", "t").map_err(|e| e.code())
        };
        assert_eq!(set("api-local", Some("kiosk-model")), Ok(()));
        assert_eq!(set("codex", None), Err("observer-model-invalid"));
        assert_eq!(set("api-local", Some("a b")), Err("observer-model-invalid"));
        assert_eq!(k.model.as_ref().unwrap().model.as_deref(), Some("kiosk-model"));
        k.apply(Change::SetModel { schema_version: 1, expected_revision: 1, model: None }, "a", "t").unwrap();
        assert_eq!(k.model, None);
        let decode = |raw: &str| serde_json::from_str::<Change>(raw);
        assert!(decode(r#"{"action":"set_model","schema_version":1,"expected_revision":0,"model":null}"#).is_ok());
        assert!(decode(r#"{"action":"set_model","schema_version":1,"expected_revision":0}"#).is_err());
        assert!(decode(r#"{"action":"set_model","schema_version":1,"expected_revision":0,"model":null,"x":1}"#).is_err());
    }

    #[test]
    fn a_damaged_document_is_not_an_empty_one() {
        assert_eq!(Knowledge::parse(None).unwrap(), Knowledge::default());
        assert_eq!(Knowledge::parse(Some(b"{}")).unwrap_err().code(), "observer-knowledge-invalid");
    }
}
