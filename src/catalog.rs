//! A catalogue groups actions by the answer and input vocabulary of the
//! presenting application. Each action still dispatches a concrete operation.
//! A package contributes data. Only trusted host code builds the closures here.
use crate::{
    Call, Caller, Direct, Failure, Handle, Host, InvocationId, Key, Operation, Phase, Prepared,
    Review, Reviewable, Session, valid_name,
};
use std::{any::TypeId, collections::BTreeMap, sync::Arc};

mod bound;
#[cfg(test)]
mod tests;

use bound::{Bound, Captured, Row};

/// What a resolver looks at to answer for one moment, such as what is selected.
///
/// Any owned type is its own context, so most applications never name this trait. To lend a resolver
/// something borrowed, such as the application's live state, implement it for a marker:
///
/// ```
/// use ergon::Context;
/// struct App { clips: Vec<u32> }
/// struct Looking<'a> { app: &'a App, clip: u32 }
///
/// trait Borrowed {}
/// impl Context for dyn Borrowed {
///     type At<'a> = Looking<'a>;
/// }
/// // Its actions are then registered in a `Catalog<Host, dyn Borrowed, …>`.
/// fn length(cx: &<dyn Borrowed as Context>::At<'_>) -> u32 { cx.app.clips[cx.clip as usize] }
/// assert_eq!(length(&Looking { app: &App { clips: vec![7, 9] }, clip: 1 }), 9);
/// ```
///
/// The marker is unsized because every sized type already has its own implementation.
pub trait Context {
    /// The value a resolver is handed.
    type At<'a>;
}
impl<T: 'static> Context for T {
    type At<'a> = T;
}

/// A cheap host decision for the current context. Capture identities here,
/// leaving expensive work (including all package calls) for dispatch.
///
/// D describes a missing value to whoever supplies it. It defaults to a field
/// name and can be any type the presenting application understands.
pub enum Choice<O: Operation, I, D = String> {
    /// Omit the action entirely.
    Hidden,
    /// Show a safe explanation without a dispatch route.
    Disabled(O::Error),
    /// All arguments are bound. Dispatch accepts no additional input.
    Ready(O::Target, O),
    /// Capture the target now and decode the missing value later.
    Needs(O::Target, Prompt<O, I, D>),
}

type Decoder<O, I> = Box<dyn Fn(I) -> Result<O, Failure<<O as Operation>::Error>>>;

/// Host-side description and decoder for a value provided after selection.
/// A dialog, palette and socket can use the same decoder.
///
/// The decoder may run once per keystroke in a live dialog, so it must be pure
/// and cheap. It turns input into an operation and leaves target and
/// permission checks to the owner.
pub struct Prompt<O: Operation, I, D = String> {
    description: D,
    decode: Decoder<O, I>,
}
impl<O: Operation, I> Prompt<O, I> {
    /// Capture a field name and one trusted decoder for that field.
    pub fn new(
        argument: impl Into<String>,
        decode: impl Fn(I) -> Result<O, Failure<O::Error>> + 'static,
    ) -> Self {
        Self::described(argument.into(), decode)
    }
}
impl<O: Operation, I, D> Prompt<O, I, D> {
    /// Capture a typed description derived from the current context, such as
    /// a label with the range and initial value for this selection. Read it
    /// back through [Availability::Needs].
    pub fn described(
        description: D,
        decode: impl Fn(I) -> Result<O, Failure<O::Error>> + 'static,
    ) -> Self {
        Self {
            description,
            decode: Box::new(decode),
        }
    }
}

/// Which interaction, if any, is available now.
#[derive(Debug, PartialEq, Eq)]
pub enum Availability<E, D = String> {
    /// The host can accept this request now, subject to final checks.
    Ready,
    /// The caller still needs to supply the described value.
    Needs(D),
    /// The owner supplied a reason that can be presented to this caller.
    Disabled(E),
}

