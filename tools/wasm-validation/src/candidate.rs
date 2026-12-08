//! Per-attempt Wasmtime profiles for candidates with host-owned provenance.

mod signature;
mod submit;

use super::{Failure, Profile, compile, load};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use wasmtime::{Instance, Store, StoreLimits, StoreLimitsBuilder};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Attribution {
    attempt: String,
    label: String,
}

struct Policy {
    fuel: u64,
    memory_bytes: usize,
    output_bytes: usize,
    guest_deadline: Option<Duration>,
}

struct Attempt {
    attribution: Attribution,
    limits: StoreLimits,
    candidate: Option<Vec<u8>>,
}

/// Execute the candidate ABI in a fresh Store with host-supplied attribution.
/// The guest sees only the scalar input. The single memory and the bytes copied
/// out of it are bounded independently by the supplied policy. Every failure
/// drops the Store and its buffer before any candidate can reach the caller.
/// Fuel bounds guest execution. The enclosing process controls compilation and
/// total host resources.
fn invoke(
    bytes: &[u8],
    attribution: Attribution,
    input: i32,
    policy: &Policy,
) -> Result<Attempt, Failure> {
    let (engine, module) = compile(bytes, Profile::Candidate, policy.guest_deadline.is_some())?;
    let mut store = new_store(&engine, attribution, policy)?;
    let instance = Instance::new(&mut store, &module, &[]).map_err(|_| Failure::Execution)?;
    let produce = instance
        .get_typed_func::<i32, i32>(&mut store, "candidate_len")
        .map_err(|_| Failure::UnsupportedProfile)?;
    let memory = instance
        .get_memory(&mut store, "memory")
        .ok_or(Failure::UnsupportedProfile)?;
    let length = call_guest(&engine, policy.guest_deadline, || {
        produce.call(&mut store, input)
    })?;
    let length = usize::try_from(length).map_err(|_| Failure::InvalidCandidate)?;
    if length > policy.output_bytes || length > memory.data_size(&store) {
        return Err(Failure::InvalidCandidate);
    }

    let mut output = Vec::new();
    output
        .try_reserve_exact(length)
        .map_err(|_| Failure::Execution)?;
    output.resize(length, 0);
    memory
        .read(&store, 0, &mut output)
        .map_err(|_| Failure::Execution)?;
    store.data_mut().candidate = Some(output);
    Ok(store.into_data())
}

/// Configure the per-invocation Store and its memory, fuel and epoch limits.
fn new_store(
    engine: &wasmtime::Engine,
    attribution: Attribution,
    policy: &Policy,
) -> Result<Store<Attempt>, Failure> {
    let mut store = Store::new(
        engine,
        Attempt {
            attribution,
            limits: StoreLimitsBuilder::new()
                .memory_size(policy.memory_bytes)
                .instances(1)
                .memories(1)
                .tables(0)
                .build(),
            candidate: None,
        },
    );
    store.limiter(|attempt| &mut attempt.limits);
    store.set_fuel(policy.fuel).map_err(|_| Failure::Engine)?;
    if policy.guest_deadline.is_some() {
        store.set_epoch_deadline(1);
    }
    Ok(store)
}

/// Classify the actual guest trap without exposing private error text.
fn guest_failure(error: wasmtime::Error) -> Failure {
    if matches!(
        error.downcast_ref::<Failure>(),
        Some(Failure::InvalidCandidate)
    ) {
        return Failure::InvalidCandidate;
    }
    Failure::from_guest_trap(error)
}

/// Apply an optional host deadline to guest execution on its private Engine.
/// The timer ends on completion and is joined before the caller can publish a
/// candidate. A late successful return is refused even if the timer ran late.
fn call_guest<T>(
    engine: &wasmtime::Engine,
    budget: Option<Duration>,
    invoke: impl FnOnce() -> wasmtime::Result<T>,
) -> Result<T, Failure> {
    let Some(budget) = budget else {
        return invoke().map_err(guest_failure);
    };
    let deadline = Instant::now()
        .checked_add(budget)
        .ok_or(Failure::Arguments)?;
    std::thread::scope(|scope| {
        let (finished, timer) = mpsc::channel::<()>();
        let timer = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                if timer.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    == Err(RecvTimeoutError::Timeout)
                {
                    engine.increment_epoch();
                }
            })
            .map_err(|_| Failure::Engine)?;
        let result = invoke();
        let completed = Instant::now();
        drop(finished);
        timer.join().map_err(|_| Failure::Engine)?;
        let value = result.map_err(guest_failure)?;
        if completed >= deadline {
            return Err(Failure::EpochDeadline);
        }
        Ok(value)
    })
}

