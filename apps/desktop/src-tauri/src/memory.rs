//! The memory form, translated to and from the host's `[memory]` table.

use serde::{Deserialize, Serialize};
use toml::{Table, Value};

const LEXICAL: &str = "lexical";
const SERVICE: &str = "openai_compatible";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySettings {
    pub kind: String,
    pub base_url: String,
    pub model: String,
}

fn text(table: &Table, name: &str) -> String {
    let value = table.get(name).and_then(Value::as_str);
    value.unwrap_or_default().to_owned()
}

pub fn describe(table: &Table) -> MemorySettings {
    let kind = text(table, "kind");
    MemorySettings {
        kind: if kind.is_empty() {
            LEXICAL.into()
        } else {
            kind
        },
        base_url: text(table, "base_url"),
        model: text(table, "model"),
    }
}

/// Fine tuning written by hand survives as long as the service and model do.
pub fn changed(table: &Table, change: &MemorySettings) -> Table {
    let mut next = if describe(table) == *change {
        table.clone()
    } else {
        table
            .iter()
            .filter(|(name, _)| *name == "recall")
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    };
    next.insert("kind".into(), change.kind.as_str().into());
    if change.kind == SERVICE {
        next.insert("base_url".into(), change.base_url.as_str().into());
        next.insert("model".into(), change.model.as_str().into());
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuning_stays_with_its_model_and_the_amount_always_stays() {
        let table: Table = toml::from_str(
            "kind = \"openai_compatible\"\nbase_url = \"http://x/v1\"\nmodel = \"a\"\n\
             min_score = 0.4\nrecall = 3",
        )
        .unwrap();
        let same = describe(&table);
        assert_eq!(changed(&table, &same), table);
        let other = MemorySettings {
            model: "b".into(),
            ..same
        };
        let next = changed(&table, &other);
        assert!(!next.contains_key("min_score") && next.contains_key("recall"));
        assert_eq!(describe(&Table::new()).kind, "lexical");
    }
}
