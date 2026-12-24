# Reviewed Operations and Receipts

Some operations should not run until somebody has seen what they will do. This page adds an approval step to such an operation, and then a receipt, so that a caller who loses the reply can find out what happened. The Rust examples on this page form one program.

If you have not defined an operation yet, start with [Getting Started](getting-started.md).

## How a review works

A **reviewed operation** runs in separate steps:

1. The caller asks the host to **prepare** the operation. The host works out the exact change and keeps it private. The caller gets a **proposal**, which is a handle with a preview. Nothing has changed yet.
2. A reviewer looks at the preview and **approves** it. The host issues an approval for that exact version of the proposal.
3. The caller asks the host to **commit** the proposal with the approval. The host checks everything again and makes the change.

Ergon supplies two in-memory helpers for the host. A **review book** (`ReviewBook`) keeps open proposals and their approvals. A **receipt book** (`ReceiptBook`) records what became of each request. You can implement the same traits without them if you have your own storage.

## Define a reviewed operation

This text editor can replace every match in a document. The operation's `Path` is `Reviewed`, and `Reviewable` names what a reviewer sees:

```rust
use ergon::{
    Action, Admission, Answer, Approval, Call, Catalog, Choice, Failure, Host, InvocationId, Key,
    Operation, Prepared, Progress, Proposal, ReceiptBook, ReceiptLimits, Recover, Review,
    ReviewBook, ReviewDraft, ReviewId, Reviewable, Reviewed, Session, Status,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
struct DocumentId(u32);

struct ReplaceAll {
    find: String,
    with: String,
}

#[derive(Clone, Debug, PartialEq)]
enum EditError {
    NoMatches,
}

impl Operation for ReplaceAll {
    const KEY: Key = Key::new("text.replace-all", 1);
    type Target = DocumentId;
    type Output = u32; // The document's new version.
    type Error = EditError;
    type Path = Reviewed;
}

impl Reviewable for ReplaceAll {
    type Preview = String;
}
```

## Write the host

The host keeps the document, the review book, and the receipt book together. `Change` is the private data behind each proposal. It records the version it was based on:

```rust
struct Document {
    id: DocumentId,
    version: u32,
    text: String,
}

struct Change {
    document: DocumentId,
    based_on: u32,
    text: String,
}

/// Stored with each approval, so that the host knows who allowed the change.
#[derive(Clone, Copy)]
struct Reviewer {
    account: u32,
    can_publish: bool,
}

/// Everything that identifies one commit request.
type Request = (Key, ReviewId);

struct Editor {
    document: Document,
    reviews: ReviewBook<ReplaceAll, Change, Reviewer>,
    receipts: ReceiptBook<Request, Answer<ReplaceAll>>,
}

impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
}
```

Implement `Review` for the operation. `prepare` computes the change once and files it. `commit` publishes that same change:

```rust
impl Review<ReplaceAll> for Editor {
    fn prepare(
        &mut self,
        _: Call<'_>,
        target: DocumentId,
        args: ReplaceAll,
    ) -> Proposal<ReplaceAll> {
        let document = &self.document;
        if target != document.id {
            return Err(Failure::Stale);
        }
        if args.find.is_empty() {
            return Err(Failure::Invalid);
        }
        let matches = document.text.matches(&args.find).count();
        if matches == 0 {
            return Err(Failure::Domain(EditError::NoMatches));
        }
        let change = Change {
            document: document.id,
            based_on: document.version,
            text: document.text.replace(&args.find, &args.with),
        };
        let preview = format!("Replace {matches} matches\n\n{}", change.text);
        Ok(self.reviews.prepare(ReviewDraft::new(change, preview)))
    }

    fn commit(
        &mut self,
        call: Call<'_>,
        prepared: &Prepared<ReplaceAll>,
        approval: Approval<ReplaceAll>,
    ) -> Answer<ReplaceAll> {
        let now = Instant::now();
        let id = call.invocation().ok_or(Failure::Invalid)?;

        // Look for a receipt first. The work starts at most once for each ID.
        let request = (call.key, prepared.id());
        let permit = match self.receipts.begin(id, &request, now)? {
            Admission::Start(permit) => permit,
            Admission::Existing(Progress::Complete(answer)) => return answer.clone(),
            Admission::Existing(_) => return Err(Failure::UnknownOutcome(id)),
        };

        // Spend the approval, but only if the document is as the reviewer saw it.
        let document = &mut self.document;
        let answer = self
            .reviews
            .commit(prepared, approval, |change, _reviewer| {
                let current = change.document == document.id && change.based_on == document.version;
                if current { Ok(()) } else { Err(Failure::Stale) }
            })
            .map(|committed| {
                document.text = committed.data.text;
                document.version += 1;
                document.version
            });

        // Record refusals too, so that they do not hold a slot forever.
        let recorded = self.receipts.complete(permit, answer.clone(), now);
        assert!(recorded.is_ok());
        answer
    }
}
```

