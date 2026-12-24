//! Proposals, decisions and one-time publication for an operation's owner.
//!
//! A [`ReviewBook`] keeps the facts of a proposal (`D`) apart from the decision
//! about it (`A`). Callers hold only opaque handles. Put the book behind the
//! same lock as the publication target, and hold it from
//! [`commit`](ReviewBook::commit) until the returned data is published.
//!
//! A [`ReviewDraft`] is what the owner files for one generation. A host with its
//! own type for an edit still being decided can put it in [`ReviewDraft::data`].

use std::{collections::BTreeMap, marker::PhantomData, sync::Arc};

use crate::{Effects, Failure, Operation, Planned, Reviewable};

/// Identifies one generation of a proposal within its book.
///
/// Include it in the canonical request given to a receipt book, so that a retry
/// still matches after the proposal is published. Two books can issue equal IDs.
/// If they share a receipt book, the request must also say which book it means.
/// The operation key does that if each operation has one review book. The ID
/// confers no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReviewId {
    proposal: u64,
    generation: u64,
}

/// A view of one exact generation of a proposal. Holding it confers no
/// authority to publish.
pub struct Prepared<O: Reviewable> {
    book: Arc<()>,
    proposal: u64,
    generation: u64,
    shown: Arc<Shown<O>>,
}

struct Shown<O: Reviewable> {
    preview: O::Preview,
    publication: Effects<Planned>,
}

impl<O: Reviewable> Prepared<O> {
    /// The effects planned for publication.
    pub fn publication(&self) -> &Effects<Planned> {
        &self.shown.publication
    }

    /// Public preview for this exact generation.
    pub fn preview(&self) -> &O::Preview {
        &self.shown.preview
    }

    /// Readable even after the proposal is revised or closed.
    pub fn id(&self) -> ReviewId {
        ReviewId {
            proposal: self.proposal,
            generation: self.generation,
        }
    }
}

impl<O: Reviewable> Clone for Prepared<O> {
    fn clone(&self) -> Self {
        Self {
            book: self.book.clone(),
            proposal: self.proposal,
            generation: self.generation,
            shown: self.shown.clone(),
        }
    }
}

/// Permission to publish one exact generation, once. It cannot be cloned and
/// only a [`ReviewBook`] can issue it.
#[must_use]
pub struct Approval<O: Reviewable> {
    book: Arc<()>,
    proposal: u64,
    decision: u64,
    operation: PhantomData<fn() -> O>,
}

/// What an owner supplies for one generation of a proposal.
pub struct ReviewDraft<O: Reviewable, D = (<O as Operation>::Target, O)> {
    /// Private to the owner: the exact change and the evidence it relied on.
    pub data: D,
    /// Shown to reviewers.
    pub preview: O::Preview,
    /// Shown to reviewers.
    pub publication: Effects<Planned>,
}

impl<O: Reviewable, D> ReviewDraft<O, D> {
    /// A draft with default publication effects.
    pub fn new(data: D, preview: O::Preview) -> Self {
        Self {
            data,
            preview,
            publication: Effects::default(),
        }
    }

    /// Supply an explicit effect report for publication.
    pub fn with_publication(mut self, publication: Effects<Planned>) -> Self {
        self.publication = publication;
        self
    }
}

/// A proposal removed from the book for publication.
#[must_use = "publish the data, or the draft is lost"]
pub struct Committed<D, A> {
    /// Owner data removed from the private proposal.
    pub data: D,
    /// The decision that authorised this publication.
    pub authority: A,
}

struct Entry<O: Reviewable, D, A> {
    generation: u64,
    data: D,
    shown: Arc<Shown<O>>,
    decision: Option<(u64, A)>,
}

