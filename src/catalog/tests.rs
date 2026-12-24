//! Offer lifecycle checks. The fixture's operation, target, input, refusal and
//! description are deliberately neither Clone, Debug nor Send, so requiring any
//! of those in the catalogue fails to compile here.
use super::*;
use crate::{Answer, Approval, Proposal, ReviewBook, ReviewDraft, Reviewed};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Clip(Rc<u32>);
struct Typed(Rc<str>);
struct Field {
    label: String,
    max: u32,
}
#[derive(PartialEq)]
struct Refusal(Rc<str>);

struct Trim(u32);
impl Operation for Trim {
    const KEY: Key = Key::new("test.trim", 1);
    type Target = Clip;
    type Output = u32;
    type Error = Refusal;
    type Path = Direct;
}
/// Shares Trim's vocabulary, so only its concrete type tells them apart.
struct Slip(u32);
impl Operation for Slip {
    const KEY: Key = Key::new("test.slip", 1);
    type Target = Clip;
    type Output = u32;
    type Error = Refusal;
    type Path = Direct;
}
struct Export(u32);
impl Operation for Export {
    const KEY: Key = Key::new("test.export", 1);
    type Target = Clip;
    type Output = ();
    type Error = Refusal;
    type Path = Reviewed;
}
impl Reviewable for Export {
    type Preview = u32;
}

type Seen = (Phase, Option<String>, Option<InvocationId>);
#[derive(Default)]
struct Owner {
    denied: Option<Phase>,
    refuse: bool,
    seen: RefCell<Vec<Seen>>,
    ran: Vec<(u32, u32)>,
    exports: ReviewBook<Export>,
}
impl Host for Owner {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
    fn allows(&self, call: Call<'_>) -> bool {
        let action = call.action.map(str::to_owned);
        self.seen
            .borrow_mut()
            .push((call.phase, action, call.invocation()));
        self.denied != Some(call.phase)
    }
}
impl Handle<Trim> for Owner {
    fn handle(&mut self, _: Call<'_>, clip: Clip, trim: Trim) -> Answer<Trim> {
        self.ran.push((*clip.0, trim.0));
        if self.refuse {
            return Err(Failure::Domain(Refusal("locked".into())));
        }
        Ok(trim.0)
    }
}
impl Handle<Slip> for Owner {
    fn handle(&mut self, _: Call<'_>, clip: Clip, slip: Slip) -> Answer<Slip> {
        self.ran.push((*clip.0, slip.0));
        Ok(slip.0)
    }
}
impl Review<Export> for Owner {
    fn prepare(&mut self, _: Call<'_>, clip: Clip, export: Export) -> Proposal<Export> {
        self.ran.push((*clip.0, export.0));
        let shown = export.0;
        Ok(self
            .exports
            .prepare(ReviewDraft::new((clip, export), shown)))
    }
    fn commit(&mut self, _: Call<'_>, _: &Prepared<Export>, _: Approval<Export>) -> Answer<Export> {
        unreachable!("these tests stop at the proposal")
    }
}

type Edits = Catalog<Owner, u32, Typed, u32, Refusal, (), Field>;
type Edit = Action<Owner, u32, Typed, u32, Refusal, (), Field>;

/// A trim limited to the length in context, counting each decode.
fn trim(decodes: &Rc<Cell<u32>>) -> Edit {
    let decodes = decodes.clone();
    Edit::direct("trim", "Trim", (), move |&max| {
        let decodes = decodes.clone();
        let field = Field {
            label: format!("End, up to {max}"),
            max,
        };
        let decode = move |typed: Typed| {
            decodes.set(decodes.get() + 1);
            match typed.0.parse() {
                Ok(end) if end <= max => Ok(Trim(end)),
                Ok(_) => Err(Failure::Domain(Refusal("past the end".into()))),
                Err(_) => Err(Failure::Invalid),
            }
        };
        Choice::Needs(Clip(Rc::new(max)), Prompt::described(field, decode))
    })
}
fn slip() -> Edit {
    Edit::direct("slip", "Slip", (), |&by| match by {
        0 => Choice::Disabled(Refusal("no media".into())),
        _ => Choice::Ready(Clip(Rc::new(by)), Slip(by)),
    })
}
fn typed(value: &str) -> Typed {
    Typed(value.into())
}
fn fixture() -> (Session<Owner>, Edits, Registration, Rc<Cell<u32>>) {
    let decodes = Rc::default();
    let mut edits = Edits::default();
    let Ok(installed) = edits.install([trim(&decodes), slip()]) else {
        panic!("valid fixture")
    };
    (Session::new(Owner::default()), edits, installed, decodes)
}

