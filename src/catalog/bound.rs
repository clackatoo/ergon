//! The type-erased half of an offer. One allocation retains the concrete
//! target, arguments and owner entry point behind a catalogue's vocabulary.
use super::Decoder;
use crate::{Call, Failure, Host, Operation};
use std::any::Any;

/// The typed values an offer can lend out. Erased as one unit, so a caller
/// naming the wrong operation never sees half of a match.
pub(super) struct Captured<O: Operation> {
    pub(super) target: O::Target,
    /// Present from the start on a ready row, or after successful validation.
    pub(super) args: Option<O>,
}

/// What a catalogue can do with a row without naming its operation.
pub(super) trait Bound<H: Host, I, R, E> {
    /// Forget a validated value. Arguments bound by the resolver remain.
    fn clear(&mut self);
    /// Replace the validated value, leaving none behind on refusal.
    fn set_input(&mut self, input: I) -> Result<(), Failure<E>>;
    /// The row's [Captured] values.
    fn captured(&self) -> &dyn Any;
    /// Dispatch once, decoding only when a new input accompanies the call.
    fn run(
        self: Box<Self>,
        host: &mut H,
        call: Call<'_>,
        input: Option<I>,
    ) -> H::Reply<Result<R, Failure<E>>>;
}

pub(super) struct Row<O: Operation, I, F> {
    pub(super) captured: Captured<O>,
    /// Absent when the resolver supplied every argument.
    pub(super) decode: Option<Decoder<O, I>>,
    pub(super) run: F,
}

impl<H, I, R, E, O, F> Bound<H, I, R, E> for Row<O, I, F>
where
    H: Host,
    O: Operation<Error = E> + 'static,
    O::Target: 'static,
    F: FnOnce(&mut H, Call<'_>, O::Target, O) -> H::Reply<Result<R, Failure<E>>>,
{
    fn clear(&mut self) {
        if self.decode.is_some() {
            self.captured.args = None;
        }
    }

    fn set_input(&mut self, input: I) -> Result<(), Failure<E>> {
        let decode = self.decode.as_ref().ok_or(Failure::Invalid)?;
        self.captured.args = None;
        self.captured.args = Some(decode(input)?);
        Ok(())
    }

    fn captured(&self) -> &dyn Any {
        &self.captured
    }

    fn run(
        mut self: Box<Self>,
        host: &mut H,
        call: Call<'_>,
        input: Option<I>,
    ) -> H::Reply<Result<R, Failure<E>>> {
        if let Some(input) = input
            && let Err(e) = self.set_input(input)
        {
            return host.ready(Err(e));
        }
        let Row { captured, run, .. } = *self;
        match captured.args {
            Some(args) => run(host, call, captured.target, args),
            None => host.ready(Err(Failure::Invalid)),
        }
    }
}
