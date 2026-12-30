//! Why is this blocked? Read-only answers for the operator and the error analyst.
//!
//! The crate owns knowledge and rules, never effects: it opens no Root, calls no
//! provider and grants nothing. Its callers supply recorded observations.
mod mechanisms;

pub use mechanisms::{
    catalogue_sha256, explain_code, families, known_codes, Basis, CodeExplanation, Family, MechanismError, Text, Verdict,
};
