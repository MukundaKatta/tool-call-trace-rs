# tool-call-trace

Record and replay tool call traces for LLM agents.

`tool-call-trace` is a small, dependency-light Rust library for capturing the
sequence of tool calls an LLM agent makes — the tool name, its JSON arguments,
the JSON result, and how long the call took. Once recorded, a trace can be
queried, summarized, and serialized to JSON for inspection, debugging, or
replay.

## Features

- Record tool calls with arguments, results, and per-call duration.
- Sequential, stable IDs for every recorded call.
- Query helpers: look up by ID (`find`), filter by tool name (`by_tool`),
  and count calls per tool (`call_counts`).
- Timing summaries: `total_duration_ms`, `avg_duration_ms`, and `slowest`.
- Serialize the full trace to a JSON array via `to_json`.
- `clear` to reset a trace and reuse it.

## Installation

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
tool-call-trace = "0.1"
serde_json = "1"
```

## Usage

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();

// Record some tool calls: name, args, result, duration in ms.
trace.record("search", json!({ "q": "rust" }), json!({ "results": [] }), 42);
trace.record("fetch",  json!({ "url": "https://example.com" }), json!({ "status": 200 }), 120);

// Inspect the trace.
assert_eq!(trace.len(), 2);
assert_eq!(trace.by_tool("search").len(), 1);

// Timing summaries.
assert_eq!(trace.total_duration_ms(), 162);
println!("avg ms: {:?}", trace.avg_duration_ms());
println!("slowest: {:?}", trace.slowest().map(|e| &e.tool_name));

// Per-tool call counts.
let counts = trace.call_counts();
assert_eq!(counts["search"], 1);

// Serialize to a JSON array.
let json = trace.to_json();
println!("{json}");
```

### API overview

| Method | Description |
| --- | --- |
| `new()` / `default()` | Create an empty trace. |
| `record(name, args, result, duration_ms)` | Record a tool call; returns its ID. |
| `len()` / `is_empty()` | Number of recorded entries. |
| `entries()` | Borrow the recorded entries as a slice. |
| `find(id)` | Look up an entry by ID. |
| `by_tool(name)` | All entries for a given tool name. |
| `call_counts()` | Map of tool name to call count. |
| `total_duration_ms()` | Sum of all call durations. |
| `avg_duration_ms()` | Average call duration (`None` if empty). |
| `slowest()` | The slowest recorded entry (`None` if empty). |
| `to_json()` | Serialize the trace to a `serde_json::Value` array. |
| `clear()` | Remove all entries and reset IDs. |

Each recorded `TraceEntry` exposes `id`, `tool_name`, `args`, `result`,
`duration_ms`, and `timestamp_ms`.

## Tech stack

- **Rust** (2021 edition)
- [`serde_json`](https://crates.io/crates/serde_json) for JSON arguments,
  results, and serialization.

## Building and testing

```sh
cargo build
cargo test
```

## License

Licensed under the MIT License.
