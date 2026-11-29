# Machine-readable CLI protocol

Eigenon exposes a versioned JSON protocol for IDE plugins, scripts, CI systems,
and future language-server integrations. Human-readable terminal output remains
the default. JSON must be requested explicitly with `--format json` or
`--format=json`.

Protocol version 1 is independent from the Eigenon package version:

```bash
eigenon --version --format json
eigenon capabilities --format json
```

Every JSON invocation writes exactly one JSON document followed by a newline to
standard output. Expected usage, input, parsing, and validation failures are
also represented by that document. Operational failures that prevent protocol
serialization are written to standard error.

## Envelope

All responses contain:

```json
{
  "protocol_version": 1,
  "eigenon_version": "0.1.0",
  "status": "success",
  "command": "version",
  "result": {
    "kind": "version",
    "version": "0.1.0"
  },
  "diagnostics": []
}
```

`result` is present on success and its `kind` identifies the command-specific
shape. Error responses omit `result` and contain one or more diagnostics:

```json
{
  "protocol_version": 1,
  "eigenon_version": "0.1.0",
  "status": "error",
  "command": "import-openqasm",
  "diagnostics": [
    {
      "severity": "error",
      "code": "unsupported_openqasm_feature",
      "message": "unsupported OpenQASM feature `reset` at 3:1",
      "source": {
        "path": "circuit.qasm",
        "start": { "line": 3, "column": 1 },
        "end": { "line": 3, "column": 2 }
      }
    }
  ]
}
```

Positions are one-based. `start` is inclusive and `end` is exclusive. The
current OpenQASM importer exposes token-start positions, so version 1 reports a
one-character range when a more precise end is unavailable. I/O diagnostics
may contain a source path without a range. Standard-input sources use
`<stdin>`.

## Supported commands

### Version and capabilities

```bash
eigenon --version --format json
eigenon capabilities --format json
```

Capabilities report supported commands, output formats, gates, OpenQASM import
and export versions, standard-input commands, and the qubit-ordering
convention. The `u3` gate name is reported as an accepted alias for `u`.
Integrations should feature-detect with this response rather than infer support
from the package version.

### Execute a circuit

```bash
eigenon run --qubits 2 --gate h:0 --gate cnot:0,1 --format json
```

The `run` result contains qubit and gate counts plus every statevector amplitude
as an index, fixed-width basis string, real and imaginary components, and
probability. Qubit `0` is the least-significant bit. As an intentional CLI-wide
safety constraint, statevector execution in both human and JSON modes is
limited to 16 qubits so a subprocess or terminal command cannot request an
unbounded allocation. Execution is also limited to 16,777,216 estimated work
units, calculated as `operation_count × 2^qubits`, so a compact input cannot
request an unbounded amount of statevector work. The Rust library API remains
available for callers that intentionally manage larger simulations.

### Export OpenQASM

```bash
eigenon export-openqasm \
  --qubits 2 \
  --gate h:0 \
  --gate cnot:0,1 \
  --qasm-version 3 \
  --format json
```

The generated source is stored in `result.source`; no raw OpenQASM is mixed
with the JSON stream.

### Import and execute OpenQASM 2.0 or OpenQASM 3

File input:

```bash
eigenon import-openqasm --file circuit.qasm --format json
```

Standard input:

```bash
eigenon import-openqasm --stdin --format json < circuit.qasm
```

Exactly one of `--file` and `--stdin` is required. The result contains register
and operation counts, the detected OpenQASM dialect, and the structured final
statevector. OpenQASM 3 support covers the static phase-one subset: optional
3.x header, `stdgates.inc`, `qubit`/`bit` declarations, fixed gates,
register-wide broadcasting, and assignment measurements. Later-phase features
such as parameterized gates, reset and classical control return source-located
diagnostics. Inputs are limited to 8 MiB, must be valid UTF-8, and `--file` must
refer to a regular file. Import accepts at most 1,000,000 lexical tokens and
may expand to at most 1,000,000 operations; register-wide OpenQASM 3 statements
count after broadcasting. The `capabilities` result exposes these as
`max_openqasm_tokens` and `max_openqasm_operations` alongside all other
resource limits for feature detection. Qubit and execution-work limits are
enforced while OpenQASM 3 is lowered, before oversized broadcasts are
materialized.

Interactive `demo` and `verify` commands intentionally remain human-only in
protocol version 1 because their educational routines write multi-step terminal
output. Requesting JSON for either command returns
`unsupported_json_command` before the routine runs, so stdout remains valid
JSON.

## Exit codes

| Code | Meaning |
| ---: | --- |
| 0 | Success |
| 2 | Invalid CLI usage or missing arguments |
| 3 | Input I/O failure |
| 4 | Source parsing failure |
| 5 | Semantic validation or unsupported behavior |
| 6 | Execution or protocol serialization failure |

Consumers should use both the process exit code and diagnostic `code`. Exit
codes describe broad failure classes; diagnostic codes provide stable,
actionable distinctions such as `openqasm_syntax`, `input_io`,
`unsupported_openqasm_feature`, and `unknown_openqasm_gate`.

## Compatibility policy

Within protocol version 1:

* existing field names and meanings remain stable;
* existing diagnostic-code meanings remain stable;
* new result fields, capability values, commands, and diagnostic codes may be
  added;
* consumers must ignore unknown additive fields and codes they do not yet use;
* a breaking field removal, rename, type change, or semantic change requires a
  new `protocol_version`.

Human-readable wording and layout are not part of this protocol and may evolve
without a protocol-version change. JSON diagnostics never contain Rust
backtraces. No IDE-specific behavior is included in Eigenon; plugins consume
the generic subprocess interface.
