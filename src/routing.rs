//! Chooses which part of an interface a matched shortcut belongs to.
//!
//! The host's key engine matches keys. The host then hands the matched actions to a [`Stack`],
//! which describes what the person is looking at, front to back. The stack answers with one
//! [`Route`]. It never sees key names, looks up commands, moves focus or runs anything.
//!
//! An engine that accepts one binding per press can be used in either of two ways:
//!
//! - Store all the actions that share a key as one binding, a `Vec<Candidate<S, A>>`, and let
//!   the stack choose between them. The example does this.
//! - Give the engine [`Stack::scopes`] as its context, let its own priorities choose, and route
//!   the single candidate it returns.
//!
//! ```
//! use ergon::routing::{Candidate, Input, Route, Stack};
//! let stack = Stack::new()
//!     .text("chat", 3)
//!     .open("flying", 2)
//!     .open("viewport", 2)
//!     .open("app", 1);
//! let actions = [Candidate::new("flying", "forward"), Candidate::new("viewport", "move")];
//! assert!(matches!(stack.route(Input::Typing, &actions, |_| true), Route::Text(&3)));
//! ```
//!
//! Suggested order: input method or focused text, the modal containing it, gesture, pointed
//! canvas, focused panel, app. A modal opened over a field goes in front of that field.
//! Order is the host's decision, and it is the only precedence among claims, except that input
//! method composition always comes first.

/// What a key press would mean to a text field. The host decides this from the raw event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A field would use it: characters, and editing or navigation keys such as Delete.
    Typing,
    /// A field has no built-in use for it, such as a chord with Ctrl.
    Command,
}

/// An action the key engine matched, with the scope it was bound in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate<S, A> {
    /// Scope eligible to claim the shortcut.
    pub scope: S,
    /// Host action to select on a match.
    pub action: A,
}

impl<S, A> Candidate<S, A> {
    /// Associate a matched action with its scope.
    pub fn new(scope: S, action: A) -> Self {
        Self { scope, action }
    }
}

/// An action and the layer that claimed it.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit<'a, S, T, A> {
    /// Winning scope.
    pub scope: &'a S,
    /// Target chosen from the winning layer.
    pub target: &'a T,
    /// Chosen action.
    pub action: &'a A,
}

// Written out because deriving would also require `S`, `T` and `A` to be `Copy`.
impl<S, T, A> Clone for Hit<'_, S, T, A> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<S, T, A> Copy for Hit<'_, S, T, A> {}

