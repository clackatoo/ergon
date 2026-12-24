# Getting Started

This page adds Ergon to a project, defines one operation, runs it, and keeps a target for later use. The Rust examples on the page form one program. To run them, paste them in order into a `main` function, and leave out the last one, which is meant to fail.

## Add the dependency

Ergon needs Rust 1.100 or later. Add the package from GitHub to your `Cargo.toml`, and replace *commit* with the full ID of the commit you want to build against:

```toml
[dependencies]
ergon = { package = "ergon-ops", git = "https://github.com/clackatoo/ergon", rev = "<commit>" }
```

The package is named `ergon-ops`. The library you import is named `ergon`.

## Define an operation

An **operation** is a Rust value that describes one thing the application can do. Its fields are the arguments. This one resizes an image:

```rust
use ergon::{Answer, Call, Direct, Failure, Handle, Host, Key, Operation, Session};

#[derive(Clone, Copy, Debug, PartialEq)]
struct ImageId(u32);

struct Resize {
    width: u32,
    height: u32,
}

#[derive(Debug, PartialEq)]
enum EditError {
    TooLarge,
}

impl Operation for Resize {
    const KEY: Key = Key::new("image.resize", 1);
    type Target = ImageId;
    type Output = (u32, u32);
    type Error = EditError;
    type Path = Direct;
}
```

The implementation answers five questions about the operation:

- **`KEY`** is its name and the version of its contract. The name has two or more parts joined by dots, made of ASCII letters, digits, `_`, and `-`, and it is at most 255 bytes long. The version starts at 1. Raise it when you change what the arguments or results mean.
- **`Target`** is the thing the operation acts on, such as an image, a document, or a pair of files. Use `()` if it acts on the whole application.
- **`Output`** is what the caller gets back.
- **`Error`** is your own type for refusals. Ergon passes it back unchanged.
- **`Path`** is `Direct` if the operation can run as soon as it is requested. It is `Reviewed` if somebody must approve a proposal first. [Reviewed operations](reviews.md) have their own page.

## Write the host

The **host** is your own type that holds the application's state and carries out operations. Implement `Host` once, and `Handle` for each direct operation:

```rust
struct Editor {
    image: ImageId,
    size: (u32, u32),
}

impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
}

impl Handle<Resize> for Editor {
    fn handle(&mut self, _: Call<'_>, target: ImageId, args: Resize) -> Answer<Resize> {
        if target != self.image {
            return Err(Failure::Stale);
        }
        if args.width == 0 || args.height == 0 {
            return Err(Failure::Invalid);
        }
        if args.width > 10_000 || args.height > 10_000 {
            return Err(Failure::Domain(EditError::TooLarge));
        }
        self.size = (args.width, args.height);
        Ok(self.size)
    }
}
```

`Reply<T>` is what a call returns. Here the host answers at once, so a reply is the value itself. A host with a work queue or an async runtime returns its own ticket or future instead, as [choosing a reply type](host.md#choose-a-reply-type) explains.

`Answer<Resize>` is short for `Result<(u32, u32), Failure<EditError>>`. The handler is the only place that changes the image, so every menu, shortcut, and script gets the same checks.

## Run it

A **session** pairs one host with one caller. `Session::new` makes a session for your own application code. Use `on` to name the target and `invoke` to run the operation:

```rust
let mut session = Session::new(Editor { image: ImageId(1), size: (640, 480) });

let answer = session.on(ImageId(1)).invoke(Resize { width: 1920, height: 1080 });
assert_eq!(answer, Ok((1920, 1080)));

let refused = session.on(ImageId(1)).invoke(Resize { width: 20_000, height: 10 });
assert_eq!(refused, Err(Failure::Domain(EditError::TooLarge)));
```

## Keep the target for later

Suppose that a user opens a Resize dialog, switches to another image, and then selects **Apply**. The image the dialog was opened for must change, not the one that has focus.

A **binding** is an operation's target, chosen in advance and tied to the session that made it. Make it when the dialog opens, and use it when the user applies the change:

```rust
let dialog = session.bind::<Resize>(ImageId(1)).unwrap();
assert_eq!(dialog.target(), &ImageId(1));

// Another image is opened while the dialog is on screen.
session.host_mut().image = ImageId(2);

let late = session.invoke(&dialog, Resize { width: 800, height: 600 });
assert_eq!(late, Err(Failure::Stale));
```

This host edits one image at a time, so it refuses the late change instead of resizing the wrong image. A host that keeps several images open would find `ImageId(1)` and resize it.

A binding works only in the session that made it. Any other session answers `Failure::Stale`. The target type must implement `Clone`, because a binding can be used more than once.

## Handle a refusal

Every refusal is a `Failure<E>`, where `E` is the operation's own error type. This table lists the variants:

| Variant | Meaning |
|---|---|
| `Invalid` | The input is malformed, or it belongs to a different operation. |
| `Unavailable` | The target or service cannot take the request. |
| `Denied` | This caller is not allowed to do this. |
| `Stale` | Something the request relied on has changed. Choose the target again, or renew the review. |
| `Conflict` | The request clashes with a decision that was already made. |
| `NeedsDecision(id)` | The request is waiting for permission. The ID names the question. |
| `UnknownOutcome(id)` | The request might have taken effect. Find out what happened before you try again. |
| `Domain(error)` | Your own error. |

Ergon never returns `NeedsDecision` or `UnknownOutcome` by itself. They are for hosts that ask for permission or lose track of work.

## What the compiler checks

The target and the arguments belong together. Asking for a resize on something that isn't an image does not compile:

```rust,compile_fail,E0271
fn wrong_target(session: &mut Session<Editor>, folder: String, size: Resize) {
    session.on(folder).invoke(size);
}
```

## Next steps

- To list operations in a menu or command palette, read [The Action Catalog](catalog.md).
- To add an approval step, read [Reviewed Operations and Receipts](reviews.md).
- To see what Ergon leaves to your application, read [Host Responsibilities](host.md).