/// An optional override for a context-sensitive title and check mark.
#[derive(Default)]
pub struct Presentation {
    /// Override the registered title for this context.
    pub title: Option<String>,
    /// Current toggle state, absent on ordinary commands.
    pub checked: Option<bool>,
}

type Selected<H, I, R, E> = Box<dyn Bound<H, I, R, E>>;
type Resolve<H, C, I, R, E, D> =
    dyn for<'a, 'b> Fn(
        &'a <C as Context>::At<'b>,
    ) -> Option<(Availability<E, D>, Option<Selected<H, I, R, E>>)>;
type Present<C> = dyn for<'a, 'b> Fn(&'a <C as Context>::At<'b>) -> Presentation;
type Access<H, E> = for<'a> fn(
    &Session<H>,
    Phase,
    Option<InvocationId>,
    Option<&'a str>,
) -> Result<Call<'a>, Failure<E>>;

/// Owned action metadata. M can include grouping, key scopes, schemas and
/// help text. Multiple presentations may invoke the same operation. D describes
/// a missing value for the current context.
pub struct Action<H: Host, C: Context + ?Sized, I, R, E, M = (), D = String> {
    name: Arc<str>,
    title: Arc<str>,
    metadata: Arc<M>,
    aliases: BTreeMap<Caller, Arc<str>>,
    key: Key,
    ty: TypeId,
    phase: Phase,
    access: Access<H, E>,
    present: Box<Present<C>>,
    resolve: Box<Resolve<H, C, I, R, E, D>>,
}

