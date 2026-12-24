# Ergon

Ergon is a small Rust library for describing what an application can do. You define each operation once, as an ordinary typed value. Menus, command palettes, keyboard shortcuts, scripts, and AI agents can then find and run the same operation, and you can require approval for the risky ones.

It is for people who write interactive applications in Rust, such as editors and developer tools, where one action can start from several places. Without a shared definition, each menu, shortcut, and agent tool tends to get its own copy of the arguments, the checks, and the error handling. Ergon gives them one route to your code. It has no dependencies, uses no unsafe code, and starts no threads or tasks.

Ergon was made for the Clackatoo developer tools.

## Example

This image editor has one operation. Application code runs it directly, and a menu finds it by name and asks for the missing number:

```rust
use ergon::{
    Action, Answer, Call, Catalog, Choice, Direct, Failure, Handle, Host, Key, Operation, Prompt,
    Session,
};

/// The operation: turn an image by some number of degrees.
struct Rotate {
    degrees: u32,
}

impl Operation for Rotate {
    const KEY: Key = Key::new("image.rotate", 1);
    type Target = u32; // Which image to turn.
    type Output = u32; // Its new angle.
    type Error = &'static str;
    type Path = Direct;
}

struct Editor {
    image: u32,
    angle: u32,
}

impl Host for Editor {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
}

impl Handle<Rotate> for Editor {
    fn handle(&mut self, _: Call<'_>, image: u32, rotate: Rotate) -> Answer<Rotate> {
        if image != self.image {
            return Err(Failure::Stale);
        }
        if !rotate.degrees.is_multiple_of(90) {
            return Err(Failure::Domain("turn by a multiple of 90 degrees"));
        }
        self.angle = (self.angle + rotate.degrees) % 360;
        Ok(self.angle)
    }
}

fn main() {
    let mut session = Session::new(Editor { image: 7, angle: 0 });

    // Application code calls the operation directly.
    assert_eq!(session.on(7).invoke(Rotate { degrees: 90 }), Ok(90));

    // A menu finds it by name. The selected image is the context.
    let mut actions = Catalog::<Editor, u32, u32, u32, &'static str>::default();
    actions
        .register(Action::direct("rotate", "Rotate Image", (), |selected: &u32| {
            Choice::Needs(*selected, Prompt::new("degrees", |degrees| Ok(Rotate { degrees })))
        }))
        .unwrap();

    let offer = actions.offer(&session, &7, "rotate").unwrap();
    assert_eq!(offer.title(), "Rotate Image");
    assert_eq!(actions.submit(&mut session, offer, None, Some(180)), Ok(270));
}
```

## Add it to a project

Ergon needs Rust 1.100 or later. It is not on crates.io, so add it from GitHub, and replace *commit* with the full ID of the commit you want:

```toml
[dependencies]
ergon = { package = "ergon-ops", git = "https://github.com/clackatoo/ergon", rev = "<commit>" }
```

## Main ideas

These terms appear throughout the library:

- An **operation** is a Rust value that describes one thing the application can do. It has a versioned name, a target type, a result type, and an error type.
- The **target** is what the operation acts on, such as an image or a document. It is chosen when the user picks something, and later changes of focus do not affect it.
- The **host** is your own type. It holds the state, carries out operations, and decides who can do what.
- A **session** pairs one host with one caller, such as your own code or an agent. A **binding** is a target kept for later use in that session.
- A **catalog** lists actions by name. An **offer** is one action, resolved for one moment and ready to preview or submit.
- A **reviewed operation** is prepared first, and changes nothing until somebody approves that exact proposal.
- A **receipt** records what became of a request, so that a caller who lost the reply can ask.
- An **effect report** says what an operation reads, changes, sends, and runs, and how certain that is.

## Documentation

Each page answers a different question:

- [Getting Started](https://github.com/clackatoo/ergon/blob/main/docs/getting-started.md): define an operation, run it, and keep a target for later.
- [The Action Catalog](https://github.com/clackatoo/ergon/blob/main/docs/catalog.md): build menus and palettes, ask for missing values, and open actions to agents.
- [Reviewed Operations and Receipts](https://github.com/clackatoo/ergon/blob/main/docs/reviews.md): add an approval step, and recover from a lost reply.
- [Describing Effects](https://github.com/clackatoo/ergon/blob/main/docs/effects.md): say what an operation does, and check it against a grant.
- [Routing Keys](https://github.com/clackatoo/ergon/blob/main/docs/routing.md): decide which part of the interface gets a key press.
- [Host Responsibilities](https://github.com/clackatoo/ergon/blob/main/docs/host.md): what your application must provide, including access checks, async replies, and adapters.
- [Design Choices](https://github.com/clackatoo/ergon/blob/main/docs/design.md): why the API is the way it is, and what it cannot do.

For the reference documentation of every type, run `cargo doc --no-deps --open` in a copy of this repository.

## Status and limits

Ergon is at version 0.1.0. The API is not stable, and a later version can change any part of it. These are the limits most likely to affect you:

- Every action in one catalog returns the same type. One catalog cannot mix direct and reviewed actions.
- Catalogs and offers cannot move between threads.
- Proposals, approvals, and receipts are kept in memory only. A missing receipt never proves that it is safe to try again.
- `Failure` and two other error types do not implement `std::error::Error`.
- Ergon has no network protocol and no argument schemas. Connecting an agent or a remote client takes an adapter that you write.

[Design Choices](https://github.com/clackatoo/ergon/blob/main/docs/design.md#limits) has the full list, with workarounds where they exist.

## Run the checks

The repository pins its compiler version. The scripts need Python 3. Run these commands from the root of the repository:

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
python3 checks/check_api.py
python3 checks/effect_model.py
```

`check_api.py` compiles and runs the examples in `docs/`, and confirms that the compiler rejects the ones marked as mistakes. `effect_model.py` checks the rules for comparing effects. To measure the cost of typed calls and catalog lookups on your own machine, run `cargo run --locked --release --example catalog_cost`.

## License

Ergon is available under the terms of either the [MIT license](https://github.com/clackatoo/ergon/blob/main/LICENSE-MIT) or the [Apache License, Version 2.0](https://github.com/clackatoo/ergon/blob/main/LICENSE-APACHE): MIT or Apache-2.0, at your option.
