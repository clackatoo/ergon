# Ergon application operations

This is the local Rust implementation for Wrenwright, Framewright and Clackatoo. It has no dependencies and starts no tasks. The [design](ERGON_DESIGN.md) and its [effects](ERGON_EFFECTS.md) are beside it. Add this to the workspace manifest, with the commit you want.

```toml
[workspace.dependencies]
ergon = { package = "ergon-ops", git = "file:///home/jack/projects/ergon", rev = "…" }
```

In a member crate, use `ergon.workspace = true` under `[dependencies]`. The repository exists only on this machine. The package has not been published.

## Importing Ergon

Use qualified paths such as `ergon::catalog::Action` and `ergon::reviews::ReviewBook` alongside application types. The old `ergon::Draft` is now `ergon::reviews::ReviewDraft`, also available at the root as `ergon::ReviewDraft`. Framewright can keep using `Draft` for its drag preview.

## First edit

The operation is an ordinary Rust value. A host may answer directly or return its own ticket. A binding keeps the resource chosen when a gesture or dialog started. It cannot follow focus to a different timeline.

```rust
use ergon::{Answer, Call, Direct, Failure, Handle, Host, Key, Operation, Session};

#[derive(Clone, Copy)]
struct Timeline(u64);
struct SetWidth(u32);
impl Operation for SetWidth {
    const KEY: Key = Key::new("framewright.timeline.set-width", 1);
    type Target = Timeline;
    type Output = u32;
    type Error = &'static str;
    type Path = Direct;
}

struct Editor { timeline: Timeline, width: u32 }
impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T { value }
}
impl Handle<SetWidth> for Editor {
    fn handle(&mut self, _: Call<'_>, target: Timeline, edit: SetWidth) -> Answer<SetWidth> {
        if target.0 != self.timeline.0 { return Err(Failure::Stale) }
        if edit.0 == 0 { return Err(Failure::Domain("empty timeline")) }
        self.width = edit.0;
        Ok(self.width)
    }
}
let mut app = Session::new(Editor { timeline: Timeline(1), width: 640 });
let chosen = app.bind::<SetWidth>(Timeline(1)).unwrap();
assert_eq!(app.invoke(&chosen, SetWidth(1920)), Ok(1920));
```

## From a menu row to an edit

Keep the offer while a dialog is open. When a value changes, validate it with `set_input`. For a ready row, go straight to `preview`. The preview borrows the target and operation so the app can draw a prediction without starting work. The following example keeps the clip selected when the menu opened.

```rust
use ergon::{Action, Answer, Availability, Call, Catalog, Choice, Direct, Failure,
            Handle, Host, Key, Operation, Prompt, Session};

struct Speed { clip: u64, percent: u32 }
impl Operation for Speed {
    const KEY: Key = Key::new("video.speed", 1);
    type Target = u64; // Project
    type Output = (u64, u32);
    type Error = &'static str;
    type Path = Direct;
}
struct Editor;
impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T { value }
}
impl Handle<Speed> for Editor {
    fn handle(&mut self, _: Call<'_>, project: u64, op: Speed) -> Answer<Speed> {
        if project != 1 { return Err(Failure::Stale); }
        if !(5..=2000).contains(&op.percent) { return Err(Failure::Invalid); }
        Ok((op.clip, op.percent))
    }
}
struct Pick { project: u64, clip: u64, max: u32 }
struct Percent { max: u32 }
let mut actions = Catalog::<Editor, Pick, u32, (u64, u32), &'static str, (), Percent>::default();
actions.register(Action::direct("speed", "Set Speed", (), |pick: &Pick| {
    let Pick { project, clip, max } = *pick;
    Choice::Needs(project, Prompt::described(Percent { max }, move |percent| {
        if !(5..=max).contains(&percent) { return Err(Failure::Domain("out of range")); }
        Ok(Speed { clip, percent })
    }))
})).unwrap();

// Preferences can list registered names without creating a session.
assert_eq!(actions.descriptions().next().unwrap().title, "Set Speed");
let mut session = Session::new(Editor);
let mut pick = Pick { project: 1, clip: 8, max: 2000 };
let mut offer = actions.offer(&session, &pick, "speed").unwrap();
assert!(matches!(offer.availability(), Availability::Needs(Percent { max: 2000 })));
assert_eq!(actions.set_input(&session, &mut offer, 15000), Err(Failure::Domain("out of range")));
pick.clip = 9;
actions.set_input(&session, &mut offer, 1500).unwrap();
let (project, edit) = actions.preview::<Speed>(&session, &offer).unwrap();
assert_eq!((*project, edit.clip, edit.percent), (1, 8, 1500));
assert_ne!(edit.clip, pick.clip);
assert_eq!(actions.submit(&mut session, offer, None, None), Ok((8, 1500)));
```

Each new attempt clears any earlier value, including when validation fails. Retry locally while the offer still exists. Submit with `None` for the exact previewed operation or `Some(value)` to supply a new input in one call. Both forms consume the offer, even on refusal. For a reviewed operation, submission only prepares a proposal.

