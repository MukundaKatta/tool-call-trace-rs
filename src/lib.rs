/*!
`tool-call-trace`: record and replay tool call traces for LLM agents.

This crate provides a small, dependency-light way to capture the tool calls an
agent makes (name, arguments, result, and timing) and to *replay* them later so
the same agent run can be re-executed deterministically — useful for testing,
debugging, and offline evaluation without hitting real tools or APIs.

# Recording

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();
trace.record("search", json!({"q": "rust"}), json!({"results": []}), 42);
assert_eq!(trace.len(), 1);
```

# Replaying

A trace can be serialized to JSON, restored with [`ToolCallTrace::from_json`],
and then consumed call-by-call with a [`Replayer`]:

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();
trace.record("search", json!({"q": "rust"}), json!({"hits": 3}), 42);

// Persist and restore (e.g. across process runs).
let saved = trace.to_json();
let restored = ToolCallTrace::from_json(&saved).unwrap();

// Replay the recorded results in order.
let mut replay = restored.replayer();
let result = replay.next_result().unwrap();
assert_eq!(result["hits"], 3);
assert!(replay.is_finished());
```
*/

use serde_json::Value;

/// A single recorded tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceEntry {
    /// Sequential identifier assigned when the call was recorded (starts at 0).
    pub id: usize,
    /// Name of the tool that was invoked.
    pub tool_name: String,
    /// Arguments passed to the tool.
    pub args: Value,
    /// Result the tool returned.
    pub result: Value,
    /// Wall-clock duration of the call in milliseconds.
    pub duration_ms: u64,
    /// Logical timestamp of the call in milliseconds, relative to the trace start.
    pub timestamp_ms: u64,
}

/// Records a sequence of tool calls.
///
/// Entries are stored in the order they are recorded and each is assigned a
/// monotonically increasing [`TraceEntry::id`].
#[derive(Debug, Clone, Default)]
pub struct ToolCallTrace {
    entries: Vec<TraceEntry>,
    next_id: usize,
    /// Monotonic clock base (ms since epoch approximation, defaulting to call count * 1000)
    clock_offset: u64,
}

