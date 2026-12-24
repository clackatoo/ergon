//! Release-mode measurement for a menu reconsidered on every selection change.
use ergon::*;
use std::{hint::black_box, ops::ControlFlow, time::Instant};

struct Apply(u64);
impl Operation for Apply {
    const KEY: Key = Key::new("bench.apply", 1);
    type Target = u64;
    type Output = u64;
    type Error = ();
    type Path = Direct;
}
struct Owner;
impl Host for Owner {
    type Reply<T> = T;
    fn ready<T>(&self, value: T) -> T {
        value
    }
}
impl Handle<Apply> for Owner {
    fn handle(&mut self, _: Call<'_>, t: u64, args: Apply) -> Answer<Apply> {
        Ok(t ^ args.0)
    }
}
fn measure(label: &str, n: u64, mut f: impl FnMut(u64) -> u64) {
    let mut samples = Vec::new();
    for _ in 0..31 {
        let start = Instant::now();
        for i in 0..n {
            black_box(f(black_box(i)));
        }
        samples.push(start.elapsed().as_secs_f64() * 1e9 / n as f64);
    }
    samples.sort_unstable_by(f64::total_cmp);
    println!(
        "{label}: median {:.2} ns, p95 batch mean {:.2} ns",
        samples[15], samples[29]
    );
}
fn main() {
    let mut app = Session::new(Owner);
    let mut actions = Catalog::<Owner, u64, (), u64, ()>::default();
    let rows = (0..500).map(|i| {
        Action::direct(format!("clip.action{i}"), "Apply", (), move |pick: &u64| {
            if *pick == i {
                Choice::Disabled(())
            } else {
                Choice::Ready(*pick, Apply(i))
            }
        })
    });
    let _package = actions.install(rows).unwrap();
    let b = app.bind::<Apply>(42).unwrap();
    measure("plain", 50_000, |i| black_box(42) ^ i);
    measure("typed", 50_000, |i| {
        black_box(app.on(black_box(42)).invoke(Apply(i))).unwrap()
    });
    measure("bound", 50_000, |i| {
        black_box(app.invoke(black_box(&b), Apply(i))).unwrap()
    });
    measure("discover and invoke", 5_000, |i| {
        let row = actions.offer(&app, &(i + 500), "clip.action42").unwrap();
        actions.submit(&mut app, row, None, None).unwrap()
    });
    measure("visit 500 actions", 100, |i| {
        let mut count = 0;
        let _: ControlFlow<()> = actions.visit(&app, &i, |offer| {
            count += u64::from(matches!(
                black_box(offer.availability()),
                Availability::Ready
            ));
            ControlFlow::Continue(())
        });
        assert_eq!(count, 499);
        count
    });

    // One retained dialog, redrawn from a fresh typed value on each edit.
    let mut prompts = Catalog::<Owner, u64, u64, u64, ()>::default();
    let _prompt_package = prompts
        .register(Action::direct("clip.set", "Set", (), |pick: &u64| {
            Choice::Needs(*pick, Prompt::new("value", |value: u64| Ok(Apply(value))))
        }))
        .unwrap();
    let mut prompt = prompts.offer(&app, &1_000, "clip.set").unwrap();
    measure("set input and preview", 50_000, |i| {
        prompts.set_input(&app, &mut prompt, i).unwrap();
        let (target, args) = black_box(prompts.preview::<Apply>(&app, black_box(&prompt))).unwrap();
        *target ^ args.0
    });
    let ready = actions.offer(&app, &1_000, "clip.action42").unwrap();
    measure("preview ready row", 50_000, |i| {
        let (target, args) = black_box(actions.preview::<Apply>(&app, black_box(&ready))).unwrap();
        *target ^ args.0 ^ i
    });
    measure("describe 500 actions", 100, |i| {
        let mut count = 0;
        for row in black_box(&actions).descriptions() {
            black_box((row.name, row.title, row.metadata, row.key));
            count += 1;
        }
        assert_eq!(count, 500);
        count ^ i
    });
}
