//! Closed host import for copying one untrusted candidate out of guest memory.
use super::{Attempt, Attribution, Failure, Policy, Profile, call_guest, compile, new_store};
use std::path::Path;
use wasmtime::{Caller, Linker};

/// Read a regular input into the already bounded memory. Oversized files,
/// unreadable input and lengths outside the signed i32 ABI refuse before execution.
fn copy_input(path: &Path, mut memory: &mut [u8]) -> Result<i32, Failure> {
    let mut file = crate::open_input(path).map_err(|_| Failure::InputFile)?;
    if !file.metadata().map_err(|_| Failure::InputFile)?.is_file() {
        return Err(Failure::InputFile);
    }
    let size = std::io::copy(&mut file, &mut memory).map_err(|_| Failure::InputFile)?;
    i32::try_from(size).map_err(|_| Failure::InputFile)
}

/// Copy the single bounded candidate from current guest memory. Invalid
/// coordinates, duplicate submissions and allocation failures trap the guest.
fn submit(
    mut caller: Caller<'_, Attempt>,
    ptr: i32,
    len: i32,
    max_bytes: usize,
) -> wasmtime::Result<()> {
    let invalid = || wasmtime::Error::new(Failure::InvalidCandidate);
    if caller.data().candidate.is_some() {
        return Err(invalid());
    }
    let start = usize::try_from(ptr).map_err(|_| invalid())?;
    let len = usize::try_from(len).map_err(|_| invalid())?;
    if len > max_bytes {
        return Err(invalid());
    }
    let end = start.checked_add(len).ok_or_else(invalid)?;
    let memory = caller
        .get_export("memory")
        .and_then(wasmtime::Extern::into_memory)
        .ok_or_else(invalid)?;
    let bytes = memory.data(&caller).get(start..end).ok_or_else(invalid)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(len)
        .map_err(|_| Failure::Execution)?;
    output.extend_from_slice(bytes);
    caller.data_mut().candidate = Some(output);
    Ok(())
}

/// Report instrumented Wasm fuel spent since the fresh Store started.
/// The i64 result carries u64 bits and has no relation to wall time.
fn fuel_used(caller: Caller<'_, Attempt>, initial: u64) -> wasmtime::Result<i64> {
    let remaining = caller.get_fuel()?;
    let used = initial.checked_sub(remaining).ok_or(Failure::Execution)?;
    Ok(i64::from_ne_bytes(used.to_ne_bytes()))
}

/// Execute with a fresh Store and one host import. Only a normal return with
/// one complete copy makes an attempt available to the caller's digest check.
pub(super) fn invoke(
    bytes: &[u8],
    attribution: Attribution,
    input: &Path,
    policy: &Policy,
    profile: Profile,
) -> Result<Attempt, Failure> {
    let (engine, module) = compile(bytes, profile, policy.guest_deadline.is_some())?;
    let mut store = new_store(&engine, attribution, policy)?;
    let mut linker = Linker::new(&engine);
    let output_bytes = policy.output_bytes;
    linker
        .func_wrap(
            "swarm",
            "submit",
            move |caller: Caller<'_, Attempt>, ptr: i32, len: i32| {
                submit(caller, ptr, len, output_bytes)
            },
        )
        .map_err(|_| Failure::Engine)?;
    if matches!(profile, Profile::Metered | Profile::SignedMetered) {
        let initial = policy.fuel;
        linker
            .func_wrap("swarm", "fuel_used", move |caller: Caller<'_, Attempt>| {
                fuel_used(caller, initial)
            })
            .map_err(|_| Failure::Engine)?;
    }
    let instance = linker
        .instantiate(&mut store, &module)
        .map_err(|_| Failure::Execution)?;
    let memory = instance
        .get_memory(&mut store, "memory")
        .ok_or(Failure::UnsupportedProfile)?;
    let run = instance
        .get_typed_func::<i32, ()>(&mut store, "run")
        .map_err(|_| Failure::UnsupportedProfile)?;
    let length = copy_input(input, memory.data_mut(&mut store))?;
    call_guest(&engine, policy.guest_deadline, || {
        run.call(&mut store, length)
    })?;
    let attempt = store.into_data();
    if attempt.candidate.is_none() {
        return Err(Failure::InvalidCandidate);
    }
    Ok(attempt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metered_samples_increase_and_repeat_from_a_fresh_store() {
        let wat = r#"(module
            (import "swarm" "submit" (func $submit (param i32 i32)))
            (import "swarm" "fuel_used" (func $fuel (result i64)))
            (memory (export "memory") 1)
            (func (export "run") (param i32)
                i32.const 0 call $fuel i64.store
                i32.const 8 call $fuel i64.store
                i32.const 0 i32.const 16 call $submit))"#;
        let module = wat::parse_str(wat).unwrap();
        let input = tempfile::NamedTempFile::new().unwrap();
        let policy = Policy {
            fuel: 128,
            memory_bytes: 65536,
            output_bytes: 16,
            guest_deadline: None,
        };
        let run = || {
            invoke(
                &module,
                Attribution {
                    attempt: "fixture".into(),
                    label: "fixture".into(),
                },
                input.path(),
                &policy,
                Profile::Metered,
            )
            .unwrap()
            .candidate
            .unwrap()
        };
        let bytes = run();
        assert_eq!(bytes, run());
        let first = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let second = u64::from_le_bytes(bytes[8..].try_into().unwrap());
        assert!(first < second && second < policy.fuel);
    }
}
