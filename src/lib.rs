//! Typed application operations for native and queued owners.
//!
//! A host retains its own state, authorisation and execution model. The operation
//! is its input. The session supplies caller identity and binds explicit targets.
//! Use a [Catalog] when a caller needs to discover operations by name.
//!
//! # Finding a name
//!
//! The operation contract is defined here at the root. Everything else lives in a
//! module you can name:
//!
//! - [`session`]: hosts, callers, bindings and submission.
//! - [`catalog`]: actions a caller can discover by name.
//! - [`reviews`]: proposals, approvals and one-time publication.
//! - [`receipts`]: admission and outcome records.
//! - [`effects`]: what an operation may do, plans to do or did.
//! - [`routing`]: which part of an interface a shortcut belongs to.
//!
//! The root also reexports every public item except those in [`routing`], so
//! `ergon::ReviewBook` and `ergon::reviews::ReviewBook` are the same type.
//!
//! # Migrating from `Draft`
//!
//! `ergon::Draft` is now [`ReviewDraft`]. Its parameters, fields and methods are
//! unchanged, so replacing the name is enough. There is no alias, which leaves
//! `Draft` free for a host's own type when both crates are imported with `*`.
//! Such an import of this crate now brings in the module names as well.
#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod catalog;
pub mod effects;
pub mod receipts;
pub mod reviews;
pub mod routing;
pub mod session;

pub use catalog::*;
pub use effects::*;
pub use receipts::*;
pub use reviews::*;
pub use session::*;

/// A stable operation name and the version of its contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    /// Namespaced, stable machine name.
    pub name: &'static str,
    /// Nonzero schema generation.
    pub version: u16,
}

impl Key {
    /// Invalid keys are refused on binding and submission.
    pub const fn new(name: &'static str, version: u16) -> Self {
        Self { name, version }
    }
    /// Accept up to 255 bytes of nonempty dot-separated ASCII names, digits, underscores and hyphens.
    pub fn is_valid(self) -> bool {
        self.version != 0 && self.name.contains('.') && valid_name(self.name)
    }
}

fn valid_name(s: &str) -> bool {
    s.len() <= 255
        && s.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

/// The owner can publish after ordinary admission.
pub enum Direct {}
/// Requires preparation and a distinct approval before publication.
pub enum Reviewed {}
mod private {
    pub trait Sealed {}
    impl Sealed for super::Direct {}
    impl Sealed for super::Reviewed {}
}
/// How the owner publishes this operation.
pub trait Path: private::Sealed {}
impl Path for Direct {}
impl Path for Reviewed {}

/// A contract independent of any UI, runtime, wire encoding or concrete host.
/// Exposure is closed to external callers unless explicitly opted in.
pub trait Operation: Sized {
    /// One versioned identity across presentations.
    const KEY: Key;
    /// Outer exposure limit. Current host access may further restrict it.
    const CALLERS: &'static [Caller] = &[Caller::Native];
    /// Explicit resource identity and any evidence the owner relies on.
    type Target;
    /// Owned result or handle returned by the owner.
    type Output;
    /// Typed refusal, kept intact on the return path.
    type Error;
    /// Direct execution or separate reviewed publication.
    type Path: Path;
}
/// Publication must use a reviewed proposal of this operation's own type.
pub trait Reviewable: Operation<Path = Reviewed> {
    /// What a reviewer can inspect for one proposal generation.
    type Preview;
}

/// An identity reserved by the caller before dispatch. Scope it by authenticated
/// principal and owner in durable storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InvocationId(pub u128);
/// An outstanding permission question at the owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DecisionId(pub u128);

/// Retains domain failures without converting them into presentation text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure<E> {
    /// Malformed input or incompatible operation identity.
    Invalid,
    /// The route or resource cannot currently serve this request.
    Unavailable,
    /// Caller or grant does not permit the requested phase.
    Denied,
    /// Evidence has changed. Bind again or renew the review.
    Stale,
    /// The owner cannot admit this work alongside an existing decision.
    Conflict,
    /// Wait for an authorised decision on this reference.
    NeedsDecision(DecisionId),
    /// Reconcile the original request before considering a retry.
    UnknownOutcome(InvocationId),
    /// An application-specific refusal.
    Domain(E),
}
/// Typed completion of a single attempt.
pub type Answer<O> = Result<<O as Operation>::Output, Failure<<O as Operation>::Error>>;
/// Typed completion of preparation, with no publication implied.
pub type Proposal<O> = Result<Prepared<O>, Failure<<O as Operation>::Error>>;

/// Status for an earlier invocation. Only the owner can reconcile an unknown outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress<T> {
    /// Reserved or still running.
    Pending,
    /// The recorded outcome, including any refusal.
    Complete(T),
    /// The owner cannot yet establish what happened.
    Unknown,
    /// Evidence aged out. This does not prove the request failed.
    Expired,
}
