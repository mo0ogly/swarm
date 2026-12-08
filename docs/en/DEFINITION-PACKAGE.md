# Signed definition package (v1)

[Français](../architecture/DEFINITION-PACKAGE.md)

## Scope and status

A definition package carries **one validated mission plan** from a definition
Root to an execution Root. This page describes the data and signature contract
shipped in `swarm-engine` (`definition_package.rs`).

**Shipped in the engine library, tested:** the envelope, its signature and its
refusals; building the body from a preparation whose plan is ready; import
into another Root.
**Not shipped:** key custody and pinning, CLI command, HTTP routes, Admin
section, refusal of a withdrawn package, automatic conversion and release. No
public journey calls these functions yet: they are usable from Rust code only.

A package that opens successfully establishes only that these exact bytes were
signed by the pinned publication key and that this engine understands the
envelope. It carries no right: it authenticates no operator, adopts no plan,
creates no Work, releases no task and starts no provider.

## Content

| Field | Meaning |
| --- | --- |
| `body.brief`, `body.brief_sha256` | Exact adopted brief text and its digest |
| `body.format_version` | Package format; only value 1 is read or written |
| `body.method` | Preparation method the plan was validated under |
| `body.method_sha256` | Digest of the method sources seen by the definition Root |
| `body.min_settings_schema` | Lowest settings schema of the execution engine |
| `body.need` | Exact need text, empty when none |
| `body.origin` | Definition Root, preparation, revision, approval instant; audit information, never an authorization |
| `body.plan` | Exact validated plan text, never normalized |
| `body.plan_sha256` | Hex SHA-256 of the plan; same digest as recorded at conversion and checked at release |
| `body.title` | Preparation title |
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
| Digest differs from the plan or the brief | `definition-package-plan-hash-mismatch` |
| Engine schema below the package minimum | `definition-package-engine-too-old` |

Sealing refuses the same format, field and digest defects before signing. The
size bound and the engine schema come from the caller: the module holds no
default value.

## Publication from a preparation

`definition_body_from_preparation` builds the body from a preparation that was
read. It requires a ready plan, a verdict whose three digests equal the current
method, adopted brief and plan, and coherent document digests; otherwise
`definition-package-preparation-not-ready`.

This function applies no confidentiality control: the caller must have obtained
the preparation through an authorized read (`preparation_show` under its reader
verdict). The package takes the need, brief and plan texts out of the Root; a
package file is no longer under the engine's Bell-LaPadula control. No public
command exposes it until this point is decided.

## Import into an execution Root

`RootStore::import_definition_package`:

1. opens the package (every refusal above, before any Root read);
2. requires the method to be available in this Root with the same digest,
   otherwise `definition-package-method-mismatch`, with nothing written;
3. replays five existing public commands: `create`, `save` brief,
   `adopt-brief`, `save` plan, `validate-plan`. This Root's editing and plan
   policies, revision checks and receipts apply.

Event identifiers derive from the package digest: importing the same bytes
again replays the receipts and returns the same preparation, with no new row.
This is not a refusal: a second import has no effect.

The sequence is not one transaction. If a command fails, for example because
this Root's plan policy refuses the plan, earlier commands stay recorded as a
draft preparation without verdict; the error names the step and keeps the
original cause.

The result is a ready plan and nothing more: no Work bound, no mission created
or released, no team configured, no provider called. Conversion and release
remain the existing explicit commands.

## Compatibility with engine evolution

The package format is separate from internal schemas. An execution engine does
not open a package requiring a newer settings schema than its own: update
execution before definition.

## Limits

Private key custody and public key pinning are not implemented: the caller
supplies the keys. Nothing refuses a package withdrawn after publication. The
declared origin is not verified beyond the signature. Tests use two fixture
Roots on one host; nothing was tried across two machines, under load, or with
classified documents.

## Replay the tests

```bash
cargo test --manifest-path rust/Cargo.toml --offline --locked -p swarm-engine --lib definition_package
cargo test --manifest-path rust/Cargo.toml --offline --locked -p swarm-engine --test definition_package
```
