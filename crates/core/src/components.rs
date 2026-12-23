//! Components a reply can carry: a fenced `ui` block with one JSON object per
//! line. They are plain text to the engine, so they stream, save and retry like
//! any other reply; the app draws them.

const OPENING: &str = "```ui";
const CLOSING: &str = "```";

/// One example line each: small models copy examples better than schemas.
pub(crate) const GUIDE: &str = r#"

When something is easier to look at or press than to read, put components in the reply: a fenced code block with the language ui, one complete JSON object per line. These exist, with these fields only:
```ui
{"type":"stats","items":[{"label":"Spent","value":"$320","change":"-12%","trend":"down"}]}
{"type":"table","title":"Plans","columns":["Name","Price"],"rows":[["Basic",5],["Pro",12]]}
{"type":"chart","kind":"bar","title":"Sleep","unit":"h","points":[{"label":"Mon","value":7.5}]}
{"type":"card","title":"Flight","text":"On time","facts":[{"label":"Gate","value":"B4"}]}
{"type":"checklist","title":"To pack","items":[{"text":"Passport","done":false}]}
{"type":"timeline","title":"Saturday","items":[{"time":"10:00","title":"Museum","note":"Buy tickets first"}]}
{"type":"choices","prompt":"Which one?","options":["The first","The second"]}
{"type":"form","title":"Trip","fields":[{"id":"days","label":"Days","kind":"number","min":1,"max":14,"value":3},{"id":"pace","label":"Pace","kind":"select","options":["Slow","Fast"]}],"submit":"Plan it"}
{"type":"timer","title":"Tea","seconds":180}
```
A chart is "bar" or "line". A form field is "text", "number", "select", "date", "toggle" or "range". What the user picks or fills in arrives as their next message.
Use components for figures, comparisons, plans, and questions with a few answers; use plain text for everything else. Write component text in the user's language, use only facts you have, and do not repeat in text what a component shows."#;

/// The reply without its components, for places that want prose.
pub(crate) fn prose(reply: &str) -> String {
    let mut is_inside = false;
    let kept: Vec<&str> = reply
        .lines()
        .filter(|line| {
            let line = line.trim();
            if is_inside {
                is_inside = line != CLOSING;
                return false;
            }
            is_inside = line == OPENING;
            !is_inside
        })
        .collect();
    kept.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_leaves_out_components_and_keeps_other_code() {
        let reply =
            "Here:\n```ui\n{\"type\":\"timer\",\"seconds\":5}\n```\nand\n```rust\nlet a;\n```";
        assert_eq!(prose(reply), "Here:\nand\n```rust\nlet a;\n```");
        assert_eq!(prose("Cut\n```ui\n{\"type\""), "Cut");
        assert_eq!(prose("Only words"), "Only words");
    }

    #[test]
    fn every_example_line_is_valid_json() {
        let lines: Vec<_> = GUIDE.lines().filter(|line| line.starts_with('{')).collect();
        assert_eq!(lines.len(), 9);
        for line in lines {
            serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
    }
}
