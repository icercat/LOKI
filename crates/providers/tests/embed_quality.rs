//! Measures a real embedding service. Run by hand:
//! `LOKI_TEST_EMBEDDINGS="http://127.0.0.1:11434/v1 snowflake-arctic-embed2" \
//!  cargo test -p loki-providers --test embed_quality -- --nocapture`
//! With `--ignored` it fetches the built-in one and measures that.

use std::time::Instant;

use loki_core::slots::{Embedder, Purpose};
use loki_helpers::{Helper, Job, Store, default_folder, running};
use loki_providers::{BuiltInEmbedder, Lexical, OpenAiEmbedder};

/// Each question belongs to the note at the same place.
const PAIRS: [(&str, &str); 10] = [
    ("我的貓叫什麼名字？", "使用者養了一隻三歲的橘貓，名叫麻糬。"),
    ("晚餐可以吃蝦子嗎", "使用者對甲殼類海鮮過敏。"),
    (
        "我車停在哪",
        "User: 車子停在 B2 的 137 號\nLoki: 記住了，B2 的 137 號。",
    ),
    (
        "上次那個資料庫問題怎麼解的",
        "User: PostgreSQL 連線一直斷\nLoki: 把 PgBouncer 改成 session 模式就好了。",
    ),
    (
        "幫我想生日禮物給我姊",
        "使用者的姊姊喜歡園藝和陶器，生日在四月。",
    ),
    (
        "When is my flight?",
        "User: 我 3 月 5 日早上飛東京\nLoki: 祝順風。",
    ),
    ("我平常喝什麼咖啡", "使用者只喝不加糖的拿鐵。"),
    (
        "推薦我一本書",
        "User: 我最近在看勒瑰恩的科幻小說，很喜歡\nLoki: 可以接著看《黑暗的左手》。",
    ),
    (
        "我的網站用什麼寫的",
        "使用者的部落格是用 Astro 架的，放在 Cloudflare。",
    ),
    (
        "我幾點要去健身房",
        "User: 我每週二四晚上七點練重訓\nLoki: 好習慣。",
    ),
];
/// Belong to nothing above.
const STRAY: [&str; 5] = [
    "你好",
    "1 加 1 等於多少",
    "寫一首關於海的詩",
    "謝謝",
    "What is the capital of France?",
];

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
    let length = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let lengths = length(a) * length(b);
    if lengths > 0.0 { dot / lengths } else { 0.0 }
}

/// Prints every score, and returns how many questions find their note first
/// and above the threshold.
async fn measure(embedder: &dyn Embedder) -> usize {
    let texts = |items: Vec<&str>| items.into_iter().map(str::to_owned).collect::<Vec<_>>();
    let notes = embedder
        .embed(
            &texts(PAIRS.iter().map(|(_, note)| *note).collect()),
            Purpose::Document,
        )
        .await
        .unwrap();
    let asked = texts(PAIRS.iter().map(|(ask, _)| *ask).chain(STRAY).collect());
    let questions = embedder.embed(&asked, Purpose::Query).await.unwrap();
    let mut found = 0;
    println!("{} at {}", embedder.id(), embedder.min_score());
    for (place, (text, question)) in asked.iter().zip(&questions).enumerate() {
        let scores: Vec<_> = notes.iter().map(|note| cosine(question, note)).collect();
        let own = scores.get(place).copied();
        let best_other = scores
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != place)
            .map(|(_, score)| *score)
            .fold(f32::MIN, f32::max);
        println!("  own {own:.2?}  best other {best_other:.2}  {text}");
        found +=
            usize::from(own.is_some_and(|own| own > best_other && own >= embedder.min_score()));
    }
    found
}

#[tokio::test]
async fn a_real_service_finds_what_was_meant() {
    measure(&Lexical).await;
    let Ok(service) = std::env::var("LOKI_TEST_EMBEDDINGS") else {
        return;
    };
    let (base_url, model) = service.split_once(' ').expect("\"<base url> <model>\"");
    let config =
        toml::from_str(&format!("base_url = \"{base_url}\"\nmodel = \"{model}\"")).unwrap();
    let embedder = OpenAiEmbedder::new(config, None).unwrap();
    assert!(measure(&embedder).await >= 8);
}

#[tokio::test]
#[ignore = "downloads a model and runs it"]
async fn the_built_in_one_finds_what_was_meant() {
    let helper = Helper::for_this_computer(Job::Memory).expect("offered here");
    let store = Store::new(default_folder().unwrap());
    store.install(&helper, |_| ()).await.unwrap();
    let embedder = BuiltInEmbedder::new(toml::from_str("").unwrap()).unwrap();
    let begun = Instant::now();
    embedder.warm_up().await;
    println!("ready in {:?}", begun.elapsed());

    let url = format!("{}/embeddings", running(Job::Memory).unwrap().base_url());
    let request = reqwest::Client::new().post(url).bearer_auth("wrong");
    assert_eq!(request.body("{}").send().await.unwrap().status(), 401);

    let begun = Instant::now();
    let question = ["晚餐可以吃蝦子嗎".to_owned()];
    embedder.embed(&question, Purpose::Query).await.unwrap();
    println!("one question in {:?}", begun.elapsed());
    let begun = Instant::now();
    let long = [
        "今天天氣很好。🙂".repeat(1_000),
        "let x = {a[0]};\n".repeat(1_000),
    ];
    embedder.embed(&long, Purpose::Document).await.unwrap();
    println!("two of the longest in {:?}", begun.elapsed());
    assert!(measure(&embedder).await >= 8);
    embedder.rest().await;
}