impl<H: Host + 'static, C: Context + ?Sized, I: 'static, R, E: 'static, M, D>
    Action<H, C, I, R, E, M, D>
{
    /// Register a direct operation. The resolver is evaluated on the presenting
    /// thread and must be cheap, side-effect free and safe to call repeatedly.
    pub fn direct<O>(
        name: impl Into<Arc<str>>,
        title: impl Into<Arc<str>>,
        metadata: M,
        resolve: impl Fn(&C::At<'_>) -> Choice<O, I, D> + 'static,
    ) -> Self
    where
        O: Operation<Path = Direct, Output = R, Error = E> + 'static,
        O::Target: 'static,
        H: Handle<O>,
    {
        Self::new(name, title, metadata, resolve, Phase::Invoke, H::handle)
    }

    fn new<O>(
        name: impl Into<Arc<str>>,
        title: impl Into<Arc<str>>,
        metadata: M,
        resolve: impl Fn(&C::At<'_>) -> Choice<O, I, D> + 'static,
        phase: Phase,
        run: impl Fn(&mut H, Call<'_>, O::Target, O) -> H::Reply<Result<R, Failure<E>>> + Copy + 'static,
    ) -> Self
    where
        O: Operation<Error = E> + 'static,
        O::Target: 'static,
    {
        let resolver = move |cx: &C::At<'_>| {
            let (state, target, args, decode) = match resolve(cx) {
                Choice::Hidden => return None,
                Choice::Disabled(e) => return Some((Availability::Disabled(e), None)),
                Choice::Ready(target, args) => (Availability::Ready, target, Some(args), None),
                Choice::Needs(target, prompt) => (
                    Availability::Needs(prompt.description),
                    target,
                    None,
                    Some(prompt.decode),
                ),
            };
            let selected: Selected<H, I, R, E> = Box::new(Row {
                captured: Captured { target, args },
                decode,
                run,
            });
            Some((state, Some(selected)))
        };
        Self {
            name: name.into(),
            title: title.into(),
            metadata: Arc::new(metadata),
            aliases: BTreeMap::new(),
            key: O::KEY,
            phase,
            ty: TypeId::of::<O>(),
            access: Session::<H>::check::<O>,
            present: Box::new(|_| Presentation::default()),
            resolve: Box::new(resolver),
        }
    }
    /// Declare the public spelling for one caller. Exposure also requires
    /// operation-level opt-in and the current host's permission.
    pub fn expose(mut self, caller: Caller, alias: impl Into<String>) -> Self {
        self.aliases.insert(caller, Arc::from(alias.into()));
        self
    }
    /// Compute a contextual title or check mark from a cheap snapshot.
    pub fn present(mut self, f: impl Fn(&C::At<'_>) -> Presentation + 'static) -> Self {
        self.present = Box::new(f);
        self
    }
}

impl<H: Host + 'static, C: Context + ?Sized, I: 'static, O: Reviewable + 'static, M, D>
    Action<H, C, I, Prepared<O>, O::Error, M, D>
where
    H: Review<O>,
    O::Target: 'static,
    O::Error: 'static,
{
    /// Selecting a reviewed operation can only prepare a proposal.
    pub fn reviewed(
        name: impl Into<Arc<str>>,
        title: impl Into<Arc<str>>,
        metadata: M,
        resolve: impl Fn(&C::At<'_>) -> Choice<O, I, D> + 'static,
    ) -> Self {
        Self::new(name, title, metadata, resolve, Phase::Prepare, H::prepare)
    }
}

/// Registration errors never partially install a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationError {
    /// Invalid operation key, action name, title or alias.
    InvalidName,
    /// The stable action name already exists.
    DuplicateName,
    /// The alias collides after ASCII case folding in this caller’s namespace.
    DuplicateAlias(Caller),
    /// A different Rust type already owns this versioned key.
    ConflictingType(Key),
    /// No actions were supplied.
    Empty,
}

/// A removal handle scoped to one installation, including after name reuse.
pub struct Registration(Arc<()>);

/// A bound, one-use choice. In-process only. Socket adapters retain it behind
/// their own connection-local handles and submit the value separately.
///
/// An open dialog can keep one offer, validate each edit with
/// [Catalog::set_input] and draw the result from [Catalog::preview]. The target
/// stays as resolved throughout, and nothing runs until [Catalog::submit].
pub struct Offer<H: Host, I, R, E, M = (), D = String> {
    stamp: Arc<()>,
    generation: Arc<()>,
    name: Arc<str>,
    title: Arc<str>,
    key: Key,
    alias: Arc<str>,
    checked: Option<bool>,
    metadata: Arc<M>,
    state: Availability<E, D>,
    /// Absent only on a disabled choice.
    selected: Option<Selected<H, I, R, E>>,
}
impl<H: Host, I, R, E, M, D> Offer<H, I, R, E, M, D> {
    /// Stable internal action identity.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Versioned operation behind this presentation.
    pub fn key(&self) -> Key {
        self.key
    }
    /// Public spelling for this caller.
    pub fn alias(&self) -> &str {
        &self.alias
    }
    /// Title computed when this offer was resolved.
    pub fn title(&self) -> &str {
        &self.title
    }
    /// Optional check mark as of discovery.
    pub fn checked(&self) -> Option<bool> {
        self.checked
    }
    /// Host-provided description, for example a menu group or argument schema.
    pub fn metadata(&self) -> &M {
        &self.metadata
    }
    /// Whether the caller can submit, needs input or should show a reason.
    /// This records the resolver's answer, so an offer that needed a value still
    /// describes that value after [Catalog::set_input] accepts one.
    pub fn availability(&self) -> &Availability<E, D> {
        &self.state
    }
}

/// One registered action, borrowed from [Catalog::descriptions].
#[derive(Debug)]
pub struct Description<'a, M = ()> {
    /// Stable internal action identity.
    pub name: &'a str,
    /// Registered title, before any contextual override.
    pub title: &'a str,
    /// Host-provided description, for example a menu group or argument schema.
    pub metadata: &'a M,
    /// Versioned operation behind this presentation.
    pub key: Key,
}

struct Installed<A> {
    generation: Arc<()>,
    action: A,
}
type Entries<H, C, I, R, E, M, D> = BTreeMap<Arc<str>, Installed<Action<H, C, I, R, E, M, D>>>;
/// A page of choices, already bound to the original context.
pub type Offers<H, I, R, E, M = (), D = String> = Result<Page<Offer<H, I, R, E, M, D>>, Failure<E>>;

/// A deterministic catalogue with atomic package registration and removal.
/// No sandbox or remote code executes during discovery.
pub struct Catalog<H: Host, C: Context + ?Sized, I, R, E, M = (), D = String> {
    entries: Entries<H, C, I, R, E, M, D>,
    aliases: BTreeMap<(Caller, String), Arc<str>>,
    revision: Arc<()>,
}
impl<H: Host, C: Context + ?Sized, I, R, E, M, D> Default for Catalog<H, C, I, R, E, M, D> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            aliases: BTreeMap::new(),
            revision: Arc::new(()),
        }
    }
}

