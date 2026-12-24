# The Action Catalog

A **catalog** lists what an application can do in its current state, for a menu, a command palette, a keyboard shortcut, or an AI agent. It finds operations by name, collects missing arguments, and hands the finished operation to the same host that serves your typed calls.

You do not need a catalog to run operations. If you have not defined one yet, start with [Getting Started](getting-started.md). The Rust examples on this page form one program.

## Terms

The catalog adds these terms:

- An **action** is one entry in the catalog: a name, a title, and a function that decides whether the action applies. Two actions can use the same operation with different arguments.
- The **context** is what that function looks at, such as the current selection.
- An **offer** is an action resolved for one moment. It already holds the target, and it can be submitted once.
- A **prompt** describes a value the user still has to supply, and turns that value into an operation.

## Describe the operations

This image editor puts its layer edits in one enum, and the enum is the operation:

```rust
use ergon::{
    Action, Answer, Availability, Call, Caller, Catalog, Choice, Direct, Failure, Handle, Host,
    Key, Offer, Operation, Presentation, Prompt, Session,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct LayerId(u32);

#[derive(Debug, PartialEq)]
enum Edit {
    SetOpacity(u32),
    Delete,
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Locked,
    OutOfRange { max: u32 },
}

impl Operation for Edit {
    const KEY: Key = Key::new("image.edit-layer", 1);
    const CALLERS: &'static [Caller] = &[Caller::Native, Caller::Agent];
    type Target = LayerId;
    type Output = usize;
    type Error = Refusal;
    type Path = Direct;
}

#[derive(Default)]
struct Editor {
    history: Vec<(LayerId, Edit)>,
}

impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
    fn allows(&self, call: Call<'_>) -> bool {
        matches!(call.caller, Caller::Native | Caller::Agent)
    }
}

impl Handle<Edit> for Editor {
    fn handle(&mut self, _: Call<'_>, layer: LayerId, edit: Edit) -> Answer<Edit> {
        // A real editor checks that the layer still exists and is unlocked.
        self.history.push((layer, edit));
        Ok(self.history.len())
    }
}
```

