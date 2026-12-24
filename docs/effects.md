# Describing Effects

An **effect report** says what an operation reads, changes, sends, and runs. A reviewer, a permission policy, or an AI agent can use it without understanding your application's own types. This page shows how to write a report, check it against what a caller is allowed to do, and avoid claiming more than you know.

A report is evidence from whoever wrote it. It does not enforce anything, and it does not grant permission. Reports are optional, and every part of one starts as unknown. The Rust examples on this page form one program.

## What a report covers

A report has five parts, which Ergon calls **dimensions**. This table lists them:

| Dimension | What it lists |
|---|---|
| `reads` | Resources whose contents are read. |
| `changes` | Resources that are created, updated, deleted, or moved, and the store where that happens. |
| `transfers` | Data that is sent somewhere, and its destination. |
| `executions` | Programs that are run, and the environment they run in. Give each combination of program and arguments its own ID, because the name of an executable says little. |
| `impact` | Resources that look or behave differently as a result, although the operation does not touch them. |

A resource is identified by a `ResourceId`, a number that your application assigns. Give different resources different IDs. Ergon compares the IDs and cannot tell that two of them mean the same file.

The store of a change is a `Store`. It separates a change to the application's open state, which might be unsaved (`Working`), from a change to files on disk (`ProjectFiles`), a private proposal (`PrivateReview`), or recovery data (`Recovery`). `Other` is for anything else, and it might overlap the named stores.

## Say how much you know

Each dimension carries its own claim, because you might know every file an operation changes and still not know everything it reads. This table lists the claims:

| Claim | Meaning |
|---|---|
| `Claim::exact(items)` | These effects happen, and no others. |
| `Claim::none()` | Nothing happens in this dimension. |
| `Claim::bounded(items, within)` | These effects happen. Anything else stays inside a limit that you enforce. |
| `Claim::at_most(within)` | Nothing is certain to happen, and everything stays inside a limit that you enforce. |
| `Claim::partial(items)` | These effects happen. There could be more. |
| `Claim::unknown()` | You make no statement. This is the default. |

`Claim::bounded` returns an error if an effect you list is outside the limit. Include retries, failures, and cleanup in an exact claim or a limit. If a plug-in or a child process could do something you cannot see, use a partial claim.

This is the plan for saving one document:

```rust
use ergon::{
    Call, Change, Claim, Coverage, Declared, Direct, Effects, Evidence, Execution, Failure, Grant,
    Host, Inspect, Inspection, Key, Observed, Operation, Planned, ResourceId, Scope, ScopeCheck,
    Session, Store,
};

const DOCUMENT: ResourceId = ResourceId(1);
const FORMATTER: ResourceId = ResourceId(2);
const SANDBOX: ResourceId = ResourceId(3);

let write_file = Change::update(DOCUMENT, Store::ProjectFiles);

let save = Effects::<Planned>::new()
    .with_reads(Claim::exact([DOCUMENT]))
    .with_changes(Claim::exact([write_file]))
    .with_transfers(Claim::none())
    .with_executions(Claim::none());
```

It says nothing about `impact`, so that dimension is unknown.

## Check a plan against a grant

A `Grant` lists the reads, changes, transfers, and executions that a caller is allowed. Anything you leave out is not allowed:

```rust
let grant = Grant {
    reads: Scope::new([DOCUMENT]),
    changes: Scope::new([write_file]),
    ..Grant::default()
};
assert_eq!(save.check(&grant), ScopeCheck::Inside);
```

The check has three possible answers:

- `Inside`: everything the operation could do is in the grant.
- `Outside`: something the operation will do is not in the grant.
- `Unresolved`: the report does not say enough to decide.

Treat `Unresolved` as a reason to stop. Gather more evidence, ask a person, or refuse. A plan can list only permitted effects and still be unresolved, because it does not rule out others:

```rust
let vague = save.clone().with_changes(Claim::partial([write_file]));
assert_eq!(vague.check(&grant), ScopeCheck::Unresolved);
```

`Inside` alone is not permission. Your policy still decides whether the report can be trusted and whether the caller can act. `Grant` has no field for `impact`, and `check` ignores it, because a resource that only looks different needs no access.

## Combine steps

Use `and` for two steps that both happen, and `or` for two alternatives of which one happens. This save runs a formatter afterward:

```rust
let format = Effects::<Planned>::new()
    .with_reads(Claim::exact([DOCUMENT]))
    .with_changes(Claim::exact([write_file]))
    .with_transfers(Claim::none())
    .with_executions(Claim::exact([Execution { program: FORMATTER, environment: SANDBOX }]));

assert_eq!(save.and(&format).check(&grant), ScopeCheck::Outside);
assert_eq!(save.or(&format).check(&grant), ScopeCheck::Unresolved);
```

