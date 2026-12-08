//! Import of a signed definition package into this Root as a validated
//! preparation, by replaying the existing public preparation commands.
//!
//! Nothing here writes preparation storage directly: every effect goes through
//! `preparation_command`, so this Root's method catalogue, editing and plan
//! policies, revision checks, receipts and reader frontier all apply. An
//! imported preparation is a ready plan only. It is not converted to missions,
//! not released, and no provider is called.
use super::{RootStore, RootStoreError};
use crate::{DefinitionPackageError, Preparation, WorkEnvironment};
use std::{error::Error, fmt};

/// Why an import stopped. `step` names the replayed command that failed.
#[derive(Debug)]
pub enum DefinitionImportError {
    /// The package bytes did not open; nothing was read from or written to the Root.
    Package(DefinitionPackageError),
    /// This Root cannot honour the package; nothing was written.
    Refused(&'static str),
    /// A replayed command failed. Commands that succeeded before it stay
    /// recorded; the original typed cause is retained.
    Preparation { step: &'static str, cause: Box<RootStoreError> },
}
impl DefinitionImportError {
    /// Stable content-free code of the first failure.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Package(e) => e.code(),
            Self::Refused(code) => code,
            Self::Preparation { cause, .. } => cause.code(),
        }
    }
    /// Replayed command at which the import stopped, when one had started.
    pub fn step(&self) -> Option<&'static str> {
        match self {
            Self::Preparation { step, .. } => Some(step),
            _ => None,
        }
    }
}
impl fmt::Display for DefinitionImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl Error for DefinitionImportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Package(e) => Some(e),
            Self::Refused(_) => None,
            Self::Preparation { cause, .. } => Some(cause.as_ref()),
        }
    }
}

impl RootStore {
    /// Import `raw` against the publication key saved in this Root's settings.
    ///
    /// The operator choice is the `definition_publication_public_key` setting
    /// (Admin, settings journal). It is read once at the start of this call:
    /// absent or empty refuses `definition-package-key-not-configured` before
    /// the package is decoded, and an invalid saved value returns the settings
    /// refusal under the step `settings`. There is no fallback key and no key
    /// argument. Everything else is [`Self::import_definition_package`].
    /// A key change saved after this read does not affect the call in flight.
    pub fn import_pinned_definition_package<W: WorkEnvironment>(
        &self,
        raw: &[u8],
        max_bytes: usize,
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<Preparation, DefinitionImportError> {
        let failed = |cause| DefinitionImportError::Preparation { step: "settings", cause: Box::new(cause) };
        let pinned = self
            .settings()
            .map_err(failed)?
            .values
            .definition_publication_key()
            .map_err(|e| failed(RootStoreError::Settings(e)))?
            .ok_or(DefinitionImportError::Refused("definition-package-key-not-configured"))?;
        self.import_definition_package(raw, &pinned, max_bytes, environment, reader_token)
    }

    /// Open `raw` against `pinned_public_key`, then record its need, brief and
    /// plan in this Root as a preparation and validate the plan here.
    ///
    /// Order and effects:
    /// 1. The package is opened with this build's settings schema and the
    ///    caller's `max_bytes`; any refusal returns before the Root is read.
    /// 2. The package method must be available in this Root's catalogue with
    ///    the same source digest, else `definition-package-method-mismatch`
    ///    with nothing written.
    /// 3. Five public commands are replayed in order: `create`, `save` brief,
    ///    `adopt-brief`, `save` plan, `validate-plan`. Their event identifiers
    ///    derive from the package digest, so importing the same bytes again
    ///    replays the recorded receipts and returns the same preparation
    ///    without a new row.
    ///
    /// The sequence is not one transaction. If a command fails, for example
    /// because this Root's plan policy refuses the plan, the commands before it
    /// stay recorded as a draft preparation without verdict; the error names
    /// the step and keeps the original cause. Importing again resumes from the
    /// recorded receipts and fails at the same step while the cause remains.
    ///
    /// `reader_token` is forwarded unchanged to each command. Success returns
    /// a ready plan only: no Work is bound, no mission is created or released,
    /// no organization is configured and no provider is called. Pinning the
    /// key, authorizing the operator and refusing a withdrawn package remain
    /// the caller's responsibility.
    pub fn import_definition_package<W: WorkEnvironment>(
        &self,
        raw: &[u8],
        pinned_public_key: &crate::DefinitionVerifyingKey,
        max_bytes: usize,
        environment: &mut W,
        reader_token: Option<&str>,
    ) -> Result<Preparation, DefinitionImportError> {
        let body = crate::open_definition_package(
            raw,
            pinned_public_key,
            crate::engine_settings_schema_max(),
            max_bytes,
        )
        .map_err(DefinitionImportError::Package)?;
        let methods = self.preparation_methods().map_err(|cause| DefinitionImportError::Preparation {
            step: "methods",
            cause: Box::new(cause),
        })?;
        if !methods
            .value
            .iter()
            .any(|m| m.id == body.method && m.available && m.sha256 == body.method_sha256)
        {
            return Err(DefinitionImportError::Refused("definition-package-method-mismatch"));
        }
        // 96 bits of the package digest: distinct packages get distinct events.
        let digest = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(raw));
        let tag = &digest[..24];
        let mut run = |step: &'static str, suffix: &str, mut value: serde_json::Value| {
            value["version"] = 1.into();
            value["event_id"] = format!("defpkg-{tag}-{suffix}").into();
            let request = serde_json::to_vec(&value).map_err(|_| DefinitionImportError::Refused("definition-package-encoding"))?;
            self.preparation_command(&request, environment, reader_token)
                .map(|observed| observed.value)
                .map_err(|cause| DefinitionImportError::Preparation { step, cause: Box::new(cause) })
        };
        let mut p = run("create", "create", serde_json::json!({
            "action": "create", "expected_revision": 0,
            "title": body.title, "method": body.method, "text": body.need,
        }))?;
        p = run("save-brief", "brief", serde_json::json!({
            "action": "save", "preparation_id": p.id, "expected_revision": p.revision,
            "document": "brief", "text": body.brief,
        }))?;
        p = run("adopt-brief", "adopt", serde_json::json!({
            "action": "adopt-brief", "preparation_id": p.id, "expected_revision": p.revision,
            "sha256": body.brief_sha256,
        }))?;
        p = run("save-plan", "plan", serde_json::json!({
            "action": "save", "preparation_id": p.id, "expected_revision": p.revision,
            "document": "plan", "text": body.plan,
        }))?;
        p = run("validate-plan", "valid", serde_json::json!({
            "action": "validate-plan", "preparation_id": p.id, "expected_revision": p.revision,
            "sha256": body.plan_sha256,
        }))?;
        // The replayed receipts must describe exactly what was signed.
        let bound = p.verdict.as_deref().is_some_and(|v| {
            v.plan_hash == body.plan_sha256
                && v.brief_hash == body.brief_sha256
                && v.method_hash == body.method_sha256
        });
        if !bound {
            return Err(DefinitionImportError::Refused("definition-package-import-mismatch"));
        }
        Ok(p)
    }
}
