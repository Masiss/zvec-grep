//! Config section parsers (extracted from config.rs).

use super::*;

pub(super) fn parse_defaults(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    check_known_fields(fields, &["embedding", "modelCacheDir"], "defaults")?;
    let mut parsed = Map::new();
    for name in ["embedding", "modelCacheDir"] {
        if let Some(value) = non_empty_string(fields, name, &format!("defaults.{name}"))? {
            parsed.insert(name.to_owned(), json!(value));
        }
    }
    Ok(non_empty_object(parsed))
}

pub(super) fn parse_providers(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    let mut parsed = Map::new();
    for (provider, value) in fields {
        let path = format!("providers.{provider}");
        if !valid_provider_name(provider) {
            return Err(invalid_field(&path));
        }
        let provider_fields = value.as_object().ok_or_else(|| invalid_field(&path))?;
        check_known_fields(provider_fields, &["apiKey"], &path)?;
        if let Some(api_key) =
            non_empty_string(provider_fields, "apiKey", &format!("{path}.apiKey"))?
        {
            parsed.insert(provider.to_owned(), json!({ "apiKey": api_key }));
        }
    }
    Ok(non_empty_object(parsed))
}

pub(super) fn parse_models(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    let mut parsed = Map::new();
    for (reference, value) in fields {
        let path = format!("models.{reference}");
        if !valid_model_reference(reference) {
            return Err(invalid_field(&path));
        }
        let model_fields = value.as_object().ok_or_else(|| invalid_field(&path))?;
        check_known_fields(model_fields, &["endpoint", "device"], &path)?;
        let endpoint = non_empty_string(model_fields, "endpoint", &format!("{path}.endpoint"))?;
        if let Some(endpoint) = &endpoint {
            let valid = reqwest::Url::parse(endpoint)
                .is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
            if !valid || reference.starts_with("local/") {
                return Err(invalid_field(&format!("{path}.endpoint")));
            }
        }
        let device = model_fields.get("device");
        if device.is_some_and(|device| {
            !matches!(
                device.as_str(),
                Some("auto" | "cpu" | "metal" | "vulkan" | "cuda")
            ) || !reference.starts_with("local/")
        }) {
            return Err(invalid_field(&format!("{path}.device")));
        }
        let mut model = Map::new();
        if let Some(endpoint) = endpoint {
            model.insert("endpoint".to_owned(), json!(endpoint));
        }
        if let Some(device) = device {
            model.insert("device".to_owned(), device.clone());
        }
        if !model.is_empty() {
            parsed.insert(reference.to_owned(), Value::Object(model));
        }
    }
    Ok(non_empty_object(parsed))
}

pub(super) fn parse_client(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    check_known_fields(fields, &["mode", "serverUrl"], "client")?;
    let mut parsed = Map::new();
    if let Some(mode) = fields.get("mode") {
        if !matches!(mode.as_str(), Some("direct" | "server" | "auto")) {
            return Err(invalid_field("client.mode"));
        }
        parsed.insert("mode".to_owned(), mode.clone());
    }
    if let Some(server_url) = non_empty_string(fields, "serverUrl", "client.serverUrl")? {
        parsed.insert("serverUrl".to_owned(), json!(server_url));
    }
    Ok(non_empty_object(parsed))
}

pub(super) fn parse_server(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    check_known_fields(fields, &["host", "port"], "server")?;
    let mut parsed = Map::new();
    if let Some(host) = non_empty_string(fields, "host", "server.host")? {
        parsed.insert("host".to_owned(), json!(host));
    }
    if let Some(port) = fields.get("port") {
        let port =
            json_integer_in_range(port, 1, 65_535).ok_or_else(|| invalid_field("server.port"))?;
        parsed.insert("port".to_owned(), json!(port));
    }
    Ok(non_empty_object(parsed))
}

pub(super) fn parse_log(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    check_known_fields(fields, &["maxBytes", "keep", "level"], "log")?;
    let mut parsed = Map::new();
    for (name, minimum) in [("maxBytes", 1_u64), ("keep", 0)] {
        if let Some(value) = fields.get(name) {
            let number = json_integer_in_range(value, minimum, 9_007_199_254_740_991)
                .ok_or_else(|| invalid_field(&format!("log.{name}")))?;
            parsed.insert(name.to_owned(), json!(number));
        }
    }
    if let Some(level) = fields.get("level") {
        if !matches!(level.as_str(), Some("info" | "debug")) {
            return Err(invalid_field("log.level"));
        }
        parsed.insert("level".to_owned(), level.clone());
    }
    Ok(non_empty_object(parsed))
}

pub(super) fn parse_daemon(fields: &Map<String, Value>) -> Result<Option<Value>, EngineError> {
    check_known_fields(fields, &["scheduler"], "daemon")?;
    let mut parsed = Map::new();
    if let Some(scheduler) = fields.get("scheduler") {
        let scheduler = scheduler
            .as_object()
            .ok_or_else(|| invalid_field("daemon.scheduler"))?;
        check_known_fields(
            scheduler,
            &["manual_concurrency", "watch_concurrency", "queue_capacity"],
            "daemon.scheduler",
        )?;
        let mut values = Map::new();
        for name in ["manual_concurrency", "watch_concurrency"] {
            if let Some(value) = scheduler.get(name) {
                let number = json_integer_in_range(value, 1, 64)
                    .ok_or_else(|| invalid_field(&format!("daemon.scheduler.{name}")))?;
                values.insert(name.to_owned(), json!(number));
            }
        }
        if let Some(value) = scheduler.get("queue_capacity") {
            let number = json_integer_in_range(value, 1, 65_536)
                .ok_or_else(|| invalid_field("daemon.scheduler.queue_capacity"))?;
            values.insert("queue_capacity".to_owned(), json!(number));
        }
        if !values.is_empty() {
            parsed.insert("scheduler".to_owned(), Value::Object(values));
        }
    }
    Ok(non_empty_object(parsed))
}
