# Routing Keys

One key can mean several things. W might type a letter, move a camera forward, or select a tool, depending on what the user is doing. The `ergon::routing` module decides which part of the interface a key press belongs to.

Routing does not read the keyboard, look up bindings, move focus, or run anything. Your key engine matches the press to actions, and routing chooses between them. It does not depend on the rest of Ergon, so you can use it alone. Import its names from `ergon::routing`, because the crate root does not export them. The Rust examples on this page form one program.

## Terms

Routing uses these terms:

- A **scope** is the part of the interface a shortcut is bound in, such as the text field, the canvas, or the whole application. You define the type.
- A **target** is the particular view or object that an action would affect.
- A **candidate** is an action that matched the key, with its scope.
- A **layer** is a scope and a target that are on screen at the moment of the press.
- A **stack** is all the layers, ordered from front to back.

## Route a key press

Build a stack that describes what the user is looking at, and pass it every action the key matched. In this example W is bound twice. The user is flying through a 3D view:

```rust
use ergon::routing::{Candidate, Ended, Holds, Input, Route, Stack};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scope {
    Window,
    Canvas,
    Flying,
    Chat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    FlyForward,
    MoveTool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewId(u32);

const WINDOW: ViewId = ViewId(0);
const CANVAS: ViewId = ViewId(1);
const CHAT: ViewId = ViewId(2);

let w = [
    Candidate::new(Scope::Canvas, Action::MoveTool),
    Candidate::new(Scope::Flying, Action::FlyForward),
];
let exists = |_: &ViewId| true;

let flying = Stack::new()
    .open(Scope::Flying, CANVAS)
    .open(Scope::Canvas, CANVAS)
    .open(Scope::Window, WINDOW);

let Route::Run(hit) = flying.route(Input::Typing, &w, exists) else {
    panic!("expected an action");
};
assert_eq!((*hit.action, *hit.target), (Action::FlyForward, CANVAS));
```

The front layer wins. When the user stops flying, build the stack without the `Flying` layer, and the same key selects the Move tool. If a chat field has focus, the field gets the letter:

```rust
let typing = Stack::new()
    .text(Scope::Chat, CHAT)
    .open(Scope::Canvas, CANVAS)
    .open(Scope::Window, WINDOW);
assert_eq!(typing.route(Input::Typing, &w, exists), Route::Text(&CHAT));
```

`Input` says what the press would mean to a text field. Use `Input::Typing` for characters and for editing or navigation keys, such as <kbd>Delete</kbd>. Use `Input::Command` for a press that a field does not use, such as a chord with <kbd>Ctrl</kbd>. Your application decides which it is.

## Choose the layers

Each method adds a layer behind the ones already in the stack, except for `beside`. This table lists them:

| Method | Use it for | What it takes |
|---|---|---|
| `open` | Gestures, canvases, panels, and the application window | Its own shortcuts. Everything else goes to the layers behind it. |
| `beside` | A view with equal claim to the one added before it | The same as `open`. If both claim the press, the result is ambiguous. |
| `text` | The text field with focus | Its own shortcuts, and all `Typing` from the layers behind it. |
| `composing` | A text field while its input method is composing a character | Every press, unless a modal layer is in front of it. |
| `modal` | A dialog, or a gesture that excludes everything else | Its own shortcuts. Nothing reaches the layers behind it. |

This is the suggested order, from front to back:

1. The text field with focus
2. The dialog that contains the field
3. The gesture in progress
4. The canvas under the pointer
5. The panel with focus
6. The application window

If a dialog opens over a text field, put the dialog in front of the field.

## Act on the result

`route` returns one of these answers:

| Route | What to do |
|---|---|
| `Run(hit)` | Run `hit.action` on `hit.target`. |
| `Text(target)` | Give the original key events to this field or its input method. If the key engine used several events to match a chord, give the field all of them, in order. |
| `Captured(target)` | Stop. A modal layer took the press. |
| `Pass` | Nothing wants the press. You can offer it to something else. |
| `Ambiguous(hits)` | Run none of them. Layers of equal rank claimed the press, or one scope had two actions for it. |
| `Gone(target)` | Run nothing. The press belonged to a target that no longer exists. |

Only `Pass` can go anywhere else. The last argument of `route` is your function that says whether a target still exists. A press for a missing target never falls through to the layer behind it, so a shortcut cannot act on the wrong view.

To run an action from the [action catalog](catalog.md), use the action's name as the candidate's action, and look up an offer for it.

## Follow a held key to its end

A held key must stop what it started, even if focus has moved by the time the user releases it. `Holds` remembers where each hold began. The hold's ID comes from your key engine:

```rust
let mut holds = Holds::new();
let hold = 7;
assert!(holds.begin(hold, hit));

// Focus moves to the chat, and then the key comes up.
let ended = holds.end(&hold, exists);
assert_eq!(ended, Some(Ended::Live { scope: Scope::Flying, target: CANVAS }));

// A hold ends once.
assert_eq!(holds.end(&hold, exists), None);
```

Send releases to `Holds::end`, never to `route`. It returns `Ended::Gone` if the target no longer exists. In that case, clear your held state and tell no other target.

To end holds early, use `end_where`. For example, end the flying gesture when a text field takes focus. The key's later release then returns `None`.

## Use a key engine that chooses by itself

Some key engines accept one action for each key and context. You have two options:

- Bind the key to a list of candidates, and let the stack choose, as in the examples on this page.
- Give the engine the result of `Stack::scopes` as its context. It lists the scopes that could claim a command, from front to back. Let the engine choose, and pass the one action it returns to `route`.
