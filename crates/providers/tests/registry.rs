use loki_providers::build_slots;
use toml::Table;

fn build(model: &str, context: &str) -> Result<String, String> {
    let table = |source: &str| source.parse::<Table>().unwrap();
    let secret = |name: &str| (name == "KNOWN").then(|| "key".to_owned());
    build_slots(&table(model), &table(context), &Table::new(), &secret)
        .map(|slots| slots.model.descriptor().kind)
        .map_err(|error| error.to_string())
}

const CONTEXT: &str = "kind = \"recent_messages\"\ntoken_counter = \"heuristic\"";
const SCRIPTED: &str = "kind = \"scripted\"";

#[test]
fn only_the_config_changes_between_models() {
    assert_eq!(build(SCRIPTED, CONTEXT).unwrap(), "scripted");
    let openai = "kind = \"openai_compatible\"\nbase_url = \"http://localhost/v1\"\nmodel = \"m\"\napi_key_env = \"KNOWN\"";
    assert_eq!(build(openai, CONTEXT).unwrap(), "openai_compatible");
}

#[test]
fn memory_can_be_chosen_or_turned_off() {
    let build = |memory: &str| {
        let table = |source: &str| source.parse::<Table>().unwrap();
        build_slots(&table(SCRIPTED), &table(CONTEXT), &table(memory), &|_| None)
            .map(|slots| slots.memory.map(|memory| memory.embedder.id()))
            .map_err(|error| error.to_string())
    };
    assert_eq!(build("").unwrap().as_deref(), Some("lexical"));
    assert_eq!(build("kind = \"off\"").unwrap(), None);
    let service = "kind = \"openai_compatible\"\nbase_url = \"http://x\"\nmodel = \"e\"";
    assert_eq!(build(service).unwrap().as_deref(), Some("e"));
    assert!(build("recall = 0").unwrap_err().contains("[memory] recall"));
    assert!(build("kind = \"lexical\"\nmodel = \"x\"").is_err());
}

#[test]
fn mistakes_name_the_slot_and_the_field() {
    let openai = |rest: &str| format!("kind = \"openai_compatible\"\nmodel = \"m\"\n{rest}");
    let cases = [
        (String::new(), CONTEXT, "[model] kind: missing"),
        (
            "kind = \"gpt\"".into(),
            CONTEXT,
            "[model] kind: unknown \"gpt\"",
        ),
        (openai(""), CONTEXT, "base_url"),
        (
            openai("base_url = \"ftp://x\""),
            CONTEXT,
            "[model] base_url",
        ),
        (
            openai("base_url = \"http://u:p@x\""),
            CONTEXT,
            "api_key_env",
        ),
        (openai("base_url = \"http://x\"\ntypo = 1"), CONTEXT, "typo"),
        (
            openai("base_url = \"http://x\"\napi_key_env = \"NOPE\""),
            CONTEXT,
            "NOPE is not set",
        ),
        (
            openai("base_url = \"http://x\"\ncontext_tokens = 10"),
            CONTEXT,
            "max_output_tokens",
        ),
        (SCRIPTED.into(), "kind = \"magic\"", "[context] kind"),
        (
            SCRIPTED.into(),
            "kind = \"recent_messages\"\ntoken_counter = \"exact\"",
            "[context] token_counter",
        ),
    ];
    for (model, context, expected) in cases {
        let error = build(&model, context).unwrap_err();
        assert!(
            error.contains(expected),
            "{error:?} should mention {expected:?}"
        );
    }
}
