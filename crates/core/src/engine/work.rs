//! What a turn has gathered on its way, kept small enough for the model to
//! read. Long work goes on for as long as it gets somewhere.

use std::sync::Arc;

use serde_json::Value;

use crate::slots::{MAX_RESULT_CHARS, ModelMessage, Role, ToolCall};

/// Stops a model that never comes to an end.
const MAX_ROUNDS: u32 = 50;
/// The same call this often in a row is not made again.
const MAX_SAME: u32 = 3;
/// And after this often, there are no more tools.
const MAX_STUCK: u32 = 6;
/// Rounds the model still sees in full, however little room there is.
const FRESH_ROUNDS: usize = 2;
/// What stays of an older result when room is needed.
const KEPT_CHARS: usize = 240;
const SHORTENED: &str = "\n[shortened to save room; use the tool again if you need the rest]";
/// With less than this, another result would not be worth reading.
const LEAST_ROOM: usize = 900;
/// Names, roles and the like around each message.
const AROUND: usize = 30;

/// Room is counted in thirds of a token: one for each ASCII character, and six
/// for any other, which is more than models take.
const PER_TOKEN: usize = 3;

fn size_of(char: char) -> usize {
    if char.is_ascii() { 1 } else { 6 }
}

fn size(text: &str) -> usize {
    text.chars().map(size_of).sum()
}

fn size_of_message(message: &ModelMessage) -> usize {
    let calls: usize = message
        .tool_calls
        .iter()
        .map(|call| AROUND + size(&call.name) + size(&call.arguments))
        .sum();
    let original = message
        .original
        .as_ref()
        .map_or(0, |original| size(&original.to_string()));
    AROUND + size(&message.content) + calls + original
}

/// As much of a text as fits.
fn fit(text: &str, room: usize) -> String {
    let mut used = 0;
    let end = text
        .char_indices()
        .take(MAX_RESULT_CHARS)
        .take_while(|(_, char)| {
            used += size_of(*char);
            used <= room
        })
        .last()
        .map_or(0, |(index, char)| index + char.len_utf8());
    if end == text.len() {
        return text.to_owned();
    }
    format!("{}\n[cut here]", &text[..end])
}

fn start_of(text: &str) -> Option<String> {
    let (end, _) = text.char_indices().nth(KEPT_CHARS)?;
    (text.len() > end + SHORTENED.len()).then(|| format!("{}{SHORTENED}", &text[..end]))
}

/// Shortens the long texts in a call, such as a whole file, so that what is
/// left is still JSON.
fn shorten_arguments(arguments: &str) -> Option<String> {
    fn shorten(value: &mut Value) {
        match value {
            Value::String(text) => {
                if let Some(short) = start_of(text) {
                    *text = short;
                }
            }
            Value::Array(items) => items.iter_mut().for_each(shorten),
            Value::Object(fields) => fields.values_mut().for_each(shorten),
            _ => {}
        }
    }
    if arguments.len() <= KEPT_CHARS + SHORTENED.len() {
        return None;
    }
    let mut value = serde_json::from_str(arguments).ok()?;
    shorten(&mut value);
    let short = value.to_string();
    (short.len() < arguments.len()).then_some(short)
}

#[derive(Clone)]
pub(super) struct Work {
    messages: Vec<ModelMessage>,
    /// The prefix of the system message when this work began.
    base: Arc<str>,
    /// Where the work begins; what lies before is the conversation.
    begin: usize,
    /// How much the work may take, and how much it takes. A long call can take
    /// more than there is until older ones are shortened.
    limit: usize,
    used: usize,
    rounds: u32,
    last_call: Option<(String, String)>,
    same: u32,
}

impl Work {
    pub fn new(messages: Vec<ModelMessage>, room_tokens: u32, base: Arc<str>) -> Self {
        Self {
            begin: messages.len(),
            messages,
            base,
            limit: room_tokens as usize * PER_TOKEN,
            used: 0,
            rounds: 0,
            last_call: None,
            same: 0,
        }
    }

    pub fn messages(&self) -> &[ModelMessage] {
        &self.messages
    }

    pub fn room_tokens(&self) -> u32 {
        u32::try_from(self.room() / PER_TOKEN).unwrap_or(u32::MAX)
    }

    fn room(&self) -> usize {
        self.limit.saturating_sub(self.used)
    }

    /// Whether it is time to answer with what there is.
    pub fn is_over(&self) -> bool {
        self.rounds >= MAX_ROUNDS || self.same >= MAX_STUCK || self.room() < LEAST_ROOM
    }

    pub fn asked(&mut self, said: &str, calls: &[ToolCall], original: Option<Value>) {
        self.rounds += 1;
        self.push(ModelMessage {
            tool_calls: calls.to_vec(),
            original,
            ..ModelMessage::new(Role::Assistant, said)
        });
        self.make_room(LEAST_ROOM);
    }