The preview here is plain text, but it can be any type, such as a structured diff. A draft can also carry a [description of its effects](effects.md), added with `ReviewDraft::with_publication`, for a reviewer or a permission policy to check.

## Decide who can approve

A session can prepare and commit, but it has no method to approve. Approval belongs to a separate route that only your reviewers can reach. The function you pass to `ReviewBook::approve` checks the reviewer and returns the authority to record:

```rust
impl Editor {
    fn approve(
        &mut self,
        proposal: &Prepared<ReplaceAll>,
        reviewer: Reviewer,
    ) -> Result<Approval<ReplaceAll>, Failure<EditError>> {
        self.reviews.approve(proposal, |_change| {
            // Your own rule. It can also inspect the change.
            if reviewer.can_publish { Ok(reviewer) } else { Err(Failure::Denied) }
        })
    }

    /// Issue an ID for committing one proposal.
    fn reserve(
        &mut self,
        proposal: &Prepared<ReplaceAll>,
    ) -> Result<InvocationId, Failure<EditError>> {
        let request = (ReplaceAll::KEY, proposal.id());
        Ok(self.receipts.reserve(request, Instant::now())?)
    }
}
```

## Prepare, approve, and commit

Create the session, and give the receipt book its limits and its **epoch**. The epoch is a number that marks the IDs this book issues. It must be different for every book whose IDs could reach this one, including books from earlier runs of the program. This example uses a fixed number to stay short. A real application needs a different number for each run, such as a counter kept on disk.

```rust
let epoch = 1;
let limits = ReceiptLimits {
    capacity: 100,
    reservation: Duration::from_secs(60),
    outcome: Duration::from_secs(3600),
};
let mut session = Session::new(Editor {
    document: Document { id: DocumentId(1), version: 1, text: "red, red, blue".into() },
    reviews: ReviewBook::new(),
    receipts: ReceiptBook::new(epoch, limits),
});

let edit = ReplaceAll { find: "red".into(), with: "green".into() };
let proposal = session.on(DocumentId(1)).prepare(edit).unwrap();
assert_eq!(proposal.preview(), "Replace 2 matches\n\ngreen, green, blue");
assert_eq!(session.host().document.text, "red, red, blue");

let reviewer = Reviewer { account: 12, can_publish: true };
let approval = session.host_mut().approve(&proposal, reviewer).ok().unwrap();
let id = session.host_mut().reserve(&proposal).unwrap();
assert_eq!(session.commit(id, &proposal, approval), Ok(2));
assert_eq!(session.host().document.text, "green, green, blue");
```

`commit` always takes the approval, even if the host refuses. This is what the review book does with each step:

| Event | Effect |
|---|---|
| `revise` succeeds | The proposal gets a new generation. Every earlier handle and approval is stale. |
| `approve` is called again | The new approval replaces an unused earlier one. |
| `revoke` is called | The approval is withdrawn, and the proposal stays open. Use this when a reviewer declines. |
| `commit` succeeds | The proposal is removed from the book, so no other request can publish it. |
| `commit` fails its final check | The approval is spent, and the proposal stays open. Publishing needs another approval. |
| `discard` is called | The proposal is closed, and you get its private data back. |

A **generation** is one exact version of a proposal. The book answers `Failure::Stale` to an old generation or a replaced approval, `Failure::Conflict` to a proposal that is already closed, and `Failure::Invalid` to a handle or approval from somewhere else.

Proposals stay open until you close them. Use `retain` to drop the ones you no longer want, or abandoned proposals will use memory for as long as the program runs.

## Recover from a lost reply

A caller can commit a change and never see the answer, for example because a connection closed. Committing again is not the way to find out. `Session::commit` has already taken the approval, and an approval cannot be copied. Ask what happened to the ID instead.

To support that, implement `Recover`:

```rust
impl Recover<ReplaceAll> for Editor {
    fn status(&mut self, _: Call<'_>, id: InvocationId) -> Status<ReplaceAll> {
        // The function decides whether this caller can see the original request.
        let mine = |request: &Request| request.0 == ReplaceAll::KEY;
        Ok(match self.receipts.status(id, Instant::now(), mine)? {
            Progress::Pending => Progress::Pending,
            Progress::Complete(answer) => Progress::Complete(answer.clone()),
            Progress::Unknown => Progress::Unknown,
            Progress::Expired => Progress::Expired,
        })
    }
}

assert_eq!(session.status::<ReplaceAll>(id), Ok(Progress::Complete(Ok(2))));
```

