//! Keeps the record of long work small. Each request to the model repeats
//! nearly all of the one before, so only what differs is written down.

use serde_json::{Value, json};

/// Stands for this many entries that are, at the same places of the same list,
/// as they were in the request before. The app puts them back.
const AS_BEFORE: &str = "as_before";

pub(super) fn since(before: Option<&Value>, now: &Value) -> Value {
    let (Some(Value::Object(before)), Value::Object(fields)) = (before, now) else {
        return now.clone();
    };
    let fields = fields.iter().map(|(name, value)| {
        let value = match (before.get(name), value) {
            (Some(Value::Array(before)), Value::Array(now)) => list_since(before, now),
            _ => value.clone(),
        };
        (name.clone(), value)
    });
    Value::Object(fields.collect())
}

fn list_since(before: &[Value], now: &[Value]) -> Value {
    let mut entries = Vec::new();
    let mut same = 0;
    for (index, entry) in now.iter().enumerate() {
        if before.get(index) == Some(entry) {
            same += 1;
            continue;
        }
        if same > 0 {
            entries.push(json!({ AS_BEFORE: same }));
            same = 0;
        }
        entries.push(entry.clone());
    }
    if same > 0 {
        entries.push(json!({ AS_BEFORE: same }));
    }
    Value::Array(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_differs_is_kept() {
        let first = json!({ "model": "m", "messages": ["a", "b", "c"], "tools": ["t"] });
        assert_eq!(since(None, &first), first);
        let second = json!({ "model": "m", "messages": ["a", "B", "c", "d"], "tools": ["t"] });
        assert_eq!(
            since(Some(&first), &second),
            json!({
                "model": "m",
                "messages": [{ "as_before": 1 }, "B", { "as_before": 1 }, "d"],
                "tools": [{ "as_before": 1 }],
            })
        );
    }
}
