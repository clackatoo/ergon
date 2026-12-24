# Ergon · describing effects

Design exploration, 23 December 2026. This refines [the operation API](ERGON_DESIGN.md). The examples compile against [the local crate](README.md). The applications still use their existing APIs.

## What would a person want to know?

Imagine asking an agent to rename a type. It finds 37 matches in six files and prepares a review. Two files already contain unsaved work. Before approving, the user sees which changes will reach disk.

> **Replace 37 matches in 6 working documents**
>
> 2 already have unsaved edits. This will leave the documents unsaved.
> The daemon will update its recovery copies. No project files will be created, moved or deleted.
>
> Review changes · Apply to working documents · Decline

These are illustrative counts. Only make the statements supported by the owner. The same review can supply a typed diff to the editor, a bounded effect summary to a permission policy and a shorter, separately redacted account to an agent. A later Save All gets its own plan. Saving those documents could include edits the agent never made.

Three distinct questions guide the design.

| Question | Example | Used for |
| --- | --- | --- |
| Which resources would be acted on? | Change the settings of one timeline | Scope checks, conflicts, approval |
| What else might the user notice? | Four clips display that timeline | Preview, navigation, impact warnings |
| What can the owner establish afterwards? | The edit committed, the export has yet to run | History, recovery, undo |

A clip can display a different image while its own data stays unchanged. If the application also regenerates a thumbnail on disk or publishes a new asset, that is another action. Include it in the relevant plan or gate it separately.

## One operation, multiple kinds of evidence

Keep application-specific facts typed. Add common questions that any adapter can ask without understanding video editing or Rust.

```rust
fn resize_summary(inspection: &Inspection<ResizeFacts>) -> Option<String> {
    let Evidence::Known(facts) = inspection.facts() else { return None };
    let (w, h) = facts.new_size;
    let impact = match inspection.effects().impact() {
        Coverage::Exact(clips) => format!("{} referencing clips", clips.len()),
        Coverage::Partial(clips) => format!("at least {} referencing clips", clips.len()),
        _ => "reference count unavailable".into(),
    };
    Some(format!("Resize to {w} × {h} · {impact}"))
}
```

The example defines impact as *directly referencing clips*. Framewright's [settings command](/home/jack/projects/framewright2/crates/fw-doc/src/command.rs:1352) replaces one settings record and produces the inverse. The document can [find nodes referring to that timeline](/home/jack/projects/framewright2/crates/fw-doc/src/timelines.rs:87). Counting all downstream uses would be a different query. Whole-document analysis can be deferred until the preview is requested. A missing impact count need not prevent a policy from checking the exact set of writes.

### Where a statement comes from

| API | Meaning | Example |
| --- | --- | --- |
| `Effects<Declared>` | What a definition or external tool claims it may do | Can launch a process |
| `Effects<Planned>` | What a particular owner expects or bounds for this specific action | Launch this build in this execution checkout |
| `Effects<Observed>` | What an owner or observer can attest after execution | The process started. Its final outcome remains unknown |

The stage does not establish trust. Keep the issuer, authority, operation key and generation, target evidence, phase and input identity with each report. Retain the source of individual claims when combining reports from different issuers. The receiver decides which owners may attest to each fact. A static hint cannot turn into a verified plan by copying its fields. An observed write cannot retroactively approve a plan.

Use a separate report for inspection, preparation, publication and any subsequent work that crosses an admission boundary. `inspection.effects()` describes the proposed action. The permission to perform inspection itself comes first. Listing a tool should never read the project to determine its exact effects. If inspection requires a new read, external call or costly analysis, check access before doing it or return less information. Never invoke a tool to discover whether it is safe to invoke.

### What the report covers