#[test]
fn a_dialog_previews_each_value_and_submits_the_last_without_decoding_again() {
    let (mut app, edits, _installed, decodes) = fixture();
    let mut cx = 100;
    let mut offer = edits.offer(&app, &cx, "trim").unwrap();
    cx = 7;
    let Availability::Needs(field) = offer.availability() else {
        panic!("expected a prompt")
    };
    assert_eq!((field.label.as_str(), field.max), ("End, up to 100", 100));
    assert!(matches!(
        edits.preview::<Trim>(&app, &offer),
        Err(Failure::Invalid)
    ));
    app.host().seen.borrow_mut().clear();
    for value in [40, 65] {
        assert!(
            edits
                .set_input(&app, &mut offer, typed(&value.to_string()))
                .is_ok()
        );
        let Ok((clip, trim)) = edits.preview::<Trim>(&app, &offer) else {
            panic!("expected a preview")
        };
        assert_eq!((*clip.0, trim.0), (100, value));
        assert_ne!(*clip.0, cx);
    }
    assert!(matches!(offer.availability(), Availability::Needs(_)));
    assert!(app.host().ran.is_empty());
    let id = Some(InvocationId(4));
    assert!(matches!(edits.submit(&mut app, offer, id, None), Ok(65)));
    assert_eq!(app.host().ran, [(100, 65)]);
    assert_eq!(decodes.get(), 2);
    let at = |phase, id| (phase, Some("trim".to_owned()), id);
    assert_eq!(
        *app.host().seen.borrow(),
        [
            at(Phase::Bind, None),
            at(Phase::Inspect, None),
            at(Phase::Bind, None),
            at(Phase::Inspect, None),
            at(Phase::Invoke, id),
        ]
    );
}

#[test]
fn every_refused_attempt_discards_the_previous_value() {
    let (mut app, edits, _installed, decodes) = fixture();
    let other = Session::new(Owner::default());
    let accepted = |app: &Session<Owner>| {
        let mut offer = edits.offer(app, &100, "trim").unwrap();
        assert!(edits.set_input(app, &mut offer, typed("5")).is_ok());
        assert!(edits.preview::<Trim>(app, &offer).is_ok());
        offer
    };

    let mut malformed = accepted(&app);
    assert!(matches!(
        edits.set_input(&app, &mut malformed, typed("soon")),
        Err(Failure::Invalid)
    ));
    let mut refused = accepted(&app);
    assert!(matches!(
        edits.set_input(&app, &mut refused, typed("101")),
        Err(Failure::Domain(Refusal(why))) if &*why == "past the end"
    ));
    let mut stale = accepted(&app);
    let mut denied = accepted(&app);
    let decoded = decodes.get();
    assert!(matches!(
        edits.set_input(&other, &mut stale, typed("6")),
        Err(Failure::Stale)
    ));
    app.host_mut().denied = Some(Phase::Bind);
    assert!(matches!(
        edits.set_input(&app, &mut denied, typed("6")),
        Err(Failure::Denied)
    ));
    app.host_mut().denied = None;
    assert_eq!(decodes.get(), decoded);

    for offer in [malformed, refused, stale, denied] {
        assert!(matches!(
            edits.preview::<Trim>(&app, &offer),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            edits.submit(&mut app, offer, None, None),
            Err(Failure::Invalid)
        ));
    }
    assert!(app.host().ran.is_empty());
}

