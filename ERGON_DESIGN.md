# Ergon · application operations

**Local implementation, 23 December 2026.** [ergon-ops](README.md) builds as `ergon`. These examples compile against that crate. The surrounding discussion also records integration requirements for individual owners and adapters. Durable storage, application-specific permissions, wire schemas and service integration remain host work. No package has been published.

[Investigation and working prototype](../clackatoo-suite/experiments/operations/README.md) · [Agent acceptance workflow](../clackatoo-suite/AGENT_WORKSPACES.md#the-acceptance-workflow) · [Vigil semantics](../clackatoo-suite/VIGIL_DESIGN.md)

## Start with a call

A user opens a timeline's Size dialog, switches to a different timeline and finally presses Apply. The original timeline should change, or the user should hear why it can no longer be changed. Reaching for whatever is focused when Apply runs would resize the wrong timeline.

```rust
fn resize_now(app: &mut Session<Desktop>, timeline: Timeline) -> Answer<Resize> {
    app.on(timeline).invoke(Resize { width: 1920, height: 1080 })
}

fn open_dialog(app: &Session<Desktop>, timeline: Timeline)
    -> Result<Binding<Resize>, Failure<EditError>>
{
    app.bind::<Resize>(timeline)
}

fn apply_dialog(app: &mut Session<Desktop>, dialog: &Binding<Resize>, input: Resize)
    -> Answer<Resize>
{
    app.invoke(dialog, input)
}
```

Use `on` for immediate calls. Keep a typed binding when the user, script or agent will supply arguments later. A binding remembers the operation, owner, target and observations relevant to the choice. It is the typed representation of a capability, scoped to the session that resolved it. A session supplies the current caller and route. The owner validates both at invocation. A stale dialog may offer to reopen on the newer version. It cannot silently redirect itself.

## The operation is the argument type

The most useful simplification from the [experiment](../clackatoo-suite/experiments/operations/domains.rs) is removing the separate input type and moving the implementation off the operation. One application can implement the operation locally while another forwards it. A public contract can live in a small shared module without importing either application.

```rust
struct Resize {
    width: u32,
    height: u32,
}

impl Operation for Resize {
    const KEY: Key = Key::new("framewright.timeline.resize", 1);
    const CALLERS: &'static [Caller] = &[Caller::Native, Caller::Agent];
    type Target = Timeline;
    type Path = Direct;
    type Output = Edit;
    type Error = EditError;
}

impl Handle<Resize> for Desktop {
    fn handle(&mut self, call: Call<'_>, target: Timeline, input: Resize) -> Answer<Resize> {
        self.resize(call, target, input.width, input.height)
    }
}
```

- `Target` identifies the objects the user chose. Use `()` for a global operation, a typed reference for one resource or a named structure for a pair such as source and destination. Preserve roles, identity and versions. The owner decides if a set can be committed atomically.
- `Resize` contains only the arguments. A provider cannot choose its own actor, approval, authority or policy through extra input fields. A resource supplied by an untrusted caller must be resolved within the current session.
- `Key` is a namespaced name and a nonzero schema version. Preserve it across refactors. Incompatible changes to arguments, targets, results or promised behaviour need a new version. A command alias, a translated label and a CAF tool name each have their own namespace.
- `Answer<O>` means `Result<O::Output, Failure<O::Error>>`. The owner keeps concrete errors and native results. It also owns undo grouping, transaction validity and partial success. A generic success flag would lose important facts.
- `Call` is a short-lived view of host-supplied context. It exposes the caller kind, key, action name when present, phase and optional invocation identity. The authenticated host retains the actor, delegation and purpose. Pass owned references to a worker and revalidate when executing. Never hold a mutable UI borrow across a wait.

Ergon supplies two **publication paths**. `Direct` lets the owner perform the requested operation after admission. `Reviewed` requires a prepared proposal and a separate commit. Direct work may still require permission. A permission prompt authorises an action. A review selects the exact change to publish. An application can require both.

A query, observation, job or resumable interaction can all have ordinary typed outputs. A query can return data, an observation a subscription and a job a handle to running work. A job can later produce a reviewed proposal. These choices are independent of the publication path.

## Registration and discovery

```rust
type Actions = Catalog<Desktop, Timeline, Resize, Edit, EditError>;
type SizeOffer = Offer<Desktop, Resize, Edit, EditError>;

fn describe(catalog: &mut Actions) -> Result<Registration, RegistrationError> {
    catalog.register(
        Action::direct("resize-timeline", "Resize timeline", (), |timeline: &Timeline| {
            Choice::Needs(*timeline, Prompt::new("size", |size: Resize| {
                if size.width == 0 || size.height == 0 { return Err(Failure::Invalid); }
                Ok(size)
            }))
        }).expose(Caller::Agent, "timeline_resize")
    )
}
```

The handler is the single execution path. Registration attaches descriptions and adapters to it. A host can call a private Rust operation without a catalogue. Any surface that acts on behalf of another principal must go through its declared exposure and the same owner checks. No surface is exported by default. A visible menu entry creates no agent permission.

**One typed definition supplies all presentations.** A surface supplies a spelling, help, argument layout or result presentation. For the existing line-number setting, reuse the setting key, scope, choices and setter. The palette completes `relative`, GCSL decodes it and an optional tool schema lists it from the same choice table. The editor continues to receive its native LineNumbers value. Changing an allowed value in one place must change all enabled presentations.

| Caller | What it holds | What the adapter does |
| --- | --- | --- |
| Rust or key binding | Typed target and operation | Dispatch directly with no schema materialisation |
| Resource menu | An offer bound to the original pick | Check availability and collect missing arguments |
| Palette, CLI or GCSL | Alias and supplied values | Parse, validate and complete against the operation's input description |
| CAF | An explicitly exported tool and a session-scoped target | Generate the object schema, translate the transcript, pass the host's decision through |
| Remote host | Stable key, target evidence, typed payload and request identity where needed | Negotiate a supported version and let the receiver resolve the operation again |

Use the real CAF restrictions from the pilot. Tool names must be valid and distinct even after case folding and the root schema must be an object. Reject collisions at registration. For unit arguments the adapter supplies an empty object. Native Rust calls need no serialisation traits. A local subscription or editor handle requires an explicit projection before export.

### Offer, bind, invoke

```rust
fn menu(actions: &Actions, app: &Session<Desktop>, timeline: &Timeline, after: Option<Cursor>)
    -> Result<Page<SizeOffer>, Failure<EditError>>
{
    actions.page(app, timeline, after, 64)
}

fn explain_choice(app: &mut Session<Desktop>, chosen: &Binding<Resize>, input: &Resize)
    -> Result<Inspection<ResizeFacts>, Failure<EditError>>
{
    app.inspect(chosen, input)
}
```

The host fixes the caller kind when it creates the session. The presenter retains each original offer with its row. `submit` checks the session and registration generation. The host checks target evidence and current access. A cursor belongs to one catalogue revision and session. The presenter must retain the same context snapshot and restart pagination when its visibility or selection changes. On expiry, refresh the page and restore selection by identity. Never run a replacement row because it occupies the same index.

1. **Offer.** Query a catalogue snapshot by surface, principal and optional target. Enumerate cheap summaries, with a stable key and label. Return available, disabled with a safe reason, or hidden. Omit hidden entries. An unknown availability can request more evidence on demand. Enumeration cannot launch a provider, read whole documents or perform an action.
2. **Bind.** The resolver captures the target and relevant evidence from the original snapshot. The offer retains these with the session and registration generation. Materialise expensive previews only when requested. Bind directly by Rust type when the caller already knows the operation.
3. **Invoke or prepare.** Resolve the binding under current access and owner state. Changed evidence produces a stale result if the operation depended on it. A live build's output counter can advance without invalidating a pause button. Replacing the build invalidates it. A workspace replacement depends on content versions even if a later undo restores the same bytes.

Dynamic calls follow the same steps through an erased adapter. A catalogue entry stores the typed route plus its conversion functions. Reject malformed or unknown fields before dispatch. A single exact key has one route per owner. Provider selection and merging stay inside that route. A new registration cannot steal an existing binding. Removing a registration retires outstanding offers and prevents new dispatch. The owner remains responsible for already accepted work and receipts. Install packages atomically, including aliases. Each installation and removal invalidates previous page cursors.

### A dialog that survives a correction

Keep one offer while the user edits a field. In Framewright, changing the selection during Set Speed must leave the originally chosen clips in the preview. A speed of 15,000% should show a refusal. Correcting it to 1,500% should update that same preview. The equivalent Size dialog can use these two calls.

```rust
fn change_size(actions: &Actions, app: &Session<Desktop>, offer: &mut SizeOffer, size: Resize)
    -> Result<(Timeline, u32, u32), Failure<EditError>>
{
    actions.set_input(app, offer, size)?;
    let (timeline, edit) = actions.preview::<Resize>(app, offer)?;
    Ok((*timeline, edit.width, edit.height))
}

fn apply_size(actions: &Actions, app: &mut Session<Desktop>, offer: SizeOffer)
    -> Answer<Resize>
{
    actions.submit(app, offer, None, None)
}
```

Each attempt replaces the input. A failed attempt clears the previous decoded value. The caller can show the error and keep the offer. A highlighted ready row can go straight to `preview`. Its result borrows the captured target and operation, so it cannot outlive the offer. The application can run its own planner on those values. Ergon never calls a package, starts a review or submits work during preview.

The host checks `Bind` for a new value, `Inspect` for a preview and `Invoke` or `Prepare` for submission. Submission consumes the offer even if the owner refuses. A stale session or replaced registration requires fresh discovery. Recheck the actor, grant, target and arguments in the owner's admission turn.

### Input descriptions and the shortcuts page

The last catalogue parameter is the application's description of missing input. It defaults to a field name. For Move to Track the host can capture the current timeline's track IDs and labels in a typed description and validate against the same choices. Share large choice lists through an application-owned handle. A dynamic description belongs to one offer. Registered metadata belongs to the action across contexts.

```rust
struct SizeLimits { max_width: u32 }
type SizeActions = Catalog<Desktop, (Timeline, u32), Resize, Edit, EditError, (), SizeLimits>;

fn limited_size(actions: &mut SizeActions) -> Result<Registration, RegistrationError> {
    actions.register(Action::direct("resize", "Resize", (), |&(timeline, max_width)| {
        Choice::Needs(timeline, Prompt::described(SizeLimits { max_width }, move |size: Resize| {
            if size.width == 0 || size.width > max_width || size.height == 0 {
                return Err(Failure::Invalid);
            }
            Ok(size)
        }))
    }))
}

fn shortcuts(actions: &SizeActions) -> Vec<(&str, &str)> {
    actions.descriptions().map(|row| (row.name, row.title)).collect()
}
```

The local shortcuts page needs a stable list before a project opens. It reads the registered title, name, key and metadata for every installed action in name order, including actions hidden in a menu. This inventory is for trusted host code. Use `offer`, `visit` or `page` for caller-specific exposure, contextual titles and availability.

### A caller that learns the operation at runtime

The CAF adapter can be handed a session-scoped tool offer without knowing the Rust type of the chosen operation. The opaque token stays in the adapter. The model supplies the argument object. A separate request for the input schema is useful when there are thousands of available operations.

```rust
fn submit_tool(actions: &Actions, app: &mut Session<Desktop>,
               offer: SizeOffer, id: InvocationId, input: Resize)
    -> Answer<Resize>
{
    actions.submit(app, offer, Some(id), Some(input))
}
```

In this example the host adapter has decoded the input into a Resize. A real external adapter must configure Host::allows for authorised agent calls. The fixture defaults to native only. It issues the token when projecting an offer to that surface. The receiver checks its session, actor, target and registration, then decodes the object into the registered Rust type. A direct route calls `Handle`. A reviewed route calls `Review::prepare` and returns a review reference. Only a separately authorised decision route can commit. A pending permission question returns a decision reference. Each reference is scoped and rechecked when resumed. Neither reference confers the authority to answer its own question.

For CAF, the adapter converts the typed answer into an agent reply and an independently redacted transcript entry. A build reference can become the target of a follow operation without serialising a live Rust handle. A dropped CAF future may end a foreground tool or release an observation, depending on ownership. A dynamic adapter that cannot preserve the declared semantics must decline registration.

## Review and publication

```rust
struct Replace {
    selection: Selection,
    text: String,
}

impl Operation for Replace {
    const KEY: Key = Key::new("clackatoo.search.replace", 1);
    type Target = Results;
    type Path = Reviewed;
    type Output = Receipt;
    type Error = EditError;
}

impl Reviewable for Replace {
    type Preview = Diff;
}

async fn replace(
    app: &mut Session<Daemon>, results: Results, selection: Selection,
    reviewer: &Reviewer, journal: &mut Journal,
) -> Answer<Replace> {
    let proposal = app.on(results).prepare(Replace {
        selection,
        text: "DocumentId".into(),
    }).await?;
    let approval = reviewer.decide(&proposal).await?;
    let id = journal.reserve(&proposal)?;
    app.commit(id, &proposal, approval).await
}
```

Here the reviewer and journal are host services. A real UI can pause between any two steps, close a pane and resume from another authorised session. A prepared handle may refer to a paged diff or the application's existing review buffer. `preview()` exposes the typed view. It need not duplicate the working documents.

| Transition | Owner obligation |
| --- | --- |
| Prepare | Recompute and validate targets and affected resources. Retain a private proposal, evidence and generation. Report preparation effects separately. Leave the publication target untouched. |
| Edit proposal, toggle a group or rebase | Issue a new review generation. Keep existing work accessible. Earlier approvals cannot transfer. |
| Decide | A trusted reviewer binds a decision to the operation, owner, exact proposal generation, approved groups, relevant evidence and applicable authority. Allow the human and automatic reviewers to see the same proposed effects. |
| Commit | Check access, evidence, decision and generation at the publication boundary. Serialize competing commits of the same proposal. A second request ID cannot publish it twice. Store the outcome with the owner's transaction. |
| Changed target | Refuse the obsolete publication. Offer a fresh comparison or rebase. Preserve both drafts. |
| Decline, park or lose the view | Keep these distinct. The owner decides retention and whether the original requester still awaits a response. |
| Undo | Ask the owner for an inverse against current state. Treat an inverse requiring review as another reviewed operation. |

`Approval<Replace>` is consumed by the call. Rust distinguishes operation types, while only the owner can distinguish two proposals of the same type or detect replay from a second process. Authorising preparation alone can never authorise commit. An adapter cannot turn a reviewed operation into a direct one, even under automatic approval.

### Losing the reply

For a recoverable effect, persist an invocation ID with the intended operation **before the first possible send**. An owner's existing durable proposal or transaction identity can serve this purpose if it satisfies the contract. Use the same protocol for paid turns, submitted builds and external commands when available. Short local reads need no durable record.

- Scope lookup by owner and authorised caller. Associate an ID with a canonical request including key, target, arguments, generation and effect-relevant options. Concurrent identical submissions observe one admission. Reusing an ID for different work is a conflict.
- Reconcile an existing record before attempting a fresh admission. A committed receipt remains valid after its approval is spent. Recheck access to the receipt. A recorded pending request can be followed.
- If the external system might have acted before a receipt was persisted, return an unknown outcome and reconcile with that system. A timeout, expired history or an empty Vigil tracker cannot establish that retrying is safe. Advertise recovery and retention limits per operation. Offer a deliberate new request only with the uncertainty visible.

```rust
async fn reconnect(app: &mut Session<Daemon>, id: InvocationId)
    -> Result<Progress<Answer<Replace>>, Failure<EditError>>
{
    app.status::<Replace>(id).await
}
```

Only owners implementing `Recover<O>` expose this typed status lookup. It can itself fail, for example on loss of access. A successful lookup returns pending, complete with the original answer, unknown or expired. Each of these keeps the original identity. A result whose payload can expire independently needs a durable reference or receipt for recovery.

For Clackatoo, map the proposal to the existing workspace summary and review generation, use CommitReview for reviewed publication and Status to reconcile. The current daemon looks up a completed receipt by owner and transaction ID. Comparing a new invocation's canonical contents and recovering an arbitrary external effect require additional owner support. The prototype establishes neither guarantee.

## Long-running operations

```rust
async fn watch(app: &mut Session<Daemon>, journal: &mut Journal, project: Project)
    -> Result<(Build, Follow), Failure<BuildError>>
{
    let id = journal.reserve_start(&project, &StartBuild)?;
    let build = app.on(project).with_id(id).invoke(StartBuild).await?;
    let output = build.follow(0)?;
    Ok((build, output))
}

async fn stop(build: &Build, displayed: Attempt)
    -> Result<Decision, Failure<BuildError>>
{
    build.request_stop(displayed).await
}
```

A reserved ID lets the owner correlate a submission. Recovery additionally needs a reliable status lookup for that operation. Resolve the start ticket when the owner accepts the build. The returned Build owns the public identity. Its follow and stop methods are native conveniences for separate operations, each with its own access check. A reader may be allowed to follow but forbidden to stop.

| Event | Meaning |
| --- | --- |
| Drop an unaccepted request | Try to withdraw delivery. Reconcile if acceptance raced with withdrawal. |
| Drop a view | Release that subscription. Other viewers and independently owned work continue. |
| Cancel an owned foreground tool | Forward cancellation to the exact attempt. Keep pending, unknown and observed termination distinct. |
| Accept a stop | The owner received the request. Report completion only after termination evidence. |
| Reconnect | Request the next cursor or obtain a fresh snapshot on a gap. Reopening history never launches work. |

A host chooses its concrete `Reply<T>`. Desktop can return T immediately. A daemon connection can return a typed ticket with its own ID and awaitable response. The immediate path requires no runtime, heap allocation by the call wrapper, provider lookup or operation tracking. A remote ticket must own everything needed after dispatch. It cannot borrow the UI session until completion.

Keep the operation, invocation, underlying activity, execution attempt and each view distinct. A Vigil owner can expose its existing wait. A Tinkerjay owner retains the distinction between pause and freeze, and can keep an action alive for another build. A peinit owner can return a different active ID for a merged request while retaining each caller's own record. Never pre-merge writes by comparing names or argument hashes.

## Reviewer evidence and failures

The [effect descriptions proposal](ERGON_EFFECTS.md) separates typed domain facts from common questions about reads, changes, disclosures, execution and impact. `Inspect<O>` returns `Inspection<F>`. Its `facts` retain the application's `Evidence<F>`. Each part of `effects` has its own coverage. A prepared review exposes the plan for publication through `publication()`. A declaration, plan and observation are distinct types. Inspecting can require access to read data. It never confers permission to execute the operation or reserve publication.

A permission decision can suspend either path. Resume by an opaque decision reference under current access, tied to this invocation and evidence. A second answer or a changed input cannot resume it again. A denial is terminal for that invocation. Return an invalid input, unavailable operation, stale binding, conflict, pending decision, unknown outcome or typed domain failure distinctly. Show only safe detail to each surface. Never treat an unknown outcome as an ordinary retriable failure.

## Scope and acceptance

Keep the base contract usable with core Rust types. Separate optional catalogue, argument descriptions, codecs and integrations from the typed route. Avoid a mandatory schema language or a dependency on an application. Use the current resource registry for Clackatoo discovery, its services layer for provider selection and observations, its transaction owner for edits and CAF for its chat and tool protocol. Keep a one-agent direct chat on its existing route. Creating a global catalogue, remote session or new Vigil operation per tool call would need measurement and justification.

The host integration will need constructors for owner-issued evidence and decisions, a versioned codec for each exported operation and a mapping from native errors into safe public detail. Keep these behind the owner's integration boundary. Rust privacy alone cannot authenticate an issuer across a transport.

The [host fixtures](checks/api.rs) supply example application types. The checker compiles the library from source. Run `python3 checks/check_api.py` to type-check the Rust blocks here and verify that each misuse below fails compilation. Runtime acceptance still requires the following checks.

1. Present a single setting in Classic, ADE, the command palette and GCSL. Confirm the same values, validation, scope and completion. Check that registering it has no effect on agent visibility.
2. Repeat the [three-surface Framewright test](../clackatoo-suite/experiments/operations/domains.rs) against the proposed API. Switch focus, withdraw access, reuse a binding after registration replacement and verify the same undo history.
3. Run the two-client workspace review with a stale generation, concurrent approvals, a lost commit reply, daemon restart and an expired receipt. Verify exact publication count and recovery of unrelated drafts.
4. Exercise independent follow and stop across two sessions, including late output, a superseded attempt, provider loss and a caller disconnect during admission. Test CAF's foreground tool and detached activity paths separately.
5. Compare direct Rust execution, typed binding, cached discovery, fresh discovery and boundary conversion. Record allocations, first call, steady state and tail latency. Check agent parity separately under the [existing plan](../clackatoo-suite/AGENT_WORKSPACES.md#proposed-parity-checks). The earlier tracker timings measure only Vigil bookkeeping.

### Cases the compiler should reject

Submission consumes a choice. A preview can borrow a choice only while it still exists. Reviewed operations use `Action::reviewed` to offer preparation.

```rust,compile_fail,E0382
fn submit_twice(actions: &Actions, app: &mut Session<Desktop>, row: SizeOffer) {
    let _first = actions.submit(app, row, None, None);
    let _second = actions.submit(app, row, None, None);
}
```

```rust,compile_fail,E0505
fn use_preview_after_submit(actions: &Actions, app: &mut Session<Desktop>, row: SizeOffer) {
    if let Ok((_, args)) = actions.preview::<Resize>(app, &row) {
        let _result = actions.submit(app, row, None, None);
        let _width = args.width;
    }
}
```

```rust,compile_fail,E0271
fn wrong_target(app: &mut Session<Desktop>, project: Project, size: Resize) {
    app.on(project).invoke(size);
}
```

```rust,compile_fail,E0271
fn skip_review(app: &mut Session<Daemon>, results: Results, change: Replace) {
    app.on(results).invoke(change);
}
```

```rust,compile_fail,E0382
fn reuse_approval(app: &mut Session<Daemon>, p: &Prepared<Replace>,
                  id: InvocationId, approval: Approval<Replace>) {
    let _first = app.commit(id, p, approval);
    let _second = app.commit(id, p, approval);
}
```

```rust,compile_fail,E0271
fn wrong_surface() {
    let _: Action<Daemon, (), (), Receipt, EditError> =
        Action::direct::<Replace>("replace", "Replace", (), |_| Choice::Hidden);
}
```
