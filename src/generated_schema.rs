// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Validation against the JSON Schemas generated from `typespec/`.

use serde_json::Value;

/// The named schemas of one directory under `engineering_assurance/schemas/`.
macro_rules! generated_schemas {
    ($directory:literal: $($name:literal),+ $(,)?) => {
        &[$((
            $name,
            include_str!(concat!(
                "../engineering_assurance/schemas/",
                $directory,
                "/",
                $name,
                ".json"
            )),
        )),+]
    };
}
pub(crate) use generated_schemas;

/// Why `value` does not satisfy the schema `name`, or `None` when it does.
/// `schemas` holds that schema and every schema it refers to.
pub(crate) fn violation(schemas: &[(&str, &str)], name: &str, value: &Value) -> Option<String> {
    let validator = || {
        let mut registry = jsonschema::Registry::new();
        let mut root = None;
        for (schema_name, text) in schemas {
            let schema: Value = serde_json::from_str(text).ok()?;
            let id = schema.get("$id")?.as_str()?.to_owned();
            if *schema_name == name {
                root = Some(schema.clone());
            }
            registry = registry
                .add(id, jsonschema::Resource::from_contents(schema))
                .ok()?;
        }
        let registry = registry.prepare().ok()?;
        jsonschema::options()
            .with_registry(&registry)
            .build(&root?)
            .ok()
    };
    let Some(validator) = validator() else {
        return Some(format!("the generated schema {name} is not usable"));
    };
    validator
        .validate(value)
        .err()
        .map(|error| format!("{}: {error}", error.instance_path()))
}