/// Run one operator-authorized candidate control. Reject an invalid request,
/// profile or execution with a stable diagnostic. Match the returned host
/// attribution and digest before reporting the boolean verdict. The argument
/// values come from the trusted control configuration, and are not an
/// authentication mechanism. No candidate bytes or labels enter stdout or
/// diagnostics. The explicit signed diagnostic command reports the signature
/// decision before handing the same accepted bytes to Wasmtime.
pub(super) fn run(profile: Profile, diagnostics: bool) -> Result<bool, Failure> {
    let mut args = std::env::args_os().skip(2);
    let path = args.next().ok_or(Failure::Arguments)?;
    let parse_text = |arg: std::ffi::OsString| arg.into_string().map_err(|_| Failure::Arguments);
    let signature_params = if matches!(profile, Profile::SignedMetered) {
        let key = args.next().ok_or(Failure::Arguments)?;
        let signature = args.next().ok_or(Failure::Arguments)?;
        Some((key, signature))
    } else {
        None
    };
    let attempt = parse_text(args.next().ok_or(Failure::Arguments)?)?;
    let label = parse_text(args.next().ok_or(Failure::Arguments)?)?;
    let input = args.next().ok_or(Failure::Arguments)?;
    let mut text = args.map(parse_text);
    let [fuel, memory, output, digest]: [String; 4] = text
        .by_ref()
        .take(4)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| Failure::Arguments)?;
    let guest_deadline = text
        .next()
        .transpose()?
        .map(|milliseconds| {
            let count = milliseconds
                .parse::<u64>()
                .map_err(|_| Failure::Arguments)?;
            if count == 0 {
                return Err(Failure::Arguments);
            }
            Ok(Duration::from_millis(count))
        })
        .transpose()?;
    if text.next().is_some() || attempt.is_empty() || label.is_empty() {
        return Err(Failure::Arguments);
    }
    let policy = Policy {
        fuel: fuel.parse().map_err(|_| Failure::Arguments)?,
        memory_bytes: memory.parse().map_err(|_| Failure::Arguments)?,
        output_bytes: output.parse().map_err(|_| Failure::Arguments)?,
        guest_deadline,
    };
    if policy.fuel == 0 || policy.memory_bytes == 0 {
        return Err(Failure::Arguments);
    }
    let expected = hex::decode(digest).map_err(|_| Failure::Arguments)?;
    let expected: [u8; 32] = expected.try_into().map_err(|_| Failure::Arguments)?;
    let attribution = Attribution { attempt, label };
    let scalar = if matches!(
        profile,
        Profile::Submit | Profile::Metered | Profile::SignedMetered
    ) {
        None
    } else {
        Some(
            parse_text(input.clone())?
                .parse()
                .map_err(|_| Failure::Arguments)?,
        )
    };
    let module = load(Path::new(&path))?;
    if let Some((key, signature)) = signature_params {
        let verified = signature::verify(&module, &key, &signature);
        if diagnostics {
            match &verified {
                Ok(()) => super::signed_diagnostic("info", "signature", "verified", None),
                Err(failure) => {
                    super::signed_diagnostic("warn", "signature", "refused", Some(failure.code()))
                }
            }
        }
        verified?;
    }
    let result = if let Some(value) = scalar {
        invoke(&module, attribution.clone(), value, &policy)?
    } else {
        submit::invoke(
            &module,
            attribution.clone(),
            Path::new(&input),
            &policy,
            profile,
        )?
    };
    let bytes = result
        .candidate
        .as_deref()
        .ok_or(Failure::InvalidCandidate)?;
    let observed: [u8; 32] = Sha256::digest(bytes).into();
    Ok(result.attribution == attribution && observed == expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODULE: &str = r#"(module
        (memory (export "memory") 1)
        (func (export "candidate_len") (param i32) (result i32)
            i32.const 0 local.get 0 i32.store8 i32.const 1))"#;

    fn attempt(label: &str) -> Attribution {
        Attribution {
            attempt: format!("fixture-{label}"),
            label: label.into(),
        }
    }

    fn policy() -> Policy {
        Policy {
            fuel: 100,
            memory_bytes: 65_536,
            output_bytes: 1,
            guest_deadline: None,
        }
    }

    #[test]
    fn concurrent_attempts_own_distinct_attributions_and_buffers() {
        let bytes = wat::parse_str(MODULE).unwrap();
        let (mut first, second) = std::thread::scope(|scope| {
            let first = scope.spawn(|| invoke(&bytes, attempt("first"), 7, &policy()).unwrap());
            let second = invoke(&bytes, attempt("second"), 8, &policy()).unwrap();
            (first.join().unwrap(), second)
        });
        assert_eq!(first.attribution, attempt("first"));
        assert_eq!(second.attribution, attempt("second"));
        assert_eq!(first.candidate.as_deref(), Some(&[7][..]));
        first.candidate.as_mut().unwrap()[0] = 9;
        assert_eq!(second.candidate.as_deref(), Some(&[8][..]));
    }

    /// A read-only second call must observe the initial guest data segment.
    #[test]
    fn second_invocation_starts_from_declared_initial_memory() {
        let bytes = wat::parse_str(
            r#"(module
                (memory (export "memory") 1)
                (data (i32.const 0) "\2a")
                (func (export "candidate_len") (param i32) (result i32)
                    local.get 0 if
                        i32.const 0 i32.const 99 i32.store8
                    end
                    i32.const 1))"#,
        )
        .unwrap();
        let first = invoke(&bytes, attempt("fresh-write"), 1, &policy()).unwrap();
        assert_eq!(first.attribution, attempt("fresh-write"));
        assert_eq!(first.candidate.as_deref(), Some(&[99][..]));

        let second = invoke(&bytes, attempt("fresh-read"), 0, &policy()).unwrap();
        assert_eq!(second.attribution, attempt("fresh-read"));
        assert_eq!(second.candidate.as_deref(), Some(&[42][..]));
        assert_eq!(first.candidate.as_deref(), Some(&[99][..]));
    }

    #[test]
    fn guest_profile_declines_capabilities_and_unexpected_resources() {
        let bytes = wat::parse_str(MODULE).unwrap();
        assert!(invoke(&bytes, attempt("nominal"), 7, &policy()).is_ok());
        for declaration in [
            r#"(import "fixture" "signal" (func))"#,
            "(table 1 funcref)",
            "(func $start) (start $start)",
        ] {
            let source = MODULE.replacen("(module", &format!("(module {declaration}"), 1);
            let bytes = wat::parse_str(source).unwrap();
            assert!(matches!(
                invoke(&bytes, attempt("profile"), 7, &policy()),
                Err(Failure::UnsupportedProfile)
            ));
        }
    }

    #[test]
    fn guest_and_host_bounds_decline_without_a_candidate() {
        let bytes = wat::parse_str(MODULE).unwrap();
        let run = |p| invoke(&bytes, attempt("bounds"), 7, &p);
        assert!(run(policy()).is_ok());
        assert!(matches!(
            run(Policy {
                memory_bytes: 1,
                ..policy()
            }),
            Err(Failure::Execution)
        ));
        assert!(matches!(
            run(Policy {
                fuel: 1,
                ..policy()
            }),
            Err(Failure::FuelExhausted)
        ));
        assert!(matches!(
            run(Policy {
                output_bytes: 0,
                ..policy()
            }),
            Err(Failure::InvalidCandidate)
        ));
        for length in [-1, 65_537] {
            let source = MODULE.replace("i32.const 1))", &format!("i32.const {length}))"));
            let bytes = wat::parse_str(source).unwrap();
            let limits = Policy {
                output_bytes: 65_537,
                ..policy()
            };
            assert!(matches!(
                invoke(&bytes, attempt("length"), 7, &limits),
                Err(Failure::InvalidCandidate)
            ));
        }
    }
}
