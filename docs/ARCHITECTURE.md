# Architecture

Project separates circuit construction, backend-independent representation,
and low-level execution.

Custom CLI circuit follows this path:

```text
command-line arguments
→ GateSpec parsing
→ qubit validation
→ Circuit construction
→ CircuitIr
→ selected CircuitBackend
→ state-vector execution
→ Dirac notation output
```

Example:

```bash
eigenon run --qubits 2 --gate h:0 --gate cnot:0,1
```

## Circuit API

Circuit API stores quantum operations in execution order inside an immutable
backend-independent `CircuitIr`. The default `run()` convenience method uses
`StateVectorBackend`, while `run_with()` accepts any `CircuitBackend`.

```rust
use eigenon::circuit::core::Circuit;

let mut circuit = Circuit::new(2);
circuit.h(0).cnot(0, 1);
let state = circuit.run();
```

Backends receive semantic operations rather than engine matrices:

```text
Circuit builder
    ↓
CircuitIr { qubits, classical bits, operations }
    ├── StateVectorBackend
    ├── OpenQASM 2/3 exporters
    ├── analyzers and optimization passes
    └── future GPU, tensor-network, and remote backends
```

Existing `Circuit::run()` and circuit-based OpenQASM functions are compatibility
wrappers over the IR APIs. Backend errors and output types pass through
`Circuit::run_with()` unchanged.

## State-Vector Representation

An `n`-qubit state is stored as a complex vector containing `2^n` amplitudes.

For two qubits:

```text
index 0 → |00>
index 1 → |01>
index 2 → |10>
index 3 → |11>
```

The simulator provides helpers for:

* Dirac notation formatting
* probability calculation
* normalization checks
* state comparison with numerical tolerances
* shot-based measurement

## Qubit Ordering

Eigenon uses little-endian qubit indexing:

```text
q0 = least significant bit
```

Printed basis states use standard binary notation, so `q0` appears as the rightmost bit.

```text
X(q0) |0000> = |0001>
```

Controlled gates use:

```text
cnot(control, target)
cz(control, target)
mcx(controls, target)
mcz(controls, target)
```

For generic local gates:

```text
targets[0]     → most significant local matrix bit
targets[k - 1] → least significant local matrix bit
```

The same convention is used by the Circuit API, CLI, dense baseline, and matrix-free execution engine.

## Matrix-Free Execution

The primary execution path updates the state vector directly. Single-qubit gates operate on amplitude pairs that differ in the selected qubit bit.

Generic `k`-qubit gates operate on local blocks of `2^k` amplitudes without constructing a full-system matrix. State-vector memory complexity remains:

```text
O(2^n)
```

Sequential temporary storage depends on the gate width:

```text
O(2^k)
```

Parallel generic-gate execution keeps one reusable scratch block per active
worker, for `O(p * 2^k)` temporary storage with `p` Rayon workers. The
single-qubit and controlled single-qubit paths update disjoint slices directly
and do not allocate per-worker amplitude buffers.

For sufficiently large contiguous statevectors, the engine partitions work
into aligned power-of-two chunks above the highest qubit touched by an
operation. Each amplitude pair or local gate block belongs to exactly one
chunk, so Rayon workers mutate disjoint memory without locks or unsafe code.
Small inputs, single-worker pools, and operations that span the entire
statevector use the sequential path to avoid scheduling overhead.

## Dense Baseline

Eigenon also keeps a dense full-operator implementation for correctness verification. The dense path is not intended for scalable execution. It is used as an independent baseline for comparing matrix-free results.

## Supported Operations

Single-qubit gates:

```text
I, X, Y, Z, H, S, T, Rx(theta), Ry(theta), Rz(theta), U(theta, phi, lambda)
```

Two-qubit gates:

```text
CNOT, CZ
```

The generic execution engine can also apply arbitrary local `2^k × 2^k` gate matrices.

Parameterized gate angles are stored as finite `f64` values in radians. Matrix
construction remains at the execution boundary, while exporters preserve the
semantic gate and its parameters. OpenQASM 2.0 names the universal gate `u3`;
OpenQASM 3.0 names the equivalent gate `U`.

