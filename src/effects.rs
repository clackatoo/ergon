//! Descriptions of what an operation may do, is expected to do or did.
//!
//! A report is evidence from its issuer. It neither enforces a bound nor grants
//! permission. Every dimension starts as [`Coverage::Unknown`], so absence must be
//! stated with an empty [`Claim::exact`].
//!
//! Claims are sets of identities. They do not count repeats, order steps or resolve
//! aliases, so quantities such as cost ceilings need their own accounting.

use std::{fmt, marker::PhantomData};

/// Application facts, with how much of them the owner could establish.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Evidence<F> {
    /// The application established all requested facts.
    Known(F),
    /// Some facts could be established.
    Partial(F),
    #[default]
    /// No reliable facts available.
    Unknown,
}

/// Stage: what a definition or external tool claims it may do.
pub enum Declared {}
/// Stage: what an owner expects or bounds for one specific action.
pub enum Planned {}
/// Stage: what an owner or observer attests after execution.
pub enum Observed {}

/// An opaque identity issued by the resource's owner.
///
/// Give distinct resources distinct identities, including copies of one document in
/// different stores. Scope checks compare identities and cannot detect aliases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceId(pub u128);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// Which representation of a resource is affected.
pub enum Store {
    /// An unpublished proposal.
    PrivateReview,
    /// Current application state, possibly unsaved.
    Working,
    /// Files in the user’s project.
    ProjectFiles,
    /// Owner-managed recovery data.
    Recovery,
    /// A store this vocabulary cannot name. It may overlap any other store.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// One resource mutation.
pub enum Mutation {
    /// Create the named resource.
    Create(ResourceId),
    /// Modify an existing resource.
    Update(ResourceId),
    /// Remove an existing resource.
    Delete(ResourceId),
    /// Relocate a resource between two locations.
    Move {
        /// Original location.
        from: ResourceId,
        /// New location.
        to: ResourceId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// A mutation in a particular store.
pub struct Change {
    /// What happens to the resource.
    pub mutation: Mutation,
    /// Where the change is visible.
    pub store: Store,
}

impl Change {
    /// Describe a single mutation.
    pub const fn new(mutation: Mutation, store: Store) -> Self {
        Self { mutation, store }
    }

    /// Describe creation.
    pub const fn create(id: ResourceId, store: Store) -> Self {
        Self::new(Mutation::Create(id), store)
    }

    /// Describe modification.
    pub const fn update(id: ResourceId, store: Store) -> Self {
        Self::new(Mutation::Update(id), store)
    }

    /// Describe removal.
    pub const fn delete(id: ResourceId, store: Store) -> Self {
        Self::new(Mutation::Delete(id), store)
    }

    /// Describe a move, retaining both endpoints.
    pub const fn moved(from: ResourceId, to: ResourceId, store: Store) -> Self {
        Self::new(Mutation::Move { from, to }, store)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// A disclosure or transfer to a destination.
pub struct Transfer {
    /// The material being transferred.
    pub data: ResourceId,
    /// Recipient or destination resource.
    pub destination: ResourceId,
}

/// `program` should identify the resolved plan, including arguments. The executable
/// alone says little about what will run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Execution {
    /// Identity of the resolved program, including its arguments.
    pub program: ResourceId,
    /// Execution context, including its isolation boundary.
    pub environment: ResourceId,
}

/// A finite set of permitted or possible effects.
///
/// Call [`Scope::contains`] before running a late effect to enforce the bound.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Scope<E>(Vec<E>); // Sorted, without duplicates.

impl<E> Default for Scope<E> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<E: Ord> Scope<E> {
    /// Construct a finite set with duplicates removed.
    pub fn new(items: impl IntoIterator<Item = E>) -> Self {
        let mut items: Vec<_> = items.into_iter().collect();
        items.sort_unstable();
        items.dedup();
        Self(items)
    }

    /// Check membership by exact identity.
    pub fn contains(&self, item: &E) -> bool {
        self.0.binary_search(item).is_ok()
    }

    fn covers(&self, items: &[E]) -> bool {
        items.iter().all(|item| self.contains(item))
    }
}

impl<E> Scope<E> {
    /// All members in sorted order.
    pub fn as_slice(&self) -> &[E] {
        &self.0
    }
}

impl<E: Ord> FromIterator<E> for Scope<E> {
    fn from_iter<I: IntoIterator<Item = E>>(items: I) -> Self {
        Self::new(items)
    }
}

impl<E: Clone + Ord> Scope<E> {
    fn union(&self, other: &Self) -> Self {
        self.0.iter().chain(&other.0).cloned().collect()
    }

    fn intersection(&self, other: &Self) -> Self {
        let shared = self.0.iter().filter(|item| other.contains(item));
        shared.cloned().collect()
    }
}

/// A borrowed view of one dimension. Items are sorted and distinct.
#[derive(Debug, PartialEq, Eq)]
pub enum Coverage<'a, E> {
    /// These effects and no others. Empty establishes absence.
    Exact(&'a [E]),
    /// `required` will occur. Anything else stays inside `within`.
    Bounded {
        /// Effects that must occur.
        required: &'a [E],
        /// The enforced upper bound.
        within: &'a Scope<E>,
    },
    /// These effects are known, with no upper bound on the rest.
    Partial(&'a [E]),
    /// No available evidence.
    Unknown,
}

impl<E> Clone for Coverage<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for Coverage<'_, E> {}

/// Whether effects fit a scope. `Inside` alone never grants permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[must_use]
pub enum ScopeCheck {
    /// Every possible effect is in scope.
    Inside,
    /// A required effect is out of scope.
    Outside,
    /// The evidence cannot decide.
    Unresolved,
}

impl ScopeCheck {
    /// Combines checks that must all pass.
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Outside, _) | (_, Self::Outside) => Self::Outside,
            (Self::Inside, Self::Inside) => Self::Inside,
            _ => Self::Unresolved,
        }
    }
}

impl<'a, E: Ord> Coverage<'a, E> {
    /// The effects known to occur. Never treat this list as complete.
    pub fn required(self) -> &'a [E] {
        match self {
            Self::Exact(items) | Self::Partial(items) => items,
            Self::Bounded { required, .. } => required,
            Self::Unknown => &[],
        }
    }