Running the formatter is not in the grant, so doing both steps is outside it. If only one step happens, the combined report cannot say which. Check each alternative by itself if you need a precise answer. If either side has no limit in a dimension, neither has the combination.

## Let a caller inspect an operation

A host can explain an operation before it runs. Implement `Inspect` and return your own typed facts together with a plan. In this video editor, changing the size of a timeline also changes how the clips that show it look, so the clips belong in `impact`:

```rust
struct Resize {
    width: u32,
    height: u32,
}

impl Operation for Resize {
    const KEY: Key = Key::new("timeline.resize", 1);
    type Target = u32;
    type Output = ();
    type Error = ();
    type Path = Direct;
}

struct ResizeFacts {
    new_size: (u32, u32),
}

struct Editor {
    clips_showing_timeline: Vec<ResourceId>,
}

impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
}

impl Inspect<Resize> for Editor {
    type Facts = ResizeFacts;
    fn inspect(
        &mut self,
        _: Call<'_>,
        _timeline: &u32,
        args: &Resize,
    ) -> Result<Inspection<ResizeFacts>, Failure<()>> {
        let facts = ResizeFacts { new_size: (args.width, args.height) };
        let clips = self.clips_showing_timeline.iter().copied();
        let plan = Effects::new().with_impact(Claim::exact(clips));
        Ok(Inspection::new(Evidence::Known(facts), plan))
    }
}
```

The code that shows the result has to handle each strength of claim. This function never presents a partial list as a total:

```rust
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

let clips = vec![ResourceId(20), ResourceId(21)];
let mut session = Session::new(Editor { clips_showing_timeline: clips });
let timeline = session.bind::<Resize>(4).unwrap();
let inspection = session.inspect(&timeline, &Resize { width: 1920, height: 1080 }).unwrap();
assert_eq!(
    resize_summary(&inspection).unwrap(),
    "Resize to 1920 × 1080 · 2 referencing clips"
);
```

The session asks the host to allow `Phase::Inspect` before it calls `inspect`. An inspection must not change anything or hold a place for the operation.

A [reviewed operation](reviews.md) can carry a plan as well. Attach it with `ReviewDraft::with_publication`, and read it from the proposal with `publication()`.

## Answer yes, no, or unknown

A question about a plan has three answers. This function tells a reviewer whether a plan leaves the project's files alone:

```rust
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

assert_eq!(project_files_untouched(&save), Some(false));
assert_eq!(project_files_untouched(&Effects::new()), None);

let backup = Claim::exact([Change::create(DOCUMENT, Store::Recovery)]);
assert_eq!(project_files_untouched(&Effects::new().with_changes(backup)), Some(true));
```

It answers `Some(true)` only for an exact claim. It answers `None` when a change is in `Store::Other`, because that store could overlap the project's files.

## Keep plans, declarations, and results apart

A report is about one stage, and the stage is part of its type:

- `Effects<Declared>` is what a definition or an outside tool says it might do.
- `Effects<Planned>` is what the host expects from one specific request.
- `Effects<Observed>` is what the host saw after the operation ran.

No conversion exists between them, so a tool's claim about itself cannot pass for a plan:

```rust,compile_fail,E0308
fn declaration_is_not_a_plan(hints: &Effects<Declared>) {
    let _ = project_files_untouched(hints);
}
```

A record of what happened cannot approve a plan afterward either:

```rust,compile_fail,E0308
fn observation_is_not_a_plan(receipt: &Effects<Observed>) {
    let _ = project_files_untouched(receipt);
}
```

`Inspection` and `Prepared` carry plans. Ergon has no place of its own for the other two stages. If you use them, return them in your own types.

## Keep a report true

The type system cannot tell whether a report is honest or current. That is the host's part:

- **Build the report from the change you will make.** Work out the files, settings, or commands once, and use that result for both the report and the work.
- **Check a late effect before it happens.** If you claimed a limit, call `bound_contains` on that dimension, and stop the effect if it returns false.
- **Tie an approval to the exact plan.** If the plan changes, ask again, even if the number of files is the same. A [review book](reviews.md) does this for you.
- **Record where a report came from.** `with_provenance` adds the issuer, the operation, and other details. These are labels, and Ergon does not verify them. A combined report keeps the sources of both sides. Keep the original reports as well if you need to know who made each claim.

## Limits

A claim is a set of IDs. It has no order and no counts, so it cannot say that something happens twice. Cost, time, and spending limits need their own accounting. Ergon also has no dimension for stopping work, for how lasting a change is, or for whether it can be undone. Say those things in your own facts or in the preview.
