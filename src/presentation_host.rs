// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! What a decision run showed to its person, and whether a choice was made on
//! that (FR-048, FR-090).
//!
//! A run retains one presentation. A later `present` with other content
//! replaces it, and the retained item then holds the digest of the one it
//! replaced, so that a choice made on an earlier presentation is recognized.

use engineering_assurance::change_record::canonical_digest;
use ix_trace_rs::implements;
use serde::Serialize;
use serde_json::{Value, json};

/// The member of a retained presentation that holds the digest of the one it
/// replaced.
const REPLACES: &str = "replaces";
/// The member that names the file a value was read from. Another file with the
/// same content shows the same thing.
const SOURCE: &str = "source";

/// What a `present` answer says about the presentation it replaced.
#[derive(Debug, Serialize)]
pub(crate) struct Replaced {
    /// The request members whose content differs.
    pub(crate) inputs: Vec<&'static str>,
    /// The digest of the replaced presentation.
    pub(crate) presentation_sha256: String,
}

/// The digest of a presentation as the run retains it. `None` when it cannot
/// be written as canonical JSON.
pub(crate) fn digest(presentation: &Value) -> Option<String> {
    canonical_digest(presentation).ok()
}

/// Whether a choice that names `given` was made on the retained `presentation`.
/// A choice may leave the digest out while the run was presented once.
#[implements("FR-048-AC-25", "FR-090-AC-5")]
pub(crate) fn is_choice_on(presentation: &Value, given: Option<&str>) -> bool {
    match given {
        Some(given) => digest(presentation).as_deref() == Some(given),
        None => presentation.get(REPLACES).is_none_or(Value::is_null),
    }
}

/// Whether two values have the same content. The run's state passes through a
/// JavaScript program, which rewrites `1.0` as `1`, so numbers are compared by
/// value.
#[implements("FR-048-AC-23")]
pub(crate) fn same_content(retained: &Value, shown: &Value) -> bool {
    match (retained, shown) {
        (Value::Number(retained), Value::Number(shown)) => retained.as_f64() == shown.as_f64(),
        (Value::Array(retained), Value::Array(shown)) => {
            retained.len() == shown.len()
                && retained
                    .iter()
                    .zip(shown)
                    .all(|(retained, shown)| same_content(retained, shown))
        }
        (Value::Object(retained), Value::Object(shown)) => {
            retained.len() == shown.len()
                && retained.iter().all(|(name, value)| {
                    shown
                        .get(name)
                        .is_some_and(|other| same_content(value, other))
                })
        }
        _ => retained == shown,
    }
}

/// [`same_content`] of two supplied inputs, whatever file each was read from.
#[implements("FR-048-AC-23")]
pub(crate) fn same_input(retained: &Value, shown: &Value) -> bool {
    let without_source = |value: &Value| {
        let mut value = value.clone();
        if let Some(object) = value.as_object_mut() {
            object.remove(SOURCE);
        }
        value
    };
    same_content(&without_source(retained), &without_source(shown))
}

/// The patch that turns the retained presentation into `shown` and keeps the
/// digest `replaced` in it. ix-flow merges a patch member by member and cannot
/// remove one, so a member that `shown` lacks becomes null.
#[implements("FR-048-AC-23")]
pub(crate) fn replacement(retained: &Value, shown: &Value, replaced: &str) -> Value {
    let mut patch = shown.clone();
    if let (Some(patch), Some(retained)) = (patch.as_object_mut(), retained.as_object()) {
        for name in retained.keys() {
            patch.entry(name).or_insert(Value::Null);
        }
        patch.insert(REPLACES.to_owned(), json!(replaced));
    }
    patch
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;
    use serde_json::{Value, json};

    use super::{digest, is_choice_on, replacement, same_content, same_input};

    fn parsed(text: &str) -> Value {
        serde_json::from_str(text).expect("JSON")
    }

    #[test]
    #[trace("FR-048-AC-23")]
    fn a_number_that_the_workflow_engine_rewrote_is_the_same_content() {
        for (retained, supplied) in [
            ("1", "1.0"),
            ("1000", "1e3"),
            ("9007199254740992", "9007199254740993"),
        ] {
            assert!(
                same_content(&parsed(retained), &parsed(supplied)),
                "{retained} {supplied}"
            );
        }
        assert!(!same_content(&parsed("1"), &parsed("2")));
        assert!(!same_content(&parsed("1"), &parsed("\"1\"")));
        assert!(!same_content(&parsed("[1,2]"), &parsed("[2,1]")));
        assert!(!same_content(
            &parsed("{\"a\":1}"),
            &parsed("{\"a\":1,\"b\":2}")
        ));
        assert!(!same_content(
            &parsed("{\"a\":null}"),
            &parsed("{\"b\":null}")
        ));
    }

    #[test]
    #[trace("FR-048-AC-23")]
    fn only_the_file_name_of_an_input_is_left_out_of_the_comparison() {
        let input = |source: &str, text: &str| json!({"source": source, "text": text});
        assert!(same_input(&input("/a", "x"), &input("/b", "x")));
        assert!(!same_input(&input("/a", "x"), &input("/a", "y")));
        let nested = |source: &str| json!({"document": {"source": source}});
        assert!(!same_input(&nested("/a"), &nested("/b")));
    }

    #[test]
    #[trace("FR-048-AC-25", "FR-090-AC-5")]
    fn a_choice_without_a_digest_is_taken_only_before_a_replacement() {
        let first = json!({"id": "presentation", "old": 1});
        let first_digest = digest(&first).expect("digest");
        assert!(is_choice_on(&first, None));
        assert!(is_choice_on(&first, Some(&first_digest)));

        let second = replacement(&first, &json!({"id": "presentation"}), &first_digest);
        assert_eq!(second["old"], Value::Null);
        let second_digest = digest(&second).expect("digest");
        assert!(is_choice_on(&second, Some(&second_digest)));
        assert!(!is_choice_on(&second, Some(&first_digest)));
        assert!(!is_choice_on(&second, None));
    }
}
