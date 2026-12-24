//! Framewright 3 contract fixture. Choose an action, type a value,
//! preview it, correct it and submit once. The editor queue is a fixture.
use ergon::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProjectId(u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClipId(u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrackId(u32);
#[derive(Clone, Debug, PartialEq, Eq)]
struct Track {
    id: TrackId,
    name: &'static str,
}

/// Every edit carries the clips that were selected when it was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    SetSpeed { clips: Vec<ClipId>, percent: u32 },
    MoveToTrack { clips: Vec<ClipId>, track: TrackId },
    Delete { clips: Vec<ClipId> },
}
impl Operation for Act {
    const KEY: Key = Key::new("framewright.act", 1);
    type Target = ProjectId;
    type Output = Receipt;
    type Error = Refusal;
    type Path = Direct;
}
/// Never offered. Previewing an offer as this type must fail.
#[derive(Debug)]
struct Zoom;
impl Operation for Zoom {
    const KEY: Key = Key::new("framewright.zoom", 1);
    type Target = ProjectId;
    type Output = Receipt;
    type Error = Refusal;
    type Path = Direct;
}

#[derive(Debug, PartialEq, Eq)]
struct Receipt {
    revision: usize,
}
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    NothingSelected,
    SpeedTooHigh { typed: String, max: u32 },
    NoSuchTrack(TrackId),
}
/// What a dialog or palette needs in order to ask for the missing value.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    Percent { min: u32, max: u32 },
    Track(Vec<Track>),
}
enum Input {
    Text(String),
    Track(TrackId),
}
fn text(typed: &str) -> Input {
    Input::Text(typed.into())
}
#[derive(Debug, PartialEq, Eq)]
struct Shortcut(&'static str);

type Pending<T> = Receiver<T>;
/// Accepts edits immediately and publishes them when the queue runs.
#[derive(Default)]
struct Editor {
    denied: Option<Phase>,
    queue: Vec<(ProjectId, Act, Sender<Answer<Act>>)>,
    published: Vec<(ProjectId, Act)>,
}
impl Editor {
    fn run_queue(&mut self) {
        for (project, act, reply) in self.queue.drain(..) {
            self.published.push((project, act));
            let revision = self.published.len();
            reply.send(Ok(Receipt { revision })).unwrap();
        }
    }
}
impl Host for Editor {
    type Reply<T> = Pending<T>;
    fn ready<T>(&self, value: T) -> Pending<T> {
        let (tx, rx) = mpsc::channel();
        tx.send(value).unwrap();
        rx
    }
    fn allows(&self, call: Call<'_>) -> bool {
        self.denied != Some(call.phase)
    }
}
impl Handle<Act> for Editor {
    fn handle(&mut self, _: Call<'_>, project: ProjectId, act: Act) -> Pending<Answer<Act>> {
        let (tx, rx) = mpsc::channel();
        self.queue.push((project, act, tx));
        rx
    }
}

/// The focused project as the palette sees it, with call counters.
struct View {
    project: ProjectId,
    selection: Vec<ClipId>,
    tracks: Vec<Track>,
    resolved: Cell<usize>,
    decoded: Rc<Cell<usize>>,
}
fn view() -> View {
    View {
        project: ProjectId(1),
        selection: vec![ClipId(4), ClipId(5)],
        tracks: vec![
            Track {
                id: TrackId(1),
                name: "Picture",
            },
            Track {
                id: TrackId(2),
                name: "Titles",
            },
        ],
        resolved: Cell::new(0),
        decoded: Rc::default(),
    }
}

type Actions = Catalog<Editor, View, Input, Receipt, Refusal, Shortcut, Ask>;
type Row = Action<Editor, View, Input, Receipt, Refusal, Shortcut, Ask>;
type Chosen = Offer<Editor, Input, Receipt, Refusal, Shortcut, Ask>;

const MIN_SPEED: u32 = 5;
const MAX_SPEED: u32 = 2_000;

fn set_speed() -> Row {
    Row::direct("set-speed", "Set Speed", Shortcut("Ctrl+R"), |view| {
        view.resolved.set(view.resolved.get() + 1);
        if view.selection.is_empty() {
            return Choice::Disabled(Refusal::NothingSelected);
        }
        let clips = view.selection.clone();
        let decoded = view.decoded.clone();
        Choice::Needs(
            view.project,
            Prompt::described(
                Ask::Percent {
                    min: MIN_SPEED,
                    max: MAX_SPEED,
                },
                move |input| {
                    decoded.set(decoded.get() + 1);
                    let Input::Text(typed) = input else {
                        return Err(Failure::Invalid);
                    };
                    let percent = typed.parse().map_err(|_| Failure::Invalid)?;
                    if percent < MIN_SPEED {
                        return Err(Failure::Invalid);
                    }
                    if percent > MAX_SPEED {
                        return Err(too_high(&typed));
                    }
                    Ok(Act::SetSpeed {
                        clips: clips.clone(),
                        percent,
                    })
                },
            ),
        )
    })
}
fn move_to_track() -> Row {
    Row::direct("move-to-track", "Move to Track", Shortcut("M"), |view| {
        let clips = view.selection.clone();
        let tracks = view.tracks.clone();
        Choice::Needs(
            view.project,
            Prompt::described(Ask::Track(tracks.clone()), move |input| {
                let Input::Track(track) = input else {
                    return Err(Failure::Invalid);
                };
                if !tracks.iter().any(|t| t.id == track) {
                    return Err(Failure::Domain(Refusal::NoSuchTrack(track)));
                }
                Ok(Act::MoveToTrack {
                    clips: clips.clone(),
                    track,
                })
            }),
        )
    })
}
fn delete() -> Row {
    Row::direct("delete", "Delete", Shortcut("Del"), |view| {
        let clips = view.selection.clone();
        Choice::Ready(view.project, Act::Delete { clips })
    })
}

fn too_high(typed: &str) -> Failure<Refusal> {
    Failure::Domain(Refusal::SpeedTooHigh {
        typed: typed.into(),
        max: MAX_SPEED,
    })
}
/// Set Speed on the clips and project selected in a fresh [view].
fn speed(percent: u32) -> (ProjectId, Act) {
    let clips = vec![ClipId(4), ClipId(5)];
    (ProjectId(1), Act::SetSpeed { clips, percent })
}
/// Copy the preview so the offer can be edited or submitted afterwards.
fn preview(
    actions: &Actions,
    app: &Session<Editor>,
    offer: &Chosen,
) -> Result<(ProjectId, Act), Failure<Refusal>> {
    let (project, act) = actions.preview::<Act>(app, offer)?;
    Ok((*project, act.clone()))
}

#[test]
fn set_speed_is_refused_corrected_and_submitted_once_on_the_original_clips() {
    let mut app = Session::new(Editor::default());
    let mut actions = Actions::default();
    actions.register(set_speed()).unwrap();
    let mut view = view();
    let mut offer = actions.offer(&app, &view, "set-speed").unwrap();
    assert_eq!(
        offer.availability(),
        &Availability::Needs(Ask::Percent { min: 5, max: 2_000 })
    );
    assert_eq!(
        actions.set_input(&app, &mut offer, text("15000")),
        Err(too_high("15000"))
    );

    // The dialog stays open while another project takes focus.
    view.project = ProjectId(2);
    view.selection = vec![ClipId(9)];
    // The first keystroke is below the minimum. The next one makes it valid.
    assert_eq!(
        actions.set_input(&app, &mut offer, text("1")),
        Err(Failure::Invalid)
    );
    for (typed, percent) in [("15", 15), ("150", 150), ("1500", 1500)] {
        actions.set_input(&app, &mut offer, text(typed)).unwrap();
        for _ in 0..2 {
            assert_eq!(preview(&actions, &app, &offer), Ok(speed(percent)));
        }
    }
    assert!(app.host().queue.is_empty());

    let ticket = actions.submit(&mut app, offer, None, None);
    assert_eq!(app.host().queue.len(), 1);
    assert!(ticket.try_recv().is_err(), "the edit is only queued");
    app.host_mut().run_queue();
    assert_eq!(ticket.recv().unwrap(), Ok(Receipt { revision: 1 }));
    assert_eq!(app.host().published, [speed(1500)]);
    assert_eq!(view.resolved.get(), 1);
    assert_eq!(view.decoded.get(), 5, "once per typed value");
}

#[test]
fn invalid_input_clears_the_previous_valid_value() {
    let mut app = Session::new(Editor::default());
    let mut actions = Actions::default();
    actions.register(set_speed()).unwrap();
    let mut offer = actions.offer(&app, &view(), "set-speed").unwrap();
    actions.set_input(&app, &mut offer, text("1500")).unwrap();
    assert_eq!(
        actions.set_input(&app, &mut offer, text("15000")),
        Err(too_high("15000"))
    );
    assert_eq!(preview(&actions, &app, &offer), Err(Failure::Invalid));
    let ticket = actions.submit(&mut app, offer, None, None);
    assert_eq!(ticket.recv().unwrap(), Err(Failure::Invalid));
    assert!(app.host().queue.is_empty());
}

#[test]
fn move_to_track_keeps_the_choices_it_showed() {
    let mut app = Session::new(Editor::default());
    let mut actions = Actions::default();
    actions.register(move_to_track()).unwrap();
    let mut view = view();
    let shown = view.tracks.clone();
    let mut offer = actions.offer(&app, &view, "move-to-track").unwrap();

    view.tracks = vec![Track {
        id: TrackId(3),
        name: "Music",
    }];
    let reopened = actions.offer(&app, &view, "move-to-track").unwrap();
    assert_eq!(
        reopened.availability(),
        &Availability::Needs(Ask::Track(view.tracks.clone()))
    );
    assert_eq!(
        offer.availability(),
        &Availability::Needs(Ask::Track(shown))
    );
    assert_eq!(
        actions.set_input(&app, &mut offer, Input::Track(TrackId(3))),
        Err(Failure::Domain(Refusal::NoSuchTrack(TrackId(3))))
    );
    actions
        .set_input(&app, &mut offer, Input::Track(TrackId(2)))
        .unwrap();
    let ticket = actions.submit(&mut app, offer, None, None);
    app.host_mut().run_queue();
    assert!(ticket.recv().unwrap().is_ok());
    let moved = Act::MoveToTrack {
        clips: vec![ClipId(4), ClipId(5)],
        track: TrackId(2),
    };
    assert_eq!(app.host().published, [(ProjectId(1), moved)]);
}

#[test]
fn palette_previews_ready_rows_and_explains_the_rest() {
    let mut app = Session::new(Editor::default());
    let mut actions = Actions::default();
    actions.install([delete(), set_speed()]).unwrap();
    let mut view = view();

    let ready = actions.offer(&app, &view, "delete").unwrap();
    let shown = preview(&actions, &app, &ready).unwrap();
    assert_eq!(
        actions.preview::<Zoom>(&app, &ready).err(),
        Some(Failure::Invalid)
    );
    let unanswered = actions.offer(&app, &view, "set-speed").unwrap();
    assert_eq!(preview(&actions, &app, &unanswered), Err(Failure::Invalid));
    view.selection.clear();
    let disabled = actions.offer(&app, &view, "set-speed").unwrap();
    assert_eq!(
        disabled.availability(),
        &Availability::Disabled(Refusal::NothingSelected)
    );
    assert_eq!(
        preview(&actions, &app, &disabled),
        Err(Failure::Unavailable)
    );

    assert!(app.host().queue.is_empty());
    let ticket = actions.submit(&mut app, ready, None, None);
    app.host_mut().run_queue();
    assert_eq!(ticket.recv().unwrap(), Ok(Receipt { revision: 1 }));
    assert_eq!(app.host().published, [shown]);
}

#[test]
fn shortcut_inventory_lists_hidden_rows_without_resolving_any() {
    fn unresolved(name: &str, title: &str, keys: &'static str) -> Row {
        Row::direct::<Act>(name, title, Shortcut(keys), |_| {
            panic!("the inventory has no context to resolve")
        })
    }
    fn inventory(actions: &Actions) -> Vec<(&str, &str, Key, &str)> {
        actions
            .descriptions()
            .map(|d| (d.name, d.title, d.key, d.metadata.0))
            .collect()
    }
    let mut actions = Actions::default();
    let package = actions
        .register(unresolved("music.beat", "Beat Splitter", "B"))
        .unwrap();
    actions
        .install([
            unresolved("split", "Split", "S"),
            Row::direct::<Act>("angle", "Switch Angle", Shortcut("A"), |_| Choice::Hidden),
        ])
        .unwrap();
    let app = Session::new(Editor::default());
    assert!(actions.offer(&app, &view(), "angle").is_none());

    let angle = ("angle", "Switch Angle", Act::KEY, "A");
    let beat = ("music.beat", "Beat Splitter", Act::KEY, "B");
    let split = ("split", "Split", Act::KEY, "S");
    assert_eq!(inventory(&actions), [angle, beat, split]);
    assert!(actions.remove(&package));
    assert_eq!(inventory(&actions), [angle, split]);
}

#[test]
fn an_open_prompt_cannot_outlive_its_package_or_change_session() {
    let mut app = Session::new(Editor::default());
    let mut other = Session::new(Editor::default());
    let mut actions = Actions::default();
    let package = actions.register(set_speed()).unwrap();
    let answered = |actions: &Actions| {
        let mut offer = actions.offer(&app, &view(), "set-speed").unwrap();
        actions.set_input(&app, &mut offer, text("1500")).unwrap();
        offer
    };
    let elsewhere = answered(&actions);
    let reloaded = answered(&actions);
    let assert_stale = |actions: &Actions, app: &mut Session<Editor>, mut offer: Chosen| {
        assert_eq!(preview(actions, app, &offer), Err(Failure::Stale));
        assert_eq!(
            actions.set_input(app, &mut offer, text("200")),
            Err(Failure::Stale)
        );
        let ticket = actions.submit(app, offer, None, None);
        assert_eq!(ticket.recv().unwrap(), Err(Failure::Stale));
        assert!(app.host().queue.is_empty());
    };
    assert_stale(&actions, &mut other, elsewhere);
    assert!(actions.remove(&package));
    actions.register(set_speed()).unwrap();
    assert_stale(&actions, &mut app, reloaded);
}

#[test]
fn typing_previewing_and_submitting_each_check_the_current_grant() {
    let mut app = Session::new(Editor::default());
    let mut actions = Actions::default();
    actions.register(set_speed()).unwrap();
    let mut offer = actions.offer(&app, &view(), "set-speed").unwrap();

    app.host_mut().denied = Some(Phase::Bind);
    assert_eq!(
        actions.set_input(&app, &mut offer, text("1500")),
        Err(Failure::Denied)
    );
    app.host_mut().denied = Some(Phase::Inspect);
    actions.set_input(&app, &mut offer, text("1500")).unwrap();
    assert_eq!(preview(&actions, &app, &offer), Err(Failure::Denied));
    app.host_mut().denied = Some(Phase::Invoke);
    assert_eq!(preview(&actions, &app, &offer), Ok(speed(1500)));
    let ticket = actions.submit(&mut app, offer, None, None);
    assert_eq!(ticket.recv().unwrap(), Err(Failure::Denied));
    assert!(app.host().queue.is_empty());
}

#[test]
fn a_submitted_value_overrides_the_typed_one() {
    let mut app = Session::new(Editor::default());
    let mut actions = Actions::default();
    actions.register(set_speed()).unwrap();
    let view = view();
    let answered = |app: &Session<Editor>| {
        let mut offer = actions.offer(app, &view, "set-speed").unwrap();
        actions.set_input(app, &mut offer, text("1500")).unwrap();
        view.decoded.set(0);
        offer
    };
    let offer = answered(&app);
    let ticket = actions.submit(&mut app, offer, None, Some(text("15000")));
    assert_eq!(ticket.recv().unwrap(), Err(too_high("15000")));
    assert!(app.host().queue.is_empty(), "no fallback to 1500");

    let offer = answered(&app);
    let ticket = actions.submit(&mut app, offer, None, Some(text("200")));
    assert_eq!(view.decoded.get(), 1);
    app.host_mut().run_queue();
    assert_eq!(ticket.recv().unwrap(), Ok(Receipt { revision: 1 }));
    assert_eq!(app.host().published, [speed(200)]);
}

#[test]
fn a_plain_field_name_is_still_the_default_description() {
    let mut app = Session::new(Editor::default());
    let mut actions = Catalog::<Editor, View, Input, Receipt, Refusal>::default();
    actions
        .register(Action::direct("move", "Move", (), |view: &View| {
            let clips = view.selection.clone();
            let decode = move |input| match input {
                Input::Track(track) => Ok(Act::MoveToTrack {
                    clips: clips.clone(),
                    track,
                }),
                Input::Text(_) => Err(Failure::Invalid),
            };
            Choice::Needs(view.project, Prompt::new("track", decode))
        }))
        .unwrap();
    let mut offer = actions.offer(&app, &view(), "move").unwrap();
    assert_eq!(offer.availability(), &Availability::Needs("track".into()));
    actions
        .set_input(&app, &mut offer, Input::Track(TrackId(2)))
        .unwrap();
    let (project, act) = actions.preview::<Act>(&app, &offer).unwrap();
    let shown = (*project, act.clone());
    let ticket = actions.submit(&mut app, offer, None, None);
    app.host_mut().run_queue();
    assert!(ticket.recv().unwrap().is_ok());
    assert_eq!(app.host().published, [shown]);
}
