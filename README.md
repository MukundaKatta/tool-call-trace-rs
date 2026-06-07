# tool-call-trace

[![CI](https://github.com/MukundaKatta/tool-call-trace-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/MukundaKatta/tool-call-trace-rs/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/tool-call-trace.svg)](https://crates.io/crates/tool-call-trace)
[![license](https://img.shields.io/crates/l/tool-call-trace.svg)](#license)

Record and replay tool call traces for LLM agents.

When an LLM agent runs, it makes a sequence of tool calls — each with a name,
arguments, a result, and some latency. `tool-call-trace` captures that sequence
and lets you **replay** it later so the same run can be reproduced
deterministically. That makes it easy to:

- write fast, hermetic tests for agent logic without calling real tools or APIs,
- debug a misbehaving run by inspecting exactly what was called and when,
- compute simple statistics (per-tool counts, total/average latency, slowest call),
- persist a run to JSON and restore it in another process.

The crate is intentionally small and has a single dependency (`serde_json`).

## Install

Add it to your `Cargo.toml`:

```toml
[dependencies]
tool-call-trace = "0.1"
serde_json = "1"
```

Or via cargo:

```sh
cargo add tool-call-trace serde_json
```

## Usage

### Recording a run

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();

// record(tool_name, args, result, duration_ms) -> entry id
trace.record("search", json!({"q": "rust"}), json!({"hits": 3}), 42);
trace.record("fetch",  json!({"url": "https://example.com"}), json!({"status": 200}), 120);

assert_eq!(trace.len(), 2);
assert_eq!(trace.total_duration_ms(), 162);
println!("slowest: {}", trace.slowest().unwrap().tool_name); // "fetch"
```

### Persisting and restoring

`to_json` produces a JSON array that round-trips losslessly through `from_json`:

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();
trace.record("search", json!({"q": "rust"}), json!({"hits": 3}), 42);

let saved: serde_json::Value = trace.to_json();
// ... write `saved` to a file, send it over the wire, etc. ...

let restored = ToolCallTrace::from_json(&saved).unwrap();
assert_eq!(restored.len(), 1);
```

### Replaying

A `Replayer` walks the recorded entries in order. Use `next_result` to pull the
canned results, or `expect` to also assert the agent invoked the tool you expect
with the arguments you expect:

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();
trace.record("search", json!({"q": "rust"}), json!({"hits": 3}), 42);
trace.record("fetch",  json!({"url": "https://example.com"}), json!({"status": 200}), 120);

let mut replay = trace.replayer();

// Drive your agent against the trace; for each call it makes, verify + fetch result.
let r1 = replay.expect("search", &json!({"q": "rust"})).unwrap();
assert_eq!(r1["hits"], 3);

let r2 = replay.expect("fetch", &json!({"url": "https://example.com"})).unwrap();
assert_eq!(r2["status"], 200);

assert!(replay.is_finished());
```

If the agent diverges from the recorded run, `expect` returns a
`ReplayMismatch` describing what was expected versus what the trace held.

## API overview

### `ToolCallTrace`

| Method | Description |
| --- | --- |
| `new()` / `default()` | Create an empty trace. |
| `record(name, args, result, duration_ms) -> usize` | Append a call; returns its id. |
| `len()` / `is_empty()` | Size of the trace. |
| `entries() -> &[TraceEntry]` | All entries in record order. |
| `find(id) -> Option<&TraceEntry>` | Look up an entry by id. |
| `by_tool(name) -> Vec<&TraceEntry>` | All entries for a given tool. |
| `total_duration_ms()` / `avg_duration_ms()` | Latency aggregates. |
| `slowest() -> Option<&TraceEntry>` | The longest-running call. |
| `call_counts() -> HashMap<String, usize>` | Calls per tool. |
| `clear()` | Drop all entries and reset ids. |
| `to_json() -> Value` | Serialize to a JSON array. |
| `from_json(&Value) -> Result<Self, TraceError>` | Restore from a JSON array. |
| `replayer() -> Replayer` | Begin replaying the trace. |

### `Replayer`

| Method | Description |
| --- | --- |
| `peek() -> Option<&TraceEntry>` | Next entry without advancing. |
| `next_entry()` / `next_result()` | Advance and return the entry / its result. |
| `expect(name, &args) -> Result<&Value, ReplayMismatch>` | Verify the next call and return its result. |
| `position()` / `remaining()` / `is_finished()` | Cursor state. |
| `reset()` | Rewind to the start. |

`Replayer` also implements `Iterator<Item = &TraceEntry>`.

### Types

- `TraceEntry` — a recorded call: `id`, `tool_name`, `args`, `result`, `duration_ms`, `timestamp_ms`.
- `TraceError` — returned by `from_json` (not an array, entry not an object, missing field).
- `ReplayMismatch` — returned by `Replayer::expect` (exhausted or mismatch).

## Development

```sh
cargo build
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## License

Licensed under the [MIT License](LICENSE).
