# Design Choices

This page explains the choices that shape Ergon's API and the reasons for them, and it lists the limits of version 0.1.0. You do not need it to use the library. Read it if you are deciding whether Ergon suits your application, or if you wonder why something is the way it is.

## The operation is its own argument type

An operation is an ordinary Rust value, and its fields are the arguments. The code that carries it out belongs to the host, not to the operation. This keeps the definition small enough to share: one program can run an operation, and another can define the same operation and forward it to a server. The compiler also ties each operation to its target, result, and error types, so no call needs a string key or an untyped map of arguments.

## One handler serves every caller

A menu row, a shortcut, a script, and an agent all reach the same `Handle` or `Review` implementation. They differ only in how they find the operation and collect its arguments. Validation written in the handler applies to all of them, and a rule changes in one place.

## Targets are chosen early and kept

A user often chooses something, opens a dialog or menu, and then changes focus before confirming. Looking up "the current selection" when the operation runs would change the wrong thing. Bindings and offers hold the target from the moment of choice, and nothing in Ergon replaces it later. If the target is no longer valid, the host refuses. Ergon does not guess a new one.

## An offer is used once

Submitting an offer consumes it, so one menu row cannot run twice by accident. An offer also remembers which registration it came from. If an extension is reloaded while its menu is open, the old row fails instead of running code the user did not choose.

## Seeing an action is not permission to run it

An action can be visible and still be refused. Discovery, binding, previewing, submitting, and publishing are separate phases, and the host is asked about each one. An operation starts closed to every caller except native code. To open it, its author must list the kind of caller, and the host must allow the call. To make it available by name, the catalog must also expose it to that kind of caller. An omission keeps it closed.

## Approval is separate from preparation

A reviewed operation has a different `Path` type, so the method that runs a direct operation does not accept it. An adapter cannot skip the review by mistake. `Session` has no method for approving, because the party that asks for a change should not also be able to approve it by default.

An approval names one generation of one proposal. If the proposal changes in any way, the approval is stale. The alternative, comparing the old and new versions to decide whether an approval still applies, would need rules that Ergon cannot know.

## Invocation IDs are issued in sequence

A receipt book must forget old records at some point. If IDs were random, a forgotten ID would look like one that was never used, and the work could run twice. A sequence number tells the two apart: an ID below the next number was issued, so a missing record means that it has expired. The **epoch**, which you choose, separates one book's numbers from another's.

Unfinished work is never dropped to make room. A full book refuses new requests, because forgetting work in progress would hide an unknown outcome.

## Effects are unknown until stated

An empty list is ambiguous. It can mean "nothing happens" or "nobody checked". Ergon therefore makes absence an explicit claim, and every dimension starts as unknown. A check answers `Unresolved` when the evidence has a gap, even if every listed effect is allowed.

A small [model of effect checks](../checks/effect_model.py) tests this rule against every combination of four effects. In 369 of its 1,296 cases, checking only the listed effects would pass a plan that could go outside what is allowed. The model covers constructed cases, and it says nothing about whether a real host reports honestly.

## The core stays small

Ergon has no dependencies and no unsafe code. It starts no threads or tasks, and it includes no async runtime, serialization, argument schema, or network protocol. Those choices belong to the application, and most applications have already made them. The cost is that connecting an agent or a remote client takes an adapter that you write.

## Limits

These limits apply to version 0.1.0:

- **One result type for each catalog.** One catalog cannot mix direct and reviewed actions, or two different reviewed operations. The [catalog page](catalog.md#limits) describes the ways around this.
- **Catalogs stay on one thread.** `Catalog`, `Action`, `Offer`, and `Prompt` cannot move between threads.
- **A boxed future cannot be the reply type.** Use an [enum with a variant for a known answer](host.md#choose-a-reply-type).
- **Three error types lack the standard traits.** `Failure`, `ReceiptError`, and `RegistrationError` do not implement `std::error::Error`. [Wrap them](host.md#convert-errors) in your own type.
- **The books are in memory only.** Proposals, approvals, and receipts are lost when the program stops. A missing receipt never proves that it is safe to try again.
- **A `ReviewId` is unique only within its review book.** If two review books share a receipt book, [each request must identify the book](reviews.md#keep-receipts-correct).
- **Effects have a fixed vocabulary.** Reports have five dimensions and hold sets of IDs. [Amounts, order, and cost](effects.md#limits) are left out.
- **The API is not stable.** A later version can change any of this. Pin the commit you build against.