    /// Whether the model keeps doing the very same thing.
    pub fn is_stuck_on(&mut self, call: &ToolCall) -> bool {
        let this = (call.name.clone(), call.arguments.clone());
        if self.last_call.as_ref() == Some(&this) {
            self.same += 1;
        } else {
            self.last_call = Some(this);
            self.same = 1;
        }
        self.same > MAX_SAME
    }

    /// The results of one message, in the order of its calls. What the short
    /// ones leave goes to the others.
    pub fn answered(&mut self, results: Vec<(ToolCall, String)>) {
        let needed: usize = results
            .iter()
            .map(|(_, result)| AROUND + size(result).min(MAX_RESULT_CHARS * 6))
            .sum();
        self.make_room(needed + LEAST_ROOM);
        let count = results.len();
        for (index, (call, result)) in results.into_iter().enumerate() {
            let share = self.room() / (count - index);
            self.push(ModelMessage {
                tool_call_id: Some(call.id),
                ..ModelMessage::new(Role::Tool, fit(&result, share.saturating_sub(AROUND)))
            });
        }
    }

    /// A new turn inherits the tool results and the rest of the system message.
    /// Rebuild context if the builder changed the prefix or the new text won't fit.
    pub fn hear(&mut self, text: &str, base: Arc<str>) -> bool {
        if self.base != base {
            let Some(system) = self.messages.first_mut() else {
                return false;
            };
            if system.role != Role::System || !system.content.starts_with(self.base.as_ref()) {
                return false;
            }
            system.content.replace_range(..self.base.len(), &base);
            self.limit = self
                .limit
                .saturating_add(size(&self.base))
                .saturating_sub(size(&base));
            self.base = base;
            self.drop_originals();
        }
        let message = ModelMessage::new(Role::User, text);
        let needed = size_of_message(&message) + LEAST_ROOM;
        self.make_room(needed);
        if self.room() < needed {
            return false;
        }
        self.push(message);
        (self.rounds, self.same, self.last_call) = (0, 0, None);
        true
    }

    fn push(&mut self, message: ModelMessage) {
        self.used += size_of_message(&message);
        self.messages.push(message);
    }

    /// They cannot be shortened, and once anything before them is, their service
    /// takes none of them.
    fn drop_originals(&mut self) {
        for message in &mut self.messages {
            let before = size_of_message(message);
            if message.original.take().is_some() {
                self.used -= before.saturating_sub(size_of_message(message));
            }
        }
    }

