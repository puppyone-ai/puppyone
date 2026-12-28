use super::*;
use po_client::cloud_access::model_connections::drivers::ollama_detail;
use serde_json::json;

#[test]
fn ollama_catalog_marks_loaded_models_and_their_context() {
    let tags = json!({"models": [
        {"name": "qwen3:8b"}, {"model": "llama3.2"}, {"name": ""}, {"name": "bad\u{7}id"}
    ]});
    let running = json!({"models": [{"name": "qwen3:8b", "context_length": 8192}]});
    let models = ollama_models(&tags, Some(&running));
    assert_eq!(
        models
            .iter()
            .map(|m| (m.id.as_str(), m.loaded, m.context))
            .collect::<Vec<_>>(),
        vec![
            ("qwen3:8b", Some(true), Some(8192)),
            ("llama3.2", Some(false), None)
        ]
    );
    // Without `/api/ps` the loaded state is unknown, not "not loaded".
    assert!(
        ollama_models(&tags, None)
            .iter()
            .all(|m| m.loaded.is_none())
    );
}

#[test]
fn lm_studio_catalog_keeps_language_models_with_reported_capabilities() {
    let value = json!({"models": [
        {"type": "llm", "key": "qwen/qwen3-8b", "display_name": "Qwen3 8B",
         "capabilities": {"trained_for_tool_use": true, "vision": false},
         "loaded_instances": [{"config": {"context_length": 32768}}, {"config": {"context_length": 4096}}]},
        {"type": "embedding", "key": "nomic-embed"},
        {"type": "llm", "key": "gemma"}
    ]});
    let models = lm_studio_models(&value);
    assert_eq!(models.len(), 2);
    assert_eq!(
        (
            models[0].name.as_str(),
            models[0].tools,
            models[0].loaded,
            models[0].context
        ),
        ("Qwen3 8B", Some(true), Some(true), Some(4096))
    );
    assert_eq!(
        (models[1].name.as_str(), models[1].tools, models[1].loaded),
        ("gemma", None, Some(false))
    );
}

#[test]
fn openai_catalog_lists_valid_ids_only() {
    let value = json!({"data": [{"id": "gpt-4.1"}, {"id": "  "}, {"id": 7}, {"id": "o3"}]});
    let ids: Vec<_> = openai_models(&value).into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["gpt-4.1", "o3"]);
}

#[test]
fn the_context_budget_fills_unreported_windows_within_the_maximum() {
    let connection = ModelConnection {
        manual_context_window: Some(32768),
        ..Default::default()
    };
    let models = project(
        &connection,
        vec![
            CatalogModel {
                context: Some(8192),
                ..CatalogModel::named("loaded".into())
            },
            CatalogModel {
                max_context: Some(4096),
                ..CatalogModel::named("small".into())
            },
            CatalogModel::named("open".into()),
        ],
    );
    assert_eq!(
        models.iter().map(|m| m.context).collect::<Vec<_>>(),
        [Some(8192), Some(4096), Some(32768)]
    );
    let mut detail = CatalogModel::named("qwen3".into());
    ollama_detail(
        &mut detail,
        &json!({"capabilities": ["completion", "tools"], "model_info": {"qwen3.context_length": 40960}}),
    );
    assert_eq!(
        (detail.tools, detail.images, detail.max_context),
        (Some(true), Some(false), Some(40960))
    );
}
