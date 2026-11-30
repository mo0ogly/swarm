//! Per-attempt Wasmtime profile for candidates with host-owned provenance.

use super::{Failure, Profile, compile, load};
use sha2::{Digest, Sha256};
use std::path::Path;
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
}

struct Attempt {
    attribution: Attribution,
    limits: StoreLimits,
    candidate: Vec<u8>,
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
    let (engine, module) = compile(bytes, Profile::Candidate)?;
    let mut store = Store::new(
        &engine,
        Attempt {
            attribution,
            limits: StoreLimitsBuilder::new()
                .memory_size(policy.memory_bytes)
                .instances(1)
                .memories(1)
                .tables(0)
                .build(),
            candidate: Vec::new(),
        },
    );
    store.limiter(|attempt| &mut attempt.limits);
    store.set_fuel(policy.fuel).map_err(|_| Failure::Engine)?;
    let instance = Instance::new(&mut store, &module, &[]).map_err(|_| Failure::Execution)?;
    let produce = instance
        .get_typed_func::<i32, i32>(&mut store, "candidate_len")
        .map_err(|_| Failure::UnsupportedProfile)?;
    let memory = instance
        .get_memory(&mut store, "memory")
        .ok_or(Failure::UnsupportedProfile)?;
    let length = produce
        .call(&mut store, input)
        .map_err(|_| Failure::Execution)?;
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
    store.data_mut().candidate = output;
    Ok(store.into_data())
}

/// Run one operator-authorized candidate control. Reject an invalid request,
/// profile or execution with a stable diagnostic. Match the returned host
/// attribution and digest before reporting the boolean verdict. The argument
/// values come from the trusted control configuration, and are not an
/// authentication mechanism. No candidate bytes or labels enter stdout.
pub(super) fn run() -> Result<bool, Failure> {
    let mut args = std::env::args_os().skip(2);
    let path = args.next().ok_or(Failure::Arguments)?;
    let mut text = args.map(|arg| arg.into_string().map_err(|_| Failure::Arguments));
    let Some([attempt, label, input, fuel, memory, output, digest]) = text
        .by_ref()
        .take(7)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .ok()
    else {
        return Err(Failure::Arguments);
    };
    if text.next().is_some() || attempt.is_empty() || label.is_empty() {
        return Err(Failure::Arguments);
    }
    let input = input.parse().map_err(|_| Failure::Arguments)?;
    let policy = Policy {
        fuel: fuel.parse().map_err(|_| Failure::Arguments)?,
        memory_bytes: memory.parse().map_err(|_| Failure::Arguments)?,
        output_bytes: output.parse().map_err(|_| Failure::Arguments)?,
    };
    if policy.fuel == 0 || policy.memory_bytes == 0 {
        return Err(Failure::Arguments);
    }
    let expected = hex::decode(digest).map_err(|_| Failure::Arguments)?;
    let expected: [u8; 32] = expected.try_into().map_err(|_| Failure::Arguments)?;
    let attribution = Attribution { attempt, label };
    let result = invoke(
        &load(Path::new(&path))?,
        attribution.clone(),
        input,
        &policy,
    )?;
    let observed: [u8; 32] = Sha256::digest(&result.candidate).into();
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
        assert_eq!(first.candidate, [7]);
        first.candidate[0] = 9;
        assert_eq!(second.candidate, [8]);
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
            Err(Failure::Execution)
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
