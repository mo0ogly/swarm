//! Pure validation command for Swarm's operator-authorized task controls.

#![forbid(unsafe_code)]

mod candidate;
#[cfg(target_os = "linux")]
mod endorsement;

use std::fs::File;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::ExitCode;
use wasmparser::{Encoding, Parser, Payload};
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

const MAX_MODULE_BYTES: u64 = 65_536;

#[derive(Debug, PartialEq, Eq)]
enum Failure {
    Arguments,
    InputFile,
    ModuleTooLarge,
    InvalidModule,
    ModuleSignature,
    UnsupportedProfile,
    UnsupportedProfileImports,
    UnsupportedProfileMemory,
    Engine,
    Execution,
    FuelExhausted,
    EpochDeadline,
    InvalidVerdict,
    InvalidCandidate,
    Output,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.code())
    }
}

impl std::error::Error for Failure {}

impl Failure {
    /// Classify a Wasmtime guest call failure without exposing guest error text.
    /// Fuel and host interruption retain their own codes. All other traps and
    /// unknown errors use the generic execution diagnostic.
    fn from_guest_trap(error: wasmtime::Error) -> Self {
        match error.downcast_ref::<wasmtime::Trap>() {
            Some(wasmtime::Trap::OutOfFuel) => Self::FuelExhausted,
            Some(wasmtime::Trap::Interrupt) => Self::EpochDeadline,
            _ => Self::Execution,
        }
    }

    /// Return one fixed operator diagnostic for a rejected submission ABI.
    /// No guest-provided import name, memory detail or source path is rendered.
    fn capability_code(&self) -> Option<&'static str> {
        match self {
            Self::UnsupportedProfileImports => Some("wasm-control-profile-imports"),
            Self::UnsupportedProfileMemory => Some("wasm-control-profile-memory"),
            _ => None,
        }
    }

    /// Return a stable diagnostic without printing module bytes or a private path.
    fn code(&self) -> &'static str {
        match self {
            Self::Arguments => "wasm-control-arguments",
            Self::InputFile => "wasm-control-input-file",
            Self::ModuleTooLarge => "wasm-control-module-too-large",
            Self::InvalidModule => "wasm-control-invalid-module",
            Self::ModuleSignature => "wasm-control-module-signature",
            Self::UnsupportedProfile
            | Self::UnsupportedProfileImports
            | Self::UnsupportedProfileMemory => "wasm-control-unsupported-profile",
            Self::Engine => "wasm-control-engine",
            Self::Execution => "wasm-control-execution",
            Self::FuelExhausted => "wasm-control-fuel-exhausted",
            Self::EpochDeadline => "wasm-control-epoch-deadline",
            Self::InvalidVerdict => "wasm-control-invalid-verdict",
            Self::InvalidCandidate => "wasm-control-invalid-candidate",
            Self::Output => "wasm-control-output",
        }
    }
}

/// Open for inspection without waiting for a FIFO writer on Linux. Verify
/// the opened descriptor at the caller before attempting a read.
fn open_input(path: &Path) -> io::Result<File> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    opts.open(path)
}

/// Read bounded bytes from one opened regular file. A failed read produces no verdict.
fn load(path: &Path) -> Result<Vec<u8>, Failure> {
    let file = open_input(path).map_err(|_| Failure::InputFile)?;
    if !file.metadata().map_err(|_| Failure::InputFile)?.is_file() {
        return Err(Failure::InputFile);
    }
    let mut bytes = Vec::new();
    file.take(MAX_MODULE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::InputFile)?;
    if bytes.len() as u64 > MAX_MODULE_BYTES {
        return Err(Failure::ModuleTooLarge);
    }
    Ok(bytes)
}

#[derive(Clone, Copy)]
enum Profile {
    Scalar,
    Candidate,
    Submit,
    Metered,
    SignedMetered,
}

