//! Bounded, in-memory admission and outcome records for an operation's owner.
//!
//! Reserve an ID, [`begin`](ReceiptBook::begin) it with the same request, then
//! settle it. Only one caller ever receives the [`Permit`] to perform the work.
//! Put the book behind the same lock as the owner's state when callers race.
//! It does not survive a restart, so effects that must be recoverable across
//! one also need durable evidence from the owner.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::{Failure, InvocationId, Progress};

/// Storage and retention limits for a [`ReceiptBook`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptLimits {
    /// Maximum records held, including reservations and unsettled work.
    pub capacity: usize,
    /// How long an ID may wait before it is begun.
    pub reservation: Duration,
    /// How long an outcome is kept once settled.
    pub outcome: Duration,
}

/// Why the book refused a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptError {
    /// Every slot holds a record that cannot yet be forgotten.
    Full,
    /// This book did not issue the ID, or the caller may not see it.
    Denied,
    /// The ID was reserved for a different request.
    Conflict,
}

impl<E> From<ReceiptError> for Failure<E> {
    fn from(error: ReceiptError) -> Self {
        match error {
            ReceiptError::Full => Failure::Unavailable,
            ReceiptError::Denied => Failure::Denied,
            ReceiptError::Conflict => Failure::Conflict,
        }
    }
}

/// The sole right to perform one admitted invocation.
///
/// Complete it with a refusal too: dropping it leaves the invocation pending
/// and its slot in use. If the worker is lost, call
/// [`ReceiptBook::mark_unknown`] and reconcile.
#[must_use = "perform the work, then pass the permit to ReceiptBook::complete"]
#[derive(Debug)]
pub struct Permit(InvocationId);

impl Permit {
    /// Identity of the admitted request.
    pub fn id(&self) -> InvocationId {
        self.0
    }
}

/// The result of presenting an ID for execution.
#[must_use]
pub enum Admission<'a, T> {
    /// Perform the work now. Returned at most once per ID.
    Start(Permit),
    /// Do not perform the work. This is what is known about the ID.
    Existing(Progress<&'a T>),
}

/// The invocation was not awaiting an outcome. Returns the rejected one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotOutstanding<T>(pub T);

enum State<T> {
    Reserved(Instant),
    Running,
    Unknown,
    Complete(Instant, T),
}

struct Record<R, T> {
    request: R,
    state: State<T>,
}

/// Records of requests `R` and their outcomes `T`.
///
/// `R` is the canonical request: include the operation key, target, arguments,
/// actor, review generation and every option that changes the effect. The book
/// compares it with `Eq`, never by hash.
///
/// Unsettled work is never evicted, and outcomes are never evicted early. A
/// book with no room refuses new reservations. IDs are issued in sequence, so
/// a forgotten ID is still recognised as expired and cannot run again.
pub struct ReceiptBook<R, T> {
    epoch: u64,
    next: u64,
    limits: ReceiptLimits,
    records: BTreeMap<u64, Record<R, T>>,
}

impl<R: Eq, T> ReceiptBook<R, T> {
    /// `epoch` must differ for every book whose IDs might be presented here,
    /// including books from earlier runs of the process.
    pub fn new(epoch: u64, limits: ReceiptLimits) -> Self {
        Self {
            epoch,
            next: 0,
            limits,
            records: BTreeMap::new(),
        }
    }

    /// Issue an ID for exactly this request. Nothing is admitted yet, so a
    /// caller that loses this reply can safely reserve again.
    pub fn reserve(&mut self, request: R, now: Instant) -> Result<InvocationId, ReceiptError> {
        self.sweep(now);
        let sequence = self.next;
        let next = sequence.checked_add(1).ok_or(ReceiptError::Full)?;
        if self.records.len() >= self.limits.capacity {
            return Err(ReceiptError::Full);
        }
        self.next = next;
        let state = State::Reserved(now);
        self.records.insert(sequence, Record { request, state });
        Ok(InvocationId(
            (u128::from(self.epoch) << 64) | u128::from(sequence),
        ))
    }

