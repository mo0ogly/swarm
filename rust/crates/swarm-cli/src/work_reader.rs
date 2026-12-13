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
    let store = RootStore::open(std::path::Path::new(&a.root), false).map_err(root_error)?;
    let result = (|| {
        store.check_work_reader(work, token).map_err(root_error)?;
        let bytes = render(&store)?;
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
