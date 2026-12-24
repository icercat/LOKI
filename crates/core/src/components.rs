//! Components a reply can carry: a fenced `ui` block with one JSON object per
//! line. They are plain text to the engine, so they stream, save and retry like
//! any other reply; the app draws them.

use serde_json::Value;

/// The guides may take one part in this many of the context.
const GUIDE_SHARE: usize = 7;

/// JSON broken over several lines is dropped, not taken for words.
const LEFTOVER: [char; 4] = ['[', ']', '}', '"'];

/// What a reader sees of a component, in reading order.
const SHOWN: &[&str] = &[
    "title", "place", "to", "subject", "name", "prompt", "url", "source", "date", "end", "time",
    "mode", "from", "start", "label", "caption", "value", "max", "low", "high", "sky", "change",
    "unit", "price", "text", "note", "answer", "why", "good", "bad", "hex", "columns", "rows",
    "items", "points", "facts", "options", "fields", "days", "legs",
];

/// One example line each: small models copy examples better than schemas.
const BASICS: &str = r#"

When something is easier to look at or press than to read, put components in the reply: a fenced code block with the language ui, one complete JSON object per line. These exist, with these fields only:
```ui
{"type":"stats","items":[{"label":"Spent","value":"$320","change":"-12%","trend":"down","points":[410,364,320]}]}
{"type":"table","title":"Plans","columns":["Name","Price"],"rows":[["Basic",5],["Pro",12]]}
{"type":"chart","kind":"bar","title":"Sleep","unit":"h","points":[{"label":"Mon","value":7.5}]}
{"type":"card","title":"Flight","text":"On time","facts":[{"label":"Gate","value":"B4"}]}
{"type":"checklist","title":"To pack","items":[{"text":"Passport","done":false}]}
{"type":"timeline","title":"Saturday","items":[{"time":"10:00","title":"Museum","note":"Buy tickets first"}]}
{"type":"choices","prompt":"Which one?","options":["The first","The second"]}
{"type":"form","title":"Trip","fields":[{"id":"days","label":"Days","kind":"number","min":1,"max":14,"value":3},{"id":"pace","label":"Pace","kind":"select","options":["Slow","Fast"]}],"submit":"Plan it"}
{"type":"timer","title":"Tea","seconds":180}
```
A chart is "bar" or "line", or "share" for the parts of a whole. A form field is "text", "number", "select", "date", "toggle" or "range". What the user picks or fills in arrives as their next message.
Use components for figures, comparisons, plans, and questions with a few answers; use plain text for everything else. Write component text in the user's language, use only facts you have, and do not repeat in text what a component shows."#;

/// For models with the room to pick from more.
const MORE: &str = r##"

These components exist too:
```ui
{"type":"photos","title":"Kyoto","items":[{"src":"web:1a2b3c4d5e6f","caption":"The bamboo grove"}]}
{"type":"compare","title":"Hotels","items":[{"name":"Old town house","price":"$140","text":"per night","src":"web:1a2b3c4d5e6f","good":["Near the station"],"bad":["Steep stairs"],"pick":true}]}
{"type":"results","items":[{"title":"Kyoto in autumn","url":"https://example.com/kyoto","date":"2026-11","text":"The hours with the fewest people."},{"title":"Trip.md","source":"Documents"}]}
{"type":"steps","title":"Soft eggs","items":[{"title":"Boil them","text":"Straight from the fridge.","seconds":390}]}
{"type":"draft","to":"Ms Lin","subject":"Friday","text":"Hello,\n\nI will be away on Friday.","options":["Shorter","Warmer"]}
{"type":"weather","place":"Kyoto","now":14,"sky":"partly","text":"Cool after sunset","days":[{"label":"Fri","low":7,"high":16,"sky":"rain","rain":80}]}
{"type":"progress","title":"Goals","items":[{"label":"Books","value":14,"max":24,"unit":"books"}]}
{"type":"route","title":"To the temple","legs":[{"mode":"train","name":"Line 2","from":"Station","to":"Old town","start":"07:40","end":"07:56"}]}
{"type":"calendar","month":"2027-03","days":[{"date":"2027-03-12","end":"2027-03-14","label":"Parents visit"}],"pick":true}
{"type":"quiz","title":"Capitals","items":[{"prompt":"Capital of Australia?","options":["Sydney","Canberra"],"answer":"Canberra","why":"It was built to be the capital."}]}
{"type":"colors","title":"Lantern street","items":[{"name":"Lantern","hex":"#f2b84b"}]}
```
A src is an id that read_web_page listed, copied exactly, or the full path of a picture file in an open folder; never a web address, and never one you made up. Leave out photos and src when you have none.
A sky is "sun", "partly", "cloud", "rain", "storm", "snow" or "fog". A mode is "walk", "train", "bus", "flight", "car", "boat" or "bike". Use results for pages, files or notes you found, with only addresses you were given. In compare, set pick on the one you would take. In calendar, set pick to let the user choose a free day. A draft is what the user will send as their own words; options are changes they may want."##;

