# Host Responsibilities

Ergon gives an application one typed route from a request to the code that carries it out. Everything about the application itself stays with you. This page lists what your **host**, the type that implements `Host`, has to provide, and how to provide it. The Rust examples on this page form one program.

This table shows where the line is:

| Area | What Ergon does | What your application does |
|---|---|---|
| State | Holds none of it | Keeps it and changes it |
| Access | Asks your `allows` method before each call | Identifies the caller, and checks the exact target and arguments |
| Approval | Ties each approval to one version of a proposal | Decides who can approve, and shows them the proposal |
| Receipts | Keeps records in memory | Keeps durable records, and finds out what happened to lost work |
| Effects | Supplies the vocabulary and compares sets | Writes true reports, and enforces limits |
| Scheduling | Starts no threads or tasks | Runs, cancels, and times out work |
| Outside callers | Keeps a separate name for each kind of caller | Handles sign-in, messages, schemas, and safe error text |
| Undo | Nothing | All of it |

## Choose a reply type

`Host::Reply<T>` is what every call returns. Choose one of these:

- **The value itself**, `type Reply<T> = T`, if the host answers on the calling thread.
- **A ticket**, such as a channel receiver, if the host puts work in a queue.
- **An enum of your own**, if the host is asynchronous.

`Host::ready` wraps an answer that is already known, such as an early refusal. It must accept a value of any type. That rules out a boxed future as the reply type, because boxing would need the value to be `'static`, and also `Send` if the future is. Use an enum with one variant for a known answer and one for later work:

```rust
use ergon::{Answer, Call, Caller, Direct, Failure, Handle, Host, Key, Operation, Session};
use std::pin::Pin;

enum Reply<T> {
    Ready(T),
    Later(Pin<Box<dyn Future<Output = T> + Send>>),
}

impl<T> Reply<T> {
    async fn wait(self) -> T {
        match self {
            Reply::Ready(value) => value,
            Reply::Later(work) => work.await,
        }
    }
}

struct Export {
    path: String,
}

#[derive(Debug, PartialEq)]
enum ExportError {
    DiskFull,
}

impl Operation for Export {
    const KEY: Key = Key::new("document.export", 1);
    type Target = u32;
    type Output = u64;
    type Error = ExportError;
    type Path = Direct;
}

struct Exporter;

impl Host for Exporter {
    type Reply<T> = Reply<T>;
    fn ready<T>(&self, value: T) -> Reply<T> {
        Reply::Ready(value)
    }
}

async fn write_file(document: u32, path: String) -> Result<u64, ExportError> {
    // Start the real work here, and return the number of bytes written.
    Ok(0)
}

impl Handle<Export> for Exporter {
    fn handle(&mut self, _: Call<'_>, document: u32, args: Export) -> Reply<Answer<Export>> {
        if args.path.is_empty() {
            return self.ready(Err(Failure::Invalid));
        }
        Reply::Later(Box::pin(async move {
            write_file(document, args.path).await.map_err(Failure::Domain)
        }))
    }
}

async fn export(session: &mut Session<Exporter>) -> Answer<Export> {
    session.on(1).invoke(Export { path: "report.pdf".into() }).wait().await
}
```

A reply cannot borrow from the session or the host. Move everything the work needs into it, as `async move` does here.

## Check access

Before every call, the session checks that the operation's key is valid, that `CALLERS` includes the kind of caller, and that `Host::allows` returns true. The default `allows` accepts only `Caller::Native`, so a remote caller is refused here without reaching the handler:

```rust
let mut remote = Session::for_caller(Exporter, Caller::Remote);
let reply = remote.on(1).invoke(Export { path: "report.pdf".into() });
assert!(matches!(reply, Reply::Ready(Err(Failure::Denied))));
```

`allows` receives a `Call` with the operation's key, the kind of caller, the catalog action's name if there is one, the invocation ID if there is one, and the phase. The phases are `Discover`, `Bind`, `Inspect`, `Invoke`, `Prepare`, `Commit`, and `Status`. Permission for one phase does not give permission for another.

`allows` never sees the target or the arguments. Your handler must therefore check:

- That the target exists, and that it is still what the caller chose. Put a version number in the target if that matters.
- That the arguments are valid, including each step inside a batch.
- That this person or program is allowed to do this to this target.

If the handler puts work in a queue, check again when the work runs. Permission can be withdrawn while it waits.

A `Caller` is only a kind, such as `Agent`. The host knows who the caller is. Make one session, with its own host value, for each person or program. Hosts that share state can each hold an `Arc<Mutex<_>>` to it, or a handle to the thread that owns it.

## Serve scripts, agents, and remote callers

Ergon does not include a network protocol, a message format, or argument schemas. To serve a caller outside your process, or an AI agent inside it, write an adapter:

1. Identify the caller yourself, and create a session with `Session::for_caller`. Never take the kind of caller, a user name, or a permission from the message.
2. List the caller's offers with `Catalog::page`, and keep them in the adapter. Send a description of each one, with a handle that means nothing outside that connection.
3. When a request arrives, find the offer by its handle and decode the value into your catalog's input type. Refuse fields you do not know.
4. Submit the offer. The session, the catalog, and your handler make their checks.
5. Translate the answer. Send only error details that this caller is allowed to see.

`InvocationId`, `DecisionId`, and `ReviewId` are names, not secrets. Check access each time a caller presents one. If an agent can prepare a [reviewed operation](reviews.md), give approval a separate route that the agent cannot use.

## Manage long-running work

A handler can answer as soon as it accepts the work. Return a job number or a handle as the operation's `Output`, and make following and stopping the job separate operations, so that each has its own access check.

Ergon does not know when a caller stops waiting. Dropping a reply cancels the work only if your own ticket or future does that. Decide it for each operation, and say so in your documentation.

If a caller must be able to recover from a lost answer, reserve an invocation ID before sending the request, and keep a receipt. [Reviewed Operations and Receipts](reviews.md#recover-from-a-lost-reply) shows how. Ergon's books are in memory only, so work that must survive a restart also needs a record in your own storage.

## Use threads and locks

`Session`, `Binding`, `Prepared`, `Approval`, `ReviewBook`, and `ReceiptBook` can move between threads if your own types can. `Catalog`, `Action`, `Offer`, and `Prompt` cannot. Keep those on the thread that draws the interface.

If several threads share a review book or a receipt book, put it behind the same lock as the state it protects.

## Convert errors

In version 0.1.0, `Failure`, `RegistrationError`, and `ReceiptError` do not implement `Display` or `std::error::Error`. The `?` operator cannot turn them into a `Box<dyn Error>`. Wrap them in your own error type:

```rust
#[derive(Debug)]
struct ExportFailed(Failure<ExportError>);

impl std::fmt::Display for ExportFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Failure::Domain(ExportError::DiskFull) => write!(f, "the disk is full"),
            Failure::Denied => write!(f, "you do not have permission to export this document"),
            _ => write!(f, "the document could not be exported"),
        }
    }
}

impl std::error::Error for ExportFailed {}

async fn export_report(session: &mut Session<Exporter>) -> Result<u64, Box<dyn std::error::Error>> {
    Ok(export(session).await.map_err(ExportFailed)?)
}
```

`ReceiptError` converts into a `Failure`, so `?` works on it inside a handler.