    /// Admit a reserved ID, or report what became of it.
    ///
    /// Call this before checking an approval. A committed invocation must stay
    /// readable after its approval is spent.
    pub fn begin(
        &mut self,
        id: InvocationId,
        request: &R,
        now: Instant,
    ) -> Result<Admission<'_, T>, ReceiptError> {
        self.sweep(now);
        let sequence = self.sequence(&id).ok_or(ReceiptError::Denied)?;
        let Some(record) = self.records.get_mut(&sequence) else {
            return Ok(Admission::Existing(Progress::Expired));
        };
        if record.request != *request {
            return Err(ReceiptError::Conflict);
        }
        if let State::Reserved(_) = record.state {
            record.state = State::Running;
            return Ok(Admission::Start(Permit(id)));
        }
        Ok(Admission::Existing(record.progress()))
    }

    /// Look up an ID. `permits` checks current access against the original
    /// request. A reservation that has not begun is reported as pending.
    ///
    /// `Expired` says nothing about whether the work happened. It needs no
    /// access check because the request has been forgotten too.
    pub fn status(
        &mut self,
        id: InvocationId,
        now: Instant,
        permits: impl FnOnce(&R) -> bool,
    ) -> Result<Progress<&T>, ReceiptError> {
        self.sweep(now);
        let sequence = self.sequence(&id).ok_or(ReceiptError::Denied)?;
        match self.records.get(&sequence) {
            None => Ok(Progress::Expired),
            Some(record) if permits(&record.request) => Ok(record.progress()),
            Some(_) => Err(ReceiptError::Denied),
        }
    }

    /// Record the outcome of admitted work. Fails if it was reconciled first.
    pub fn complete(
        &mut self,
        permit: Permit,
        outcome: T,
        now: Instant,
    ) -> Result<(), NotOutstanding<T>> {
        self.reconcile(permit.0, outcome, now)
    }

    /// Record that admitted work may or may not have taken effect. Returns
    /// false if the ID was not running.
    pub fn mark_unknown(&mut self, id: InvocationId) -> bool {
        let Some(record) = self.outstanding(&id) else {
            return false;
        };
        let running = matches!(record.state, State::Running);
        record.state = State::Unknown;
        running
    }

    /// Settle pending or unknown work from evidence held by the system that
    /// performed it. A timeout is not evidence. If the work provably never
    /// happened, record that as an outcome; another attempt needs a new ID.
    pub fn reconcile(
        &mut self,
        id: InvocationId,
        outcome: T,
        now: Instant,
    ) -> Result<(), NotOutstanding<T>> {
        match self.outstanding(&id) {
            Some(record) => {
                record.state = State::Complete(now, outcome);
                Ok(())
            }
            None => Err(NotOutstanding(outcome)),
        }
    }

    /// Admitted work that has no outcome yet, including unknown outcomes.
    pub fn unsettled(&self) -> impl Iterator<Item = (InvocationId, &R)> {
        let epoch = u128::from(self.epoch) << 64;
        self.records
            .iter()
            .filter(|(_, record)| matches!(record.state, State::Running | State::Unknown))
            .map(move |(sequence, record)| {
                (InvocationId(epoch | u128::from(*sequence)), &record.request)
            })
    }

    /// Forget expired reservations and outcomes. Other calls that take a time
    /// do this too; use it to release memory while idle.
    pub fn sweep(&mut self, now: Instant) {
        let limits = self.limits;
        self.records.retain(|_, record| match &record.state {
            State::Reserved(at) => now.saturating_duration_since(*at) < limits.reservation,
            State::Complete(at, _) => now.saturating_duration_since(*at) < limits.outcome,
            State::Running | State::Unknown => true,
        });
    }

    fn sequence(&self, id: &InvocationId) -> Option<u64> {
        let sequence = id.0 as u64;
        ((id.0 >> 64) as u64 == self.epoch && sequence < self.next).then_some(sequence)
    }

    fn outstanding(&mut self, id: &InvocationId) -> Option<&mut Record<R, T>> {
        let sequence = self.sequence(id)?;
        self.records
            .get_mut(&sequence)
            .filter(|record| matches!(record.state, State::Running | State::Unknown))
    }
}