    /// Checks this dimension alone, for rules that ignore the others.
    pub fn check(self, allowed: &Scope<E>) -> ScopeCheck {
        if !allowed.covers(self.required()) {
            return ScopeCheck::Outside;
        }
        match self {
            Self::Exact(_) => ScopeCheck::Inside,
            Self::Bounded { within, .. } if allowed.covers(&within.0) => ScopeCheck::Inside,
            _ => ScopeCheck::Unresolved,
        }
    }

    /// Whether a finite upper bound includes `item`. Always false without a bound,
    /// so an owner can use this to gate a late effect.
    pub fn bound_contains(self, item: &E) -> bool {
        match self {
            Self::Exact(items) => items.binary_search(item).is_ok(),
            Self::Bounded { within, .. } => within.contains(item),
            Self::Partial(_) | Self::Unknown => false,
        }
    }
}

/// Required effects that fall outside their own stated bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutOfScope<E>(pub Vec<E>);

impl<E> fmt::Display for OutOfScope<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} required effects exceed the bound", self.0.len())
    }
}

impl<E: fmt::Debug> std::error::Error for OutOfScope<E> {}

/// An owned statement about one dimension. Defaults to unknown.
///
/// Equivalent statements are normalised: a bound equal to its requirements is exact,
/// and an empty partial list is unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim<E> {
    required: Scope<E>,
    limit: Limit<E>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Limit<E> {
    Required,
    Within(Scope<E>),
    Open,
}

impl<E> Default for Claim<E> {
    fn default() -> Self {
        Self {
            required: Scope::default(),
            limit: Limit::Open,
        }
    }
}

impl<E> Claim<E> {
    /// Omit any assertion about this dimension.
    pub fn unknown() -> Self {
        Self::default()
    }

