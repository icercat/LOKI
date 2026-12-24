//! Asks the real service that searches without a key, so only by hand:
//! `cargo test -p loki-providers --test search -- --ignored --nocapture`

use std::sync::Arc;

use loki_core::slots::{Permission, Tool};
use loki_providers::{
    AvatarStage, CommandsConfig, ToolsConfig, Workshop, build_search, build_tools,
};
use serde_json::{Value, json};
use toml::Table;

fn tools() -> Vec<Arc<dyn Tool>> {
    let workshop = Workshop {
        memories: None,
        stage: &Arc::<AvatarStage>::default(),
        commands: &CommandsConfig::default(),
        data_dir: std::path::Path::new("."),
        inbox: std::path::Path::new("./inbox"),
        eyes: None,
        screens: &Arc::default(),
        searcher: build_search(&Table::new(), &|_| None).unwrap(),
        key_names: &[],
    };
    build_tools(&ToolsConfig::default(), &workshop).unwrap()
}

fn find<'a>(tools: &'a [Arc<dyn Tool>], name: &str) -> &'a dyn Tool {
    let is_it = |tool: &&Arc<dyn Tool>| tool.spec().is_some_and(|spec| spec.name == name);
    tools.iter().find(is_it).unwrap().as_ref()
}

#[tokio::test]
#[ignore = "asks a service on the internet"]
async fn finds_a_page_and_reads_it_to_the_second_piece() {
    let tools = tools();
    let question = json!({ "question": "介紹台北夜市有哪些小吃的中文文章" });
    let list = find(&tools, "web_search").call(question).await.unwrap();
    println!("{}\n({} characters)", list.text, list.text.chars().count());
    assert!(list.text.chars().count() <= 5_500);

    let reader = find(&tools, "read_web_page");
    let addresses = list.text.lines().filter(|line| line.starts_with("http"));
    for url in addresses {
        let from = |offset: Value| json!({ "url": url, "offset": offset });
        assert_eq!(reader.permission(&from(json!(0))), Ok(Permission::Free));
        // Some sites turn programs away.
        let Ok(page) = reader.call(from(json!(0))).await else {
            continue;
        };
        println!("\n=== {url}\n{}", page.text);
        let more = page.text.rsplit_once("[more: offset=");
        let Some((_, rest)) = more else { continue };
        let offset: usize = rest.split(']').next().unwrap().parse().unwrap();
        let next = reader.call(from(json!(offset))).await.unwrap();
        println!("\n=== {offset}\n{}", next.text);
        return;
    }
}
