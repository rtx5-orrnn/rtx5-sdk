use jsonschema::Registry;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn contract_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("contracts/websocket/v1")
}

fn read_json(path: &Path) -> Value {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("failed reading {}: {error}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|error| panic!("invalid JSON {}: {error}", path.display()))
}

fn schemas() -> BTreeMap<String, Value> {
    let directory = contract_root().join("schemas");
    let mut paths = fs::read_dir(&directory)
        .expect("read schema directory")
        .map(|entry| entry.expect("schema entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect::<Vec<_>>();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .expect("schema filename")
                .to_string_lossy()
                .into_owned();
            (name, read_json(&path))
        })
        .collect()
}

fn registry<'a>(schemas: &'a BTreeMap<String, Value>) -> Registry<'a> {
    let mut registry = Registry::new();
    for (name, schema) in schemas {
        let id = schema
            .get("$id")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("schema {name} has no $id"));
        assert!(
            id.ends_with(name),
            "schema {name} has mismatched stable id {id}"
        );
        registry = registry
            .add(id, schema)
            .unwrap_or_else(|error| panic!("registering {name}: {error}"));
    }
    registry.prepare().expect("prepare local schema registry")
}

fn fixture_schema(name: &str) -> &str {
    match name {
        "position_opened.json" => "position_opened.schema.json",
        "position_updated.json" => "position_updated.schema.json",
        "position_closed.json" => "position_closed.schema.json",
        "position_partial_close.json" => "position_partial_close.schema.json",
        "position_pnl_updated.json" => "position_pnl_updated.schema.json",
        "deal_created.json" => "deal_created.schema.json",
        "account_updated.json" => "account_updated.schema.json",
        "tick.json" => "tick.schema.json",
        "subscription_ack.json" => "subscription_ack.schema.json",
        "reconcile_required.json" => "reconcile_required.schema.json",
        "error.json" => "error.schema.json",
        "subscribe_positions.json" | "subscribe_ticks.json" => "subscribe.schema.json",
        "unsubscribe.json" => "unsubscribe.schema.json",
        "unsubscribed.json" => "unsubscribed.schema.json",
        name if name.starts_with("delivery_") => "delivery-event.schema.json",
        _ => panic!("fixture has no declared schema: {name}"),
    }
}