`CALLERS` and `allows` matter only for callers other than your own code. [Open an action to other callers](#open-an-action-to-other-callers) explains them.

## Name the catalog's types

A catalog has up to seven type parameters. Give yours an alias, so that they appear in one place:

```rust
/// What the user is looking at.
struct Selection {
    layer: Option<LayerId>,
    locked: bool,
}

/// Where a menu shows the action.
struct Group(&'static str);

/// How to ask for a missing number.
#[derive(Debug, PartialEq)]
struct Slider {
    max: u32,
}

type Actions = Catalog<Editor, Selection, u32, usize, Refusal, Group, Slider>;
type Entry = Action<Editor, Selection, u32, usize, Refusal, Group, Slider>;
type MenuRow = Offer<Editor, u32, usize, Refusal, Group, Slider>;
```

This table lists the parameters in order:

| Parameter | Meaning | In the example |
|---|---|---|
| `H` | The host | `Editor` |
| `C` | The context | `Selection` |
| `I` | The type of a value the user supplies | `u32` |
| `R` | The result of every action | `usize` |
| `E` | The error of every action | `Refusal` |
| `M` | Your own data about an action, such as a menu group, a shortcut, or help text. The default is `()`. | `Group` |
| `D` | How a prompt describes a missing value. The default is `String`, for a field name. | `Slider` |

## Register actions

Each action has a function, called the **resolver**, that receives the context and returns a `Choice`:

- `Hidden` leaves the action out.
- `Disabled(reason)` shows it with a reason, and it cannot run.
- `Ready(target, operation)` can run at once.
- `Needs(target, prompt)` needs one more value.

```rust
fn set_opacity() -> Entry {
    Entry::direct("layer.set-opacity", "Set Opacity", Group("Layer"), |selection| {
        let Some(layer) = selection.layer else {
            return Choice::Hidden;
        };
        if selection.locked {
            return Choice::Disabled(Refusal::Locked);
        }
        let max = 100;
        Choice::Needs(layer, Prompt::described(Slider { max }, move |percent| {
            if percent > max {
                return Err(Failure::Domain(Refusal::OutOfRange { max }));
            }
            Ok(Edit::SetOpacity(percent))
        }))
    })
}

fn delete() -> Entry {
    Entry::direct("layer.delete", "Delete Layer", Group("Layer"), |selection| {
        match selection.layer {
            Some(layer) => Choice::Ready(layer, Edit::Delete),
            None => Choice::Hidden,
        }
    })
    .expose(Caller::Agent, "delete_layer")
}

let mut actions = Actions::default();
let registration = actions.install([set_opacity(), delete()]).unwrap();
```

A resolver can run every time a menu is drawn, and a prompt's function can run on every keystroke. Keep both cheap and free of side effects. The host still makes the final checks when the operation runs.

To change a title or show a check mark for the current context, add `present`. It returns a `Presentation` with an optional title and an optional checked state:

```rust
let action = delete().present(|selection| Presentation {
    title: selection.locked.then(|| "Delete Locked Layer".to_owned()),
    checked: None,
});
```

## Show a menu

`page` returns the actions that apply, in name order and up to a limit. Hidden actions, and actions this caller cannot use, are left out:

```rust
let mut session = Session::new(Editor::default());
let mut selection = Selection { layer: Some(LayerId(1)), locked: false };

let page = actions.page(&session, &selection, None, 20).unwrap();
let rows: Vec<_> = page.items.iter().map(|offer| (offer.metadata().0, offer.title())).collect();
assert_eq!(rows, [("Layer", "Delete Layer"), ("Layer", "Set Opacity")]);
```

If more actions apply, `page.next` holds a **cursor**. Pass it back with the same context to continue. A cursor is stale after any action is added or removed, so start again from the first page.

Two other methods find actions. `offer` looks up one action by name, and returns `None` if the action is unknown, hidden, or not allowed. `visit` passes each offer to a function that can stop early.

Keep the offer with the row that shows it. When the user selects the row, submit that offer rather than looking the action up again.

## Collect a value and preview the result

One offer can stay open for as long as a dialog does. It keeps the target it was made for, even if the selection changes:

```rust
let mut offer = actions.offer(&session, &selection, "layer.set-opacity").unwrap();
assert_eq!(offer.availability(), &Availability::Needs(Slider { max: 100 }));

// The user selects another layer while the dialog is open.
selection.layer = Some(LayerId(2));

let refused = actions.set_input(&session, &mut offer, 150);
assert_eq!(refused, Err(Failure::Domain(Refusal::OutOfRange { max: 100 })));

actions.set_input(&session, &mut offer, 40).unwrap();
let (layer, edit) = actions.preview::<Edit>(&session, &offer).unwrap();
assert_eq!((layer, edit), (&LayerId(1), &Edit::SetOpacity(40)));

assert_eq!(actions.submit(&mut session, offer, None, None), Ok(1));
```

`preview` lends you the target and the operation, so that your application can draw a prediction. It does not call the host's handler. Name the operation's type, as in `preview::<Edit>`.

This table shows what each call does, and the **phase** that the host is asked to allow:

| Call | Phase | What happens |
|---|---|---|
| `offer`, `page`, `visit` | `Discover` | The resolver runs. An action that is not allowed is left out. |
| `set_input` | `Bind` | Any earlier value is discarded, and then the prompt checks the new one. |
| `preview` | `Inspect` | The catalog lends out the exact target and operation. |
| `submit` | `Invoke` or `Prepare` | The host receives the operation. The offer is used up, even if the host refuses. |

The last two arguments of `submit` are optional. The first is an [invocation ID](reviews.md#recover-from-a-lost-reply), for a host that keeps receipts. The second is a value. If you supply one, it replaces any value that `set_input` accepted, so a command line can collect and submit a value in one call.

Besides the host's own refusals, these calls return:

- `Failure::Stale` if the offer came from another session, or its action has been removed.
- `Failure::Denied` if the host does not allow the phase.
- `Failure::Unavailable` if you give a value to a disabled offer or preview it. Submitting a disabled offer returns its reason as `Failure::Domain`.
- `Failure::Invalid` if a value is missing, if the action does not take one, or if you preview the wrong operation type.

An offer does not become stale when your data changes. The host must check that the target is still what the user chose.

## Add and remove groups of actions

`install` registers several actions together, and `register` adds one. If any name is invalid or already taken, or if two operation types claim the same key, nothing is added and you get a `RegistrationError`. Otherwise, both methods return a `Registration`, which removes exactly the actions it was returned for:

```rust
let open = actions.offer(&session, &selection, "layer.delete").unwrap();

assert!(actions.remove(&registration));
actions.install([set_opacity(), delete()]).unwrap();

assert_eq!(actions.submit(&mut session, open, None, None), Err(Failure::Stale));
```

This suits extensions that can be reloaded. A menu row from the old extension cannot run its replacement, even if the names match. Dropping a `Registration` removes nothing.

## Open an action to other callers

A `Caller` is the kind of party that a session acts for: `Native`, `Script`, `Package`, `Agent`, or `Remote`. Your own code is `Native`. Any other caller can find an action only if all three of these agree:

1. The operation lists the caller in `CALLERS`. The default is `Native` only.
2. The action has a public name for that caller, set with `expose`. A native caller uses the action's own name if you do not set one.
3. The host's `allows` method returns true for the call. The default allows only `Native`.

An agent can find `delete_layer`, because `delete` exposes it. It cannot find the opacity action under any name:

```rust
let agent = Session::for_caller(Editor::default(), Caller::Agent);
assert!(actions.offer(&agent, &selection, "delete_layer").is_some());
assert!(actions.offer(&agent, &selection, "layer.set-opacity").is_none());
```

Public names are separate for each kind of caller and ignore ASCII case. `install` refuses two names that differ only in case.

A typed call, such as `session.on(layer).invoke(edit)`, does not use the catalog, so only the first and third conditions apply to it. An agent's session could therefore still ask for `Edit::SetOpacity`. If some variants are off limits to a caller, check for them in the handler. [Host Responsibilities](host.md#serve-scripts-agents-and-remote-callers) says how to connect an outside caller.

## List every action for a settings page

`descriptions` lists all registered actions with their names, titles, operation keys, and metadata. It needs no session or context, so a shortcut editor can use it before a document is open:

```rust
let names: Vec<_> = actions.descriptions().map(|action| action.name).collect();
assert_eq!(names, ["layer.delete", "layer.set-opacity"]);
```

The list includes actions that are hidden or not allowed. Use it only in your own trusted code.

## Lend live state to a resolver

Any owned type can be the context. If copying the state for every menu would be wasteful, let the resolver borrow it instead. Implement `Context` for a marker type, and name the borrowed view in `At`:

```rust
struct View<'a> {
    layers: &'a [LayerId],
    selected: usize,
}

trait Live {}
impl ergon::Context for dyn Live {
    type At<'a> = View<'a>;
}

let mut live = Catalog::<Editor, dyn Live, (), usize, Refusal>::default();
live.register(Action::direct("layer.delete", "Delete Layer", (), |view: &View<'_>| {
    Choice::Ready(view.layers[view.selected], Edit::Delete)
}))
.unwrap();

let layers = vec![LayerId(7), LayerId(8)];
let offer = live.offer(&session, &View { layers: &layers, selected: 1 }, "layer.delete").unwrap();
assert_eq!(live.preview::<Edit>(&session, &offer).unwrap().0, &LayerId(8));
```

The marker is a trait object because every sized type is already its own context.

## What the compiler checks

An offer can be submitted once:

```rust,compile_fail,E0382
fn submit_twice(actions: &Actions, session: &mut Session<Editor>, row: MenuRow) {
    let _first = actions.submit(session, row, None, None);
    let _second = actions.submit(session, row, None, None);
}
```

A preview borrows from its offer, so you cannot use the preview after you submit:

```rust,compile_fail,E0505
fn use_preview_after_submit(actions: &Actions, session: &mut Session<Editor>, row: MenuRow) {
    if let Ok((_, edit)) = actions.preview::<Edit>(session, &row) {
        let _answer = actions.submit(session, row, None, None);
        println!("{edit:?}");
    }
}
```

## Limits

**One result type for each catalog.** Every action in a catalog returns `R` and refuses with `E`. A reviewed action returns `Prepared<O>`, which names its operation. In version 0.1.0 one catalog therefore cannot hold both direct and reviewed actions, or actions for two different reviewed operations. You can work within this limit in three ways:

- Put your variants in one operation, as `Edit` does on this page. This also works for a reviewed operation.
- Give several direct operations the same `Output`: an enum of your own with a variant for each kind of result.
- Keep one catalog for each result type, and show their offers in the same menu. Names are unique only within one catalog.

**One thread.** `Catalog`, `Action`, `Offer`, and `Prompt` cannot move between threads, because they hold your functions. Keep them on the thread that draws the interface. Your handler can send the target and the operation to a worker.