/// Pagination evidence for an immutable catalogue and one session. Pass the
/// same view snapshot for the entire iteration. Restart when it changes.
pub struct Cursor {
    revision: Arc<()>,
    session: Arc<()>,
    after: Arc<str>,
}
/// A bounded window over discoverable actions.
pub struct Page<T> {
    /// Choices in stable action-name order.
    pub items: Vec<T>,
    /// Resume with the same view context, or finish if absent.
    pub next: Option<Cursor>,
}

impl<H: Host, C: Context + ?Sized, I, R, E, M, D> Catalog<H, C, I, R, E, M, D> {
    /// Register one action and return its removal handle.
    pub fn register(
        &mut self,
        action: Action<H, C, I, R, E, M, D>,
    ) -> Result<Registration, RegistrationError> {
        self.install([action])
    }

    /// Validate the entire package before publishing any of its actions.
    pub fn install(
        &mut self,
        actions: impl IntoIterator<Item = Action<H, C, I, R, E, M, D>>,
    ) -> Result<Registration, RegistrationError> {
        let mut batch = BTreeMap::new();
        let mut aliases = BTreeMap::new();
        let mut types: BTreeMap<_, _> = self
            .entries
            .values()
            .map(|v| (v.action.key, v.action.ty))
            .collect();
        let generation = Arc::new(());
        for mut a in actions {
            if !valid_name(&a.name) || !a.key.is_valid() || a.title.trim().is_empty() {
                return Err(RegistrationError::InvalidName);
            }
            if self.entries.contains_key(&a.name) || batch.contains_key(&a.name) {
                return Err(RegistrationError::DuplicateName);
            }
            if types.insert(a.key, a.ty).is_some_and(|t| t != a.ty) {
                return Err(RegistrationError::ConflictingType(a.key));
            }
            a.aliases
                .entry(Caller::Native)
                .or_insert_with(|| a.name.clone());
            for (&kind, alias) in &a.aliases {
                if !valid_name(alias) {
                    return Err(RegistrationError::InvalidName);
                }
                let k = (kind, alias.to_ascii_lowercase());
                if self.aliases.contains_key(&k) || aliases.insert(k, a.name.clone()).is_some() {
                    return Err(RegistrationError::DuplicateAlias(kind));
                }
            }
            batch.insert(
                a.name.clone(),
                Installed {
                    generation: generation.clone(),
                    action: a,
                },
            );
        }
        if batch.is_empty() {
            return Err(RegistrationError::Empty);
        }
        self.entries.append(&mut batch);
        self.aliases.append(&mut aliases);
        self.revision = Arc::new(());
        Ok(Registration(generation))
    }

