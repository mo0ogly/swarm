//! What an agent's retained log says, without interpreting its prose.
//!
//! Log text comes from an agent or its tools. It is quoted as data and never
//! followed. Only exact refusal codes, repetitions and order are extracted.
use crate::mechanisms::codes_in;
use serde::Serialize;
use std::collections::BTreeMap;

/// One retained row, as recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogLine {
    pub seq: i64,
    pub at: String,
    pub kind: String,
    pub message: String,
}

/// A message seen several times, numbers ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RepeatedMessage {
    pub count: usize,
    pub last_seq: i64,
    /// Latest wording, shortened for display.
    pub message: String,
}

/// Findings over the rows supplied. `rows == 0` means nothing was retained or
/// supplied; it never means that the agent did nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LogFindings {
    pub rows: usize,
    pub by_kind: BTreeMap<String, usize>,
    pub first_at: String,
    pub last_at: String,
    /// Engine codes quoted in the rows, with the sequence of the latest one.
    pub codes: Vec<(&'static str, i64)>,
    pub repeated: Vec<RepeatedMessage>,
    /// Latest rows, and the latest row quoting each code, in order.
    pub excerpts: Vec<LogLine>,
}

/// Display choices, not execution limits: the full log stays one click away.
const LAST_ROWS: usize = 5;
const REPEATED_ROWS: usize = 3;
const EXCERPT_CHARS: usize = 400;

/// Shorten at a character boundary and drop control characters.
pub(crate) fn short(text: &str, limit: usize) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.trim();
    if clean.chars().count() <= limit {
        return clean.to_owned();
    }
    clean.chars().take(limit).chain(['…']).collect()
}

/// Same message whatever its numbers: attempts, sizes and times differ.
fn shape(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut digits = false;
    for c in message.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
        } else {
            digits = false;
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// Read rows given in ascending order.
pub fn read_logs(rows: &[LogLine]) -> LogFindings {
    let mut findings = LogFindings { rows: rows.len(), ..Default::default() };
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return findings };
    findings.first_at = first.at.clone();
    findings.last_at = last.at.clone();
    let mut codes: BTreeMap<&'static str, i64> = BTreeMap::new();
    let mut shapes: BTreeMap<(String, String), (usize, &LogLine)> = BTreeMap::new();
    for row in rows {
        *findings.by_kind.entry(row.kind.clone()).or_default() += 1;
        for code in codes_in(&row.message) {
            codes.insert(code, row.seq);
        }
        let seen = shapes.entry((row.kind.clone(), shape(&row.message))).or_insert((0, row));
        *seen = (seen.0 + 1, row);
    }
    // A looping agent repeats one refusal: its latest row is enough.
    let kept = rows.iter().enumerate().filter(|(index, row)| index + LAST_ROWS >= rows.len() || codes.values().any(|seq| *seq == row.seq));
    findings.excerpts = kept.map(|(_, row)| LogLine { message: short(&row.message, EXCERPT_CHARS), ..row.clone() }).collect();
    findings.codes = codes.into_iter().collect();
    findings.codes.sort_by_key(|(_, seq)| std::cmp::Reverse(*seq));
    let mut repeated: Vec<_> = shapes
        .into_values()
        .filter(|(count, row)| *count > 1 && !row.message.trim().is_empty())
        .map(|(count, row)| RepeatedMessage { count, last_seq: row.seq, message: short(&row.message, EXCERPT_CHARS) })
        .collect();
    repeated.sort_by_key(|r| std::cmp::Reverse((r.count, r.last_seq)));
    repeated.truncate(REPEATED_ROWS);
    findings.repeated = repeated;
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(seq: i64, kind: &str, message: &str) -> LogLine {
        LogLine { seq, at: format!("t{seq}"), kind: kind.into(), message: message.into() }
    }

    #[test]
    fn codes_repetitions_and_last_rows_are_reported() {
        let mut rows: Vec<_> = (1..=9).map(|n| row(n, "output", &format!("retry {n} failed"))).collect();
        rows.insert(1, row(100, "lifecycle", "refused: agent-execution-context-stale"));
        rows.push(row(101, "lifecycle", "done"));
        let f = read_logs(&rows);
        assert_eq!((f.rows, f.by_kind["output"], f.by_kind["lifecycle"]), (11, 9, 2));
        assert_eq!(f.codes, [("agent-execution-context-stale", 100)]);
        assert_eq!((f.repeated[0].count, f.repeated[0].message.as_str()), (9, "retry 9 failed"));
        assert_eq!(f.repeated.len(), 1);
        // The row with a code is kept although it is not among the latest.
        assert_eq!(f.excerpts.iter().map(|r| r.seq).collect::<Vec<_>>(), [100, 6, 7, 8, 9, 101]);
    }

    /// A refusal repeated all over the page keeps one excerpt, not the page.
    #[test]
    fn a_looping_refusal_keeps_a_short_sheet() {
        let mut rows: Vec<_> = (1..=2000).map(|seq| row(seq, "lifecycle", "refused: agent-storage-busy")).collect();
        rows.extend((2001..=2010).map(|seq| row(seq, "output", "x")));
        let found = read_logs(&rows);
        assert_eq!(found.excerpts.iter().map(|l| l.seq).collect::<Vec<_>>(), [2000, 2006, 2007, 2008, 2009, 2010]);
        assert_eq!(found.repeated[0].count, 2000);
    }

    #[test]
    fn an_empty_log_states_nothing() {
        let f = read_logs(&[]);
        assert_eq!(f, LogFindings::default());
    }

    #[test]
    fn untrusted_text_is_bounded_and_without_control_characters() {
        let f = read_logs(&[row(1, "output", &format!("\u{1b}[31m{}", "é".repeat(900)))]);
        let text = &f.excerpts[0].message;
        assert!(text.chars().count() <= EXCERPT_CHARS + 1 && text.ends_with('…') && !text.contains('\u{1b}'));
        assert!(f.repeated.is_empty());
    }
}