impl ToolCallTrace {
    /// Create an empty trace.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
            clock_offset: 0,
        }
    }

    /// Record a tool call with args, result, and duration.
    ///
    /// Returns the [`TraceEntry::id`] assigned to the new entry.
    pub fn record(&mut self, name: &str, args: Value, result: Value, duration_ms: u64) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let timestamp_ms = self.clock_offset + self.entries.len() as u64 * 1000;
        self.entries.push(TraceEntry {
            id,
            tool_name: name.to_string(),
            args,
            result,
            duration_ms,
            timestamp_ms,
        });
        id
    }

    /// Number of recorded entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no calls have been recorded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All recorded entries, in record order.
    pub fn entries(&self) -> &[TraceEntry] {
        &self.entries
    }

    /// Find all entries for a tool name.
    pub fn by_tool(&self, name: &str) -> Vec<&TraceEntry> {
        self.entries
            .iter()
            .filter(|e| e.tool_name == name)
            .collect()
    }

    /// Find entry by id.
    pub fn find(&self, id: usize) -> Option<&TraceEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Total duration across all calls.
    pub fn total_duration_ms(&self) -> u64 {
        self.entries.iter().map(|e| e.duration_ms).sum()
    }

    /// Average duration in ms (None if empty).
    pub fn avg_duration_ms(&self) -> Option<f64> {
        if self.entries.is_empty() {
            return None;
        }
        Some(self.total_duration_ms() as f64 / self.entries.len() as f64)
    }

    /// Slowest entry (None if empty).
    pub fn slowest(&self) -> Option<&TraceEntry> {
        self.entries.iter().max_by_key(|e| e.duration_ms)
    }

    /// Call counts by tool name.
    pub fn call_counts(&self) -> std::collections::HashMap<String, usize> {
        let mut map = std::collections::HashMap::new();
        for e in &self.entries {
            *map.entry(e.tool_name.clone()).or_insert(0) += 1;
        }
        map
    }

    /// Clear all entries.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.next_id = 0;
    }

    /// Serialize to a JSON array.
    ///
    /// The output round-trips through [`ToolCallTrace::from_json`]: every field of
    /// each [`TraceEntry`], including `id`, `timestamp_ms`, and `duration_ms`, is
    /// preserved.
    pub fn to_json(&self) -> Value {
        Value::Array(
            self.entries
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "id": e.id,
                        "tool": e.tool_name,
                        "args": e.args,
                        "result": e.result,
                        "duration_ms": e.duration_ms,
                        "timestamp_ms": e.timestamp_ms,
                    })
                })
                .collect(),
        )
    }

    /// Reconstruct a trace from the JSON array produced by [`ToolCallTrace::to_json`].
    ///
    /// Returns [`TraceError`] if the value is not a JSON array or if any entry is
    /// missing a required field (`tool`, `args`, `result`). The `id`,
    /// `duration_ms`, and `timestamp_ms` fields are optional: when absent they are
    /// derived from the entry's position, mirroring the values [`record`] would
    /// have assigned.
    ///
    /// [`record`]: ToolCallTrace::record
    pub fn from_json(value: &Value) -> Result<Self, TraceError> {
        let array = value.as_array().ok_or(TraceError::NotAnArray)?;
        let mut trace = ToolCallTrace::new();
        for (idx, item) in array.iter().enumerate() {
            let obj = item.as_object().ok_or(TraceError::EntryNotAnObject(idx))?;
            let tool_name = obj
                .get("tool")
                .and_then(Value::as_str)
                .ok_or(TraceError::MissingField {
                    index: idx,
                    field: "tool",
                })?
                .to_string();
            let args = obj
                .get("args")
                .ok_or(TraceError::MissingField {
                    index: idx,
                    field: "args",
                })?
                .clone();
            let result = obj
                .get("result")
                .ok_or(TraceError::MissingField {
                    index: idx,
                    field: "result",
                })?
                .clone();
            let id = obj
                .get("id")
                .and_then(Value::as_u64)
                .map_or(idx, |v| v as usize);
            let duration_ms = obj.get("duration_ms").and_then(Value::as_u64).unwrap_or(0);
            let timestamp_ms = obj
                .get("timestamp_ms")
                .and_then(Value::as_u64)
                .unwrap_or(idx as u64 * 1000);
            trace.entries.push(TraceEntry {
                id,
                tool_name,
                args,
                result,
                duration_ms,
                timestamp_ms,
            });
        }
        // Continue id assignment after the highest restored id so newly recorded
        // calls do not collide with restored ones.
        trace.next_id = trace.entries.iter().map(|e| e.id + 1).max().unwrap_or(0);
        Ok(trace)
    }

    /// Create a [`Replayer`] that yields the recorded results in order.
    ///
    /// This is the core of the "replay" half of the crate: instead of calling a
    /// real tool, an agent under test can pull the next recorded result and verify
    /// it requested the expected tool with the expected arguments.
    pub fn replayer(&self) -> Replayer<'_> {
        Replayer {
            trace: self,
            cursor: 0,
        }
    }
}

/// Errors returned when reconstructing a trace from JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceError {
    /// The top-level JSON value was not an array.
    NotAnArray,
    /// The entry at the given index was not a JSON object.
    EntryNotAnObject(usize),
    /// A required field was missing from the entry at the given index.
    MissingField {
        /// Index of the offending entry within the array.
        index: usize,
        /// Name of the field that was missing.
        field: &'static str,
    },
}

impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TraceError::NotAnArray => write!(f, "expected a JSON array of trace entries"),
            TraceError::EntryNotAnObject(i) => write!(f, "trace entry {i} is not a JSON object"),
            TraceError::MissingField { index, field } => {
                write!(f, "trace entry {index} is missing required field `{field}`")
            }
        }
    }
}

impl std::error::Error for TraceError {}