impl<R, T> Record<R, T> {
    fn progress(&self) -> Progress<&T> {
        match &self.state {
            State::Reserved(_) | State::Running => Progress::Pending,
            State::Unknown => Progress::Unknown,
            State::Complete(_, outcome) => Progress::Complete(outcome),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    type Book = ReceiptBook<(&'static str, u32), u32>;
    const REQUEST: (&str, u32) = ("ana", 7);
    const SECOND: Duration = Duration::from_secs(1);

    fn book(capacity: usize) -> Book {
        ReceiptBook::new(
            9,
            ReceiptLimits {
                capacity,
                reservation: SECOND * 5,
                outcome: SECOND * 10,
            },
        )
    }

    fn start(book: &mut Book, id: InvocationId, now: Instant) -> Permit {
        match book.begin(id, &REQUEST, now) {
            Ok(Admission::Start(permit)) => permit,
            _ => panic!("expected admission"),
        }
    }

    #[test]
    fn replay_returns_the_original_outcome() {
        let (mut book, now) = (book(2), Instant::now());
        let id = book.reserve(REQUEST, now).unwrap();
        let permit = start(&mut book, id, now);
        assert!(matches!(
            book.begin(id, &REQUEST, now),
            Ok(Admission::Existing(Progress::Pending))
        ));
        book.complete(permit, 42, now).unwrap();
        assert!(matches!(
            book.begin(id, &REQUEST, now),
            Ok(Admission::Existing(Progress::Complete(42)))
        ));
    }

    #[test]
    fn a_different_request_conflicts_without_admission() {
        let (mut book, now) = (book(2), Instant::now());
        let id = book.reserve(REQUEST, now).unwrap();
        for other in [("ana", 8), ("ben", 7)] {
            assert!(matches!(
                book.begin(id, &other, now),
                Err(ReceiptError::Conflict)
            ));
        }
        let _permit = start(&mut book, id, now);
    }

    #[test]
    fn expired_ids_never_run() {
        let (mut book, now) = (book(1), Instant::now());
        let unused = book.reserve(REQUEST, now).unwrap();
        let later = now + SECOND * 5;
        assert!(matches!(
            book.begin(unused, &REQUEST, later),
            Ok(Admission::Existing(Progress::Expired))
        ));

        let used = book.reserve(REQUEST, later).unwrap();
        let permit = start(&mut book, used, later);
        book.complete(permit, 1, later).unwrap();
        let last = later + SECOND * 10;
        assert!(matches!(
            book.status(used, last, |_| true),
            Ok(Progress::Expired)
        ));
        let replacement = book.reserve(REQUEST, last).unwrap();
        assert_ne!(replacement.0, used.0);
        assert!(matches!(
            book.begin(used, &REQUEST, last),
            Ok(Admission::Existing(Progress::Expired))
        ));
    }

    #[test]
    fn unsettled_work_outlives_retention_and_holds_its_slot() {
        let (mut book, now) = (book(1), Instant::now());
        let id = book.reserve(REQUEST, now).unwrap();
        let permit = start(&mut book, id, now);
        let later = now + SECOND * 1000;
        assert!(matches!(
            book.reserve(REQUEST, later),
            Err(ReceiptError::Full)
        ));
        assert!(book.mark_unknown(id));
        assert!(!book.mark_unknown(id));
        assert!(matches!(
            book.begin(id, &REQUEST, later),
            Ok(Admission::Existing(Progress::Unknown))
        ));
        assert_eq!(book.unsettled().count(), 1);

        book.reconcile(id, 5, later).unwrap();
        assert_eq!(book.complete(permit, 6, later), Err(NotOutstanding(6)));
        assert!(matches!(
            book.status(id, later, |_| true),
            Ok(Progress::Complete(5))
        ));
        assert_eq!(book.unsettled().count(), 0);
    }

    #[test]
    fn unissued_foreign_and_hidden_ids_are_denied() {
        let (mut book, now) = (book(2), Instant::now());
        let id = book.reserve(REQUEST, now).unwrap();
        for forged in [id.0 + 1, id.0 as u64 as u128] {
            assert!(matches!(
                book.begin(InvocationId(forged), &REQUEST, now),
                Err(ReceiptError::Denied)
            ));
        }
        assert!(matches!(
            book.status(id, now, |request| request.0 == "ben"),
            Err(ReceiptError::Denied)
        ));
        // Work that never began has no outcome to reconcile.
        assert!(book.reconcile(id, 1, now).is_err());
    }

    #[test]
    fn concurrent_submissions_are_admitted_once() {
        let now = Instant::now();
        let mut book = book(1);
        let id = book.reserve(REQUEST, now).unwrap().0;
        let book = Arc::new(Mutex::new(book));
        let threads: Vec<_> = (0..16)
            .map(|_| {
                let book = book.clone();
                std::thread::spawn(move || {
                    matches!(
                        book.lock().unwrap().begin(InvocationId(id), &REQUEST, now),
                        Ok(Admission::Start(_))
                    )
                })
            })
            .collect();
        let started = threads.into_iter().map(|t| t.join().unwrap());
        assert_eq!(started.filter(|started| *started).count(), 1);
    }
}