The prompt decoder now takes `Fn`. Capture reusable evidence and keep decoding free of side effects. Use `Prompt::new("field", decoder)` for a simple name or `Prompt::described(description, decoder)` for an application type such as a choice of tracks. The final type parameter defaults to `String`. The offer keeps its original `Availability::Needs` description throughout the dialog, including after successful validation.

Only trusted local code should use `descriptions()`. It includes hidden actions and skips contextual and permission checks. Use `offer`, `page` or `visit` for a specific caller. Input validation checks `Phase::Bind`, preview checks `Phase::Inspect`, and submission checks `Phase::Invoke` or `Phase::Prepare`. The owner still validates the concrete operation when it runs.

## Framewright contract

The [prompt fixture](tests/action_prompts.rs) covers Set Speed, Move to Track, palette previews and keyboard shortcuts. The [editing fixture](tests/framewright.rs) uses a small linked-clip planner and a channel as a ticket. The [cross-project test](../clackatoo-suite/experiments/operations/domains.rs) separately exercises Framewright 2's real editor via a Clackatoo resource action, a command and CAF's tool test driver.

- **Project edits.** Framewright 3 uses `ProjectId` as the target and carries clip identities and observations inside the edit. Batch steps can refer to different clips and to outputs from earlier steps. Resolve those references in the planner. Submit the entire edit once, with one journal identity.
- **Gestures.** Keep the original pick and snapshot. Replan the private preview from that snapshot on each move. Release invokes the final edit once. Cancel drops the draft. The session checks only the evidence the operation depends on. An unrelated edit need not end the drag.
- **Session.** Use `Host::Reply<T> = Pending<T>` for the entire answer. A direct edit yields `Pending<Result<Receipt, ergon::Failure<fw_protocol::Failure>>>` when the domain error is the session's failure type. Map the outer error once at the adapter. Preserve the actor, undo group, invocation identity, exact time representation, limits and durability status at the owner. Use `Session::on(target).with_id(id).invoke(edit)` or `invoke_with_id(&binding, edit, Some(id))`.
- **Presentation.** Define a type alias for `Catalog<HostType, Context, Input, ResultType, DomainError, Metadata, InputDescription>`. Each catalogue shares a result and input vocabulary. Actions may use different Rust operation and target types. A host with mixed view changes, session requests and edits can use its own result enum. Store presentation groups, key scopes and static argument descriptions in Metadata. Use a cheap, immutable selection and history snapshot as Context.
- **Discovery.** Register `Action::direct` or `Action::reviewed`. The resolver returns `Choice::Hidden`, `Disabled(reason)`, `Ready(target, args)` or `Needs(target, prompt)`. Use `present` for contextual titles and toggle state. Build external schemas from the same argument description. Adapters enforce their own field, name, size, reserved-word and encoding restrictions.
- **Packages.** Install a package's owned descriptions together with `Catalog::install`. The host evaluates declarative pick requirements. Choosing a row can queue the actual package call. Removing its registration prevents old rows from invoking a replacement. Recheck package access and generation again on the worker before execution. Accepted work has a separate lifetime.
- **Keys.** The host's key engine matches bindings. Pass the candidates and ordered layers to `routing::Stack`. A focused text field can retain a typed W. Otherwise a flying gesture can outrank the pointed viewport. Hold releases return to the original target. Keep full native events for text delivery if matching consumed them.
- **Agent calls.** The trusted adapter chooses a session per actor, retains offers locally and accepts only the expected input. A socket transports a scoped reference and data. A native Rust closure never crosses the wire. Use `Operation::CALLERS` for the maximum exposure, `Action::expose` for the external spelling and `Host::allows` for current grants. Typed calls bypass the catalogue, so the handler must always verify concrete targets, arguments, nested batch steps and grants at publication. Never trust an actor field in a payload.
- **Review.** A reviewed action returns a private `Prepared<O>` with its planned effects. Only the owner issues a decision. Commit consumes it after revalidation. A revised proposal needs fresh approval. Use a separate presentation for review decisions.
- **Recovery.** The optional books are in memory. Reserve a canonical request before dispatch. Check `ReceiptBook::begin` before consuming approval so a replay can retrieve its prior receipt. Use a unique epoch per book, cap outstanding work and retain unresolved records. Bound private proposals with the owner's admission policy and `ReviewBook::retain`. Keep review consumption and actual publication under the same owner lock. Durable edits need the native transaction journal for restart recovery. A missing receipt never proves a retry is safe.
- **Effects.** Use `Inspect` for optional typed evidence. Unknown coverage is the default. An owner must enforce any bound it advertises. Scope comparison supplies evidence for a policy. The application still decides whether to allow, refuse or ask.

## Verification

From this repository's root run the following. The Unix socket test needs permission for a local socket pair.

```sh
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
python3 checks/check_api.py
python3 checks/effect_model.py
cargo run --locked --offline --release --example catalog_cost
```

The performance probe measures cheap in-process work in 31 batches. Use 0.5 ms per 500 actions as an initial catalogue budget on the development machine. It excludes drawing, actual media planning, sandbox execution and socket traffic. The reported percentile is over batch means. See the [experiment instructions](../clackatoo-suite/experiments/operations/README.md) for the separate cross-project test.