An *invocation ID* names one request. Reserve it, and store it where the caller can find it again, before the request is sent. The same ID never starts work twice. This table says what each status allows:

| Status | Meaning | What the caller can do |
|---|---|---|
| `Pending` | The ID is reserved, or the work is running. | Wait, and ask again. |
| `Complete(answer)` | The host recorded this answer, which can be a refusal. | Use the answer. |
| `Unknown` | The host cannot tell whether the change took effect. | Find out from the system that did the work. |
| `Expired` | The record has been forgotten. | Treat it as unknown. It does not mean that the request failed. |

A missing or expired receipt never proves that it is safe to try again. Look at the document, or at whatever else the operation changes.

A direct operation can use receipts too. Attach the ID with `session.on(target).with_id(id).invoke(args)`, and call `begin` and `complete` in the handler.

## Keep receipts correct

The receipt book follows your calls. It does not watch the work. The host must keep to these rules:

- **Put everything that identifies the request in `Request`.** The book refuses an ID that arrives with a different request. Include the caller's identity if the host serves more than one person, and every option that changes the effect.
- **Identify the review book as well.** Each review book numbers its proposals from zero, so a `ReviewId` is unique only within one book. If two review books share a receipt book, the request must also include the operation key, as `Request` does on this page. If two review books hold the same operation, add something else that tells the books apart.
- **Check access in `status`.** IDs are easy to guess, because a book issues them in sequence. The function you pass to `ReceiptBook::status` must refuse a caller who cannot see the original request.
- **Finish every admitted request.** Pass the permit to `complete`, for a refusal as well as a success. Dropping it leaves the request pending and its slot in use.
- **Call `mark_unknown` if the work is lost.** After you find out what happened, record it with `reconcile`. A timeout does not tell you what happened.
- **Expect a full book.** Reservations and settled answers expire after the times you set. Unfinished work never does. When every slot is taken, `reserve` fails with `ReceiptError::Full`.
- **Use one lock.** If several threads use the host, put the books behind the same lock as the data they protect. Hold the lock from `ReviewBook::commit` until the change is made.

Both books are in memory only. After a restart, every proposal, approval, and receipt is gone. A book with a new epoch refuses an old ID with `ReceiptError::Denied`, and that proves nothing about the old request either. If a change must be traceable across a restart, record its ID with the change in your own durable storage.

## Offer a reviewed operation in a catalog

`Action::reviewed` puts the operation in a [catalog](catalog.md). Submitting its offer only prepares a proposal, so a menu or an agent cannot skip the review:

```rust
let mut actions = Catalog::<Editor, DocumentId, (), Prepared<ReplaceAll>, EditError>::default();
actions.register(Action::reviewed("text.use-semicolons", "Use Semicolons", (), |document| {
    Choice::Ready(*document, ReplaceAll { find: ",".into(), with: ";".into() })
}))
.unwrap();

let offer = actions.offer(&session, &DocumentId(1), "text.use-semicolons").unwrap();
let proposal = actions.submit(&mut session, offer, None, None).unwrap();
assert_eq!(proposal.preview(), "Replace 2 matches\n\ngreen; green; blue");
assert_eq!(session.host().document.text, "green, green, blue");
```

In version 0.1.0 a catalog holds one result type, so this one can list only actions for `ReplaceAll`. The [limits of a catalog](catalog.md#limits) describe the ways around that.

## What the compiler checks

A reviewed operation cannot be invoked directly:

```rust,compile_fail,E0271
fn skip_review(session: &mut Session<Editor>, document: DocumentId, edit: ReplaceAll) {
    session.on(document).invoke(edit);
}
```

It cannot be registered as a direct action either:

```rust,compile_fail,E0271
fn wrong_surface() {
    let _: Action<Editor, (), (), u32, EditError> =
        Action::direct::<ReplaceAll>("replace", "Replace", (), |_| Choice::Hidden);
}
```

An approval can be used once:

```rust,compile_fail,E0382
fn reuse_approval(
    session: &mut Session<Editor>,
    proposal: &Prepared<ReplaceAll>,
    id: InvocationId,
    approval: Approval<ReplaceAll>,
) {
    let _first = session.commit(id, proposal, approval);
    let _second = session.commit(id, proposal, approval);
}
```

The compiler cannot tell two proposals of the same operation apart, or stop your own code from approving a proposal nobody has read. The review book checks the first. The second is up to the host.