| Dimension | Data the owner supplies |
| --- | --- |
| Reads | Source identity, version or scope, and the extent read when relevant |
| Changes | Create, update, delete or move, with a distinct store for private review, working documents, project files and recovery data. A move preserves both endpoints. |
| Transfers | Which data goes to which destination. Returning selected text to a remote model can cross a boundary even if opening it locally changes nothing. |
| Executions | Program, arguments or plan identity, working environment and limits on descendant work. Knowing the executable alone says little about what it will do. |
| Impact | A labelled relationship to potentially affected resources. Visibility and impact alone grant no additional access. |
| Extensions | Lifecycle control such as stopping an attempt, provider usage and cost ceilings, or application-specific effects. Preserve unrecognised dimensions as unresolved when relevant. |

The initial sketch exercises the first five dimensions. Use owner-qualified, typed identities in the domain and opaque references at the common boundary. A display path, title or command string alone cannot identify a resource. Policy should evaluate a complete immutable set or a query over the owner's pinned snapshot. A page of 50 hits is evidence about those 50 hits. A trusted owner can separately attest to a property of *all* hits without disclosing every path to the model.

Keep undo, transaction guarantees, durability and cost as attributes of the steps they apply to. An inverse may be available only while history survives. An undoable local edit does not make an upload reversible. A forecast of 30 seconds is useful to show, but only an enforced limit can establish a spending ceiling.

## What does an empty list mean?

Each question has independent coverage. For plans, distinguish what a successful execution requires from the full set of effects that might occur, including retries, failure and cleanup.

| Coverage | Interpretation for a plan |
| --- | --- |
| `Exact(items)` | The required and maximum sets coincide for this question. Exact empty establishes absence. |
| `Bounded { required, within }` | The listed effects are required. Additional effects must fit an owner-enforced scope. That scope may be a pinned set or a checkable predicate. |
| `Partial(items)` | The listed effects are known. There is no reliable upper bound on the remainder. |
| `Unknown` | No usable evidence for this question. |

```rust
fn project_files_untouched(plan: &Effects<Planned>) -> Option<bool> {
    let touches = |change: &Change| matches!(change.store, Store::ProjectFiles);
    match plan.changes() {
        Coverage::Exact(items) if items.iter().any(touches) => Some(false),
        Coverage::Exact(items) if items.iter().all(|c| !matches!(c.store, Store::Other))
            => Some(true),
        Coverage::Bounded { required, .. } | Coverage::Partial(required)
            if required.iter().any(touches) => Some(false),
        _ => None,
    }
}

fn review_summary(proposal: &Prepared<Replace>) -> Option<bool> {
    project_files_untouched(proposal.publication())
}
```

This deliberately modest helper answers only whether the **change inventory** covers project files. The owner may report complete coverage only if every relevant write is included. An unconstrained subprocess, opaque plug-in or callback prevents claiming exact absence. A scope-aware policy could also prove that a bounded set excludes project files. A renderer with only the visible subset must preserve uncertainty.

### Composition and decisions

For two required steps, union the required effects and union their possible effects. If either has no upper bound in a dimension, the combination loses that bound. For alternatives, intersect the required sets and union the possible sets. Keep the original alternatives for precise decisions when the bounds lose information. After selecting a branch the owner can narrow the plan if it commits to that choice. Falling back to another branch requires a check against the original approved scope.

An owner can admit an operation automatically only when the applicable policy, authority and evidence allow it. A required action outside the caller's grant must be refused. If the upper bound is entirely inside the grant, this scope check passes. Otherwise seek more evidence, constrain execution, ask an authorised decision maker or decline. Passing a scope check alone never grants permission. Unknown metadata irrelevant to a specific rule need not force a prompt.

For example, allow a build to update anything in its private scratch directory only if the owner can enforce that boundary. The choice of working directory alone provides no such assurance. A local classifier may recommend a decision when policy allows discretion. It cannot establish an absent effect, override a denial or mint a review approval.