/// An owner's open proposals for one operation.
///
/// `D` is the owner's private data for a proposal. `A` records who decided and
/// under what authority. Failures are reported as:
///
/// - `Invalid`: the handle came from another book, or the approval is for
///   another proposal.
/// - `Stale`: the proposal was revised, or the approval was replaced or revoked.
/// - `Conflict`: the proposal was already committed or discarded.
///
/// Proposals stay until committed, discarded or dropped by
/// [`retain`](ReviewBook::retain).
pub struct ReviewBook<O: Reviewable, D = (<O as Operation>::Target, O), A = ()> {
    identity: Arc<()>,
    next_proposal: u64,
    next_decision: u64,
    entries: BTreeMap<u64, Entry<O, D, A>>,
}

impl<O: Reviewable, D, A> Default for ReviewBook<O, D, A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<O: Reviewable, D, A> ReviewBook<O, D, A> {
    /// Start an independent review authority.
    pub fn new() -> Self {
        Self {
            identity: Arc::new(()),
            next_proposal: 0,
            next_decision: 0,
            entries: BTreeMap::new(),
        }
    }

    /// Open a proposal. The owner has already validated the draft.
    pub fn prepare(&mut self, draft: ReviewDraft<O, D>) -> Prepared<O> {
        let proposal = self.next_proposal;
        self.next_proposal += 1;
        let entry = Entry::new(0, draft);
        let prepared = self.handle(proposal, &entry);
        self.entries.insert(proposal, entry);
        prepared
    }

    /// Replace the current generation. `edit` runs only if `prepared` is
    /// current, and an error leaves the proposal and its decision unchanged.
    /// On success every earlier handle and approval is stale.
    pub fn revise(
        &mut self,
        prepared: &Prepared<O>,
        edit: impl FnOnce(&D) -> Result<ReviewDraft<O, D>, Failure<O::Error>>,
    ) -> Result<Prepared<O>, Failure<O::Error>> {
        let entry = self.current_mut(prepared)?;
        *entry = Entry::new(entry.generation + 1, edit(&entry.data)?);
        self.latest(prepared)
    }

    /// The newest generation of the proposal behind a possibly stale handle.
    /// Check that the caller may see it before returning it to them.
    pub fn latest(&self, prepared: &Prepared<O>) -> Result<Prepared<O>, Failure<O::Error>> {
        self.check_book(&prepared.book)?;
        let entry = self
            .entries
            .get(&prepared.proposal)
            .ok_or(Failure::Conflict)?;
        Ok(self.handle(prepared.proposal, entry))
    }

    /// The owner's private data for the current generation.
    pub fn data(&self, prepared: &Prepared<O>) -> Result<&D, Failure<O::Error>> {
        self.check_book(&prepared.book)?;
        let entry = self
            .entries
            .get(&prepared.proposal)
            .ok_or(Failure::Conflict)?;
        entry.check(prepared)?;
        Ok(&entry.data)
    }

    /// Record a decision to publish exactly this generation.
    ///
    /// `authorise` must establish that the reviewer may decide, and returns the
    /// authority to record. A new approval replaces an unspent earlier one.
    pub fn approve(
        &mut self,
        prepared: &Prepared<O>,
        authorise: impl FnOnce(&D) -> Result<A, Failure<O::Error>>,
    ) -> Result<Approval<O>, Failure<O::Error>> {
        let decision = self.next_decision;
        let entry = self.current_mut(prepared)?;
        entry.decision = Some((decision, authorise(&entry.data)?));
        self.next_decision += 1;
        Ok(Approval {
            book: self.identity.clone(),
            proposal: prepared.proposal,
            decision,
            operation: PhantomData,
        })
    }

    /// Withdraw any unspent approval and keep the proposal, as when declining.
    pub fn revoke(&mut self, prepared: &Prepared<O>) -> Result<(), Failure<O::Error>> {
        self.current_mut(prepared)?.decision = None;
        Ok(())
    }

