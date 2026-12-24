// Application fixtures for the design checker. Ergon itself is the real library.
#![allow(dead_code, unused_variables)]
#![forbid(unsafe_code)]
use ergon::*;

#[derive(Clone, Copy)]
struct Timeline;
struct Results;
struct Project;
struct Selection;
struct Edit;
struct Diff;
struct Receipt;
struct EditError;
struct BuildError;
struct Build;
struct Attempt;
struct Follow;
struct Decision;
struct Desktop;
struct Daemon;
struct Ticket<T>(T);
impl<T> core::future::IntoFuture for Ticket<T> {
    type Output = T;
    type IntoFuture = core::future::Ready<T>;
    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.0)
    }
}
impl Host for Desktop {
    type Reply<T> = T;
    fn ready<T>(&self, t: T) -> T {
        t
    }
}
impl Host for Daemon {
    type Reply<T> = Ticket<T>;
    fn ready<T>(&self, t: T) -> Ticket<T> {
        Ticket(t)
    }
}

impl Desktop {
    fn resize(
        &mut self,
        call: Call<'_>,
        timeline: Timeline,
        width: u32,
        height: u32,
    ) -> Result<Edit, Failure<EditError>> {
        Ok(Edit)
    }
}
impl Review<Replace> for Daemon {
    fn prepare(&mut self, _: Call<'_>, _: Results, _: Replace) -> Ticket<Proposal<Replace>> {
        Ticket(Err(Failure::Unavailable))
    }
    fn commit(
        &mut self,
        _: Call<'_>,
        _: &Prepared<Replace>,
        _: Approval<Replace>,
    ) -> Ticket<Answer<Replace>> {
        Ticket(Err(Failure::Unavailable))
    }
}
struct ResizeFacts {
    old_size: (u32, u32),
    new_size: (u32, u32),
    affected_timelines: Vec<Timeline>,
}
impl Inspect<Resize> for Desktop {
    type Facts = ResizeFacts;
    fn inspect(
        &mut self,
        _: Call<'_>,
        _: &Timeline,
        _: &Resize,
    ) -> Result<Inspection<ResizeFacts>, Failure<EditError>> {
        Ok(Inspection::new(Evidence::Unknown, Effects::default()))
    }
}
impl Recover<Replace> for Daemon {
    fn status(
        &mut self,
        _: Call<'_>,
        _: InvocationId,
    ) -> Ticket<Result<Progress<Answer<Replace>>, Failure<EditError>>> {
        Ticket(Ok(Progress::Unknown))
    }
}
struct StartBuild;
impl Operation for StartBuild {
    const KEY: Key = Key::new("project.build", 1);
    type Target = Project;
    type Path = Direct;
    type Output = Build;
    type Error = BuildError;
}
impl Handle<StartBuild> for Daemon {
    fn handle(&mut self, _: Call<'_>, _: Project, _: StartBuild) -> Ticket<Answer<StartBuild>> {
        Ticket(Ok(Build))
    }
}
impl Build {
    fn follow(&self, after: u64) -> Result<Follow, Failure<BuildError>> {
        Ok(Follow)
    }
    fn request_stop(&self, expected: Attempt) -> Ticket<Result<Decision, Failure<BuildError>>> {
        Ticket(Ok(Decision))
    }
}
struct Reviewer;
impl Reviewer {
    async fn decide(&self, _: &Prepared<Replace>) -> Result<Approval<Replace>, Failure<EditError>> {
        Err(Failure::Denied)
    }
}
struct Journal;
impl Journal {
    fn reserve_start(
        &mut self,
        project: &Project,
        input: &StartBuild,
    ) -> Result<InvocationId, Failure<BuildError>> {
        Ok(InvocationId(1))
    }
    fn reserve(&mut self, p: &Prepared<Replace>) -> Result<InvocationId, Failure<EditError>> {
        Ok(InvocationId(2))
    }
}
