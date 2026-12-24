//! Callers, targets and the traits a host implements to serve them.
//!
//! A [`Session`] pairs one [`Host`] with one authenticated caller. Submit to a
//! target at once with [`Session::on`], or keep it for later with
//! [`Session::bind`]. A [`Binding`] works only in the session that made it.
//!
//! A host implements [`Handle`] for direct operations and [`Review`] for reviewed
//! ones. [`Inspect`] and [`Recover`] are optional. The session checks caller
//! exposure and [`Host::allows`] before every call. The host still validates the
//! target, arguments and current grants itself.

use crate::{
    Answer, Approval, Direct, Failure, Inspection, InvocationId, Key, Operation, Prepared,
    Progress, Proposal, Reviewable,
};
use std::sync::Arc;

/// The authenticated kind of caller. Independent of menu/shortcut presentation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, PartialOrd, Ord)]
pub enum Caller {
    /// Local application code.
    Native,
    /// A script running with host-defined access.
    Script,
    /// An installed extension.
    Package,
    /// A tool adapter serving a model.
    Agent,
    /// An external client whose role is remote access itself.
    Remote,
}

/// Checks for one phase never grant another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// Expose a choice in the catalogue.
    Discover,
    /// Retain a typed target for later use.
    Bind,
    /// Read evidence for a proposed action.
    Inspect,
    /// Submit a direct action.
    Invoke,
    /// Create a private proposal.
    Prepare,
    /// Publish a reviewed proposal.
    Commit,
    /// Read a recorded outcome.
    Status,
}

/// Host-created context. Copy any evidence needed by an off-thread owner
/// into its queued request and recheck at the publication boundary.
#[derive(Clone, Copy, Debug)]
pub struct Call<'a> {
    /// Contract selected for this call.
    pub key: Key,
    /// Kind of principal supplied by the trusted adapter.
    pub caller: Caller,
    /// Admission being requested.
    pub phase: Phase,
    /// Internal action name for catalogue calls, absent for direct typed calls.
    pub action: Option<&'a str>,
    id: Option<InvocationId>,
}
impl Call<'_> {
    /// Absent for short-lived requests without a recovery identity.
    pub fn invocation(&self) -> Option<InvocationId> {
        self.id
    }
}

/// The host represents one authenticated principal. Construct a new session
/// when changing principal. Queued owners return their native ticket from both
/// methods and can complete immediate refusals locally.
pub trait Host {
    /// An immediate result or a host-owned ticket yielding T.
    type Reply<T>;
    /// Wrap a local result, including an early refusal, without scheduling work.
    fn ready<T>(&self, value: T) -> Self::Reply<T>;
    /// Cheap access check on each route, including discovery and receipt reads.
    /// Hosts supporting external callers must opt in. The handler remains
    /// responsible for target, input, actor and current grant validation.
    fn allows(&self, call: Call<'_>) -> bool {
        call.caller == Caller::Native
    }
}
/// The one direct entry point, including calls made through an action.
pub trait Handle<O: Operation<Path = Direct>>: Host {
    /// Validate the concrete arguments against the target and execute or enqueue.
    fn handle(&mut self, call: Call<'_>, target: O::Target, args: O) -> Self::Reply<Answer<O>>;
}
/// Owner of review generations, decision checks and atomic publication.
pub trait Review<O: Reviewable>: Host {
    /// Prepare one private proposal and retain its supporting evidence.
    fn prepare(&mut self, call: Call<'_>, target: O::Target, args: O) -> Self::Reply<Proposal<O>>;
    /// Revalidate and consume the decision under the owner’s publication lock.
    fn commit(
        &mut self,
        call: Call<'_>,
        prepared: &Prepared<O>,
        approval: Approval<O>,
    ) -> Self::Reply<Answer<O>>;
}
/// Inspection and lookup failures are separate from the underlying operation's answer.
pub type Checked<O, T> = Result<T, Failure<<O as Operation>::Error>>;
/// Typed state of a previous operation, or failure to look it up.
pub type Status<O> = Checked<O, Progress<Answer<O>>>;
/// Evidence obtained before publication.
pub type Findings<H, O> = Checked<O, Inspection<<H as Inspect<O>>::Facts>>;

/// Resolve evidence for the proposed action without publishing it.
pub trait Inspect<O: Operation>: Host {
    /// Application facts that accompany the common effect report.
    type Facts;
    /// Inspect only after verifying read access. Do not reserve publication.
    fn inspect(
        &mut self,
        call: Call<'_>,
        target: &O::Target,
        args: &O,
    ) -> Self::Reply<Findings<Self, O>>;
}
/// Look up an existing invocation without attempting it again.
pub trait Recover<O: Operation>: Host {
    /// Look up the authenticated caller’s original request without resending it.
    fn status(&mut self, call: Call<'_>, id: InvocationId) -> Self::Reply<Status<O>>;
}

/// A reference to one explicit target. Cannot be redirected to another session.
pub struct Binding<O: Operation> {
    pub(crate) session: Arc<()>,
    pub(crate) target: O::Target,
}
impl<O: Operation> Binding<O> {
    /// The originally selected target.
    pub fn target(&self) -> &O::Target {
        &self.target
    }
}

/// One host and one authenticated caller. Bindings do not keep the host alive.
pub struct Session<H> {
    host: H,
    identity: Arc<()>,
    caller: Caller,
}
impl<H: Host> Session<H> {
    /// Create an in-process native session.
    pub fn new(host: H) -> Self {
        Self::for_caller(host, Caller::Native)
    }
    /// Call only in the trusted adapter, never using a caller-provided kind.
    pub fn for_caller(host: H, caller: Caller) -> Self {
        Self {
            host,
            caller,
            identity: Arc::new(()),
        }
    }
    /// Borrow the host for read-only queries.
    pub fn host(&self) -> &H {
        &self.host
    }
    /// Retain the same owner and principal. For a new identity create a new session.
    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
    /// Consume this session. Existing bindings no longer have a destination.
    pub fn into_host(self) -> H {
        self.host
    }
    /// Caller kind fixed at creation.
    pub fn caller(&self) -> Caller {
        self.caller
    }
    /// Target one operation without a catalogue lookup.
    pub fn on<T>(&mut self, target: T) -> At<'_, H, T> {
        At {
            session: self,
            target,
            id: None,
        }
    }

