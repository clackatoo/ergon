//! Executable boundary for Framewright 3. The tiny linked-clip planner and
//! session here are fixtures. The operation, catalogue and offers are real.
use ergon::*;
use std::sync::mpsc::{self, Receiver};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pick {
    project: u32,
    clip: u32,
    revision: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    PastEnd,
    NothingToUndo,
}

#[derive(Debug)]
enum Edit {
    Trim(u32),
    SplitAndTrimTail { at: u32, end: u32 },
    Undo,
}

impl Operation for Edit {
    const KEY: Key = Key::new("framewright.edit", 1);
    const CALLERS: &'static [Caller] = &[Caller::Native, Caller::Package, Caller::Agent];
    type Target = Pick;
    type Output = Receipt;
    type Error = Refusal;
    type Path = Direct;
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Receipt {
    revision: u32,
    on_disk: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Clip {
    video: u32,
    audio: u32,
    tail: Option<(u32, u32)>,
}
impl Clip {
    fn plan(&self, edit: &Edit) -> Result<Self, Refusal> {
        let (end, tail) = match *edit {
            Edit::Trim(end) => (end, None),
            // Framewright resolves the reference to the new tail inside its
            // own edit. Neither step gets submitted independently.
            Edit::SplitAndTrimTail { at, end } if at < end => (at, Some((at, end))),
            Edit::SplitAndTrimTail { .. } => return Err(Refusal::PastEnd),
            Edit::Undo => return Err(Refusal::NothingToUndo),
        };
        if end == 0 || end > 100 || tail.is_some_and(|(_, end)| end > 100) {
            return Err(Refusal::PastEnd);
        }
        Ok(Clip {
            video: end,
            audio: end,
            tail,
        })
    }
}
#[derive(Clone, Copy)]
struct Context {
    pick: Pick,
    undo: bool,
}
struct Owner {
    current: Pick,
    clip: Clip,
    undo: Vec<Clip>,
    granted: bool,
    sent: Vec<(Caller, Option<InvocationId>)>,
}
impl Default for Owner {
    fn default() -> Self {
        Self {
            current: Pick {
                project: 7,
                clip: 3,
                revision: 1,
            },
            clip: Clip {
                video: 100,
                audio: 100,
                tail: None,
            },
            undo: vec![],
            granted: true,
            sent: vec![],
        }
    }
}
impl Host for Owner {
    type Reply<T> = Receiver<T>;
    fn ready<T>(&self, t: T) -> Receiver<T> {
        let (tx, rx) = mpsc::channel();
        tx.send(t).unwrap();
        rx
    }
    fn allows(&self, _: Call<'_>) -> bool {
        self.granted
    }
}
impl Handle<Edit> for Owner {
    fn handle(&mut self, call: Call<'_>, target: Pick, edit: Edit) -> Receiver<Answer<Edit>> {
        self.sent.push((call.caller, call.invocation()));
        if target != self.current {
            return self.ready(Err(Failure::Stale));
        }
        let result = (|| {
            if matches!(edit, Edit::Undo) {
                if call.caller != Caller::Native {
                    return Err(Failure::Denied);
                }
                self.clip = self
                    .undo
                    .pop()
                    .ok_or(Failure::Domain(Refusal::NothingToUndo))?;
            } else {
                let next = self.clip.plan(&edit).map_err(Failure::Domain)?;
                self.undo.push(std::mem::replace(&mut self.clip, next));
            }
            self.current.revision += 1;
            Ok(Receipt {
                revision: self.current.revision,
                on_disk: false,
            })
        })();
        self.ready(result)
    }
}

type Actions = Catalog<Owner, Context, String, Receipt, Refusal>;
type Row = Action<Owner, Context, String, Receipt, Refusal>;
fn trim(name: &str) -> Row {
    Row::direct(name, "Trim", (), |cx| {
        Choice::Needs(
            cx.pick,
            Prompt::new("end", |value: String| {
                let end = value.strip_suffix('s').ok_or(Failure::Invalid)?;
                Ok(Edit::Trim(end.parse().map_err(|_| Failure::Invalid)?))
            }),
        )
    })
    .expose(Caller::Agent, "clip_trim")
    .expose(Caller::Package, "trim")
}
fn undo() -> Row {
    Row::direct("undo", "Undo", (), |cx| {
        if cx.undo {
            Choice::Ready(cx.pick, Edit::Undo)
        } else {
            Choice::Disabled(Refusal::NothingToUndo)
        }
    })
    .present(|cx| Presentation {
        title: cx.undo.then(|| "Undo Trim".to_owned()),
        checked: None,
    })
}

#[test]
fn pointer_menu_package_and_agent_get_identical_linked_edits_and_refusals() {
    for end in [65, 101] {
        for (caller, alias) in [
            (Caller::Native, None),
            (Caller::Native, Some("trim")),
            (Caller::Package, Some("trim")),
            (Caller::Agent, Some("clip_trim")),
        ] {
            let mut app = Session::for_caller(Owner::default(), caller);
            let pick = app.host().current;
            let before = app.host().clip.clone();
            let id = InvocationId(90);
            let ticket = if let Some(alias) = alias {
                let mut actions = Actions::default();
                actions.register(trim("trim")).unwrap();
                let mut cx = Context { pick, undo: false };
                let chosen = actions.offer(&app, &cx, alias).unwrap();
                assert_eq!(chosen.availability(), &Availability::Needs("end".into()));
                cx.pick.clip = 9;
                assert_ne!(app.host().current, cx.pick);
                actions.submit(&mut app, chosen, Some(id), Some(format!("{end}s")))
            } else {
                let drag = app.bind::<Edit>(pick).unwrap();
                for at in 1..=100 {
                    before.plan(&Edit::Trim(at)).unwrap();
                }
                assert!(app.host().sent.is_empty());
                app.invoke_with_id(&drag, Edit::Trim(end), Some(id))
            };
            assert_eq!(app.host().sent, [(caller, Some(id))]);
            let answer = ticket.recv().unwrap();
            if end > 100 {
                assert_eq!(answer, Err(Failure::Domain(Refusal::PastEnd)));
                assert!(app.host().undo.is_empty());
                assert_eq!(app.host().clip, before)
            } else {
                assert_eq!(
                    answer,
                    Ok(Receipt {
                        revision: 2,
                        on_disk: false
                    })
                );
                assert_eq!(
                    app.host().clip,
                    Clip {
                        video: end,
                        audio: end,
                        tail: None
                    }
                );
                assert_eq!(app.host().undo, [before]);
            }
        }
    }
}

#[test]
fn split_and_trim_tail_are_one_step_and_undo_is_a_live_offer() {
    let mut app = Session::new(Owner::default());
    let mut actions = Actions::default();
    let mut cx = Context {
        pick: app.host().current,
        undo: false,
    };
    let original = app.host().clip.clone();
    actions
        .install([
            undo(),
            Row::direct("split", "Split", (), |cx| {
                Choice::Ready(cx.pick, Edit::SplitAndTrimTail { at: 20, end: 60 })
            }),
        ])
        .unwrap();
    let disabled = actions.offer(&app, &cx, "undo").unwrap();
    assert_eq!(
        disabled.availability(),
        &Availability::Disabled(Refusal::NothingToUndo)
    );
    let chosen = actions.offer(&app, &cx, "split").unwrap();
    actions
        .submit(&mut app, chosen, None, None)
        .recv()
        .unwrap()
        .unwrap();
    assert_eq!(app.host().undo.len(), 1);
    assert_eq!(app.host().clip.tail, Some((20, 60)));
    cx.undo = true;
    cx.pick = app.host().current;
    let chosen = actions.offer(&app, &cx, "undo").unwrap();
    assert_eq!(chosen.title(), "Undo Trim");
    actions
        .submit(&mut app, chosen, None, None)
        .recv()
        .unwrap()
        .unwrap();
    assert_eq!(app.host().clip, original);
}

#[test]
fn package_reload_cannot_take_over_a_menu_row_and_failed_batches_install_nothing() {
    let mut app = Session::new(Owner::default());
    let mut actions = Actions::default();
    let cx = Context {
        pick: app.host().current,
        undo: false,
    };
    let package = actions.register(trim("vendor.trim")).unwrap();
    let row = actions.offer(&app, &cx, "vendor.trim").unwrap();
    assert!(app.host().sent.is_empty());
    assert!(matches!(
        actions.install([
            undo(),
            trim("second")
                .expose(Caller::Package, "second")
                .expose(Caller::Agent, "CLIP_TRIM")
        ]),
        Err(RegistrationError::DuplicateAlias(Caller::Agent))
    ));
    assert!(actions.offer(&app, &cx, "undo").is_none());
    assert!(actions.remove(&package));
    actions.register(trim("vendor.trim")).unwrap();
    assert!(!actions.remove(&package));
    assert_eq!(
        actions
            .submit(&mut app, row, None, Some("9s".into()))
            .recv()
            .unwrap(),
        Err(Failure::Stale)
    );
    assert!(app.host().sent.is_empty());
}

#[test]
fn private_actions_and_revoked_offers_never_dispatch() {
    let mut a = Session::for_caller(Owner::default(), Caller::Agent);
    let mut other = Session::for_caller(Owner::default(), Caller::Agent);
    let mut actions = Actions::default();
    actions.install([trim("trim"), undo()]).unwrap();
    let cx = Context {
        pick: a.host().current,
        undo: true,
    };
    assert!(actions.offer(&a, &cx, "undo").is_none());
    let pick = || actions.offer(&a, &cx, "clip_trim").unwrap();
    let b = a.bind::<Edit>(cx.pick).unwrap();
    assert_eq!(
        other.invoke(&b, Edit::Trim(2)).recv().unwrap(),
        Err(Failure::Stale)
    );
    assert_eq!(
        actions
            .submit(&mut other, pick(), None, None)
            .recv()
            .unwrap(),
        Err(Failure::Stale)
    );
    let bad = pick();
    let later = pick();
    assert_eq!(
        actions
            .submit(&mut a, bad, None, Some("1.5".into()))
            .recv()
            .unwrap(),
        Err(Failure::Invalid)
    );
    a.host_mut().granted = false;
    assert_eq!(
        actions
            .submit(&mut a, later, None, Some("9s".into()))
            .recv()
            .unwrap(),
        Err(Failure::Denied)
    );
    assert!(a.host().sent.is_empty());
    assert!(other.host().sent.is_empty());
    let mut script = Session::for_caller(Owner::default(), Caller::Script);
    assert_eq!(
        script.on(cx.pick).invoke(Edit::Trim(4)).recv().unwrap(),
        Err(Failure::Denied)
    );
}

#[test]
fn pages_belong_to_one_session_and_catalogue_while_unrelated_installs_preserve_offers() {
    let mut app = Session::new(Owner::default());
    let other = Session::new(Owner::default());
    let mut actions = Actions::default();
    let cx = Context {
        pick: app.host().current,
        undo: false,
    };
    actions.install([trim("trim"), undo()]).unwrap();
    let first = || actions.page(&app, &cx, None, 1).unwrap();
    let mut page = first();
    let row = page.items.pop().unwrap();
    assert_eq!(row.name(), "trim");
    assert_eq!(row.key(), Edit::KEY);
    let last = actions.page(&app, &cx, page.next, 1).unwrap();
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.items[0].name(), "undo");
    assert!(last.next.is_none());
    assert!(matches!(
        actions.page(&other, &cx, first().next, 1),
        Err(Failure::Stale)
    ));
    let after = first().next;
    actions
        .register(Row::direct::<Edit>("z", "Hidden", (), |_| Choice::Hidden))
        .unwrap();
    assert!(matches!(
        actions.page(&app, &cx, after, 1),
        Err(Failure::Stale)
    ));
    assert_eq!(actions.page(&app, &cx, None, 10).unwrap().items.len(), 2);
    assert!(
        actions
            .submit(&mut app, row, None, Some("10s".into()))
            .recv()
            .unwrap()
            .is_ok()
    );
}

#[test]
fn a_package_is_asked_only_on_activation_and_the_owner_rechecks_the_pick() {
    use std::cell::Cell;
    use std::rc::Rc;
    let mut app = Session::new(Owner::default());
    let cx = Context {
        pick: app.host().current,
        undo: false,
    };
    let mut actions = Actions::default();
    let asks = Rc::new(Cell::new(0));
    let package = asks.clone();
    // Instrument a package dispatch separately from the built-in planning path.
    struct AskPackage(Rc<Cell<usize>>);
    impl Operation for AskPackage {
        const KEY: Key = Key::new("package.ask", 1);
        type Target = Pick;
        type Output = Receipt;
        type Error = Refusal;
        type Path = Direct;
    }
    impl Handle<AskPackage> for Owner {
        fn handle(
            &mut self,
            call: Call<'_>,
            pick: Pick,
            package: AskPackage,
        ) -> Receiver<Answer<AskPackage>> {
            if pick != self.current {
                return self.ready(Err(Failure::Stale));
            }
            // A real host sends this request to the sandbox lane and admits its
            // result as the package's own actor. The fixture returns a fixed edit.
            package.0.set(package.0.get() + 1);
            assert_eq!(call.action, Some("music.beat"));
            let mut lane = Session::for_caller(std::mem::take(self), Caller::Package);
            let result = lane.on(pick).invoke(Edit::Trim(50));
            *self = lane.into_host();
            result
        }
    }
    actions
        .register(Row::direct(
            String::from("music.beat"),
            String::from("Beat Splitter"),
            (),
            move |cx| Choice::Ready(cx.pick, AskPackage(package.clone())),
        ))
        .unwrap();
    let first = actions.offer(&app, &cx, "music.beat").unwrap();
    let second = actions.offer(&app, &cx, "music.beat").unwrap();
    assert_eq!(asks.get(), 0);
    actions
        .submit(&mut app, first, None, None)
        .recv()
        .unwrap()
        .unwrap();
    assert_eq!(
        actions.submit(&mut app, second, None, None).recv().unwrap(),
        Err(Failure::Stale)
    );
    assert_eq!(asks.get(), 1);
    assert_eq!(app.host().sent, [(Caller::Package, None)]);
}

#[cfg(unix)]
#[test]
fn agent_value_arrives_over_a_socket_after_discovery() {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
    };
    let mut app = Session::for_caller(Owner::default(), Caller::Agent);
    let mut actions = Actions::default();
    actions.register(trim("trim")).unwrap();
    let cx = Context {
        pick: app.host().current,
        undo: false,
    };
    let row = actions.offer(&app, &cx, "clip_trim").unwrap();
    let (mut client, mut server) = UnixStream::pair().unwrap();
    // Only a field value crosses this test socket. The server keeps the offer,
    // actor, target and invocation id. This is not a Framewright wire codec.
    client.write_all(b"65s").unwrap();
    let mut bytes = [0; 3];
    server.read_exact(&mut bytes).unwrap();
    let value = String::from_utf8(bytes.to_vec()).unwrap();
    let receipt = actions
        .submit(&mut app, row, Some(InvocationId(10)), Some(value))
        .recv()
        .unwrap()
        .unwrap();
    server.write_all(&receipt.revision.to_be_bytes()).unwrap();
    let mut answer = [0; 4];
    client.read_exact(&mut answer).unwrap();
    assert_eq!(u32::from_be_bytes(answer), 2);
    assert_eq!(app.host().sent, [(Caller::Agent, Some(InvocationId(10)))]);
    assert_eq!(app.host().undo.len(), 1);
}