#[test]
fn every_schema_compiles_and_every_fixture_validates_offline() {
    let schemas = schemas();
    let registry = registry(&schemas);
    let mut validators = BTreeMap::new();
    for (name, schema) in &schemas {
        let validator = jsonschema::options()
            .with_registry(&registry)
            .should_validate_formats(true)
            .build(schema)
            .unwrap_or_else(|error| panic!("schema {name} did not compile: {error}"));
        validators.insert(name.as_str(), validator);
    }

    let fixture_dir = contract_root().join("fixtures");
    let mut paths = fs::read_dir(&fixture_dir)
        .expect("read fixture directory")
        .map(|entry| entry.expect("fixture entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect::<Vec<_>>();
    paths.sort();
    assert!(
        paths.len() >= 23,
        "expected complete publisher/delivery/control fixtures"
    );
    for path in paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let schema_name = fixture_schema(&name);
        let instance = read_json(&path);
        let validator = validators
            .get(schema_name)
            .unwrap_or_else(|| panic!("missing validator {schema_name}"));
        if let Err(error) = validator.validate(&instance) {
            panic!("fixture {name} failed {schema_name}: {error}");
        }
    }
}

#[test]
fn invalid_scope_resume_float_and_publisher_sequence_are_rejected() {
    let schemas = schemas();
    let registry = registry(&schemas);
    let compile = |name: &str| {
        jsonschema::options()
            .with_registry(&registry)
            .should_validate_formats(true)
            .build(schemas.get(name).expect("schema"))
            .unwrap()
    };

    let subscribe = compile("subscribe.schema.json");
    for invalid in [
        json!({"type":"subscribe","stream":"positions","account_login":200039,"symbols":["XAUUSD"],"delivery_mode":"reconcile"}),
        json!({"type":"subscribe","stream":"ticks","symbols":["XAUUSD","XAUUSD"],"delivery_mode":"reconcile"}),
        json!({"type":"subscribe","stream":"ticks","symbols":["rtx5.>"],"delivery_mode":"reconcile"}),
        json!({"type":"subscribe","stream":"positions","account_login":200039,"delivery_mode":"reconcile","resume_after":1}),
        json!({"type":"subscribe","stream":"positions","account_login":200039,"delivery_mode":"reconcile","subject":"rtx5.positions.>"}),
    ] {
        assert!(
            !subscribe.is_valid(&invalid),
            "unsafe subscribe accepted: {invalid}"
        );
    }

    let reconcile = compile("reconcile_required.schema.json");
    for invalid_scope in [
        json!({"stream":"positions","symbols":["XAUUSD"]}),
        json!({"stream":"ticks","account_login":200039}),
    ] {
        let invalid = json!({
            "schema_version":1,"type":"reconcile_required",
            "subscription_id":"subscription_1234567890",
            "connection_generation":"generation_123456789012",
            "reason":"initial_connect","scopes":[invalid_scope]
        });
        assert!(
            !reconcile.is_valid(&invalid),
            "cross-kind reconcile scope accepted"
        );
    }

    let delivery = compile("delivery-event.schema.json");
    let mut event = read_json(&contract_root().join("fixtures/delivery_position_pnl_updated.json"));
    event["data"]["profit"] = json!(-0.25);
    assert!(!delivery.is_valid(&event), "numeric exact decimal accepted");
    event["data"]["profit"] = json!("-0.25");
    event["sequence"] = json!(99);
    assert!(
        !delivery.is_valid(&event),
        "publisher sequence accepted as delivery sequence"
    );

    let publisher = compile("publisher-event.schema.json");
    let mut publisher_event = read_json(&contract_root().join("fixtures/position_opened.json"));
    publisher_event["sequence"] = json!(u64::MAX);
    assert!(
        publisher.is_valid(&publisher_event),
        "positive uint64 maximum must be accepted"
    );
    publisher_event["sequence"] =
        serde_json::from_str("18446744073709551616").expect("uint64 max plus one JSON");
    assert!(
        !publisher.is_valid(&publisher_event),
        "integer above positive uint64 maximum was accepted"
    );
}

#[test]
fn invalid_calendar_offset_and_non_nano_utc_timestamps_are_rejected() {
    let schemas = schemas();
    let registry = registry(&schemas);
    let publisher = jsonschema::options()
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(schemas.get("publisher-event.schema.json").expect("schema"))
        .expect("compile publisher schema");
    let mut event = read_json(&contract_root().join("fixtures/position_opened.json"));

    for invalid in [
        "2026-13-26T12:15:44Z",
        "2026-02-30T12:15:44Z",
        "2026-08-26T25:15:44Z",
        "2026-08-26T12:15:44+00:00",
        "2026-08-26T12:15:44z",
        "2026-08-26T12:15:44.1234567890Z",
    ] {
        event["event_time"] = json!(invalid);
        assert!(
            !publisher.is_valid(&event),
            "invalid RFC3339Nano UTC timestamp accepted: {invalid}"
        );
    }

    for valid in ["2024-02-29T23:59:59Z", "2026-08-26T12:15:44.123456789Z"] {
        event["event_time"] = json!(valid);
        assert!(
            publisher.is_valid(&event),
            "valid RFC3339Nano UTC timestamp rejected: {valid}"
        );
    }
}

fn collect_refs<'a>(value: &'a Value, output: &mut Vec<&'a str>) {
    match value {
        Value::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                output.push(reference);
            }
            object
                .values()
                .for_each(|value| collect_refs(value, output));
        }
        Value::Array(values) => values.iter().for_each(|value| collect_refs(value, output)),
        _ => {}
    }
}