    pub(crate) fn check<'a, O: Operation>(
        &self,
        phase: Phase,
        id: Option<InvocationId>,
        action: Option<&'a str>,
    ) -> Result<Call<'a>, Failure<O::Error>> {
        let call = Call {
            key: O::KEY,
            caller: self.caller,
            phase,
            action,
            id,
        };
        if !call.key.is_valid() {
            return Err(Failure::Invalid);
        }
        if !O::CALLERS.contains(&self.caller) || !self.host.allows(call) {
            return Err(Failure::Denied);
        }
        Ok(call)
    }
    /// Retain an explicit target in this session. Current access is checked again at use.
    pub fn bind<O: Operation>(&self, target: O::Target) -> Result<Binding<O>, Failure<O::Error>> {
        self.check::<O>(Phase::Bind, None, None)?;
        Ok(Binding {
            session: self.identity.clone(),
            target,
        })
    }
    pub(crate) fn stamp(&self) -> Arc<()> {
        self.identity.clone()
    }
    pub(crate) fn owns(&self, stamp: &Arc<()>) -> bool {
        Arc::ptr_eq(stamp, &self.identity)
    }

    /// Submit without a recovery ID.
    pub fn invoke<O: Operation<Path = Direct>>(
        &mut self,
        b: &Binding<O>,
        args: O,
    ) -> H::Reply<Answer<O>>
    where
        H: Handle<O>,
        O::Target: Clone,
    {
        self.invoke_with_id(b, args, None)
    }
    /// Submit with the owner’s optional reserved invocation identity.
    pub fn invoke_with_id<O: Operation<Path = Direct>>(
        &mut self,
        b: &Binding<O>,
        args: O,
        id: Option<InvocationId>,
    ) -> H::Reply<Answer<O>>
    where
        H: Handle<O>,
        O::Target: Clone,
    {
        if !self.owns(&b.session) {
            return self.host.ready(Err(Failure::Stale));
        }
        self.on(b.target.clone()).identified(id).invoke(args)
    }
    /// Start review on the original target.
    pub fn prepare<O: Reviewable>(&mut self, b: &Binding<O>, args: O) -> H::Reply<Proposal<O>>
    where
        H: Review<O>,
        O::Target: Clone,
    {
        if !self.owns(&b.session) {
            return self.host.ready(Err(Failure::Stale));
        }
        self.on(b.target.clone()).prepare(args)
    }
    /// Ask the owner for facts and planned effects on a bound target.
    pub fn inspect<O: Operation>(&mut self, b: &Binding<O>, args: &O) -> H::Reply<Findings<H, O>>
    where
        H: Inspect<O>,
    {
        if !self.owns(&b.session) {
            return self.host.ready(Err(Failure::Stale));
        }
        match self.check::<O>(Phase::Inspect, None, None) {
            Ok(call) => self.host.inspect(call, &b.target, args),
            Err(e) => self.host.ready(Err(e)),
        }
    }
    /// Present a decision once. The owner checks generation and retains the outcome.
    pub fn commit<O: Reviewable>(
        &mut self,
        id: InvocationId,
        p: &Prepared<O>,
        approval: Approval<O>,
    ) -> H::Reply<Answer<O>>
    where
        H: Review<O>,
    {
        match self.check::<O>(Phase::Commit, Some(id), None) {
            Ok(call) => self.host.commit(call, p, approval),
            Err(e) => self.host.ready(Err(e)),
        }
    }
    /// Recover an outcome under the current caller’s access.
    pub fn status<O: Operation>(&mut self, id: InvocationId) -> H::Reply<Status<O>>
    where
        H: Recover<O>,
    {
        match self.check::<O>(Phase::Status, Some(id), None) {
            Ok(call) => self.host.status(call, id),
            Err(e) => self.host.ready(Err(e)),
        }
    }
}

/// A single direct or reviewed submission. No catalogue lookup or type erasure.
pub struct At<'a, H, T> {
    session: &'a mut Session<H>,
    target: T,
    id: Option<InvocationId>,
}
impl<H: Host, T> At<'_, H, T> {
    /// Attach an identity reserved before submission.
    pub fn with_id(self, id: InvocationId) -> Self {
        self.identified(Some(id))
    }
    fn identified(mut self, id: Option<InvocationId>) -> Self {
        self.id = id;
        self
    }
    /// Ask the owner to handle this direct operation.
    pub fn invoke<O: Operation<Target = T, Path = Direct>>(self, args: O) -> H::Reply<Answer<O>>
    where
        H: Handle<O>,
    {
        match self.session.check::<O>(Phase::Invoke, self.id, None) {
            Ok(call) => self.session.host.handle(call, self.target, args),
            Err(e) => self.session.host.ready(Err(e)),
        }
    }
    /// Ask for a proposal. Publication requires a separate decision.
    pub fn prepare<O: Reviewable<Target = T>>(self, args: O) -> H::Reply<Proposal<O>>
    where
        H: Review<O>,
    {
        match self.session.check::<O>(Phase::Prepare, self.id, None) {
            Ok(call) => self.session.host.prepare(call, self.target, args),
            Err(e) => self.session.host.ready(Err(e)),
        }
    }
}