/// As much of the guide as is worth its place: a small context is better spent
/// on the conversation.
pub(crate) fn guide_for(budget_tokens: u32) -> String {
    let fits = |guide: &str| guide.len().div_ceil(3) * GUIDE_SHARE <= budget_tokens as usize;
    let whole = [BASICS, MORE].concat();
    match () {
        () if fits(&whole) => whole,
        () if fits(BASICS) => BASICS.into(),
        () => String::new(),
    }
}

/// Words of one component, in the order they are shown: enough to find the
/// exchange again and to know what it said.
fn words(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) if !text.trim().is_empty() => found.push(text.trim().to_owned()),
        Value::Number(number) => found.push(number.to_string()),
        Value::Array(items) => items.iter().for_each(|item| words(item, found)),
        Value::Object(fields) => {
            for name in SHOWN {
                if let Some(value) = fields.get(*name) {
                    words(value, found);
                }
            }
        }
        _ => {}
    }
}

fn is_opening(line: &str) -> bool {
    let info = line.trim_start_matches(['`', '~']);
    line.len() - info.len() >= 3
        && info
            .split_whitespace()
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("ui"))
}

/// The reply as prose, each component told in its own words.
pub(crate) fn prose(reply: &str) -> String {
    let mut is_inside = false;
    let mut kept = Vec::new();
    let mut lines = reply.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if !is_inside {
            is_inside = is_opening(trimmed);
            if !is_inside {
                kept.push(line.to_owned());
            }
        } else if trimmed.starts_with('{') {
            // Some models close the fence on the same line; half a line is skipped.
            let json = trimmed.trim_end_matches(['`', '~']);
            is_inside = json.len() == trimmed.len();
            if let Ok(component) = serde_json::from_str::<Value>(json) {
                let mut found = Vec::new();
                words(&component, &mut found);
                kept.push(found.join(", "));
            }
        } else if !trimmed.is_empty() && !trimmed.starts_with(LEFTOVER) {
            let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
            // A stray remark with more components after it does not end the block.
            let goes_on = lines
                .clone()
                .find(|later| !later.trim().is_empty())
                .is_some_and(|later| later.trim().starts_with('{'));
            is_inside = !is_fence && goes_on;
            // Without a closing fence, this is already the next sentence.
            if !is_fence && !goes_on {
                kept.push(line.to_owned());
            }
        }
    }
    kept.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_are_remembered_by_their_words() {
        let reply = "Here:\n```ui\n{\"type\":\"timeline\",\"title\":\"Saturday\",\"items\":[{\"time\":\"10:00\",\"title\":\"Museum\"}]}\n{\"type\":\"timer\",\"sec\n```\nand\n```rust\nlet a;\n```";
        // A time comes after its title: both are found, which is what matters.
        assert_eq!(
            prose(reply),
            "Here:\nSaturday, Museum, 10:00\nand\n```rust\nlet a;\n```"
        );
        assert_eq!(prose("Only words"), "Only words");
        assert_eq!(prose("Cut\n```ui\n{\"type\""), "Cut");
    }

    #[test]
    fn a_sloppy_fence_does_not_swallow_what_follows() {
        let card = r#"{"type":"card","title":"A"}"#;
        for reply in [
            format!("```UI json\n{card}\n````\nafter"),
            format!("~~~ui\n{card}\n~~~\nafter"),
            format!("```ui\n{card}```\nafter"),
            format!("```ui\n{card}\nafter"),
            format!("```ui\nstray\n{card}\n```\nafter"),
        ] {
            assert_eq!(prose(&reply), "A\nafter", "{reply}");
        }
    }

    #[test]
    fn every_example_line_is_valid_json() {
        let whole = guide_for(u32::MAX);
        let lines: Vec<_> = whole.lines().filter(|line| line.starts_with('{')).collect();
        assert_eq!(lines.len(), 20);
        for line in lines {
            serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
    }

    #[test]
    fn a_small_context_gets_a_shorter_guide_or_none() {
        // What is left of a context of 4, 8 and 16 thousand tokens.
        let lengths = [3_000, 7_000, 14_000].map(|budget| guide_for(budget).len());
        assert_eq!(lengths, [0, BASICS.len(), BASICS.len() + MORE.len()]);
    }

    #[test]
    fn a_picture_is_remembered_by_its_caption() {
        let reply = "```ui\n{\"type\":\"photos\",\"items\":[{\"src\":\"web:1a2b3c4d5e6f\",\"caption\":\"The river\"}]}\n```";
        assert_eq!(prose(reply), "The river");
    }
}
