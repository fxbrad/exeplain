use anthropic::transport::mock::MockHttpClient;
use exeplain_reader::{
    Anthropic, Brief, Input, Model, Provider, ProviderError, Reply, Stop, ToolSpec,
};
use serde_json::{Value, json};

fn brief() -> Brief {
    Brief {
        instructions: "Read.".into(),
        tools: vec![ToolSpec {
            name: "look",
            about: "Look.",
            schema: json!({
                "type": "object",
                "properties": { "part": { "type": "string" } },
                "required": ["part"],
                "additionalProperties": false,
            }),
        }],
        opening: "Start.".into(),
    }
}

fn message(stop: &str, content: Value) -> Value {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-6",
        "content": content, "stop_reason": stop, "stop_sequence": null,
        "usage": {
            "input_tokens": 1000, "output_tokens": 100,
            "cache_read_input_tokens": 10000, "cache_creation_input_tokens": 0,
        },
    })
}

fn ask(id: &str) -> Value {
    json!({ "type": "tool_use", "id": id, "name": "look", "input": { "part": "p1" } })
}

fn provider(api: &MockHttpClient) -> Anthropic {
    Anthropic::with_client(api.client(), Model::default())
}

#[tokio::test]
async fn runs_a_tool_loop_and_counts_the_cost() {
    let api = MockHttpClient::new();
    api.push_json(200, message("tool_use", json!([ask("t1")])));
    api.push_json(
        200,
        message("end_turn", json!([{ "type": "text", "text": "Done." }])),
    );
    let mut talk = provider(&api).open(brief());
    let turn = talk.next(Input::Start).await.unwrap();
    assert_eq!(turn.stop, Stop::Tools);
    assert_eq!(turn.calls[0].input["part"], "p1");
    assert!((turn.cost_usd - 0.008).abs() < 1e-9);
    let reply = Reply {
        id: "t1".into(),
        content: "{}".into(),
        failed: false,
    };
    let turn = talk.next(Input::Results(vec![reply])).await.unwrap();
    assert_eq!(turn.stop, Stop::Finished);

    let sent = api.last_request().json();
    assert_eq!(sent["messages"].as_array().unwrap().len(), 3);
    assert_eq!(sent["messages"][2]["content"][0]["type"], "tool_result");
    assert_eq!(sent["fallbacks"], "default");
    assert_eq!(sent["tools"][0]["strict"], true);
    assert_eq!(sent["output_config"]["effort"], "high");
}

#[tokio::test]
async fn drops_what_a_refusing_model_left_behind() {
    let api = MockHttpClient::new();
    let boundary = json!({
        "type": "fallback",
        "from": { "model": "claude-opus-5-6" },
        "to": { "model": "claude-opus-4-8" },
        "trigger": { "type": "refusal", "category": "cyber" },
    });
    api.push_json(
        200,
        message("tool_use", json!([ask("old"), boundary, ask("new")])),
    );
    api.push_json(
        200,
        message("end_turn", json!([{ "type": "text", "text": "Done." }])),
    );
    let mut talk = provider(&api).open(brief());
    let turn = talk.next(Input::Start).await.unwrap();
    assert_eq!(turn.calls.len(), 1);
    assert_eq!(turn.calls[0].id, "new");
    let reply = Reply {
        id: "new".into(),
        content: "{}".into(),
        failed: false,
    };
    talk.next(Input::Results(vec![reply])).await.unwrap();
    let sent = api.last_request().json();
    let kept = sent["messages"][1]["content"].as_array().unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0]["type"], "fallback");
    assert_eq!(kept[1]["id"], "new");
}

#[tokio::test]
async fn never_runs_calls_from_a_stopped_reply() {
    for (reason, wanted) in [("refusal", Stop::Refused), ("max_tokens", Stop::CutOff)] {
        let api = MockHttpClient::new();
        api.push_json(200, message(reason, json!([ask("t1")])));
        let turn = provider(&api)
            .open(brief())
            .next(Input::Start)
            .await
            .unwrap();
        assert_eq!(turn.stop, wanted);
        assert!(turn.calls.is_empty());
    }
}

#[tokio::test]
async fn asks_again_when_the_shape_is_wrong() {
    let api = MockHttpClient::new();
    api.push_json(200, message("schema_enforcement_failed", json!([])));
    api.push_json(200, message("tool_use", json!([ask("t1")])));
    let turn = provider(&api)
        .open(brief())
        .next(Input::Start)
        .await
        .unwrap();
    assert_eq!(turn.stop, Stop::Tools);
    assert!((turn.cost_usd - 0.016).abs() < 1e-9);
}

#[tokio::test]
async fn a_bad_key_is_reported_as_one() {
    let api = MockHttpClient::new();
    api.push_json(
        401,
        json!({
            "type": "error",
            "error": { "type": "authentication_error", "message": "invalid x-api-key" },
        }),
    );
    let result = provider(&api).open(brief()).next(Input::Start).await;
    assert_eq!(result.unwrap_err(), ProviderError::Key);
}