    /// Inspect the strength and contents of the claim.
    pub fn coverage(&self) -> Coverage<'_, E> {
        let required = self.required.as_slice();
        match &self.limit {
            Limit::Required => Coverage::Exact(required),
            Limit::Within(within) => Coverage::Bounded { required, within },
            Limit::Open if required.is_empty() => Coverage::Unknown,
            Limit::Open => Coverage::Partial(required),
        }
    }

    fn upper(&self) -> Option<&Scope<E>> {
        match &self.limit {
            Limit::Required => Some(&self.required),
            Limit::Within(within) => Some(within),
            Limit::Open => None,
        }
    }
}

impl<E: Ord> Claim<E> {
    /// The complete set. Include every relevant effect, also from retries and cleanup.
    pub fn exact(items: impl IntoIterator<Item = E>) -> Self {
        Self {
            required: Scope::new(items),
            limit: Limit::Required,
        }
    }

    /// States that nothing happens in this dimension.
    pub fn none() -> Self {
        Self::exact([])
    }

    /// Known effects without an upper bound.
    pub fn partial(items: impl IntoIterator<Item = E>) -> Self {
        Self {
            required: Scope::new(items),
            limit: Limit::Open,
        }
    }

    /// No effect is certain, but the owner enforces `within`.
    pub fn at_most(within: Scope<E>) -> Self {
        Self::from_bounds(Scope::default(), Some(within))
    }

    /// Certain effects plus a bound the owner enforces on everything else.
    pub fn bounded(
        required: impl IntoIterator<Item = E>,
        within: Scope<E>,
    ) -> Result<Self, OutOfScope<E>> {
        let required = Scope::new(required);
        if within.covers(&required.0) {
            return Ok(Self::from_bounds(required, Some(within)));
        }
        let outside = required.0.into_iter().filter(|item| !within.contains(item));
        Err(OutOfScope(outside.collect()))
    }

    fn from_bounds(required: Scope<E>, upper: Option<Scope<E>>) -> Self {
        let limit = match upper {
            None => Limit::Open,
            Some(within) if within == required => Limit::Required,
            Some(within) => Limit::Within(within),
        };
        Self { required, limit }
    }
}

impl<E: Clone + Ord> Claim<E> {
    /// Both steps occur. The result has a bound only if both steps do.
    pub fn and(&self, other: &Self) -> Self {
        Self::from_bounds(self.required.union(&other.required), self.join(other))
    }

    /// One alternative occurs. Only shared requirements remain certain.
    pub fn or(&self, other: &Self) -> Self {
        let required = self.required.intersection(&other.required);
        Self::from_bounds(required, self.join(other))
    }

    fn join(&self, other: &Self) -> Option<Scope<E>> {
        Some(self.upper()?.union(other.upper()?))
    }
}

/// The admission boundary a report describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectPhase {
    /// Gathering evidence.
    Inspection,
    /// Preparing a private proposal.
    Preparation,
    /// Applying the chosen action.
    Publication,
    /// Subsequent work under a separate admission.
    FollowUp,
}

/// Where a report came from. These are unauthenticated labels. The receiver decides
/// whether the issuer may attest to a fact and whether the evidence is current.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Provenance {
    /// Name of the party supplying this evidence.
    pub issuer: String,
    /// Authority associated with this claim, when known.
    pub authority: Option<ResourceId>,
    /// Stable operation name and schema version.
    pub operation: Option<(String, u16)>,
    /// Generation of the reported evidence.
    pub generation: Option<u64>,
    /// Evidence for the target version.
    pub target: Option<ResourceId>,
    /// Identity of the resolved input.
    pub input: Option<ResourceId>,
    /// Stage of work described by this report.
    pub phase: Option<EffectPhase>,
}

impl Provenance {
    /// Records the issuer. Set other fields with struct update syntax.
    pub fn new(issuer: impl Into<String>) -> Self {
        Self {
            issuer: issuer.into(),
            authority: None,
            operation: None,
            generation: None,
            target: None,
            input: None,
            phase: None,
        }
    }
}