/// Match the complete closed submission ABI. The metered profile adds
/// only a fuel counter. Duplicate or unexpected imports and non-private
/// wasm32 memory are refused before instantiation.
fn check_submission_imports(module: &Module, metered: bool) -> Result<(), Failure> {
    use wasmtime::{ExternType, ValType};
    let (mut submit, mut fuel) = (false, false);
    for import in module.imports() {
        let ExternType::Func(signature) = import.ty() else {
            return Err(Failure::UnsupportedProfileImports);
        };
        match (import.module(), import.name()) {
            ("swarm", "submit")
                if !submit
                    && signature.params().len() == 2
                    && signature.params().all(|ty| matches!(ty, ValType::I32))
                    && signature.results().len() == 0 =>
            {
                submit = true;
            }
            ("swarm", "fuel_used")
                if metered
                    && !fuel
                    && signature.params().len() == 0
                    && signature.results().len() == 1
                    && matches!(signature.results().next(), Some(ValType::I64)) =>
            {
                fuel = true;
            }
            _ => return Err(Failure::UnsupportedProfileImports),
        }
    }
    if !submit || fuel != metered {
        return Err(Failure::UnsupportedProfileImports);
    }
    if !matches!(module.get_export("memory"), Some(ExternType::Memory(memory))
        if !memory.is_64() && !memory.is_shared())
    {
        return Err(Failure::UnsupportedProfileMemory);
    }
    Ok(())
}

/// Validate the core Wasm sections and exact export names for the chosen ABI.
/// Compile the checked bytes with fuel enabled. The submission profile
/// admits a private 32-bit memory and its exact typed import set.
/// Compilation failures produce a profile or module diagnostic without exposing
/// guest bytes. The caller owns the process deadline and Store configuration.
fn compile(
    bytes: &[u8],
    profile: Profile,
    epoch_enabled: bool,
) -> Result<(Engine, Module), Failure> {
    let (memories, max_imports, exports): (u32, u32, &[&str]) = match profile {
        Profile::Scalar => (0, 0, &["check"]),
        Profile::Candidate => (1, 0, &["memory", "candidate_len"]),
        Profile::Submit => (1, 1, &["memory", "run"]),
        Profile::Metered | Profile::SignedMetered => (1, 2, &["memory", "run"]),
    };
    for section in Parser::new(0).parse_all(bytes) {
        match section.map_err(|_| Failure::InvalidModule)? {
            Payload::Version {
                encoding: Encoding::Component,
                ..
            }
            | Payload::StartSection { .. } => return Err(Failure::UnsupportedProfile),
            Payload::ImportSection(section) if section.count() > max_imports => {
                return Err(Failure::UnsupportedProfile);
            }
            Payload::MemorySection(section) if section.count() > memories => {
                return Err(Failure::UnsupportedProfile);
            }
            Payload::TableSection(section) if section.count() != 0 => {
                return Err(Failure::UnsupportedProfile);
            }
            _ => {}
        }
    }
    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(epoch_enabled);
    let engine = Engine::new(&config).map_err(|_| Failure::Engine)?;
    let module = Module::from_binary(&engine, bytes).map_err(|_| Failure::InvalidModule)?;
    if matches!(
        profile,
        Profile::Submit | Profile::Metered | Profile::SignedMetered
    ) {
        check_submission_imports(
            &module,
            matches!(profile, Profile::Metered | Profile::SignedMetered),
        )?;
    }
    if module.exports().len() != exports.len()
        || module
            .exports()
            .any(|export| !exports.contains(&export.name()))
    {
        return Err(Failure::UnsupportedProfile);
    }
    Ok((engine, module))
}

/// Invoke the closed scalar ABI in a fresh fuel-limited store. The calling protocol
/// interprets the exit value. Fuel exhaustion is reported separately from other
/// guest traps. A failure cannot produce a verdict or a candidate.
fn invoke(bytes: &[u8], input: i32, fuel: u64) -> Result<i32, Failure> {
    let (engine, module) = compile(bytes, Profile::Scalar, false)?;
    let limits = StoreLimitsBuilder::new().memories(0).tables(0).build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|limits: &mut StoreLimits| limits);
    store.set_fuel(fuel).map_err(|_| Failure::Engine)?;
    let instance = Instance::new(&mut store, &module, &[]).map_err(|_| Failure::Execution)?;
    let predicate = instance
        .get_typed_func::<i32, i32>(&mut store, "check")
        .map_err(|_| Failure::UnsupportedProfile)?;
    predicate
        .call(&mut store, input)
        .map_err(Failure::from_guest_trap)
}

/// Preserve the original binary control ABI: only 0 and 1 are valid.
fn check(bytes: &[u8], input: i32, fuel: u64) -> Result<bool, Failure> {
    match invoke(bytes, input, fuel)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Failure::InvalidVerdict),
    }
}

