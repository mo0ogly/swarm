//! Shared release point for JSON and text Work views.
use super::{write_output, Arguments, CliError};
use std::io::Write;
use swarm_engine::{RootStore, RootStoreError};

/// Preserve both failures, including a failed unlock after partial output.
fn finish<T>(value: Result<T, CliError>, close: Result<(), RootStoreError>) -> Result<T, CliError> {
    match (value, close) {
        (result, Ok(())) => result,
        (Ok(_), Err(e)) => Err(CliError::Root(Box::new(e))),
        (Err(primary), Err(cleanup)) => Err(CliError::RootCleanup {
            primary: Box::new(primary),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Read a single Work on the opened Root. Validate current local authority
/// before projection and again under shared Trust reservation before emitting
/// any bytes. Close the store before output and hold only Trust through flush.
/// A slow sink may delay Trust changes. An output failure may follow bytes.
pub(super) fn serve(
    a: &Arguments,
    out: &mut dyn Write,
    work: &str,
    render: impl FnOnce(&RootStore) -> Result<Vec<u8>, CliError>,
) -> Result<u8, CliError> {
    serve_inner(a, out, work, false, |store, _| render(store))
}

/// Publish the authorized summary before encoding, then require a fresh
/// permit for stdout. Refusal after publication does not undo the file.
#[cfg(target_os = "linux")]
pub(super) fn resume(
    a: &Arguments,
    out: &mut dyn Write,
    work: &str,
    language: swarm_engine::WorkViewLanguage,
) -> Result<u8, CliError> {
    serve_inner(a, out, work, true, |store, token| {
        let view = store.resume_work_view(work, language, token)
            .map_err(|e| CliError::Root(Box::new(e)))?;
        if a.json {
            swarm_engine::encode_work_view(&view).map_err(CliError::View)
        } else {
            Ok(format!("{}\n", view.resume_markdown).into_bytes())
        }
    })
}

/// Open writable only for resume, which must check the reader internally
/// before rendering and publishing. All paths recheck before stdout and
/// retain primary and cleanup failures. No Work reservation survives render.
fn serve_inner(
    a: &Arguments,
    out: &mut dyn Write,
    work: &str,
    publish: bool,
    render: impl FnOnce(&RootStore, Option<&str>) -> Result<Vec<u8>, CliError>,
) -> Result<u8, CliError> {
    let root_error = |e| CliError::Root(Box::new(e));
    let raw = std::env::var("SWARM_TRUST_TOKEN");
    let token = match &raw {
        Ok(value) if !value.is_empty() => Some(value.as_str()),
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(root_error(RootStoreError::Refused(
                "work-reader-authentication-required",
            )))
        }
        _ => None,
    };
    let store = RootStore::open(std::path::Path::new(&a.root), publish).map_err(root_error)?;
    let result = (|| {
        if !publish {
            store.check_work_reader(work, token).map_err(root_error)?;
        }
        let bytes = render(&store, token)?;
        let permit = store.reserve_work_reader(work, token).map_err(root_error)?;
        Ok((bytes, permit))
    })();
    let closed = store.close();
    match result {
        Err(e) => finish(Err(e), closed),
        Ok((bytes, permit)) => {
            let sent = closed
                .map_err(root_error)
                .and_then(|()| write_output(out, &bytes));
            finish(sent, permit.close()).map(|()| 0)
        }
    }
}