/// Finite scopes for the dimensions that need authority. Defaults to nothing.
///
/// Impact is absent because being affected requires no access.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grant {
    /// Permitted reads.
    pub reads: Scope<ResourceId>,
    /// Permitted mutations and stores.
    pub changes: Scope<Change>,
    /// Permitted disclosures.
    pub transfers: Scope<Transfer>,
    /// Permitted executions.
    pub executions: Scope<Execution>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Report {
    reads: Claim<ResourceId>,
    changes: Claim<Change>,
    transfers: Claim<Transfer>,
    executions: Claim<Execution>,
    impact: Claim<ResourceId>,
    // One entry per distinct contributor. None marks an unattributed one.
    sources: Vec<Option<Provenance>>,
}

/// A report for one stage. Reports cannot be converted between stages.
pub struct Effects<S> {
    report: Report,
    stage: PhantomData<S>,
}

impl<S> Default for Effects<S> {
    fn default() -> Self {
        Self::from_report(Report::default())
    }
}

impl<S> Clone for Effects<S> {
    fn clone(&self) -> Self {
        Self::from_report(self.report.clone())
    }
}

impl<S> PartialEq for Effects<S> {
    fn eq(&self, other: &Self) -> bool {
        self.report == other.report
    }
}

impl<S> Eq for Effects<S> {}

impl<S> fmt::Debug for Effects<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Effects")
            .field("stage", &self.stage)
            .field("reads", &self.reads())
            .field("changes", &self.changes())
            .field("transfers", &self.transfers())
            .field("executions", &self.executions())
            .field("impact", &self.impact())
            .field("sources", &self.report.sources)
            .finish()
    }
}

impl<S> Effects<S> {
    fn from_report(report: Report) -> Self {
        Self {
            report,
            stage: PhantomData,
        }
    }

    /// A report with every dimension unknown.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set read coverage.
    pub fn with_reads(mut self, claim: Claim<ResourceId>) -> Self {
        self.report.reads = claim;
        self
    }

    /// Set mutation coverage.
    pub fn with_changes(mut self, claim: Claim<Change>) -> Self {
        self.report.changes = claim;
        self
    }

    /// Set disclosure coverage.
    pub fn with_transfers(mut self, claim: Claim<Transfer>) -> Self {
        self.report.transfers = claim;
        self
    }

    /// Set execution coverage.
    pub fn with_executions(mut self, claim: Claim<Execution>) -> Self {
        self.report.executions = claim;
        self
    }

    /// Set the coverage of dependent resources affected indirectly.
    pub fn with_impact(mut self, claim: Claim<ResourceId>) -> Self {
        self.report.impact = claim;
        self
    }

    /// Attributes the whole report to one source, replacing earlier sources.
    pub fn with_provenance(mut self, source: Provenance) -> Self {
        self.report.sources = vec![Some(source)];
        self
    }

    /// Evidence for reading resources.
    pub fn reads(&self) -> Coverage<'_, ResourceId> {
        self.report.reads.coverage()
    }

    /// Evidence for mutating resources.
    pub fn changes(&self) -> Coverage<'_, Change> {
        self.report.changes.coverage()
    }

    /// Evidence for disclosing data.
    pub fn transfers(&self) -> Coverage<'_, Transfer> {
        self.report.transfers.coverage()
    }

    /// Evidence for starting other work.
    pub fn executions(&self) -> Coverage<'_, Execution> {
        self.report.executions.coverage()
    }

    /// Resources that may be affected without being acted on.
    pub fn impact(&self) -> Coverage<'_, ResourceId> {
        self.report.impact.coverage()
    }

    /// The source, if a single one accounts for the whole report.
    pub fn provenance(&self) -> Option<&Provenance> {
        match self.report.sources.as_slice() {
            [Some(source)] => Some(source),
            _ => None,
        }
    }

    /// Every named contributor. Keep the original reports when a decision needs to
    /// know which contributor made a particular claim.
    pub fn sources(&self) -> impl Iterator<Item = &Provenance> {
        self.report.sources.iter().flatten()
    }

    /// Combines two steps that both occur.
    pub fn and(&self, other: &Self) -> Self {
        let (a, b) = (&self.report, &other.report);
        Self::from_report(Report {
            reads: a.reads.and(&b.reads),
            changes: a.changes.and(&b.changes),
            transfers: a.transfers.and(&b.transfers),
            executions: a.executions.and(&b.executions),
            impact: a.impact.and(&b.impact),
            sources: merge_sources(a, b),
        })
    }
}

