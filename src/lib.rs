/*!
tool-call-trace: record and replay tool call traces for LLM agents.

```rust
use tool_call_trace::ToolCallTrace;
use serde_json::json;

let mut trace = ToolCallTrace::new();
trace.record("search", json!({"q": "rust"}), json!({"results": []}), 42);
assert_eq!(trace.len(), 1);
```
*/

use serde_json::Value;

/// A single recorded tool call.
#[derive(Debug, Clone)]
pub struct TraceEntry {
    pub id: usize,
    pub tool_name: String,
    pub args: Value,
    pub result: Value,
    pub duration_ms: u64,
    pub timestamp_ms: u64,
}

/// Records a sequence of tool calls.
pub struct ToolCallTrace {
    entries: Vec<TraceEntry>,
    next_id: usize,
    /// Monotonic clock base (ms since epoch approximation, defaulting to call count * 1000)
    clock_offset: u64,
}

impl ToolCallTrace {
    pub fn new() -> Self {
        Self { entries: Vec::new(), next_id: 0, clock_offset: 0 }
    }

    /// Record a tool call with args, result, and duration.
    pub fn record(&mut self, name: &str, args: Value, result: Value, duration_ms: u64) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let timestamp_ms = self.clock_offset + self.entries.len() as u64 * 1000;
        self.entries.push(TraceEntry { id, tool_name: name.to_string(), args, result, duration_ms, timestamp_ms });
        id
    }

    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    pub fn entries(&self) -> &[TraceEntry] { &self.entries }

    /// Find all entries for a tool name.
    pub fn by_tool(&self, name: &str) -> Vec<&TraceEntry> {
        self.entries.iter().filter(|e| e.tool_name == name).collect()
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
        if self.entries.is_empty() { return None; }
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

    /// Serialize to JSON array.
    pub fn to_json(&self) -> Value {
        Value::Array(self.entries.iter().map(|e| {
            serde_json::json!({
                "id": e.id,
                "tool": e.tool_name,
                "args": e.args,
                "result": e.result,
                "duration_ms": e.duration_ms,
            })
        }).collect())
    }
}

impl Default for ToolCallTrace {
    fn default() -> Self { Self::new() }
}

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
    fn result_preserved() {
        let mut t = ToolCallTrace::new();
        t.record("fn", json!({}), json!({"status": "ok", "data": [1,2,3]}), 1);
        assert_eq!(t.entries()[0].result["status"], "ok");
    }
}
