use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use eigenon::engine::constants::{gate_h, identity};
use eigenon::engine::ops::{apply_gate_inplace, apply_k_qubit_gate_inplace, tensor_product};
use eigenon::engine::utils::q0_n;
use ndarray::{Array1, Array2, ArrayD};
use num_complex::Complex64;
use std::hint::black_box;
use std::time::Duration;

fn bench_single_gate(c: &mut Criterion) {
    let mut group = c.benchmark_group("quantum_gate_application");
    group.sampling_mode(criterion::SamplingMode::Auto);
    for n in [4, 6, 8, 10, 12].iter() {
        let n = *n;
        let target = n / 2;
        let state = q0_n(n);
        let gate = gate_h();

        let mut full_matrix = identity().into_dyn();
        for i in 1..n {
            let op = if i == target { &gate } else { &identity() };
            full_matrix = tensor_product(op, &full_matrix);
        }
        let matrix_2d = full_matrix.into_dimensionality::<ndarray::Ix2>().unwrap();
        let state_vec = state.view().into_dimensionality::<ndarray::Ix1>().unwrap();

        group.bench_with_input(BenchmarkId::new("matrix_dot", n), &n, |b, _| {
            b.iter(|| black_box(matrix_2d.dot(&state_vec)))
        });

        group.bench_with_input(BenchmarkId::new("in-place", n), &n, |b, _| {
            b.iter(|| {
                let mut state_inplace = state.clone();
                apply_gate_inplace(&mut state_inplace, &gate, target);
                black_box(state_inplace)
            })
        });
    }

    group.finish();
}

fn apply_k_qubit_gate_skipping_baseline(
    state: &mut ArrayD<Complex64>,
    gate: &Array2<Complex64>,
    targets: &[usize],
) {
    let k = targets.len();
    let dim = 1usize << k;
    let mut target_mask = 0usize;
    for &target in targets {
        target_mask |= 1usize << target;
    }

    let mut indices = vec![0usize; dim];
    let mut block = vec![Complex64::new(0.0, 0.0); dim];
    let mut result = vec![Complex64::new(0.0, 0.0); dim];

    for base in 0..state.len() {
        if base & target_mask != 0 {
            continue;
        }
        for j in 0..dim {
            let mut index = base;
            for (position, &target) in targets.iter().enumerate() {
                if (j >> (k - 1 - position)) & 1 == 1 {
                    index |= 1usize << target;
                }
            }
            indices[j] = index;
            block[j] = state[index];
        }
        for row in 0..dim {
            let mut accumulator = Complex64::new(0.0, 0.0);
            for column in 0..dim {
                accumulator += gate[[row, column]] * block[column];
            }
            result[row] = accumulator;
        }
        for j in 0..dim {
            state[indices[j]] = result[j];
        }
    }
}

fn bench_k_qubit_base_iteration(c: &mut Criterion) {
    const N_QUBITS: usize = 16;
    const TARGET_ORDER: [usize; 6] = [0, 15, 7, 3, 11, 1];

    let mut group = c.benchmark_group("k_qubit_base_iteration");
    group.sampling_mode(criterion::SamplingMode::Flat);
    group.sample_size(20);

    for k in [1usize, 2, 4, 6] {
        let targets = &TARGET_ORDER[..k];
        let dim = 1usize << k;
        let state = Array1::from_shape_fn(1usize << N_QUBITS, |index| {
            Complex64::new(index as f64 / 1024.0, -(index as f64) / 2048.0)
        })
        .into_dyn();
        let gate = Array2::from_diag_elem(dim, Complex64::new(1.0, 0.0));
        let input = format!("n={N_QUBITS},k={k}");

        group.throughput(Throughput::Elements(1u64 << (N_QUBITS - k)));
        group.bench_with_input(
            BenchmarkId::new("skipping_all_indices", &input),
            &k,
            |bencher, _| {
                bencher.iter_batched(
                    || state.clone(),
                    |mut working| {
                        apply_k_qubit_gate_skipping_baseline(&mut working, &gate, targets);
                        black_box(working)
                    },
                    BatchSize::SmallInput,
                )
            },
        );
        group.bench_with_input(
            BenchmarkId::new("direct_valid_bases", &input),
            &k,
            |bencher, _| {
                bencher.iter_batched(
                    || state.clone(),
                    |mut working| {
                        apply_k_qubit_gate_inplace(&mut working, &gate, targets);
                        black_box(working)
                    },
                    BatchSize::SmallInput,
                )
            },
        );
    }

    group.finish();
}

fn apply_gate_sequential_baseline(
    state: &mut ArrayD<Complex64>,
    gate: &Array2<Complex64>,
    target: usize,
) {
    let stride = 1usize << target;
    let slice = state
        .as_slice_mut()
        .expect("benchmark state should be contiguous");
    for block in slice.chunks_exact_mut(stride * 2) {
        let (zeros, ones) = block.split_at_mut(stride);
        for (a, b) in zeros.iter_mut().zip(ones.iter_mut()) {
            let old_a = *a;
            let old_b = *b;
            *a = gate[[0, 0]] * old_a + gate[[0, 1]] * old_b;
            *b = gate[[1, 0]] * old_a + gate[[1, 1]] * old_b;
        }
    }
}

fn bench_parallel_gate_application(c: &mut Criterion) {
    const N_QUBITS: usize = 20;

    let state = Array1::from_shape_fn(1usize << N_QUBITS, |index| {
        Complex64::new(
            index as f64 / (1usize << N_QUBITS) as f64,
            -((index * 17 % (1usize << N_QUBITS)) as f64) / (1usize << N_QUBITS) as f64,
        )
    })
    .into_dyn();
    let gate = gate_h();
    let mut group = c.benchmark_group("parallel_gate_application");
    group.sampling_mode(criterion::SamplingMode::Flat);
    group.sample_size(10);
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(3));
    group.throughput(Throughput::Elements(state.len() as u64));

    for target in [0usize, N_QUBITS / 2] {
        group.bench_with_input(
            BenchmarkId::new("sequential", target),
            &target,
            |bencher, &target| {
                bencher.iter_batched(
                    || state.clone(),
                    |mut working| {
                        apply_gate_sequential_baseline(&mut working, &gate, target);
                        black_box(working)
                    },
                    BatchSize::LargeInput,
                )
            },
        );
        group.bench_with_input(
            BenchmarkId::new("adaptive_parallel", target),
            &target,
            |bencher, &target| {
                bencher.iter_batched(
                    || state.clone(),
                    |mut working| {
                        apply_gate_inplace(&mut working, &gate, target);
                        black_box(working)
                    },
                    BatchSize::LargeInput,
                )
            },
        );
    }

    group.finish();
}

criterion_group!(
    benches,
    bench_single_gate,
    bench_k_qubit_base_iteration,
    bench_parallel_gate_application
);
criterion_main!(benches);