/// Decode the operator's path, scalar input and positive fuel budget and run once.
fn run() -> Result<bool, Failure> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or(Failure::Arguments)?;
    let input = args
        .next()
        .and_then(|raw| raw.to_str()?.parse().ok())
        .ok_or(Failure::Arguments)?;
    let fuel = args
        .next()
        .and_then(|raw| raw.to_str()?.parse().ok())
        .ok_or(Failure::Arguments)?;
    if fuel == 0 || args.next().is_some() {
        return Err(Failure::Arguments);
    }
    check(&load(Path::new(&path))?, input, fuel)
}

/// Emit one safe diagnostic line on stderr without replacing the verdict.
/// A failed write or flush is ignored deliberately because stderr cannot
/// report its own failure. This does not write to stdout or retry validation.
fn write_diagnostic(message: std::fmt::Arguments<'_>) {
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "{message}").and_then(|()| stderr.flush());
}

/// Write a public diagnostic for the opt-in signed command to stderr using
/// fixed labels and codes supplied by the caller.
fn signed_diagnostic(level: &str, phase: &str, result: &str, code: Option<&str>) {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok());
    let event = serde_json::json!({
        "schema_version": 1,
        "at_unix_ms": at,
        "level": level,
        "component": "swarm-wasm-validation",
        "family": "module-identity",
        "operation": "candidate-signed-metered-v1",
        "phase": phase,
        "result": result,
        "code": code,
    });
    write_diagnostic(format_args!("{event}"));
}

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if std::env::args_os().len() != 4
        && std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("endorse-review-v1"))
    {
        return endorsement::command();
    }
    let command = std::env::args_os().nth(1);
    let scalar = std::env::args_os().len() == 4;
    let diagnostics = !scalar
        && command.as_deref()
            == Some(std::ffi::OsStr::new(
                "candidate-signed-metered-v1-diagnostics",
            ));
    if diagnostics {
        signed_diagnostic("info", "start", "started", None);
    }
    let verdict = if scalar {
        run()
    } else if command.as_deref() == Some(std::ffi::OsStr::new("candidate-v1")) {
        candidate::run(Profile::Candidate, false)
    } else if command.as_deref() == Some(std::ffi::OsStr::new("candidate-submit-v1")) {
        candidate::run(Profile::Submit, false)
    } else if command.as_deref() == Some(std::ffi::OsStr::new("candidate-metered-v1")) {
        candidate::run(Profile::Metered, false)
    } else if diagnostics
        || command.as_deref() == Some(std::ffi::OsStr::new("candidate-signed-metered-v1"))
    {
        candidate::run(Profile::SignedMetered, diagnostics)
    } else {
        run()
    };
    let result = verdict.and_then(|passed| {
        if passed {
            let mut output = io::stdout().lock();
            writeln!(output, "WASM_CONTROL_PASS")
                .and_then(|_| output.flush())
                .map_err(|_| Failure::Output)?;
        }
        Ok(passed)
    });
    match result {
        Ok(true) => {
            if diagnostics {
                signed_diagnostic("info", "outcome", "passed", None);
            }
            ExitCode::SUCCESS
        }
        Ok(false) => {
            if diagnostics {
                signed_diagnostic("warn", "outcome", "refused", Some("wasm-control-refused"));
            } else {
                write_diagnostic(format_args!("wasm-control-refused"));
            }
            ExitCode::FAILURE
        }
        Err(failure) => {
            if diagnostics {
                let (level, result) = match failure {
                    Failure::Arguments | Failure::ModuleSignature => ("warn", "refused"),
                    _ => ("error", "failed"),
                };
                if let Some(code) = failure.capability_code() {
                    signed_diagnostic("warn", "capabilities", "refused", Some(code));
                }
                signed_diagnostic(level, "outcome", result, Some(failure.code()));
            } else {
                write_diagnostic(format_args!("{}", failure.code()));
            }
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predicate_accepts_and_refuses_distinct_inputs() {
        let bytes = wat::parse_str(
            r#"(module
            (func (export "check") (param i32) (result i32)
                local.get 0 i32.const 7 i32.eq))"#,
        )
        .unwrap();
        assert_eq!(check(&bytes, 7, 100), Ok(true));
        assert_eq!(check(&bytes, 8, 100), Ok(false));
    }

    #[test]
    fn guest_import_is_refused_as_unsupported() {
        let bytes = wat::parse_str(
            r#"(module
            (import "host" "f" (func))
            (func (export "check") (param i32) (result i32) i32.const 1))"#,
        )
        .unwrap();
        assert_eq!(check(&bytes, 7, 100), Err(Failure::UnsupportedProfile));
    }
}