#[test]
fn a_panicking_decoder_leaves_no_previous_value() {
    let mut app = Session::new(Owner::default());
    let mut edits = Edits::default();
    let row = Edit::direct("trim", "Trim", (), |&max| {
        let field = Field {
            label: String::new(),
            max,
        };
        let decode = |typed: Typed| Ok(Trim(typed.0.parse().expect("a number")));
        Choice::Needs(Clip(Rc::new(max)), Prompt::described(field, decode))
    });
    assert!(edits.register(row).is_ok());
    let mut offer = edits.offer(&app, &100, "trim").unwrap();
    assert!(edits.set_input(&app, &mut offer, typed("5")).is_ok());
    let attempt = std::panic::AssertUnwindSafe(|| {
        let _ = edits.set_input(&app, &mut offer, typed("soon"));
    });
    assert!(std::panic::catch_unwind(attempt).is_err());
    assert!(matches!(
        edits.submit(&mut app, offer, None, None),
        Err(Failure::Invalid)
    ));
    assert!(app.host().ran.is_empty());
}

#[test]
fn input_at_submission_replaces_the_accepted_value_or_dispatches_nothing() {
    let (mut app, edits, _installed, decodes) = fixture();
    let accepted = |app: &Session<Owner>| {
        let mut offer = edits.offer(app, &100, "trim").unwrap();
        assert!(edits.set_input(app, &mut offer, typed("5")).is_ok());
        offer
    };
    let offer = accepted(&app);
    assert!(matches!(
        edits.submit(&mut app, offer, None, Some(typed("9"))),
        Ok(9)
    ));
    let offer = accepted(&app);
    assert!(matches!(
        edits.submit(&mut app, offer, None, Some(typed("soon"))),
        Err(Failure::Invalid)
    ));
    assert_eq!(app.host().ran, [(100, 9)]);
    assert_eq!(decodes.get(), 4);
}

#[test]
fn ready_rows_keep_their_arguments_and_disabled_rows_keep_their_reason() {
    let (mut app, edits, _installed, _) = fixture();
    let mut ready = edits.offer(&app, &3, "slip").unwrap();
    assert!(matches!(
        edits.set_input(&app, &mut ready, typed("8")),
        Err(Failure::Invalid)
    ));
    assert!(matches!(
        edits.preview::<Trim>(&app, &ready),
        Err(Failure::Invalid)
    ));
    assert!(matches!(
        edits.preview::<Slip>(&app, &ready),
        Ok((clip, Slip(3))) if *clip.0 == 3
    ));
    assert!(matches!(edits.submit(&mut app, ready, None, None), Ok(3)));
    let ready = edits.offer(&app, &3, "slip").unwrap();
    assert!(matches!(
        edits.submit(&mut app, ready, None, Some(typed("8"))),
        Err(Failure::Invalid)
    ));

    let mut disabled = edits.offer(&app, &0, "slip").unwrap();
    assert!(matches!(
        edits.set_input(&app, &mut disabled, typed("8")),
        Err(Failure::Unavailable)
    ));
    assert!(matches!(
        edits.preview::<Slip>(&app, &disabled),
        Err(Failure::Unavailable)
    ));
    assert!(matches!(
        edits.submit(&mut app, disabled, None, None),
        Err(Failure::Domain(Refusal(why))) if &*why == "no media"
    ));
    assert_eq!(app.host().ran, [(3, 3)]);
}