    /// Shortens older results, the oldest first, until there is room. The
    /// latest ones are touched only when all of it would be too much to send.
    fn make_room(&mut self, needed: usize) {
        if self.used + needed > self.limit {
            self.drop_originals();
        }
        let fresh = self
            .messages
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, message)| !message.tool_calls.is_empty())
            .nth(FRESH_ROUNDS - 1)
            .map_or(self.begin, |(index, _)| index);
        for (index, message) in self.messages.iter_mut().enumerate().skip(self.begin) {
            let needed = if index < fresh { needed } else { 0 };
            if self.used + needed <= self.limit {
                return;
            }
            let before = size_of_message(message);
            if message.role == Role::Tool
                && let Some(short) = start_of(&message.content)
            {
                message.content = short;
            }
            for call in &mut message.tool_calls {
                if let Some(short) = shorten_arguments(&call.arguments) {
                    call.arguments = short;
                }
            }
            self.used -= before.saturating_sub(size_of_message(message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(arguments: &str) -> ToolCall {
        ToolCall {
            id: "c".into(),
            name: "read_file".into(),
            arguments: arguments.into(),
        }
    }

    fn work(tokens: u32) -> Work {
        Work::new(vec![ModelMessage::new(Role::User, "go")], tokens, "".into())
    }

    fn round(work: &mut Work, arguments: &str, result: &str) {
        work.asked("", &[call(arguments)], None);
        work.answered(vec![(call(arguments), result.into())]);
    }

    #[test]
    fn a_message_goes_back_as_it_was_until_something_has_to_be_shortened() {
        let mut work = work(4_000);
        let original = || Some(Value::from("s".repeat(600)));
        let kept = |work: &Work| {
            let messages = work.messages().iter();
            messages
                .filter(|message| message.original.is_some())
                .count()
        };
        for round in 1..=2 {
            work.asked("", &[call("{}")], original());
            work.answered(vec![(call("{}"), "fine".into())]);
            assert_eq!(kept(&work), round);
        }
        let before = work.used;
        round(&mut work, "{}", &"x".repeat(12_000));
        assert_eq!(kept(&work), 0);
        assert!(work.used <= work.limit && work.used > before - 1_300);
    }

    #[test]
    fn older_results_give_way_to_newer_ones() {
        let mut work = work(4_000);
        for index in 0..12 {
            let result = format!("{index} {}", "x".repeat(3_000));
            round(&mut work, &format!("{{\"n\":{index}}}"), &result);
        }
        assert!(!work.is_over());
        let results: Vec<_> = work
            .messages()
            .iter()
            .filter(|message| message.role == Role::Tool)
            .collect();
        assert!(results[0].content.starts_with("0 x"));
        assert!(results[0].content.ends_with(SHORTENED));
        assert_eq!(results[11].content.len(), 3_003);
        assert_eq!(results[10].content.len(), 3_003);
        let total: usize = work.messages().iter().skip(1).map(size_of_message).sum();
        assert!(total <= 4_000 * PER_TOKEN);
    }

    fn taken(work: &Work) -> usize {
        let messages = work.messages().iter().skip(work.begin);
        messages.map(size_of_message).sum()
    }

    #[test]
    fn a_call_longer_than_the_room_is_counted_and_shortened() {
        let mut work = work(1_000);
        let written = serde_json::json!({ "path": "a", "content": "x".repeat(30_000) });
        round(&mut work, &written.to_string(), "saved");
        assert_eq!(work.used, taken(&work));
        assert!(work.used <= work.limit, "{}", work.used);
        for index in 0..5 {
            round(&mut work, &index.to_string(), &"y".repeat(500));
            assert_eq!(work.used, taken(&work));
            assert!(work.used <= work.limit, "{}", work.used);
        }
    }

    #[test]
    fn results_of_one_message_share_the_room() {
        let mut work = work(2_000);
        let calls = [call("1"), call("2"), call("3")];
        work.asked("", &calls, None);
        let long = "z".repeat(20_000);
        let results = [long.clone(), "short".into(), long];
        work.answered(calls.into_iter().zip(results).collect());
        let [.., first, second, third] = work.messages() else {
            panic!("three results");
        };
        assert!(first.content.len() > 1_500 && third.content.len() > 1_500);
        assert_eq!(second.content, "short");
    }

    #[test]
    fn a_message_too_long_for_the_work_is_not_taken_in() {
        let mut work = work(1_000);
        round(&mut work, "{}", "found");
        let before = work.messages().len();
        assert!(!work.hear(&"字".repeat(5_000), "".into()));
        assert_eq!(work.messages().len(), before);
        assert!(work.hear("only one", "".into()));
    }

    #[test]
    fn a_handoff_replaces_only_the_base_and_keeps_the_tool_results() {
        let messages = vec![
            ModelMessage::new(Role::System, "舊\n\nToday is Monday.\nMemory: 舊"),
            ModelMessage::new(Role::User, "go"),
        ];
        let mut work = Work::new(messages, 1_000, "舊".into());
        round(&mut work, "{}", "found");
        let mut next = work.clone();
        assert!(next.hear("keep going", "新設定".into()));
        assert_eq!(
            next.messages()[0].content,
            "新設定\n\nToday is Monday.\nMemory: 舊"
        );
        assert_eq!(&next.messages()[1..4], &work.messages()[1..]);
        assert_eq!(next.limit, work.limit + size("舊") - size("新設定"));
        assert_eq!(next.used, taken(&next));

        // A larger replacement may require rebuilding context with less history.
        assert!(!work.hear("keep going", "新".repeat(1_000).into()));
    }

    #[test]
    fn shortened_arguments_are_still_json() {
        let content = "字\"\n".repeat(500);
        let written = serde_json::json!({ "path": "a.md", "content": content }).to_string();
        let short = shorten_arguments(&written).unwrap();
        let value: Value = serde_json::from_str(&short).unwrap();
        assert_eq!(value["path"], "a.md");
        assert!(value["content"].as_str().unwrap().ends_with(SHORTENED));
        assert!(shorten_arguments(&short).is_none());
        assert!(shorten_arguments(&"broken".repeat(200)).is_none());
    }

    #[test]
    fn a_result_that_fits_nowhere_is_cut_and_ends_the_work() {
        let mut work = work(700);
        round(&mut work, "{}", &"字".repeat(5_000));
        let result = &work.messages().last().unwrap().content;
        assert!(result.ends_with("[cut here]"), "{result}");
        assert!(work.is_over());
    }

    #[test]
    fn doing_the_same_again_and_again_is_noticed() {
        let mut work = work(30_000);
        let stuck: Vec<_> = (0..5).map(|_| work.is_stuck_on(&call("{}"))).collect();
        assert_eq!(stuck, [false, false, false, true, true]);
        assert!(!work.is_stuck_on(&call("{\"offset\":2}")));
        assert!(!work.is_stuck_on(&call("{}")));
    }
}