/// Replays recorded tool calls in order.
///
/// Created via [`ToolCallTrace::replayer`]. A replayer borrows the trace and
/// walks its entries with an internal cursor; it does not mutate the trace.
#[derive(Debug)]
pub struct Replayer<'a> {
    trace: &'a ToolCallTrace,
    cursor: usize,
}

impl<'a> Replayer<'a> {
    /// Peek at the next entry without advancing the cursor.
    pub fn peek(&self) -> Option<&'a TraceEntry> {
        self.trace.entries.get(self.cursor)
    }

    /// Advance to and return the next recorded entry, or `None` when exhausted.
    pub fn next_entry(&mut self) -> Option<&'a TraceEntry> {
        let entry = self.trace.entries.get(self.cursor);
        if entry.is_some() {
            self.cursor += 1;
        }
        entry
    }

    /// Advance and return the next recorded *result*, or `None` when exhausted.
    pub fn next_result(&mut self) -> Option<&'a Value> {
        self.next_entry().map(|e| &e.result)
    }

    /// Advance and return the next result, verifying that the next recorded call
    /// matches the expected tool name and arguments.
    ///
    /// Returns [`ReplayMismatch`] if the trace is exhausted or if the next call
    /// does not match. This is the typical entry point when driving an agent
    /// against a recorded trace: it both supplies the canned result and asserts
    /// the agent behaved as it did during recording.
    pub fn expect(&mut self, tool_name: &str, args: &Value) -> Result<&'a Value, ReplayMismatch> {
        match self.peek() {
            None => Err(ReplayMismatch::Exhausted {
                expected_tool: tool_name.to_string(),
            }),
            Some(entry) if entry.tool_name == tool_name && &entry.args == args => {
                Ok(self.next_result().expect("peeked entry exists"))
            }
            Some(entry) => Err(ReplayMismatch::Mismatch {
                index: self.cursor,
                expected_tool: tool_name.to_string(),
                actual_tool: entry.tool_name.clone(),
            }),
        }
    }

    /// Number of entries already consumed.
    pub fn position(&self) -> usize {
        self.cursor
    }

    /// Number of entries remaining to be replayed.
    pub fn remaining(&self) -> usize {
        self.trace.entries.len().saturating_sub(self.cursor)
    }

    /// Returns `true` once every recorded entry has been replayed.
    pub fn is_finished(&self) -> bool {
        self.cursor >= self.trace.entries.len()
    }

    /// Rewind the cursor back to the start of the trace.
    pub fn reset(&mut self) {
        self.cursor = 0;
    }
}

impl<'a> Iterator for Replayer<'a> {
    type Item = &'a TraceEntry;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_entry()
    }
}

/// Error returned by [`Replayer::expect`] when replay does not match the trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayMismatch {
    /// The trace had no more entries when a call was expected.
    Exhausted {
        /// Tool the caller expected to invoke.
        expected_tool: String,
    },
    /// The next recorded call differed from what the caller expected.
    Mismatch {
        /// Position of the mismatched entry.
        index: usize,
        /// Tool the caller expected to invoke.
        expected_tool: String,
        /// Tool that was actually recorded at this position.
        actual_tool: String,
    },
}

impl std::fmt::Display for ReplayMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReplayMismatch::Exhausted { expected_tool } => write!(
                f,
                "replay exhausted: expected a call to `{expected_tool}` but no entries remain"
            ),
            ReplayMismatch::Mismatch {
                index,
                expected_tool,
                actual_tool,
            } => write!(
                f,
                "replay mismatch at entry {index}: expected call to `{expected_tool}`, recorded `{actual_tool}`"
            ),
        }
    }
}

