//! Public module paths, and room for a host's own `Draft`.
use std::any::TypeId;

/// Stands in for a host's edit crate, which has a `Draft` of its own.
mod host_edit {
    #[derive(Debug, PartialEq, Eq)]
    pub struct Draft {
        pub width: u32,
    }
}

struct Resize;
impl ergon::Operation for Resize {
    const KEY: ergon::Key = ergon::Key::new("test.resize", 1);
    type Target = u32;
    type Output = ();
    type Error = ();
    type Path = ergon::Reviewed;
}
impl ergon::Reviewable for Resize {
    type Preview = &'static str;
}

struct Owner;
impl ergon::session::Host for Owner {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
}

/// Asserts that each module path and root path name one type.
macro_rules! same_type {
    ($($module:ty = $root:ty),+ $(,)?) => {
        $(assert_eq!(TypeId::of::<$module>(), TypeId::of::<$root>());)+
    };
}

#[test]
fn modules_and_root_name_the_same_types() {
    same_type! {
        ergon::catalog::Presentation = ergon::Presentation,
        ergon::effects::Effects<ergon::effects::Planned> = ergon::Effects<ergon::Planned>,
        ergon::receipts::ReceiptBook<(), ()> = ergon::ReceiptBook<(), ()>,
        ergon::reviews::Approval<Resize> = ergon::Approval<Resize>,
        ergon::reviews::Prepared<Resize> = ergon::Prepared<Resize>,
        ergon::reviews::ReviewBook<Resize> = ergon::ReviewBook<Resize>,
        ergon::reviews::ReviewDraft<Resize> = ergon::ReviewDraft<Resize>,
        ergon::session::Session<Owner> = ergon::Session<Owner>,
    }
    // Routing names stay out of the root.
    let _ = ergon::routing::Input::Typing;
}

// Both globs matter. A local item or named import would shadow an Ergon `Draft`
// and hide the clash. Two globs make any use of the name ambiguous.
mod root_glob {
    use super::{Resize, host_edit::*};
    use ergon::*;

    #[test]
    fn a_host_draft_can_be_filed_for_review() {
        let mut book = ReviewBook::<Resize, Draft>::new();
        let prepared = book.prepare(ReviewDraft::new(Draft { width: 640 }, "640 wide"));
        let approval = book.approve(&prepared, |_| Ok(())).ok().unwrap();
        let committed = book
            .commit(&prepared, approval, |_, _| Ok(()))
            .ok()
            .unwrap();
        assert_eq!(committed.data, Draft { width: 640 });
    }
}

mod module_glob {
    use super::{Resize, host_edit::*};
    use ergon::reviews::*;

    #[test]
    fn a_host_draft_can_be_revised() {
        let mut book = ReviewBook::<Resize, Draft>::new();
        let first = book.prepare(ReviewDraft::new(Draft { width: 640 }, "640 wide"));
        let wider = |old: &Draft| {
            let width = old.width * 2;
            Ok(ReviewDraft::new(Draft { width }, "twice as wide"))
        };
        let second = book.revise(&first, wider).ok().unwrap();
        assert_eq!(*second.preview(), "twice as wide");
        assert_eq!(book.data(&second).ok(), Some(&Draft { width: 1280 }));
    }
}
