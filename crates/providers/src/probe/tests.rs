use super::*;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

#[test]
fn accepts_only_an_actual_structured_call_with_the_expected_input() {
    assert!(!tool_matches(
        &json!({"content":"echo_ticket(L500)"}),
        "L500"
    ));
    let msg =
        json!({"tool_calls":[{"function":{"name":TOOL,"arguments":"{\"ticket\":\"L500\"}"}}]});
    assert!(tool_matches(&msg, "L500"));
    assert!(!tool_matches(&msg, "L100"));
    let msg = json!({"content":[{"type":"tool_use","name":TOOL,"input":{"ticket":"L500"}}]});
    assert!(tool_matches(&msg, "L500"));
    assert!(!valid_vectors(
        &json!({"data":[{"embedding":[1]},{"embedding":[1]}]})
    ));
    assert!(valid_vectors(
        &json!({"data":[{"embedding":[1.0,2]},{"embedding":[1,3]}]})
    ));
}

#[tokio::test]
async fn accepting_media_without_using_it_does_not_count_as_vision_or_video() {
    let server = MockServer::start().await;
    Mock::given(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices":[{"message":{"content":"I can see everything"}}]})),
        )
        .expect(5)
        .mount(&server)
        .await;
    let result = probe_model(OPENAI, &format!("{}/v1", server.uri()), None, "test", false)
        .await
        .unwrap();
    assert_eq!(result["verified"], json!([]));
    let calls = server.received_requests().await.unwrap();
    let body = |i: usize| calls[i].body_json::<Value>().unwrap();
    assert_eq!(body(1)["messages"][0]["content"][0]["type"], "image_url");
    assert_eq!(
        body(2)["messages"][0]["content"].as_array().unwrap().len(),
        5
    );
    assert_eq!(body(3)["tools"][0]["function"]["name"], TOOL);
    assert_eq!(body(4)["messages"][0]["content"][0]["type"], "video_url");
    assert!(!body(4).to_string().contains(VIDEO_ANSWER));
    assert!(!body(4).to_string().contains("image_url"));
}

#[tokio::test]
#[ignore = "Needs an explicitly selected local model and loopback service"]
async fn live_loopback() {
    let url = std::env::var("LOKI_PROBE_URL").unwrap();
    let name = std::env::var("LOKI_PROBE_MODEL").unwrap();
    assert!(crate::openai::is_this_computer(&url));
    let key = std::env::var("LOKI_PROBE_KEY").ok();
    let result = probe_model(OPENAI, &url, key.as_deref(), &name, false)
        .await
        .unwrap();
    println!("Live result for {name} {result}");
    assert!(!result["verified"].as_array().unwrap().is_empty());
}
