//! Diagnostic output for caller-authorized tool adapters.

use std::{fmt, io};

/// I/O failures from the two independent diagnostic outputs. A failed
/// output may contain a partial message. Neither field describes the tool effect.
#[must_use]
pub struct ToolWriteDiagnosticErrors {
    pub journal: Option<io::Error>,
    pub console: Option<io::Error>,
}

/// Write one safe operator message to independent authorized outputs.
/// The caller supplies a fixed header and a display value that contains
/// no sensitive details. Every write and flush error is returned separately.
pub(crate) fn write_tool_diagnostics(
    header: &'static str,
    message: impl fmt::Display,
    journal: &mut impl io::Write,
    console: &mut impl io::Write,
) -> ToolWriteDiagnosticErrors {
    let journal = writeln!(journal, "{header}: {message}")
        .and_then(|()| journal.flush())
        .err();
    let console = writeln!(console, "{message}")
        .and_then(|()| console.flush())
        .err();
    ToolWriteDiagnosticErrors { journal, console }
}