    /// Withdraw only this installation. Already dispatched work belongs to the owner.
    pub fn remove(&mut self, registration: &Registration) -> bool {
        let old = self.entries.len();
        self.entries
            .retain(|_, e| !Arc::ptr_eq(&e.generation, &registration.0));
        if self.entries.len() == old {
            return false;
        }
        self.aliases
            .retain(|_, name| self.entries.contains_key(name));
        self.revision = Arc::new(());
        true
    }
    /// List every registered action in stable name order, including those that
    /// are hidden, disabled or closed to external callers. Use this in trusted
    /// local code such as a keymap editor, settings page or registration audit.
    /// It consults no session, resolver, presentation or permission check, so
    /// never expose the result as external discovery. Use [Catalog::page] or
    /// [Catalog::visit] to answer a caller.
    pub fn descriptions(&self) -> impl Iterator<Item = Description<'_, M>> {
        self.entries.values().map(|entry| Description {
            name: &entry.action.name,
            title: &entry.action.title,
            metadata: entry.action.metadata.as_ref(),
            key: entry.action.key,
        })
    }

    /// Look up a public spelling in this caller's namespace only.
    pub fn offer(
        &self,
        s: &Session<H>,
        cx: &C::At<'_>,
        alias: &str,
    ) -> Option<Offer<H, I, R, E, M, D>> {
        if !valid_name(alias) {
            return None;
        }
        let id = self
            .aliases
            .get(&(s.caller(), alias.to_ascii_lowercase()))?;
        Self::resolve(self.entries.get(id)?, s, cx)
    }
    fn resolve(
        e: &Installed<Action<H, C, I, R, E, M, D>>,
        s: &Session<H>,
        cx: &C::At<'_>,
    ) -> Option<Offer<H, I, R, E, M, D>> {
        let a = &e.action;
        let alias = a.aliases.get(&s.caller())?;
        (a.access)(s, Phase::Discover, None, Some(&a.name)).ok()?;
        let (state, selected) = (a.resolve)(cx)?;
        let p = (a.present)(cx);
        Some(Offer {
            stamp: s.stamp(),
            generation: e.generation.clone(),
            name: a.name.clone(),
            title: p.title.map(Arc::from).unwrap_or_else(|| a.title.clone()),
            key: a.key,
            alias: alias.clone(),
            checked: p.checked,
            metadata: a.metadata.clone(),
            state,
            selected,
        })
    }

    /// Only materialise visible offers, stopping when the visitor breaks.
    pub fn visit<B>(
        &self,
        s: &Session<H>,
        cx: &C::At<'_>,
        mut visit: impl FnMut(Offer<H, I, R, E, M, D>) -> std::ops::ControlFlow<B>,
    ) -> std::ops::ControlFlow<B> {
        for entry in self.entries.values() {
            if let Some(offer) = Self::resolve(entry, s, cx) {
                visit(offer)?
            }
        }
        std::ops::ControlFlow::Continue(())
    }

    /// Return up to limit visible offers. A stale cursor requires a fresh first page.
    pub fn page(
        &self,
        s: &Session<H>,
        cx: &C::At<'_>,
        after: Option<Cursor>,
        limit: usize,
    ) -> Offers<H, I, R, E, M, D> {
        use std::ops::Bound::{Excluded, Unbounded};
        if limit == 0 {
            return Err(Failure::Invalid);
        }
        let start = if let Some(c) = after {
            if !Arc::ptr_eq(&self.revision, &c.revision) || !s.owns(&c.session) {
                return Err(Failure::Stale);
            }
            Excluded(c.after)
        } else {
            Unbounded
        };
        let mut items = Vec::new();
        let mut next = None;
        for (_, e) in self.entries.range::<Arc<str>, _>((start, Unbounded)) {
            if let Some(offer) = Self::resolve(e, s, cx) {
                if items.len() == limit {
                    next = items.last().map(|o: &Offer<H, I, R, E, M, D>| Cursor {
                        revision: self.revision.clone(),
                        session: s.stamp(),
                        after: o.name.clone(),
                    });
                    break;
                }
                items.push(offer)
            }
        }
        Ok(Page { items, next })
    }

    /// The live installation behind an offer, provided this session made it.
    fn installed(
        &self,
        s: &Session<H>,
        offer: &Offer<H, I, R, E, M, D>,
    ) -> Option<&Action<H, C, I, R, E, M, D>> {
        self.entries
            .get(&offer.name)
            .filter(|e| s.owns(&offer.stamp) && Arc::ptr_eq(&e.generation, &offer.generation))
            .map(|e| &e.action)
    }

    /// Validate a value for an offer that needs one, keeping the original
    /// target. Call this again whenever the value changes. The latest accepted
    /// value is available to [Catalog::preview] and to [Catalog::submit].
    ///
    /// Only the prompt's decoder runs. The host is asked for [Phase::Bind]
    /// access under this action's name, and its handler is never called.
    ///
    /// Every attempt first discards the previous value, so a refusal of any
    /// kind leaves nothing to submit by accident. A decoder's own refusal is
    /// returned intact. Otherwise expect [Failure::Stale] for another session or
    /// a removed installation, [Failure::Denied] without access,
    /// [Failure::Unavailable] for a disabled offer and [Failure::Invalid] for a
    /// ready one, whose bound arguments remain unchanged.
    pub fn set_input(
        &self,
        s: &Session<H>,
        offer: &mut Offer<H, I, R, E, M, D>,
        input: I,
    ) -> Result<(), Failure<E>> {
        if let Some(selected) = &mut offer.selected {
            selected.clear();
        }
        let action = self.installed(s, offer).ok_or(Failure::Stale)?;
        (action.access)(s, Phase::Bind, None, Some(&offer.name))?;
        offer
            .selected
            .as_mut()
            .ok_or(Failure::Unavailable)?
            .set_input(input)
    }

    /// Borrow the exact target and operation that [Catalog::submit] would send
    /// without new input. The offer must be ready or hold a value accepted by
    /// [Catalog::set_input]. Name the concrete operation as `preview::<Edit>`.
    /// Works for direct and reviewed actions.
    ///
    /// This runs no decoder or handler and has no effects. The host is asked for
    /// [Phase::Inspect] access under this action's name. The owner still
    /// validates the target and arguments on submission.
    ///
    /// Returns [Failure::Stale] for another session or a removed installation,
    /// [Failure::Denied] without access, [Failure::Unavailable] for a disabled
    /// offer and [Failure::Invalid] for a missing value or a different operation
    /// type.
    pub fn preview<'a, O>(
        &self,
        s: &Session<H>,
        offer: &'a Offer<H, I, R, E, M, D>,
    ) -> Result<(&'a O::Target, &'a O), Failure<E>>
    where
        O: Operation<Error = E> + 'static,
        O::Target: 'static,
    {
        let action = self.installed(s, offer).ok_or(Failure::Stale)?;
        (action.access)(s, Phase::Inspect, None, Some(&offer.name))?;
        let captured = offer
            .selected
            .as_ref()
            .ok_or(Failure::Unavailable)?
            .captured()
            .downcast_ref::<Captured<O>>()
            .ok_or(Failure::Invalid)?;
        let args = captured.args.as_ref().ok_or(Failure::Invalid)?;
        Ok((&captured.target, args))
    }

    /// Consume a choice after validating its session, installation and current
    /// permission. A delayed dialog can never run a replacement registration.
    ///
    /// Without input, this sends a ready operation or the exact value accepted
    /// by [Catalog::set_input], without decoding again. With input, an offer
    /// that needs a value decodes it once in place of any accepted value.
    /// Missing or unexpected input is [Failure::Invalid]. The offer is spent
    /// even if the owner refuses.
    pub fn submit(
        &self,
        s: &mut Session<H>,
        offer: Offer<H, I, R, E, M, D>,
        id: Option<InvocationId>,
        input: Option<I>,
    ) -> H::Reply<Result<R, Failure<E>>> {
        let call = match self
            .installed(s, &offer)
            .ok_or(Failure::Stale)
            .and_then(|a| (a.access)(s, a.phase, id, Some(&offer.name)))
        {
            Ok(call) => call,
            Err(e) => return s.host().ready(Err(e)),
        };
        match (offer.selected, offer.state) {
            (_, Availability::Disabled(e)) => s.host().ready(Err(Failure::Domain(e))),
            (Some(selected), _) => selected.run(s.host_mut(), call, input),
            _ => s.host().ready(Err(Failure::Unavailable)),
        }
    }
}