impl std::error::Error for ReplayMismatch {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn record_and_len() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({}), json!({}), 10);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn is_empty_initially() {
        assert!(ToolCallTrace::new().is_empty());
    }

    #[test]
    fn ids_are_sequential() {
        let mut t = ToolCallTrace::new();
        let id1 = t.record("a", json!({}), json!({}), 1);
        let id2 = t.record("b", json!({}), json!({}), 1);
        assert_eq!(id1, 0);
        assert_eq!(id2, 1);
    }

    #[test]
    fn find_by_id() {
        let mut t = ToolCallTrace::new();
        let id = t.record("fetch", json!({"url": "x"}), json!({}), 50);
        let e = t.find(id).unwrap();
        assert_eq!(e.tool_name, "fetch");
        assert_eq!(e.args["url"], "x");
    }

    #[test]
    fn by_tool_filter() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({}), json!({}), 10);
        t.record("fetch", json!({}), json!({}), 20);
        t.record("search", json!({}), json!({}), 15);
        assert_eq!(t.by_tool("search").len(), 2);
        assert_eq!(t.by_tool("fetch").len(), 1);
    }

    #[test]
    fn total_duration() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 10);
        t.record("b", json!({}), json!({}), 30);
        assert_eq!(t.total_duration_ms(), 40);
    }

    #[test]
    fn avg_duration() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 10);
        t.record("b", json!({}), json!({}), 30);
        assert!((t.avg_duration_ms().unwrap() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn avg_duration_empty() {
        assert!(ToolCallTrace::new().avg_duration_ms().is_none());
    }

    #[test]
    fn slowest_entry() {
        let mut t = ToolCallTrace::new();
        t.record("fast", json!({}), json!({}), 5);
        t.record("slow", json!({}), json!({}), 100);
        assert_eq!(t.slowest().unwrap().tool_name, "slow");
    }

    #[test]
    fn call_counts() {
        let mut t = ToolCallTrace::new();
        t.record("x", json!({}), json!({}), 1);
        t.record("x", json!({}), json!({}), 1);
        t.record("y", json!({}), json!({}), 1);
        let counts = t.call_counts();
        assert_eq!(counts["x"], 2);
        assert_eq!(counts["y"], 1);
    }

    #[test]
    fn clear_resets() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        t.clear();
        assert!(t.is_empty());
        let id = t.record("b", json!({}), json!({}), 1);
        assert_eq!(id, 0);
    }

    #[test]
    fn to_json_format() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({"q": "hello"}), json!({"hits": 3}), 25);
        let j = t.to_json();
        assert_eq!(j[0]["tool"], "search");
        assert_eq!(j[0]["duration_ms"], 25);
    }

    #[test]
    fn to_json_includes_id_and_timestamp() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        t.record("b", json!({}), json!({}), 1);
        let j = t.to_json();
        assert_eq!(j[1]["id"], 1);
        assert_eq!(j[1]["timestamp_ms"], 1000);
    }

    #[test]
    fn result_preserved() {
        let mut t = ToolCallTrace::new();
        t.record("fn", json!({}), json!({"status": "ok", "data": [1,2,3]}), 1);
        assert_eq!(t.entries()[0].result["status"], "ok");
    }

    #[test]
    fn round_trip_through_json() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({"q": "rust"}), json!({"hits": 3}), 42);
        t.record("fetch", json!({"url": "x"}), json!({"body": "ok"}), 7);
        let restored = ToolCallTrace::from_json(&t.to_json()).unwrap();
        assert_eq!(restored.entries(), t.entries());
    }

    #[test]
    fn from_json_rejects_non_array() {
        let err = ToolCallTrace::from_json(&json!({"not": "array"})).unwrap_err();
        assert_eq!(err, TraceError::NotAnArray);
    }

    #[test]
    fn from_json_reports_missing_field() {
        let bad = json!([{"tool": "search", "args": {}}]); // no "result"
        let err = ToolCallTrace::from_json(&bad).unwrap_err();
        assert_eq!(
            err,
            TraceError::MissingField {
                index: 0,
                field: "result"
            }
        );
    }

    #[test]
    fn from_json_fills_optional_fields() {
        // Minimal entries without id/duration/timestamp should still load.
        let minimal = json!([
            {"tool": "a", "args": {}, "result": 1},
            {"tool": "b", "args": {}, "result": 2}
        ]);
        let t = ToolCallTrace::from_json(&minimal).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t.entries()[1].id, 1);
        assert_eq!(t.entries()[1].timestamp_ms, 1000);
    }

    #[test]
    fn record_after_restore_does_not_collide() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        let mut restored = ToolCallTrace::from_json(&t.to_json()).unwrap();
        let new_id = restored.record("b", json!({}), json!({}), 1);
        assert_eq!(new_id, 1);
        assert!(restored.find(0).is_some());
        assert!(restored.find(1).is_some());
    }

    #[test]
    fn replayer_yields_results_in_order() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!(1), 1);
        t.record("b", json!({}), json!(2), 1);
        let mut r = t.replayer();
        assert_eq!(r.next_result().unwrap(), &json!(1));
        assert_eq!(r.next_result().unwrap(), &json!(2));
        assert!(r.next_result().is_none());
        assert!(r.is_finished());
    }

    #[test]
    fn replayer_position_and_remaining() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        t.record("b", json!({}), json!({}), 1);
        let mut r = t.replayer();
        assert_eq!(r.remaining(), 2);
        assert_eq!(r.position(), 0);
        r.next_entry();
        assert_eq!(r.remaining(), 1);
        assert_eq!(r.position(), 1);
    }

    #[test]
    fn replayer_peek_does_not_advance() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        let r = t.replayer();
        assert_eq!(r.peek().unwrap().tool_name, "a");
        assert_eq!(r.peek().unwrap().tool_name, "a");
        assert_eq!(r.position(), 0);
    }

    #[test]
    fn replayer_reset() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        let mut r = t.replayer();
        r.next_entry();
        assert!(r.is_finished());
        r.reset();
        assert!(!r.is_finished());
        assert_eq!(r.position(), 0);
    }

    #[test]
    fn replayer_implements_iterator() {
        let mut t = ToolCallTrace::new();
        t.record("a", json!({}), json!({}), 1);
        t.record("b", json!({}), json!({}), 1);
        let names: Vec<&str> = t.replayer().map(|e| e.tool_name.as_str()).collect();
        assert_eq!(names, vec!["a", "b"]);
    }

    #[test]
    fn expect_matches_and_returns_result() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({"q": "rust"}), json!({"hits": 3}), 1);
        let mut r = t.replayer();
        let res = r.expect("search", &json!({"q": "rust"})).unwrap();
        assert_eq!(res, &json!({"hits": 3}));
        assert!(r.is_finished());
    }

    #[test]
    fn expect_reports_tool_mismatch() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({}), json!({}), 1);
        let mut r = t.replayer();
        let err = r.expect("fetch", &json!({})).unwrap_err();
        assert_eq!(
            err,
            ReplayMismatch::Mismatch {
                index: 0,
                expected_tool: "fetch".to_string(),
                actual_tool: "search".to_string(),
            }
        );
        // A failed expect must not consume the entry.
        assert_eq!(r.position(), 0);
    }

    #[test]
    fn expect_reports_args_mismatch() {
        let mut t = ToolCallTrace::new();
        t.record("search", json!({"q": "rust"}), json!({}), 1);
        let mut r = t.replayer();
        let err = r.expect("search", &json!({"q": "go"})).unwrap_err();
        assert!(matches!(err, ReplayMismatch::Mismatch { .. }));
    }

    #[test]
    fn expect_reports_exhaustion() {
        let t = ToolCallTrace::new();
        let mut r = t.replayer();
        let err = r.expect("search", &json!({})).unwrap_err();
        assert_eq!(
            err,
            ReplayMismatch::Exhausted {
                expected_tool: "search".to_string()
            }
        );
    }

    #[test]
    fn errors_display_messages() {
        assert!(TraceError::NotAnArray.to_string().contains("array"));
        assert!(ReplayMismatch::Exhausted {
            expected_tool: "x".into()
        }
        .to_string()
        .contains("exhausted"));
    }
}
