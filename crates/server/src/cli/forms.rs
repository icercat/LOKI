//! What changes in a table of the config file when somebody picks another
//! service, by the same rules as the forms of the app.

use toml::{Table, Value};

/// What happens to the variable that names the key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Without,
    /// As it is, if the address stays. A key never follows to another one.
    AsBefore,
    In(&'static str),
}

pub struct Service<'a> {
    pub kind: &'a str,
    pub base_url: Option<&'a str>,
    pub model: Option<&'a str>,
    pub key: Key,
}

impl Service<'_> {
    /// One that has nothing to fill in.
    pub fn plain(kind: &str) -> Service<'_> {
        Service {
            kind,
            base_url: None,
            model: None,
            key: Key::AsBefore,
        }
    }
}

const KEY: &str = "api_key_env";

pub fn text<'a>(table: &'a Table, name: &str) -> &'a str {
    table.get(name).and_then(Value::as_str).unwrap_or_default()
}

pub fn same_address(one: &str, other: &str) -> bool {
    one.trim_end_matches('/') == other.trim_end_matches('/')
}

/// Fine tuning written by hand stays as long as the service does. Fields in
/// `own` have nothing to do with the service and always stay.
pub fn changed(table: &Table, service: &Service, own: &[&str]) -> Table {
    let stays_there = same_address(
        text(table, "base_url"),
        service.base_url.unwrap_or_default(),
    );
    let is_same = stays_there && text(table, "kind") == service.kind;
    // It belongs to the address, whatever is spoken there.
    let keeps_key = stays_there && service.base_url.is_some();
    let mut next: Table = table
        .iter()
        .filter(|(name, _)| is_same || own.contains(&name.as_str()) || (keeps_key && *name == KEY))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let fields = [
        ("kind", Some(service.kind)),
        ("base_url", service.base_url),
        ("model", service.model),
    ];
    for (name, value) in fields {
        if let Some(value) = value {
            next.insert(name.into(), value.into());
        }
    }
    match service.key {
        Key::Without => drop(next.remove(KEY)),
        Key::AsBefore => {}
        Key::In(name) => drop(next.insert(KEY.into(), name.into())),
    }
    next
}

/// Memories found by one model cannot be tuned like those found by another.
pub fn without_tuning(table: &Table, model: &str, own: &[&str]) -> Table {
    if text(table, "model") == model {
        return table.clone();
    }
    let stays = |name: &str| own.contains(&name) || ["kind", "base_url", KEY].contains(&name);
    table
        .iter()
        .filter(|(name, _)| stays(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        toml::from_str(
            "kind = \"openai_compatible\"\nbase_url = \"http://x/v1\"\nmodel = \"a\"\n\
             min_score = 0.4\nrecall = 3\napi_key_env = \"MINE\"",
        )
        .unwrap()
    }

    fn at<'a>(base_url: &'a str, key: Key) -> Service<'a> {
        Service {
            kind: "openai_compatible",
            base_url: Some(base_url),
            model: Some("b"),
            key,
        }
    }

    #[test]
    fn tuning_stays_with_its_service() {
        let next = changed(&table(), &at("http://x/v1/", Key::AsBefore), &[]);
        assert_eq!(text(&next, "model"), "b");
        assert!(next.contains_key("min_score"));
        let next = changed(&table(), &at("http://y/v1", Key::AsBefore), &["recall"]);
        assert!(!next.contains_key("min_score") && next.contains_key("recall"));
        assert_eq!(changed(&table(), &Service::plain("off"), &[]).len(), 1);
    }

    #[test]
    fn a_key_never_follows_to_another_address() {
        let key = |service: &Service| text(&changed(&table(), service, &[]), KEY).to_owned();
        assert_eq!(key(&at("http://x/v1", Key::AsBefore)), "MINE");
        assert_eq!(key(&at("http://x/v1", Key::Without)), "");
        let other_dialect = Service {
            kind: "anthropic_compatible",
            ..at("http://x/v1", Key::AsBefore)
        };
        assert_eq!(key(&other_dialect), "MINE");
        assert!(!changed(&table(), &other_dialect, &[]).contains_key("min_score"));
        assert_eq!(key(&at("http://y/v1", Key::AsBefore)), "");
        assert_eq!(key(&at("http://y/v1", Key::In("NEW"))), "NEW");
    }

    #[test]
    fn another_model_is_not_tuned_like_the_last() {
        assert_eq!(without_tuning(&table(), "a", &["recall"]), table());
        let next = without_tuning(&table(), "b", &["recall"]);
        assert!(!next.contains_key("min_score") && next.contains_key("recall"));
        assert_eq!(text(&next, KEY), "MINE");
    }
}