Reusable parameterized templates are represented separately by
`ParameterizedCircuit`. Its `Rx`, `Ry` and `Rz` operations may hold either a
fixed angle or a named `Parameter`. Parameters are unique and ordered by first
appearance; operations remain in insertion order. Binding validates a complete
set of finite values and lowers the template to the existing numeric `Circuit`
without mutating it. Execution, import and export therefore continue to use one
numeric circuit representation, while future gradient and OpenQASM 3 layers
can inspect the symbolic template before binding.

## Observables

`PauliString` represents a tensor product on selected qubits, and `Hamiltonian`
stores a deterministic weighted list of those strings. Expectation evaluation
walks the statevector and transforms basis indices and phases directly. It uses
`O(2^n)` time per Pauli term and `O(1)` auxiliary memory instead of allocating
a dense `2^n × 2^n` matrix.

Pauli qubit indices follow the same little-endian convention as circuit gates:
qubit `0` is the least-significant statevector bit. Evaluation validates the
one-dimensional state size, finite amplitudes, qubit indices, coefficients,
and the residual imaginary component expected to vanish for Hermitian Pauli
Hamiltonians.

## Gradients

The parameter-shift layer consumes a `ParameterizedCircuit` and any observable
implementing `ExpectationValue`. For `Rx`, `Ry`, and `Rz`, each symbolic gate
occurrence is evaluated at `theta ± pi/2`; its contribution is half the
difference of the two expectation values.

If one named parameter appears in several gates, occurrences are shifted one
at a time and their derivatives are summed. This preserves the chain rule and
avoids the incorrect shortcut of shifting every occurrence simultaneously.
The gradient map uses stable parameter-name ordering. Measurement operations
are outside the deterministic first-phase API.

## Variational optimization

`VqeProblem` is a thin orchestration layer over parameter binding, numeric
`Circuit` execution, matrix-free Hamiltonian expectation values, and
parameter-shift gradients. It deliberately owns no second simulator or
observable representation. The public `Optimizer` trait accepts a validated
name-sorted initial parameter map, while `GradientDescent` supplies the first
deterministic implementation.

Each objective evaluation records its parameters, energy, and gradients.
Results retain the best evaluated point rather than an unevaluated final
update. Convergence uses the maximum absolute gradient; iteration limits and
floating-point configuration are validated explicitly. Measurement-bearing
templates are rejected by the gradient layer before a stochastic energy run.
Qubit indices in the ansatz and Hamiltonian use the project-wide convention:
qubit `0` is the least-significant statevector bit.

## Algorithms

Current algorithm demonstrations include:

* Deutsch
* Deutsch–Jozsa
* Grover search

Deutsch–Jozsa and the gate-level Grover implementation have been compared
against Qiskit reference circuits.

## Interoperability

The `CircuitIr` representation is shared by execution, import and export.
Eigenon imports a supported OpenQASM 2.0 subset and exports supported circuits
as OpenQASM 2.0 or OpenQASM 3.0. External Qiskit scripts validate selected
algorithms and OpenQASM interoperability.

OpenQASM 2.0 lowers MCX and MCZ operations with up to two controls to its
standard gate set. OpenQASM 3.0 preserves arbitrary multi-control operations
with the `ctrl(n) @` modifier.

OpenQASM 2.0 import has three stages:

```text
source text → tokens and syntax tree → semantic validation → Circuit operations
```

The OpenQASM 2 importer accepts one quantum register, an optional classical
register, `qelib1.inc`, fixed gates represented by `GateKind`, controlled gates
through `ccx`, and indexed measurements. The separate phased OpenQASM 3 parser
accepts `stdgates.inc`, multiple scalar or register `qubit`/`bit` declarations,
fixed gates, standard register broadcasting, and assignment measurements. It
flattens registers in declaration order and bounds broadcast expansion before
allocating operations. The one-million-token and one-million-operation bounds
are part of the public import contract and machine-readable CLI capabilities. CLI-specific qubit and
execution-work budgets are also checked during OpenQASM 3 lowering rather than
after constructing an oversized circuit. Both parsers validate all indices and operand
relationships before calling the panic-based `Circuit` builder API.
Unsupported features return source-located errors instead of being ignored.

