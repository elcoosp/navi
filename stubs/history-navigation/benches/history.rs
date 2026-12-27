//! Criterion benches for the history backends: the dispatch cost of the
//! [`HistoryBackend`] seam versus raw stack throughput. Runs on the default
//! no-op [`InMemory`] backend — the wasm `Browser` backend needs a browser
//! and is exercised by the wasm32 CI check instead.

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use history_navigation::History;

/// Number of push/traverse operations per bench iteration.
const OPS: usize = 200;

fn bench_navigation_sequence(c: &mut Criterion) {
    let mut group = c.benchmark_group("history-navigation");
    group.throughput(Throughput::Elements(OPS as u64));
    group.bench_function("default_backend_push_and_traverse", |b| {
        b.iter(|| {
            let mut history = History::new(0_usize);
            for step in 0..OPS {
                history.push(step);
            }
            history.go(-10);
            while history.forward() {}
            while history.back() {}
        });
    });
    group.bench_function("with_backend_push_and_traverse", |b| {
        b.iter(|| {
            let mut history =
                History::with_backend(Box::new(history_navigation::InMemory::new(0_usize)));
            for step in 0..OPS {
                history.push(step);
            }
            history.go(-10);
            while history.forward() {}
            while history.back() {}
        });
    });
    group.finish();
}

criterion_group!(benches, bench_navigation_sequence);
criterion_main!(benches);
