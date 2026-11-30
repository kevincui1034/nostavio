//! A small JSON Schema validator for the subset the task schemas use: `type`, `properties`,
//! `required`, `additionalProperties: false`, `items`, `enum`, `minItems`, `maxItems`,
//! `minLength`, `maxLength`. Claude Code already validates `--json-schema` output; this re-checks
//! it on the host so a wrong shape never reaches the bank. Errors name the path, never the value.

use serde_json::Value;

pub(crate) fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "$")
}

fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "null" => v.is_null(),
        _ => true,
    }
}

fn usize_of(schema: &Value, key: &str) -> Option<usize> {
    schema
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
}

fn check(schema: &Value, v: &Value, path: &str) -> Result<(), String> {
    match schema.get("type") {
        Some(Value::String(t)) if !type_ok(t, v) => {
            return Err(format!("{path}: expected {t}"));
        }
        Some(Value::Array(ts)) if !ts.iter().filter_map(Value::as_str).any(|t| type_ok(t, v)) => {
            return Err(format!("{path}: wrong type"));
        }
        _ => {}
    }
    if let Some(Value::Array(options)) = schema.get("enum")
        && !options.contains(v)
    {
        return Err(format!("{path}: not one of the allowed values"));
    }
    match v {
        Value::Object(map) => {
            let props = schema.get("properties").and_then(Value::as_object);
            if let Some(Value::Array(req)) = schema.get("required") {
                for r in req.iter().filter_map(Value::as_str) {
                    if !map.contains_key(r) {
                        return Err(format!("{path}: missing `{r}`"));
                    }
                }
            }
            let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
            for (k, child) in map {
                match props.and_then(|p| p.get(k)) {
                    Some(s) => check(s, child, &format!("{path}.{k}"))?,
                    None if closed => return Err(format!("{path}: unexpected `{k}`")),
                    None => {}
                }
            }
        }
        Value::Array(items) => {
            if let Some(min) = usize_of(schema, "minItems")
                && items.len() < min
            {
                return Err(format!("{path}: fewer than {min} items"));
            }
            if let Some(max) = usize_of(schema, "maxItems")
                && items.len() > max
            {
                return Err(format!("{path}: more than {max} items"));
            }
            if let Some(item_schema) = schema.get("items") {
                for (i, item) in items.iter().enumerate() {
                    check(item_schema, item, &format!("{path}[{i}]"))?;
                }
            }
        }
        Value::String(s) => {
            let n = s.chars().count();
            if let Some(min) = usize_of(schema, "minLength")
                && n < min
            {
                return Err(format!("{path}: shorter than {min} characters"));
            }
            if let Some(max) = usize_of(schema, "maxLength")
                && n > max
            {
                return Err(format!("{path}: longer than {max} characters"));
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn subset() {
        let s = json!({"type":"object","required":["a"],"additionalProperties":false,
            "properties":{"a":{"type":"array","maxItems":1,"items":{"type":"string","maxLength":3}},
                          "b":{"type":"string","enum":["x","y"]}}});
        assert!(validate(&s, &json!({"a":["abc"]})).is_ok());
        assert!(validate(&s, &json!({"a":["abcd"]})).is_err());
        assert!(validate(&s, &json!({"a":["a","b"]})).is_err());
        assert!(validate(&s, &json!({})).is_err());
        assert!(validate(&s, &json!({"a":[],"c":1})).is_err());
        assert!(validate(&s, &json!({"a":[],"b":"z"})).is_err());
        assert!(validate(&s, &json!([])).is_err());
        let e = validate(&s, &json!({"a":["secret-value"]})).unwrap_err();
        assert!(!e.contains("secret"));
    }
}