#[test]
fn preview_and_submit_recheck_access_and_owner_refusals_arrive_intact() {
    let (mut app, edits, _installed, _) = fixture();
    let other = Session::new(Owner::default());
    let mut offer = edits.offer(&app, &100, "trim").unwrap();
    assert!(edits.set_input(&app, &mut offer, typed("5")).is_ok());
    assert!(matches!(
        edits.preview::<Trim>(&other, &offer),
        Err(Failure::Stale)
    ));
    app.host_mut().denied = Some(Phase::Inspect);
    assert!(matches!(
        edits.preview::<Trim>(&app, &offer),
        Err(Failure::Denied)
    ));
    // Losing preview access is separate from permission to invoke.
    app.host_mut().refuse = true;
    assert!(matches!(
        edits.submit(&mut app, offer, None, None),
        Err(Failure::Domain(Refusal(why))) if &*why == "locked"
    ));
    assert_eq!(app.host().ran, [(100, 5)]);

    let mut offer = edits.offer(&app, &100, "trim").unwrap();
    assert!(edits.set_input(&app, &mut offer, typed("5")).is_ok());
    app.host_mut().denied = Some(Phase::Invoke);
    assert!(matches!(
        edits.submit(&mut app, offer, None, None),
        Err(Failure::Denied)
    ));
    assert_eq!(app.host().ran.len(), 1);
}

#[test]
fn a_replacement_installation_never_receives_an_open_dialog() {
    let (mut app, mut edits, installed, decodes) = fixture();
    let mut offer = edits.offer(&app, &100, "trim").unwrap();
    assert!(edits.set_input(&app, &mut offer, typed("5")).is_ok());
    assert!(edits.remove(&installed));
    assert!(edits.register(trim(&decodes)).is_ok());
    assert!(matches!(
        edits.preview::<Trim>(&app, &offer),
        Err(Failure::Stale)
    ));
    assert!(matches!(
        edits.set_input(&app, &mut offer, typed("6")),
        Err(Failure::Stale)
    ));
    assert_eq!(decodes.get(), 1);
    assert!(matches!(
        edits.submit(&mut app, offer, None, None),
        Err(Failure::Stale)
    ));
    assert!(app.host().ran.is_empty());
}

#[test]
fn a_reviewed_value_is_previewed_before_a_proposal_exists() {
    let mut app = Session::new(Owner::default());
    let mut exports = Catalog::<Owner, u32, u32, Prepared<Export>, Refusal>::default();
    let row = Action::reviewed("export", "Export", (), |&clip| {
        Choice::Needs(
            Clip(Rc::new(clip)),
            Prompt::new("size", |size| Ok(Export(size))),
        )
    });
    assert!(exports.register(row).is_ok());
    let mut offer = exports.offer(&app, &2, "export").unwrap();
    assert!(matches!(
        offer.availability(),
        Availability::Needs(field) if field == "size"
    ));
    assert!(exports.set_input(&app, &mut offer, 720).is_ok());
    assert!(matches!(
        exports.preview::<Export>(&app, &offer),
        Ok((clip, Export(720))) if *clip.0 == 2
    ));
    assert!(app.host().ran.is_empty());
    app.host().seen.borrow_mut().clear();
    let Ok(proposal) = exports.submit(&mut app, offer, None, None) else {
        panic!("expected a proposal")
    };
    assert_eq!(*proposal.preview(), 720);
    assert_eq!(app.host().ran, [(2, 720)]);
    assert_eq!(app.host().seen.borrow()[0].0, Phase::Prepare);
}

#[test]
fn descriptions_list_every_registration_without_consulting_it() {
    struct Group(&'static str);
    type Rows = Catalog<Owner, (), (), u32, Refusal, Group>;
    let row = |name: &str, group| {
        Action::direct::<Trim>(name, format!("Title of {name}"), Group(group), |_| {
            panic!("resolved")
        })
        .present(|_| panic!("presented"))
    };
    let mut rows = Rows::default();
    assert_eq!(rows.descriptions().count(), 0);
    let Ok(package) = rows.install([row("b", "edit"), row("c", "view")]) else {
        panic!("valid rows")
    };
    assert!(rows.register(row("a", "file")).is_ok());
    let listed: Vec<_> = rows
        .descriptions()
        .map(|d| (d.name, d.title, d.metadata.0, d.key))
        .collect();
    assert_eq!(
        listed,
        [
            ("a", "Title of a", "file", Trim::KEY),
            ("b", "Title of b", "edit", Trim::KEY),
            ("c", "Title of c", "view", Trim::KEY),
        ]
    );
    assert!(rows.remove(&package));
    assert!(rows.descriptions().map(|d| d.name).eq(["a"]));
}