The `import-openqasm --file <FILE>` CLI command owns file-system access and
passes the loaded string into the importer. After a successful import it runs
the resulting circuit and prints its register counts, operation count and final
state. Keeping file access outside the parser allows the library API to remain
usable with in-memory or externally supplied OpenQASM source.

The CLI auto-selector recognizes explicit versions and routes every headerless
program to OpenQASM 3 because OpenQASM 2 requires a header. Valid OpenQASM 3 is
therefore never routed through the OpenQASM 2 grammar. Parameterized gate
import, runtime classical values, reset, control flow, and additional framework
adapters remain future work.

## Financial research contracts

The optional `finance` domain layer sits above the circuit, execution, and
generic experiment modules. It does not add a financial solver or a second
execution path:

```text
local frozen data + provenance
    -> units, timeline and leakage validation
    -> domain adapter and candidate encoding
    -> existing CircuitIr / backend / variational layers
    -> decoded candidate
    -> feasibility and accounting recomputation
    -> controlled + unrestricted baseline evidence
```

Currency, magnitude, return/rate conventions, horizons, temporal splits,
matrix/distribution tolerances, repairs, and comparison budgets remain explicit
in serializable records. Financial objectives and constraint residuals are
recomputed after decoding; encoded Hamiltonian energy is not treated as a
domain objective. Validated deserialization routes invariant-bearing values
through checked constructors; the public finance JSON trust boundary also caps
total input bytes before decoding. See
[`FINANCIAL_INVARIANTS.md`](FINANCIAL_INVARIANTS.md) for the public contract and
safety boundary.

## CLI Gate Representation

CLI gate strings are parsed into typed `GateSpec` values:

```text
h:0
x:1
cnot:0,1
cz:1,2
rx:1.5707963267948966,0
u:0.1,0.2,0.3,1
```

Responsibilities are separated:

```text
FromStr     → parse syntax
validate    → check circuit compatibility
apply       → add the operation to Circuit
```

## Project Structure

- `benches/`: Performance benchmarks.
- `src/algorithms/`: Algorithm-level demos and helpers, including Deutsch, Deutsch-Jozsa and Grover search.
- `src/circuit/`: High-level builder, backend-independent IR, backend contract, semantic operations and reusable circuit catalog.
- `src/cli/`: Command definitions and typed gate specification parsing.
- `src/engine/`: Matrix-free execution, the default statevector backend, gate constants, measurement and state-vector utilities.
- `src/experiments/`: Modular educational and verification experiments.
    - `circuit_demos/`: User-facing demos built with the Circuit API.
    - `engine_verification/`: Low-level verification experiments for in-place execution.
    - `foundations/`: Educational examples for tensor products and basic concepts.
    - `harness`: Versioned definitions, seeded trials and raw experiment records.
- `experiments/fixtures/`: Saved deterministic and stochastic experiment definitions.
- `src/export/`: OpenQASM 2.0 and OpenQASM 3.0 exporters.
- `src/finance/`: Financial units, temporal provenance, numerical validation,
  accounting reconciliation and comparison evidence contracts.
- `src/import/`: OpenQASM 2.0 parsing, validation and circuit lowering.
- `src/lib.rs`: Quantum simulator library.
- `src/main.rs`: CLI entry point for circuits, demos, verification and export.
- `tests/`: Integration tests.
- `tests/snapshots/`: Stable OpenQASM output snapshots.
- `validation/`: External validation scripts and notes for comparing simulator behavior against reference frameworks such as Qiskit.

The IR intentionally remains a small ordered semantic operation list. It
creates a stable consumer boundary without prematurely selecting a graph form
or optimization policy. Richer passes and additional backends can now be added
without changing the Circuit builder API.