    /// Spend an approval and take the data to publish.
    ///
    /// `revalidate` checks current access, evidence and the recorded authority.
    /// If it fails the proposal is kept, and publishing needs a new approval.
    /// On success the proposal is gone, so no other request can publish it.
    /// Look up the invocation's receipt before calling this.
    pub fn commit(
        &mut self,
        prepared: &Prepared<O>,
        approval: Approval<O>,
        revalidate: impl FnOnce(&D, &A) -> Result<(), Failure<O::Error>>,
    ) -> Result<Committed<D, A>, Failure<O::Error>> {
        self.check_book(&approval.book)?;
        if approval.proposal != prepared.proposal {
            return Err(Failure::Invalid);
        }
        let entry = self.current_mut(prepared)?;
        let (_, authority) = entry
            .decision
            .take_if(|(decision, _)| *decision == approval.decision)
            .ok_or(Failure::Stale)?;
        revalidate(&entry.data, &authority)?;
        let entry = self
            .entries
            .remove(&prepared.proposal)
            .ok_or(Failure::Conflict)?;
        Ok(Committed {
            data: entry.data,
            authority,
        })
    }

    /// Close the current generation without publishing and recover its data.
    pub fn discard(&mut self, prepared: &Prepared<O>) -> Result<D, Failure<O::Error>> {
        self.current_mut(prepared)?;
        self.entries
            .remove(&prepared.proposal)
            .map(|entry| entry.data)
            .ok_or(Failure::Conflict)
    }

    /// Drop proposals the owner no longer wants to keep, including any whose
    /// handles were lost.
    pub fn retain(&mut self, mut keep: impl FnMut(&D) -> bool) {
        self.entries.retain(|_, entry| keep(&entry.data));
    }

    /// The number of open proposals.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether any proposal remains open.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn handle(&self, proposal: u64, entry: &Entry<O, D, A>) -> Prepared<O> {
        Prepared {
            book: self.identity.clone(),
            proposal,
            generation: entry.generation,
            shown: entry.shown.clone(),
        }
    }

    fn check_book(&self, book: &Arc<()>) -> Result<(), Failure<O::Error>> {
        if Arc::ptr_eq(&self.identity, book) {
            Ok(())
        } else {
            Err(Failure::Invalid)
        }
    }

    fn current_mut(
        &mut self,
        prepared: &Prepared<O>,
    ) -> Result<&mut Entry<O, D, A>, Failure<O::Error>> {
        self.check_book(&prepared.book)?;
        let entry = self
            .entries
            .get_mut(&prepared.proposal)
            .ok_or(Failure::Conflict)?;
        entry.check(prepared)?;
        Ok(entry)
    }
}

impl<O: Reviewable, D, A> Entry<O, D, A> {
    fn new(generation: u64, draft: ReviewDraft<O, D>) -> Self {
        Self {
            generation,
            data: draft.data,
            shown: Arc::new(Shown {
                preview: draft.preview,
                publication: draft.publication,
            }),
            decision: None,
        }
    }

