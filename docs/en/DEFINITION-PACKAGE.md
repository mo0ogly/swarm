# Signed definition package (v1)

[Français](../architecture/DEFINITION-PACKAGE.md)

## Scope and status

A definition package carries **one validated mission plan** from a definition
Root to an execution Root. This page describes the data and signature contract
shipped in `swarm-engine` (`definition_package.rs`).

**Shipped: the envelope, its signature and its refusals, unit tested.**
**Not shipped:** publication from a preparation, import into a Root,
requirement checks, replay refusal, Admin section, CLI and HTTP routes. No
public journey uses this module yet.

A package that opens successfully establishes only that these exact bytes were
signed by the pinned publication key and that this engine understands the
envelope. It carries no right: it authenticates no operator, adopts no plan,
creates no Work, releases no task and starts no provider.

## Content

| Field | Meaning |
| --- | --- |
| `body.format_version` | Package format; only value 1 is read or written |
| `body.method` | Preparation method the plan was validated under |
| `body.min_settings_schema` | Lowest settings schema of the execution engine |
| `body.origin` | Definition Root, preparation, revision, approval instant; audit information, never an authorization |
| `body.plan` | Exact validated plan text, never normalized |
| `body.plan_sha256` | Hex SHA-256 of the plan; same digest as recorded at conversion and checked at release |
| `key_id` | SHA-256 of the public key, unpadded URL-safe base64 |
| `signature` | Ed25519 signature of the body, prefixed by a domain separator |

The exchange form is compact JSON with sorted keys. Any other representation
of the same values refuses.

## Checks at opening

In this order, stopping at the first failure with no partial result:

| Check | Refusal code |
| --- | --- |
| Size above the caller-supplied bound | `definition-package-size` |
| Invalid JSON, unknown, duplicate or missing field, trailing content, non-canonical form | `definition-package-encoding` |
| Format other than 1 | `definition-package-format-unsupported` |
| Declared key differs from the pinned key | `definition-package-key-not-pinned` |
| Missing, malformed or wrong signature; weak key | `definition-package-signature-invalid` |
| Empty field, non-positive revision or schema | `definition-package-field-invalid` |
| Digest differs from the plan | `definition-package-plan-hash-mismatch` |
| Engine schema below the package minimum | `definition-package-engine-too-old` |

Sealing refuses the same format, field and digest defects before signing. The
size bound and the engine schema come from the caller: the module holds no
default value.

## Compatibility with engine evolution

The package format is separate from internal schemas. An execution engine does
not open a package requiring a newer settings schema than its own: update
execution before definition.

## Limits

The module reads no Root, clock or policy. Private key custody, public key
pinning, plan validation under the execution Root's policy, refusal of an
already imported or withdrawn package, and conversion remain to be built in the
import step.

## Replay the tests

```bash
cargo test --manifest-path rust/Cargo.toml --offline --locked -p swarm-engine --lib definition_package
```