#[test]
fn asyncapi_is_draft_blocked_and_all_file_references_resolve() {
    let root = contract_root();
    let path = root.join("manager-websocket-reconcile-v1.asyncapi.yaml");
    let raw = fs::read_to_string(&path).expect("read AsyncAPI");
    let document: Value = yaml_serde::from_str(&raw).expect("parse AsyncAPI YAML");

    let official_schema = read_json(&root.join("vendor/asyncapi/3.0.0.schema.json"));
    assert_eq!(
        official_schema["$id"],
        "http://asyncapi.com/definitions/3.0.0/asyncapi.json"
    );
    assert_eq!(official_schema["title"], "AsyncAPI 3.0.0 schema.");
    let official_validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&official_schema)
        .expect("compile pinned official AsyncAPI 3.0.0 schema");
    if let Err(error) = official_validator.validate(&document) {
        panic!("AsyncAPI failed pinned official 3.0.0 schema: {error}");
    }

    assert_eq!(document["asyncapi"], "3.0.0");
    assert_eq!(document["x-rtx5-contract-status"], "blocked-live");
    assert_eq!(document["x-rtx5-delivery-mode"], "reconcile");
    assert_eq!(document["x-rtx5-replay-supported"], false);
    assert_eq!(document["x-rtx5-sequence-supported"], false);
    assert_eq!(
        document["servers"]["production-template"]["protocol"],
        "wss"
    );
    assert_eq!(
        document["components"]["securitySchemes"]["managerAccessCookie"]["name"],
        "__Host-rtx5_manager_access"
    );
    assert_eq!(
        document["components"]["securitySchemes"]["managerAccessCookie"]["type"],
        "httpApiKey"
    );
    assert_eq!(
        document["components"]["securitySchemes"]["managerAccessCookie"]["in"],
        "cookie"
    );
    assert_eq!(
        document["servers"]["production-template"]["security"]
            .as_array()
            .expect("server security")
            .len(),
        1,
        "cookie authentication must not be an alternative to Origin validation"
    );
    assert_eq!(
        document["servers"]["production-template"]["x-rtx5-required-websocket-headers"]["required"]
            [0],
        "Origin"
    );

    let server = &document["servers"]["production-template"];
    let channel = &document["channels"]["managerWebSocketV1"];
    assert_eq!(server["pathname"], "/manager/ws/v1");
    assert_eq!(channel["address"], "/");
    let resolved_endpoint = format!(
        "{}://{}{}",
        server["protocol"].as_str().expect("server protocol"),
        server["host"].as_str().expect("server host"),
        server["pathname"].as_str().expect("server pathname")
    );
    assert_eq!(
        resolved_endpoint,
        "wss://manager.example.invalid/manager/ws/v1"
    );

    let receive = document["operations"]["receiveControlAndEvents"]["messages"]
        .as_array()
        .expect("receive messages");
    let serialized = serde_json::to_string(receive).unwrap();
    assert!(serialized.contains("subscriptionAck"));
    assert!(serialized.contains("reconcileRequired"));
    assert!(serialized.contains("deliveryEvent"));
    assert!(
        serialized.find("subscriptionAck").unwrap() < serialized.find("reconcileRequired").unwrap(),
        "ack must be documented before reconcile_required"
    );

    let mut references = Vec::new();
    collect_refs(&document, &mut references);
    assert!(!references.is_empty());
    for reference in references {
        if reference.starts_with("#/") {
            assert!(
                document.pointer(&reference[1..]).is_some(),
                "unresolved AsyncAPI ref {reference}"
            );
        } else {
            let relative = reference.split('#').next().unwrap();
            assert!(
                relative.starts_with("./schemas/") && root.join(relative).is_file(),
                "unresolved or non-local AsyncAPI ref {reference}"
            );
        }
    }
}
