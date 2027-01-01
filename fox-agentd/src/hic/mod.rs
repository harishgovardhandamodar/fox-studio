//! Verifiable Human-in-Control (HIC) manager plane.
//!
//! Binds human oversight decisions (approvals, autonomy changes, overrides,
//! emergency kills) to Ed25519/WebAuthn signatures over hash-only canonical
//! payloads, records them in the SHA-256 append-only ledger, and embeds them
//! into `fox.os/receipt/v1` bundles. Fail-closed everywhere.

pub mod registry;
pub mod routes;
pub mod verifier;

pub use registry::{OperatorRegistry, RegisteredOperator};
pub use verifier::{verify_human_attestation, HicError, VerifiedAttestation};
