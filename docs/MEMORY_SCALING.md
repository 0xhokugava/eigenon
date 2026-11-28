# Memory scaling benchmarks

Eigenon's primary execution path mutates a statevector in place. This document
separates two kinds of evidence:

1. a deterministic model of the numeric buffers required by each algorithm;
2. an allocator-backed release probe for small sizes that are safe to allocate.

The model counts `Complex64` numeric buffers. It intentionally excludes Rust
container metadata, allocator bookkeeping and alignment, executable code,
Criterion, and unrelated process memory. The observed probe reports those
numeric buffers alongside incremental requested allocation payload observed at
the process global-allocator boundary.

## Modeled working sets

For `n` qubits, one statevector contains `2^n` complex amplitudes. A
`Complex64` occupies 16 bytes:

```text
statevector bytes = 16 * 2^n
```

Applying a local single-qubit gate through a dense global operator requires a
`2^n x 2^n` matrix, input state, and output state:

```text
dense peak bytes = 16 * 4^n + 2 * (16 * 2^n)
```

The in-place path requires one statevector and a local 2x2 gate:

```text
matrix-free peak bytes = 16 * 2^n + 64
```

The graph uses a logarithmic byte axis so both series remain visible. Straight
lines with slopes one and two on this axis demonstrate `O(2^n)` and
`O(2^(2n)) = O(4^n)` memory respectively.

```mermaid
xychart-beta
    title "Gate-application numeric buffers"
    x-axis "qubits" [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]
    y-axis "log2(bytes)" 0 --> 45
    line [5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24]
    line [6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44]
```

The first line is matrix-free and the second is the dense operator. The plotted
lines show the dominant buffer components. The exact peak model,
including input/output statevectors and the local gate, is available as CSV
from `memory_scaling_csv`.

## Practical modeled limits

These are upper bounds based only on the numeric working sets. A real process
needs additional memory, so production workloads require safety headroom.

| Available bytes | Dense maximum | Matrix-free maximum |
| ---: | ---: | ---: |
| 1 GiB | 12 qubits | 25 qubits |
| 16 GiB | 14 qubits | 29 qubits |
| 64 GiB | 15 qubits | 31 qubits |

At 14 qubits the dense operator alone occupies 4 GiB, while the matrix-free
statevector occupies 256 KiB. At 20 qubits those components are 16 TiB and
16 MiB respectively. These limits describe allocation feasibility, not useful
runtime limits; execution time and other algorithms may impose lower bounds.

## Measure actual allocations

Run the release probe with a conservative dense limit:

```bash
cargo run --release --example memory_scaling -- --max-qubits 10 \
  --model-csv memory-scaling-model.csv \
  > memory-scaling-observed-requests.csv
```

The observed scope includes state/operator construction and one gate
application. The local 2x2 gate is prepared outside both observed scopes. The
dense probe reports requested payload for the operator, input state, output
state, and any temporary allocations requested by ndarray. The matrix-free
probe reports requested payload for the mutable state and any unexpected
temporary allocation. The counter uses each `Layout::size()` passed through
`GlobalAlloc`; it does not observe allocator headers, size-class rounding,
alignment padding, allocator-internal work, or process RSS. The command rejects
observed dense sizes above 12 qubits to avoid accidental multi-gigabyte
allocation. The `--model-csv` destination must not already exist; the probe
refuses to overwrite files or follow an existing final-component symlink.

Run on an otherwise idle machine and record the OS, architecture, Rust version,
build profile, command, and output alongside any published results. Comparing
requested-payload observations from different platforms or allocator
implementations is not valid without repeating the experiment in the same
environment.

## Reproduce the deterministic model

The public experiment helper does not allocate the modeled buffers:

```rust
use eigenon::experiments::memory_scaling::{
    memory_scaling_csv, memory_scaling_series,
};

let points = memory_scaling_series(1, 20)?;
print!("{}", memory_scaling_csv(&points));

# Ok::<(), eigenon::experiments::memory_scaling::MemoryScalingError>(())
```

The checked arithmetic returns `ModelOverflow` instead of wrapping when a
projection exceeds `u128`.