/// Where an input goes. Only [`Route::Pass`] may be offered to anything else.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Route<'a, S, T, A> {
    /// Run this action on this target.
    Run(Hit<'a, S, T, A>),
    /// Give the original input to this field or its input method. If the key engine consumed
    /// several events for the match, that means all of them, in order.
    Text(&'a T),
    /// This modal swallowed it.
    Captured(&'a T),
    /// Nothing here wants it.
    Pass,
    /// Several claims have equal rank. Run none of them.
    Ambiguous(Vec<Hit<'a, S, T, A>>),
    /// It belonged to a target that no longer exists. Run nothing in its place.
    Gone(&'a T),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Open,
    Text,
    Composing,
    Modal,
}

#[derive(Clone, Debug)]
struct Layer<S, T> {
    scope: S,
    target: T,
    kind: Kind,
}

/// What the person is looking at, front to back. `S` is the host's scope type, which can carry
/// a gesture or tool id, and `T` identifies the view or object an action would act on.
#[derive(Clone, Debug)]
pub struct Stack<S, T> {
    ranks: Vec<Vec<Layer<S, T>>>,
}

impl<S, T> Default for Stack<S, T> {
    fn default() -> Self {
        Self { ranks: Vec::new() }
    }
}

impl<S, T> Stack<S, T> {
    /// An empty stack passes input through.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a layer behind the others that claims its own shortcuts and lets the rest through.
    /// Gestures, canvases, panels, transparent overlays and the app itself are all open.
    pub fn open(self, scope: S, target: T) -> Self {
        self.behind(scope, target, Kind::Open)
    }

    /// Adds an open layer with the same rank as the one before it. If both claim an input, the
    /// route is ambiguous.
    pub fn beside(mut self, scope: S, target: T) -> Self {
        let layer = Layer {
            scope,
            target,
            kind: Kind::Open,
        };
        match self.ranks.last_mut() {
            Some(rank) => rank.push(layer),
            None => self.ranks.push(vec![layer]),
        }
        self
    }

    /// Adds the focused text field. It keeps all [`Input::Typing`] from the layers behind it.
    pub fn text(self, scope: S, target: T) -> Self {
        self.behind(scope, target, Kind::Text)
    }

    /// Adds a text field whose input method is composing. It takes every input, even its own
    /// shortcuts and those of a popup in front, unless a modal covers it.
    pub fn composing(self, scope: S, target: T) -> Self {
        self.behind(scope, target, Kind::Composing)
    }

    /// Adds a layer that hides everything behind it, such as a dialog or an exclusive gesture.
    pub fn modal(self, scope: S, target: T) -> Self {
        self.behind(scope, target, Kind::Modal)
    }

    fn behind(mut self, scope: S, target: T, kind: Kind) -> Self {
        self.ranks.push(vec![Layer {
            scope,
            target,
            kind,
        }]);
        self
    }
}

impl<S: PartialEq, T: PartialEq> Stack<S, T> {
    /// Routes one press. `candidates` holds every action the key engine matched for it, and is
    /// empty for an unbound key. `alive` says whether a target still exists.
    ///
    /// Releases go to [`Holds::end`], since the stack may have changed since the press.
    pub fn route<'a, A>(
        &'a self,
        input: Input,
        candidates: &'a [Candidate<S, A>],
        alive: impl Fn(&T) -> bool,
    ) -> Route<'a, S, T, A> {
        let checked = |target: &'a T, route| {
            if alive(target) {
                route
            } else {
                Route::Gone(target)
            }
        };

        let reachable = self.reachable();
        if let Some(field) = reachable
            .iter()
            .flatten()
            .find(|l| l.kind == Kind::Composing)
        {
            return checked(&field.target, Route::Text(&field.target));
        }
        for rank in reachable {
            let mut hits = claims(rank, candidates);
            match hits.len() {
                0 => {}
                1 => {
                    let hit = hits.remove(0);
                    return checked(hit.target, Route::Run(hit));
                }
                _ => return Route::Ambiguous(hits),
            }
            for layer in rank {
                match layer.kind {
                    Kind::Modal => return checked(&layer.target, Route::Captured(&layer.target)),
                    Kind::Text if input == Input::Typing => {
                        return checked(&layer.target, Route::Text(&layer.target));
                    }
                    _ => {}
                }
            }
        }
        Route::Pass
    }
}

impl<S, T> Stack<S, T> {
    /// The scopes that could claim a [`Input::Command`] now, front to back. Those behind a modal
    /// are left out, and there are none during composition.
    pub fn scopes(&self) -> impl Iterator<Item = &S> {
        let layers = || self.reachable().iter().flatten();
        let composing = layers().any(|l| l.kind == Kind::Composing);
        layers().filter(move |_| !composing).map(|l| &l.scope)
    }

    fn reachable(&self) -> &[Vec<Layer<S, T>>] {
        let modal = self
            .ranks
            .iter()
            .position(|rank| rank.iter().any(|l| l.kind == Kind::Modal));
        &self.ranks[..modal.map_or(self.ranks.len(), |at| at + 1)]
    }
}

fn claims<'a, S: PartialEq, T: PartialEq, A>(
    rank: &'a [Layer<S, T>],
    candidates: &'a [Candidate<S, A>],
) -> Vec<Hit<'a, S, T, A>> {
    let mut hits = Vec::new();
    for (at, layer) in rank.iter().enumerate() {
        // The same scope and target listed twice is one claim, not a clash.
        if rank[..at]
            .iter()
            .any(|l| l.scope == layer.scope && l.target == layer.target)
        {
            continue;
        }
        for candidate in candidates.iter().filter(|c| c.scope == layer.scope) {
            hits.push(Hit {
                scope: &layer.scope,
                target: &layer.target,
                action: &candidate.action,
            });
        }
    }
    hits
}

/// A finished hold. The host clears its held state either way.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Ended<S, T> {
    /// End the action on the target it began on.
    Live {
        /// Scope captured on press.
        scope: S,
        /// Target captured on press.
        target: T,
    },
    /// The target vanished during the hold. Tell no other target.
    Gone {
        /// Scope captured on press.
        scope: S,
        /// Target captured on press.
        target: T,
    },
}

/// Remembers where held shortcuts began, so each ends in the same place whatever has focus by
/// then. `H` is the key engine's id for one hold.
#[derive(Clone, Debug)]
pub struct Holds<H, S, T> {
    active: Vec<(H, S, T)>,
}

impl<H, S, T> Default for Holds<H, S, T> {
    fn default() -> Self {
        Self { active: Vec::new() }
    }
}