fn merge_sources(a: &Report, b: &Report) -> Vec<Option<Provenance>> {
    let mut merged = Vec::new();
    for report in [a, b] {
        if report.sources.is_empty() && !merged.contains(&None) {
            merged.push(None);
        }
        for source in &report.sources {
            if !merged.contains(source) {
                merged.push(source.clone());
            }
        }
    }
    merged
}

impl Effects<Planned> {
    /// Combines alternatives of which one occurs. Keep the originals for precise
    /// decisions, since this can lose correlations between effects.
    pub fn or(&self, other: &Self) -> Self {
        let (a, b) = (&self.report, &other.report);
        Self::from_report(Report {
            reads: a.reads.or(&b.reads),
            changes: a.changes.or(&b.changes),
            transfers: a.transfers.or(&b.transfers),
            executions: a.executions.or(&b.executions),
            impact: a.impact.or(&b.impact),
            sources: merge_sources(a, b),
        })
    }

    /// Checks reads, changes, transfers and executions. Impact and anything outside
    /// this vocabulary, such as provider cost, need separate rules.
    pub fn check(&self, grant: &Grant) -> ScopeCheck {
        self.reads()
            .check(&grant.reads)
            .and(self.changes().check(&grant.changes))
            .and(self.transfers().check(&grant.transfers))
            .and(self.executions().check(&grant.executions))
    }
}

/// Typed facts and the plan for the proposed action. The access needed to perform the
/// inspection is a separate matter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspection<F> {
    facts: Evidence<F>,
    effects: Effects<Planned>,
}

impl<F> Default for Inspection<F> {
    fn default() -> Self {
        Self::new(Evidence::Unknown, Effects::default())
    }
}

impl<F> Inspection<F> {
    /// Combine typed application facts with the planned effects.
    pub fn new(facts: Evidence<F>, effects: Effects<Planned>) -> Self {
        Self { facts, effects }
    }

    /// The application’s evidence.
    pub fn facts(&self) -> &Evidence<F> {
        &self.facts
    }