    fn check(&self, prepared: &Prepared<O>) -> Result<(), Failure<O::Error>> {
        if self.generation == prepared.generation {
            Ok(())
        } else {
            Err(Failure::Stale)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::{Key, Reviewed};

    struct Replace;
    impl Operation for Replace {
        const KEY: Key = Key::new("test.replace", 1);
        type Target = ();
        type Path = Reviewed;
        type Output = ();
        type Error = ();
    }
    impl Reviewable for Replace {
        type Preview = &'static str;
    }

    type Book = ReviewBook<Replace, u32, &'static str>;

    fn open(book: &mut Book, data: u32) -> Prepared<Replace> {
        book.prepare(ReviewDraft::new(data, "diff"))
    }

    fn approve(book: &mut Book, prepared: &Prepared<Replace>) -> Approval<Replace> {
        ok(book.approve(prepared, |_| Ok("ana")))
    }

    fn ok<T>(result: Result<T, Failure<()>>) -> T {
        result.unwrap_or_else(|_| panic!("unexpected failure"))
    }

    #[test]
    fn commit_returns_the_data_and_decision_once() {
        let mut book = Book::new();
        let prepared = open(&mut book, 7);
        assert_eq!(*prepared.preview(), "diff");
        let approval = approve(&mut book, &prepared);
        let committed = ok(book.commit(&prepared, approval, |data, who| {
            assert_eq!((*data, *who), (7, "ana"));
            Ok(())
        }));
        assert_eq!((committed.data, committed.authority), (7, "ana"));
        assert!(book.is_empty());
        assert!(matches!(
            book.approve(&prepared, |_| Ok("ana")),
            Err(Failure::Conflict)
        ));
    }

    #[test]
    fn revision_retires_handles_and_approvals() {
        let mut book = Book::new();
        let old = open(&mut book, 1);
        let approval = approve(&mut book, &old);
        let new = ok(book.revise(&old, |data| Ok(ReviewDraft::new(data + 1, "new diff"))));
        assert!(matches!(book.data(&old), Err(Failure::Stale)));
        assert!(matches!(
            book.commit(&new, approval, |_, _| panic!("stale approval")),
            Err(Failure::Stale)
        ));
        let approval = approve(&mut book, &new);
        assert!(matches!(
            book.commit(&old, approval, |_, _| panic!("stale handle")),
            Err(Failure::Stale)
        ));
        let latest = ok(book.latest(&old));
        assert_eq!(*latest.preview(), "new diff");
        assert_eq!(*ok(book.data(&latest)), 2);
    }

    #[test]
    fn failed_revision_keeps_the_decision() {
        let mut book = Book::new();
        let prepared = open(&mut book, 1);
        let approval = approve(&mut book, &prepared);
        assert!(matches!(
            book.revise(&prepared, |_| Err(Failure::Domain(()))),
            Err(Failure::Domain(()))
        ));
        assert_eq!(ok(book.commit(&prepared, approval, |_, _| Ok(()))).data, 1);
    }

    #[test]
    fn failed_revalidation_keeps_the_draft() {
        let mut book = Book::new();
        let prepared = open(&mut book, 3);
        let approval = approve(&mut book, &prepared);
        assert!(matches!(
            book.commit(&prepared, approval, |_, _| Err(Failure::Denied)),
            Err(Failure::Denied)
        ));
        assert_eq!(*ok(book.data(&prepared)), 3);
        let approval = approve(&mut book, &prepared);
        assert_eq!(ok(book.commit(&prepared, approval, |_, _| Ok(()))).data, 3);
    }

    #[test]
    fn approvals_are_bound_to_one_book_and_proposal() {
        let (mut book, mut other) = (Book::new(), Book::new());
        let prepared = open(&mut book, 1);
        let foreign = open(&mut other, 1);
        let sibling = open(&mut book, 2);

        assert!(matches!(book.data(&foreign), Err(Failure::Invalid)));
        let approval = approve(&mut other, &foreign);
        assert!(matches!(
            book.commit(&prepared, approval, |_, _| Ok(())),
            Err(Failure::Invalid)
        ));
        let approval = approve(&mut book, &sibling);
        assert!(matches!(
            book.commit(&prepared, approval, |_, _| Ok(())),
            Err(Failure::Invalid)
        ));
        assert_eq!(book.len(), 2);
    }

    #[test]
    fn refused_replaced_and_revoked_decisions_cannot_commit() {
        let mut book = Book::new();
        let prepared = open(&mut book, 1);
        let first = approve(&mut book, &prepared);
        assert!(matches!(
            book.approve(&prepared, |_| Err(Failure::Denied)),
            Err(Failure::Denied)
        ));
        let second = approve(&mut book, &prepared);
        assert!(matches!(
            book.commit(&prepared, first, |_, _| Ok(())),
            Err(Failure::Stale)
        ));
        ok(book.revoke(&prepared));
        assert!(matches!(
            book.commit(&prepared, second, |_, _| Ok(())),
            Err(Failure::Stale)
        ));
        assert_eq!(ok(book.discard(&prepared)), 1);
    }

    #[test]
    fn concurrent_reviewers_publish_once() {
        let mut book = Book::new();
        let prepared = open(&mut book, 1);
        let book = Mutex::new(book);
        let published = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..16)
                .map(|_| {
                    scope.spawn(|| {
                        let approval = book.lock().unwrap().approve(&prepared, |_| Ok("ana"));
                        std::thread::yield_now();
                        approval.is_ok_and(|approval| {
                            let mut book = book.lock().unwrap();
                            book.commit(&prepared, approval, |_, _| Ok(())).is_ok()
                        })
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .filter(|published| *published)
                .count()
        });
        assert_eq!(published, 1);
        assert!(book.lock().unwrap().is_empty());
    }

    #[test]
    fn a_receipt_survives_its_spent_approval() {
        use crate::{Admission, InvocationId, Progress, ReceiptBook, ReceiptLimits};
        use std::time::{Duration, Instant};

        type Outcome = Result<u32, Failure<()>>;
        struct Owner {
            receipts: ReceiptBook<(&'static str, ReviewId), Outcome>,
            reviews: Book,
            published: Vec<u32>,
        }
        impl Owner {
            fn commit(
                &mut self,
                id: InvocationId,
                prepared: &Prepared<Replace>,
                approval: Approval<Replace>,
            ) -> Outcome {
                let now = Instant::now();
                let request = ("ana", prepared.id());
                let permit = match self.receipts.begin(id, &request, now)? {
                    Admission::Start(permit) => permit,
                    Admission::Existing(Progress::Complete(Ok(value))) => return Ok(*value),
                    Admission::Existing(Progress::Complete(Err(_))) => {
                        return Err(Failure::Conflict);
                    }
                    Admission::Existing(_) => return Err(Failure::UnknownOutcome(id)),
                };
                // Settle refusals too, so they do not hold a slot forever.
                let outcome = self.reviews.commit(prepared, approval, |_, _| Ok(()));
                let (reply, stored) = match outcome {
                    Ok(committed) => {
                        self.published.push(committed.data);
                        (Ok(committed.data), Ok(committed.data))
                    }
                    Err(failure) => (Err(failure), Err(Failure::Conflict)),
                };
                assert!(self.receipts.complete(permit, stored, now).is_ok());
                reply
            }
        }

        let limits = ReceiptLimits {
            capacity: 4,
            reservation: Duration::from_secs(60),
            outcome: Duration::from_secs(60),
        };
        let mut owner = Owner {
            receipts: ReceiptBook::new(1, limits),
            reviews: Book::new(),
            published: Vec::new(),
        };
        let prepared = open(&mut owner.reviews, 7);
        let other = open(&mut owner.reviews, 8);
        let request = ("ana", prepared.id());
        let now = Instant::now();
        let first = owner.receipts.reserve(request, now).unwrap();
        let second = owner.receipts.reserve(request, now).unwrap();

        let approval = approve(&mut owner.reviews, &prepared);
        assert_eq!(ok(owner.commit(first, &prepared, approval)), 7);
        // The spent token is gone, so these retries carry an unrelated one.
        let approval = approve(&mut owner.reviews, &other);
        assert_eq!(ok(owner.commit(first, &prepared, approval)), 7);
        let approval = approve(&mut owner.reviews, &other);
        assert!(owner.commit(second, &prepared, approval).is_err());
        assert_eq!(owner.published, [7]);
        assert_eq!(owner.receipts.unsettled().count(), 0);
    }

    #[test]
    fn approval_is_not_clone() {
        // Method resolution is ambiguous, and fails to compile, if it is.
        trait NotClone<Marker> {
            fn check() {}
        }
        impl<T> NotClone<()> for T {}
        impl<T: Clone> NotClone<u8> for T {}
        <Approval<Replace> as NotClone<_>>::check();
    }
}