[The finite model](checks/effect_model.py) enumerates four independent effects and compares the scope rule with every possible effect set consistent with the supplied evidence. All 1,296 decisions and 6,561 pairs of composed plans passed. Checking only the listed requirements would incorrectly clear 369 cases. This is a constructed state space, with honest, current evidence. It measures neither application behaviour nor classifier accuracy. It omits ordering, resource aliases, quantities and runtime enforcement. Repeated charges, for instance, must be added even when they have identical targets.

## Making the description match execution

Use the owner's existing resolved plan as the source of both the description and execution. Avoid reimplementing a matcher, file resolver or command parser in the reviewer.

1. **Clackatoo.** [Replacement preparation](../clackatoo-suite/clackd/src/unix/buffers/search/replace.rs) may recheck a whole scope even when the eventual edit touches a few documents. [File operations](../clackatoo-suite/clackd/src/unix/buffers/transactions/resources.rs) can acquire related edits from language services. Derive the publication plan after expansion from the current selected groups and private revisions. [Commit](../clackatoo-suite/clackd/src/unix/buffers/transactions.rs) checks the review generation and target versions. Distinguish recovery checkpoints from writes to project files.
2. **Framewright.** Calculate old and new settings once. Have the editor validate and apply that same change. On a stale version, refresh the comparison before using an approval tied to the old settings. Record the history step separately from the prediction that an inverse will be available.
3. **Agent and shell work.** Record the exact attempt, project view and execution environment. Starting an agent can spend provider usage and disclose material even with every file tool disabled. A future tool request can have its own independent effect check. Treat any side effects beyond the managed boundary as unresolved unless the owner can constrain them.

For a direct action, an inspection is advisory. If admission depends on specific facts, bind the decision to the resolved input, current authority, policy and evidence. At execution, revalidate that exact plan or an explicitly authorised bound. For reviewed changes, use the prepared generation. A changed review invalidates approval even if its file count stays the same. A late effect outside an enforced bound must be stopped before it runs. When an observer discovers a discrepancy after the fact, preserve the observed effects and uncertainty for reconciliation. No report itself enforces anything.

### CAF integration

CAF already [previews an app tool](/home/jack/projects/caf/crates/driver-tokio/src/app_tools.rs:106) before [asking policy](/home/jack/projects/caf/crates/core/src/core/tools.rs:840). The [permission request](/home/jack/projects/caf/crates/core/src/directive.rs:188) includes hints, origin, a possibly truncated input and an optional transcript item. It does not carry a resolved effect plan. The tool's call ID and the transcript item ID are different identities.

I would give CAF an optional opaque reference to owner evidence for a served call. The host associates it with that particular call and chat, and invalidates it on withdrawal, revision or expiry. Policy resolves it asynchronously in the owner, using the current principal. A missing reference means unavailable evidence. Keep CAF independent of Ergon's vocabulary. Always preserve the normal provider-native and simple app-tool paths. Until such a bridge exists, do not infer an exact match by comparing titles, inputs or the order of concurrent calls.

For a preview that needs additional authority, CAF can show an inexpensive declaration first. A separate authorised preparation operation may produce a private proposal. A subsequent commit decision sees that proposal's actual effects. This avoids performing privileged preparation just to populate a prompt.

### Contract checks

The type system distinguishes the stage of a report. The owner still has to verify the issuer, binding and freshness.

```rust,compile_fail,E0308
fn declaration_is_not_a_plan(hints: &Effects<Declared>) {
    let _ = project_files_untouched(hints);
}
```

```rust,compile_fail,E0308
fn observation_is_not_a_plan(receipt: &Effects<Observed>) {
    let _ = project_files_untouched(receipt);
}
```

For implementation, exercise a renamed target between inspection and commit, extra edits introduced by a provider, a hidden change beyond the first page, a cancelled build with surviving children, a locally reviewed diff sent to a remote agent and two same-input CAF calls with one withdrawn. Compare the approved plan with the owner's actual receipt in each case. These runtime checks remain open.