    /// The corresponding publication plan.
    pub fn effects(&self) -> &Effects<Planned> {
        &self.effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: ResourceId = ResourceId(1);
    const B: ResourceId = ResourceId(2);
    const DRAFT: u8 = 1;
    const SAVE: u8 = 2;
    const DISCLOSE: u8 = 4;
    const UNIVERSE: u8 = 15;

    fn set(bits: u8) -> Scope<u8> {
        (0..4)
            .map(|n| 1 << n)
            .filter(|bit| bits & bit != 0)
            .collect()
    }

    fn subset(a: u8, b: u8) -> bool {
        a & !b == 0
    }

    fn claim(lower: u8, upper: u8) -> Claim<u8> {
        Claim::bounded(set(lower).0, set(upper)).unwrap()
    }

    fn states() -> Vec<(u8, u8)> {
        (0..=UNIVERSE)
            .flat_map(|lo| (0..=UNIVERSE).map(move |hi| (lo, hi)))
            .filter(|&(lo, hi)| subset(lo, hi))
            .collect()
    }

    fn possible(lower: u8, upper: u8) -> impl Iterator<Item = u8> {
        (0..=UNIVERSE).filter(move |&x| subset(lower, x) && subset(x, upper))
    }

    // Ports checks/effect_model.py.
    #[test]
    fn scope_decisions_match_the_model() {
        let (mut checks, mut shortcuts) = (0, 0);
        for (lo, hi) in states() {
            for allowed in 0..=UNIVERSE {
                let fits = possible(lo, hi).filter(|&x| subset(x, allowed)).count();
                let expected = match fits {
                    0 => ScopeCheck::Outside,
                    n if n == possible(lo, hi).count() => ScopeCheck::Inside,
                    _ => ScopeCheck::Unresolved,
                };
                let actual = claim(lo, hi).coverage().check(&set(allowed));
                assert_eq!(actual, expected, "{lo} {hi} {allowed}");
                if subset(lo, allowed) && expected != ScopeCheck::Inside {
                    shortcuts += 1;
                }
                checks += 1;
            }
        }
        assert_eq!((checks, shortcuts), (1296, 369));

        let decide = |lo, hi, allowed| claim(lo, hi).coverage().check(&set(allowed));
        assert_eq!(decide(DRAFT, DRAFT | SAVE, DRAFT), ScopeCheck::Unresolved);
        assert_eq!(
            decide(DRAFT, DRAFT | SAVE, DRAFT | SAVE),
            ScopeCheck::Inside
        );
        assert_eq!(
            decide(DRAFT | DISCLOSE, UNIVERSE, DRAFT | SAVE),
            ScopeCheck::Outside
        );
        assert_eq!(decide(0, UNIVERSE, DRAFT), ScopeCheck::Unresolved);
        assert_eq!(decide(0, 0, DRAFT), ScopeCheck::Inside);
    }

    #[test]
    fn compositions_match_the_model() {
        let mut pairs = 0;
        for (a, b) in states() {
            for (c, d) in states() {
                let (left, right) = (claim(a, b), claim(c, d));
                let both = left.and(&right);
                assert_eq!(both, claim(a | c, b | d));
                let mut reached = [false; 16];
                for x in possible(a, b) {
                    for y in possible(c, d) {
                        reached[usize::from(x | y)] = true;
                    }
                }
                for x in 0..=UNIVERSE {
                    let described = subset(a | c, x) && subset(x, b | d);
                    assert_eq!(reached[usize::from(x)], described);
                }

                let either = left.or(&right);
                assert_eq!(either, claim(a & c, b | d));
                for x in possible(a, b).chain(possible(c, d)) {
                    assert!(set(x).covers(either.coverage().required()));
                    assert!(either.upper().unwrap().covers(&set(x).0));
                }
                pairs += 1;
            }
        }
        assert_eq!(pairs, 6561);
    }

    #[test]
    fn an_open_side_removes_the_bound() {
        let open = Claim::partial([1, 2]);
        for closed in [Claim::exact([2, 3]), claim(2, 6)] {
            for joined in [open.and(&closed), closed.and(&open)] {
                assert_eq!(joined.upper(), None);
                assert!(joined.required.covers(&[1, 2]));
            }
            assert_eq!(open.or(&closed), Claim::partial([2]));
            assert_eq!(closed.or(&open), Claim::partial([2]));
            assert_eq!(closed.or(&Claim::unknown()), Claim::unknown());
        }
        assert_eq!(
            Claim::unknown().and(&Claim::exact([1])),
            Claim::partial([1])
        );
        assert_eq!(Claim::<u8>::unknown().and(&Claim::none()), Claim::unknown());
    }

    #[test]
    fn missing_bounds_never_pass() {
        let all = set(UNIVERSE);
        assert_eq!(
            Claim::unknown().coverage().check(&all),
            ScopeCheck::Unresolved
        );
        let partial = Claim::partial([1]);
        assert_eq!(partial.coverage().check(&all), ScopeCheck::Unresolved);
        assert_eq!(partial.coverage().check(&set(2)), ScopeCheck::Outside);
        assert!(!partial.coverage().bound_contains(&1));
        assert!(!Claim::unknown().coverage().bound_contains(&1));
    }

    #[test]
    fn bounds_are_validated_and_enforceable() {
        assert_eq!(
            Claim::bounded([3, 1, 4], Scope::new([1])),
            Err(OutOfScope(vec![3, 4]))
        );
        let claim = Claim::bounded([1, 1], Scope::new([2, 1, 2])).unwrap();
        assert_eq!(
            claim.coverage(),
            Coverage::Bounded {
                required: &[1],
                within: &Scope::new([1, 2]),
            }
        );
        assert!(claim.coverage().bound_contains(&2));
        assert!(!claim.coverage().bound_contains(&3));
        let exact = Claim::exact([2, 1, 2]);
        assert_eq!(exact.coverage(), Coverage::Exact(&[1, 2]));
        assert!(exact.coverage().bound_contains(&2));
        assert!(!exact.coverage().bound_contains(&3));
        assert_eq!(Claim::<u8>::at_most(Scope::default()), Claim::none());
    }

    fn closed_plan() -> Effects<Planned> {
        Effects::default()
            .with_reads(Claim::exact([A]))
            .with_changes(Claim::exact([Change::update(A, Store::Working)]))
            .with_transfers(Claim::none())
            .with_executions(Claim::none())
    }

    #[test]
    fn grants_cover_every_dimension_except_impact() {
        let grant = Grant {
            reads: Scope::new([A]),
            changes: Scope::new([Change::update(A, Store::Working)]),
            ..Grant::default()
        };
        let plan = closed_plan();
        assert!(matches!(plan.impact(), Coverage::Unknown));
        assert_eq!(plan.check(&grant), ScopeCheck::Inside);
        assert_eq!(plan.check(&Grant::default()), ScopeCheck::Outside);
        assert_eq!(
            Effects::<Planned>::default().check(&grant),
            ScopeCheck::Unresolved
        );

        let transfer = Transfer {
            data: A,
            destination: B,
        };
        let execution = Execution {
            program: A,
            environment: B,
        };
        let saved = Change::update(A, Store::ProjectFiles);
        for (outside, unknown) in [
            (
                plan.clone().with_reads(Claim::partial([B])),
                plan.clone().with_reads(Claim::unknown()),
            ),
            (
                plan.clone().with_changes(Claim::partial([saved])),
                plan.clone().with_changes(Claim::unknown()),
            ),
            (
                plan.clone().with_transfers(Claim::partial([transfer])),
                plan.clone().with_transfers(Claim::unknown()),
            ),
            (
                plan.clone().with_executions(Claim::partial([execution])),
                plan.clone().with_executions(Claim::unknown()),
            ),
        ] {
            assert_eq!(outside.check(&grant), ScopeCheck::Outside);
            assert_eq!(unknown.check(&grant), ScopeCheck::Unresolved);
            assert_eq!(plan.and(&outside).check(&grant), ScopeCheck::Outside);
            assert_eq!(plan.or(&outside).check(&grant), ScopeCheck::Unresolved);
        }
    }

    #[test]
    fn report_composition_keeps_dimensions_apart() {
        fn report(id: ResourceId) -> Effects<Planned> {
            let other = ResourceId(id.0 + 10);
            Effects::new()
                .with_reads(Claim::exact([id]))
                .with_changes(Claim::exact([Change::moved(id, other, Store::Working)]))
                .with_transfers(Claim::exact([Transfer {
                    data: id,
                    destination: other,
                }]))
                .with_executions(Claim::exact([Execution {
                    program: id,
                    environment: other,
                }]))
                .with_impact(Claim::exact([other]))
        }
        let (a, b) = (report(A), report(B));
        for (joined, count) in [(a.and(&b), 2), (a.or(&b), 0)] {
            assert_eq!(joined.reads().required().len(), count);
            assert_eq!(joined.changes().required().len(), count);
            assert_eq!(joined.transfers().required().len(), count);
            assert_eq!(joined.executions().required().len(), count);
            assert_eq!(joined.impact().required().len(), count);
            assert!(joined.reads().bound_contains(&B));
            assert!(joined.impact().bound_contains(&ResourceId(12)));
        }
    }

    #[test]
    fn combined_reports_do_not_misattribute_sources() {
        let editor = Provenance {
            phase: Some(EffectPhase::Publication),
            ..Provenance::new("editor")
        };
        let plain = closed_plan();
        let named = closed_plan().with_provenance(editor.clone());
        let build = closed_plan().with_provenance(Provenance::new("build"));
        assert_eq!(plain.provenance(), None);
        assert_eq!(named.and(&named).provenance(), Some(&editor));
        for mixed in [named.and(&plain), plain.or(&named)] {
            assert_eq!(mixed.provenance(), None);
            assert_eq!(mixed.sources().collect::<Vec<_>>(), [&editor]);
            assert_eq!(mixed.and(&named).provenance(), None);
        }
        assert_eq!(named.and(&build).provenance(), None);
        assert_eq!(named.and(&build).sources().count(), 2);
    }

    struct ResizeFacts {
        new_size: (u32, u32),
    }

    // The next two functions are copied from docs/effects.md.
    fn resize_summary(inspection: &Inspection<ResizeFacts>) -> Option<String> {
        let Evidence::Known(facts) = inspection.facts() else {
            return None;
        };
        let (w, h) = facts.new_size;
        let impact = match inspection.effects().impact() {
            Coverage::Exact(clips) => format!("{} referencing clips", clips.len()),
            Coverage::Partial(clips) => format!("at least {} referencing clips", clips.len()),
            _ => "reference count unavailable".into(),
        };
        Some(format!("Resize to {w} × {h} · {impact}"))
    }

    fn project_files_untouched(plan: &Effects<Planned>) -> Option<bool> {
        let touches = |change: &Change| matches!(change.store, Store::ProjectFiles);
        match plan.changes() {
            Coverage::Exact(items) if items.iter().any(touches) => Some(false),
            Coverage::Exact(items) if items.iter().all(|c| !matches!(c.store, Store::Other)) => {
                Some(true)
            }
            Coverage::Bounded { required, .. } | Coverage::Partial(required)
                if required.iter().any(touches) =>
            {
                Some(false)
            }
            _ => None,
        }
    }

    #[test]
    fn design_examples_work() {
        let facts = || {
            Evidence::Known(ResizeFacts {
                new_size: (1920, 1080),
            })
        };
        let summary = |claim| {
            let effects = Effects::default().with_impact(claim);
            resize_summary(&Inspection::new(facts(), effects)).unwrap()
        };
        assert_eq!(
            summary(Claim::exact([A, B])),
            "Resize to 1920 × 1080 · 2 referencing clips"
        );
        assert!(summary(Claim::partial([A])).ends_with("at least 1 referencing clips"));
        assert!(summary(Claim::unknown()).ends_with("unavailable"));
        assert_eq!(resize_summary(&Inspection::default()), None);

        let changes = |claim| project_files_untouched(&Effects::default().with_changes(claim));
        assert_eq!(changes(Claim::none()), Some(true));
        assert_eq!(
            changes(Claim::exact([Change::create(A, Store::Recovery)])),
            Some(true)
        );
        assert_eq!(
            changes(Claim::partial([Change::delete(A, Store::ProjectFiles)])),
            Some(false)
        );
        assert_eq!(
            changes(Claim::exact([Change::update(A, Store::Other)])),
            None
        );
        assert_eq!(changes(Claim::unknown()), None);
    }

    #[test]
    fn every_stage_defaults_to_unknown() {
        fn check<S>() {
            let report = Effects::<S>::default();
            assert_eq!(report.reads(), Coverage::Unknown);
            assert_eq!(report.changes(), Coverage::Unknown);
            assert_eq!(report.transfers(), Coverage::Unknown);
            assert_eq!(report.executions(), Coverage::Unknown);
            assert_eq!(report.impact(), Coverage::Unknown);
            assert_eq!(report.provenance(), None);
            assert_eq!(report, report.clone());
            assert!(format!("{report:?}").contains("Unknown"));
        }
        check::<Declared>();
        check::<Planned>();
        check::<Observed>();
    }
}
