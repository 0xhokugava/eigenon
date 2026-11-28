use eigenon::engine::constants::gate_h;
use eigenon::engine::ops::apply_gate_inplace;
use eigenon::engine::utils::{build_full_operator, q0_n};
use eigenon::experiments::memory_scaling::{memory_scaling_csv, memory_scaling_series};
use ndarray::Ix1;
use std::alloc::{GlobalAlloc, Layout, System};
use std::error::Error;
use std::hint::black_box;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs::OpenOptions, io};

struct CountingAllocator;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

fn record_allocation(bytes: usize) {
    let live = LIVE_BYTES.fetch_add(bytes, Ordering::SeqCst) + bytes;
    PEAK_BYTES.fetch_max(live, Ordering::SeqCst);
}

fn record_deallocation(bytes: usize) {
    LIVE_BYTES.fetch_sub(bytes, Ordering::SeqCst);
}

// SAFETY: Every operation delegates to `System` with the original pointer and
// layout. The atomics only observe requested allocation sizes and never access
// or alter allocated memory.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Delegating the allocation request unchanged satisfies the
        // `GlobalAlloc::alloc` contract.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            record_allocation(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        record_deallocation(layout.size());
        // SAFETY: `pointer` and `layout` are forwarded unchanged to the
        // allocator that created the allocation.
        unsafe { System.dealloc(pointer, layout) };
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: The original pointer/layout and requested size are forwarded
        // unchanged to `System`.
        let replacement = unsafe { System.realloc(pointer, layout, new_size) };
        if !replacement.is_null() {
            if new_size >= layout.size() {
                record_allocation(new_size - layout.size());
            } else {
                record_deallocation(layout.size() - new_size);
            }
        }
        replacement
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn measure_peak_increment(workload: impl FnOnce()) -> usize {
    let baseline = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(baseline, Ordering::SeqCst);
    workload();
    PEAK_BYTES.load(Ordering::SeqCst).saturating_sub(baseline)
}

fn observed_dense_requested_payload_peak(n_qubits: usize) -> usize {
    let gate = gate_h();
    measure_peak_increment(|| {
        let state = q0_n(n_qubits);
        let operator = build_full_operator(&gate, &[n_qubits / 2], n_qubits);
        let state = state.into_dimensionality::<Ix1>().unwrap();
        let result = operator.dot(&state);
        black_box(result[0]);
    })
}

fn observed_inplace_requested_payload_peak(n_qubits: usize) -> usize {
    let gate = gate_h();
    measure_peak_increment(|| {
        let mut state = q0_n(n_qubits);
        apply_gate_inplace(&mut state, &gate, n_qubits / 2);
        black_box(state[0]);
    })
}

struct Options {
    maximum_qubits: usize,
    model_csv: Option<PathBuf>,
}

fn parse_options() -> Result<Options, Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let mut maximum = 10;
    let mut model_csv = None;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--max-qubits" => {
                let value = arguments.next().ok_or("--max-qubits requires a value")?;
                maximum = value.parse()?;
            }
            "--model-csv" => {
                let value = arguments.next().ok_or("--model-csv requires a path")?;
                model_csv = Some(PathBuf::from(value));
            }
            _ => return Err(format!("unknown argument `{argument}`").into()),
        }
    }
    if maximum == 0 {
        return Err("--max-qubits must be greater than zero".into());
    }
    // Dense allocation is intentionally bounded. Larger projected sizes use
    // the allocation-free model documented in MEMORY_SCALING.md.
    if maximum > 12 {
        return Err("--max-qubits cannot exceed 12 for the measured dense probe".into());
    }
    Ok(Options {
        maximum_qubits: maximum,
        model_csv,
    })
}

fn write_new_file(path: &Path, contents: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(contents.as_bytes())
}

fn run(options: Options, output: &mut dyn Write) -> Result<(), Box<dyn Error>> {
    if let Some(path) = options.model_csv.as_deref() {
        write_new_file(path, &memory_scaling_csv(&memory_scaling_series(1, 20)?))?;
    }

    let points = memory_scaling_series(1, options.maximum_qubits)?;

    writeln!(
        output,
        "n_qubits,mode,modeled_numeric_buffer_bytes,observed_peak_requested_payload_bytes,additional_requested_payload_bytes"
    )?;
    for point in points {
        let observed_dense = observed_dense_requested_payload_peak(point.n_qubits);
        writeln!(
            output,
            "{},dense,{},{},{}",
            point.n_qubits,
            point.dense_peak_bytes,
            observed_dense,
            observed_dense.saturating_sub(usize::try_from(point.dense_peak_bytes)?),
        )?;

        let observed_inplace = observed_inplace_requested_payload_peak(point.n_qubits);
        // The local gate is created outside the measurement window, so compare
        // the probe with the modeled statevector allocation alone.
        writeln!(
            output,
            "{},matrix_free,{},{},{}",
            point.n_qubits,
            point.statevector_bytes,
            observed_inplace,
            observed_inplace.saturating_sub(usize::try_from(point.statevector_bytes)?),
        )?;
    }

    if let Some(path) = options.model_csv.as_deref() {
        eprintln!("wrote modeled memory scaling to {}", path.display());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_options()?;
    let stdout = io::stdout();
    run(options, &mut stdout.lock())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn existing_model_destination_fails_before_observed_output() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "eigenon-memory-scaling-{}-{nonce}.csv",
            std::process::id()
        ));
        fs::write(&path, "existing model\n").unwrap();

        let mut observed = Vec::new();
        let error = run(
            Options {
                maximum_qubits: 1,
                model_csv: Some(path.clone()),
            },
            &mut observed,
        )
        .unwrap_err();

        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(observed.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "existing model\n");
        fs::remove_file(path).unwrap();
    }
}