impl<H: PartialEq, S: Clone, T: Clone> Holds<H, S, T> {
    /// Start without active holds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures the release of a routed press. Returns false, keeping the original target, if
    /// this hold has already begun.
    pub fn begin<A>(&mut self, hold: H, hit: Hit<'_, S, T, A>) -> bool {
        let new = self.active.iter().all(|(id, ..)| *id != hold);
        if new {
            self.active
                .push((hold, hit.scope.clone(), hit.target.clone()));
        }
        new
    }

    /// Ends a hold on release or cancellation. `None` means its press never ran or the hold was
    /// already ended, so there is nothing to do.
    pub fn end(&mut self, hold: &H, alive: impl Fn(&T) -> bool) -> Option<Ended<S, T>> {
        let at = self.active.iter().position(|(id, ..)| id == hold)?;
        let (_, scope, target) = self.active.remove(at);
        Some(ended(scope, target, &alive))
    }

    /// Ends matching holds before their keys come up, for example when focusing a field stops a
    /// gesture. Their later releases return `None`.
    #[must_use]
    pub fn end_where(
        &mut self,
        matches: impl Fn(&S, &T) -> bool,
        alive: impl Fn(&T) -> bool,
    ) -> Vec<Ended<S, T>> {
        self.active
            .extract_if(.., |(_, scope, target)| matches(scope, target))
            .map(|(_, scope, target)| ended(scope, target, &alive))
            .collect()
    }
}

fn ended<S, T>(scope: S, target: T, alive: &impl Fn(&T) -> bool) -> Ended<S, T> {
    if alive(&target) {
        Ended::Live { scope, target }
    } else {
        Ended::Gone { scope, target }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Gesture {
        Fly,
        Trim,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Tool {
        Pen,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Scope {
        App,
        Viewport,
        Toggle,
        Field,
        Completion,
        Dialog,
        Overlay,
        Gesture(Gesture),
        Tool(Tool),
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    struct View(u32);

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Action {
        Forward,
        MoveTool,
        Blade,
        Play,
        Flip,
        Save,
        Accept,
        CancelTrim,
        ClosePath,
        DeleteWord,
        DeleteObject,
    }

    const WINDOW: View = View(0);
    const LEFT: View = View(1);
    const RIGHT: View = View(2);
    const CHAT: View = View(3);
    const POPUP: View = View(4);

    const FLY: Scope = Scope::Gesture(Gesture::Fly);
    const TRIM: Scope = Scope::Gesture(Gesture::Trim);

    type Bound = Candidate<Scope, Action>;

    fn on(scope: Scope, action: Action) -> Bound {
        Candidate::new(scope, action)
    }

    /// W is bound twice: fly forward, and pick the Move tool.
    fn w() -> [Bound; 2] {
        [
            on(Scope::Viewport, Action::MoveTool),
            on(FLY, Action::Forward),
        ]
    }

    fn viewport() -> Stack<Scope, View> {
        Stack::new()
            .open(Scope::Viewport, LEFT)
            .open(Scope::App, WINDOW)
    }

    fn all(_: &View) -> bool {
        true
    }

    fn run<'a>(route: Route<'a, Scope, View, Action>) -> (Action, View) {
        match route {
            Route::Run(hit) => (*hit.action, *hit.target),
            other => panic!("expected an action, got {other:?}"),
        }
    }

    /// A host's whole key path: press W to fly, move focus to the chat, let go.
    #[test]
    fn example_fly_then_focus_chat() {
        let keys = w();
        let mut holds = Holds::new();

        let flying = Stack::new()
            .open(FLY, LEFT)
            .open(Scope::Viewport, LEFT)
            .open(Scope::App, WINDOW);
        let Route::Run(hit) = flying.route(Input::Typing, &keys, all) else {
            panic!()
        };
        assert_eq!((*hit.action, *hit.target), (Action::Forward, LEFT));
        assert!(holds.begin(7, hit));

        // Focusing a field ends flying in the viewport where it began.
        let stopped = holds.end_where(|scope, _| *scope == FLY, all);
        assert_eq!(
            stopped,
            [Ended::Live {
                scope: FLY,
                target: LEFT
            }]
        );

        let typing = Stack::new()
            .text(Scope::Field, CHAT)
            .open(Scope::Viewport, LEFT);
        assert_eq!(typing.route(Input::Typing, &keys, all), Route::Text(&CHAT));
        assert_eq!(holds.end(&7, all), None);
    }

    #[test]
    fn w_depends_on_which_gesture_is_active() {
        let keys = w();
        assert_eq!(
            run(viewport().route(Input::Typing, &keys, all)),
            (Action::MoveTool, LEFT)
        );

        let trimming = Stack::new().open(TRIM, LEFT).open(Scope::Viewport, LEFT);
        assert_eq!(
            run(trimming.route(Input::Typing, &keys, all)),
            (Action::MoveTool, LEFT)
        );

        let exclusive = Stack::new().modal(TRIM, LEFT).open(Scope::Viewport, LEFT);
        assert_eq!(
            exclusive.route(Input::Typing, &keys, all),
            Route::Captured(&LEFT)
        );
        let escape = [on(TRIM, Action::CancelTrim)];
        assert_eq!(
            run(exclusive.route(Input::Command, &escape, all)),
            (Action::CancelTrim, LEFT)
        );
    }

    #[test]
    fn active_gesture_beats_the_tool_until_it_ends() {
        let pen = Scope::Tool(Tool::Pen);
        let escape = [on(pen, Action::ClosePath), on(TRIM, Action::CancelTrim)];
        let idle = Stack::new().open(pen, LEFT);
        assert_eq!(
            run(idle.route(Input::Command, &escape, all)),
            (Action::ClosePath, LEFT)
        );
        let trimming = Stack::new().open(TRIM, RIGHT).open(pen, LEFT);
        assert_eq!(
            run(trimming.route(Input::Command, &escape, all)),
            (Action::CancelTrim, RIGHT)
        );
    }

    #[test]
    fn scopes_lists_only_what_can_claim() {
        let dialog = Stack::new()
            .text(Scope::Field, CHAT)
            .modal(Scope::Dialog, POPUP)
            .open(Scope::App, WINDOW);
        assert!(dialog.scopes().eq(&[Scope::Field, Scope::Dialog]));
        let composing = Stack::new()
            .composing(Scope::Field, CHAT)
            .open(Scope::App, WINDOW);
        assert_eq!(composing.scopes().count(), 0);
    }

    #[test]
    fn text_keeps_typing_but_not_commands() {
        let stack = Stack::new()
            .text(Scope::Field, CHAT)
            .open(FLY, LEFT)
            .open(Scope::Viewport, LEFT)
            .open(Scope::App, WINDOW);
        assert_eq!(stack.route(Input::Typing, &w(), all), Route::Text(&CHAT));

        let delete = [on(Scope::Viewport, Action::DeleteObject)];
        assert_eq!(stack.route(Input::Typing, &delete, all), Route::Text(&CHAT));

        let unbound: [Bound; 0] = [];
        assert_eq!(
            stack.route(Input::Typing, &unbound, all),
            Route::Text(&CHAT)
        );
        assert_eq!(stack.route(Input::Command, &unbound, all), Route::Pass);

        let save = [on(Scope::App, Action::Save)];
        assert_eq!(
            run(stack.route(Input::Command, &save, all)),
            (Action::Save, WINDOW)
        );
        let word = [on(Scope::Field, Action::DeleteWord)];
        assert_eq!(
            run(stack.route(Input::Command, &word, all)),
            (Action::DeleteWord, CHAT)
        );
    }

    #[test]
    fn composition_takes_everything_unless_a_modal_covers_it() {
        let enter = [
            on(Scope::Completion, Action::Accept),
            on(Scope::Field, Action::Accept),
        ];
        let save = [on(Scope::App, Action::Save)];

        let popup = Stack::new()
            .open(Scope::Completion, POPUP)
            .text(Scope::Field, CHAT);
        assert_eq!(
            run(popup.route(Input::Typing, &enter, all)),
            (Action::Accept, POPUP)
        );

        let composing = Stack::new()
            .open(Scope::Completion, POPUP)
            .composing(Scope::Field, CHAT)
            .open(Scope::App, WINDOW);
        assert_eq!(
            composing.route(Input::Typing, &enter, all),
            Route::Text(&CHAT)
        );
        assert_eq!(
            composing.route(Input::Command, &save, all),
            Route::Text(&CHAT)
        );

        let covered = Stack::new()
            .modal(Scope::Dialog, POPUP)
            .composing(Scope::Field, CHAT);
        assert_eq!(
            covered.route(Input::Typing, &enter, all),
            Route::Captured(&POPUP)
        );
    }

    #[test]
    fn modal_swallows_what_a_transparent_overlay_lets_through() {
        let keys = w();
        let overlay = Stack::new()
            .open(Scope::Overlay, POPUP)
            .open(Scope::Viewport, LEFT);
        assert_eq!(
            run(overlay.route(Input::Typing, &keys, all)),
            (Action::MoveTool, LEFT)
        );

        let modal = Stack::new()
            .modal(Scope::Dialog, POPUP)
            .open(Scope::Viewport, LEFT);
        assert_eq!(
            modal.route(Input::Typing, &keys, all),
            Route::Captured(&POPUP)
        );

        let field_in_dialog = Stack::new()
            .text(Scope::Field, CHAT)
            .modal(Scope::Dialog, POPUP)
            .open(Scope::App, WINDOW);
        assert_eq!(
            field_in_dialog.route(Input::Typing, &keys, all),
            Route::Text(&CHAT)
        );
        let save = [on(Scope::App, Action::Save)];
        assert_eq!(
            field_in_dialog.route(Input::Command, &save, all),
            Route::Captured(&POPUP)
        );
    }

    #[test]
    fn space_on_a_toggle_does_not_also_play() {
        let space = [
            on(Scope::App, Action::Play),
            on(Scope::Toggle, Action::Flip),
        ];
        let focused = Stack::new()
            .open(Scope::Toggle, POPUP)
            .open(Scope::App, WINDOW);
        assert_eq!(
            run(focused.route(Input::Typing, &space, all)),
            (Action::Flip, POPUP)
        );
        assert_eq!(
            run(viewport().route(Input::Typing, &space, all)),
            (Action::Play, WINDOW)
        );
    }

    #[test]
    fn order_settles_a_clash_and_equal_rank_does_not() {
        let keys = w();
        let pointed_first = Stack::new()
            .open(Scope::Viewport, RIGHT)
            .open(Scope::Viewport, LEFT);
        assert_eq!(
            run(pointed_first.route(Input::Typing, &keys, all)),
            (Action::MoveTool, RIGHT)
        );

        let equal = Stack::new()
            .open(Scope::Viewport, LEFT)
            .beside(Scope::Viewport, RIGHT);
        let Route::Ambiguous(hits) = equal.route(Input::Typing, &keys, all) else {
            panic!()
        };
        assert_eq!(
            hits.iter().map(|hit| *hit.target).collect::<Vec<_>>(),
            [LEFT, RIGHT]
        );
        // A dead contender doesn't quietly decide it.
        assert!(matches!(
            equal.route(Input::Typing, &keys, |view| *view != LEFT),
            Route::Ambiguous(_)
        ));

        let twice = [
            on(Scope::Viewport, Action::MoveTool),
            on(Scope::Viewport, Action::Blade),
        ];
        assert!(matches!(
            viewport().route(Input::Typing, &twice, all),
            Route::Ambiguous(_)
        ));

        let repeated = Stack::new()
            .open(Scope::Viewport, LEFT)
            .beside(Scope::Viewport, LEFT);
        assert_eq!(
            run(repeated.route(Input::Typing, &keys, all)),
            (Action::MoveTool, LEFT)
        );
    }

    #[test]
    fn vanished_target_never_falls_through() {
        let keys = w();
        let stack = Stack::new()
            .text(Scope::Field, CHAT)
            .open(Scope::Viewport, RIGHT)
            .open(Scope::Viewport, LEFT);
        let without = |gone: View| move |view: &View| *view != gone;
        assert_eq!(
            stack.route(Input::Command, &keys, without(RIGHT)),
            Route::Gone(&RIGHT)
        );
        assert_eq!(
            stack.route(Input::Typing, &keys, without(CHAT)),
            Route::Gone(&CHAT)
        );

        let modal = Stack::new()
            .modal(Scope::Dialog, POPUP)
            .open(Scope::Viewport, LEFT);
        assert_eq!(
            modal.route(Input::Typing, &keys, without(POPUP)),
            Route::Gone(&POPUP)
        );
    }

    #[test]
    fn release_returns_to_where_the_press_went() {
        let b = [on(Scope::Viewport, Action::Blade)];
        let (left, right) = (viewport(), Stack::new().open(Scope::Viewport, RIGHT));
        let mut holds = Holds::new();

        let Route::Run(first) = left.route(Input::Typing, &b, all) else {
            panic!()
        };
        assert!(holds.begin(1, first));
        let Route::Run(second) = right.route(Input::Typing, &b, all) else {
            panic!()
        };
        assert!(!holds.begin(1, second), "a hold keeps its first target");
        assert!(holds.begin(2, second));

        let scope = Scope::Viewport;
        assert_eq!(
            holds.end(&1, all),
            Some(Ended::Live {
                scope,
                target: LEFT
            })
        );
        assert_eq!(holds.end(&1, all), None);
        let gone = holds.end(&2, |view| *view != RIGHT);
        assert_eq!(
            gone,
            Some(Ended::Gone {
                scope,
                target: RIGHT
            })
        );
        assert_eq!(holds.end(&2, all), None);
    }
}
