//! The settings of a file in the engine's shape, and back: the patch an
//! engine merges into its defaults, as JSON (`ImmersiveMapSettingsData`'s
//! keys, a colour `[r, g, b]`, a curve `{ "15": 0.2 }`, a union
//! `{ "kind": "elastic", … }`, a null where a setting is null).

use prost_reflect::{
    DynamicMessage, FieldDescriptor, Kind, MapKey, MessageDescriptor, ReflectMessage, Value,
};
use serde_json::{Map, Number, Value as Json};

use crate::check::Problem;
use crate::schema::{
    Shape, enum_number, is_nullable, is_numeric, literal, oneof_key, settings_descriptor, shape,
    variant,
};

/// The settings of a file as the patch the engine merges into its defaults.
pub fn to_engine_json(settings: &DynamicMessage) -> Json {
    message_to_json(settings)
}

/// The `Settings` message of a patch in the engine's shape. A key the
/// schema does not have, or a value of the wrong type, is a problem.
pub fn from_engine_json(patch: &Json) -> Result<DynamicMessage, Problem> {
    message_from_json(&settings_descriptor(), patch, "")
}

/// A number written as the engine writes a stop's zoom (`"15"`, `"15.5"`).
pub(crate) fn number_key(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// A number as JSON writes it from the engine: a whole one without a point.
fn number(value: f64) -> Json {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return Json::from(value as i64);
    }
    Number::from_f64(value)
        .map(Json::Number)
        .unwrap_or(Json::Null)
}

fn message_to_json(m: &DynamicMessage) -> Json {
    let d = m.descriptor();
    match shape(&d) {
        Shape::Tuple => Json::Array(
            d.fields()
                .map(|f| number(m.get_field(&f).as_f64().unwrap_or(0.0)))
                .collect(),
        ),
        Shape::NumberRecord => {
            let records = d.fields().next().expect("the stops");
            let mut out = Map::new();
            for item in m.get_field(&records).as_list().unwrap_or_default() {
                let entry = item.as_message().expect("a stop");
                let mut values = entry
                    .descriptor()
                    .fields()
                    .map(|f| entry.get_field(&f).as_f64().unwrap_or(0.0))
                    .collect::<Vec<_>>()
                    .into_iter();
                let (key, value) = (values.next().unwrap_or(0.0), values.next().unwrap_or(0.0));
                out.insert(number_key(key), number(value));
            }
            Json::Object(out)
        }
        Shape::StringRecord => {
            let entries = d.fields().next().expect("the entries");
            let mut pairs: Vec<(String, String)> = m
                .get_field(&entries)
                .as_map()
                .map(|map| {
                    map.iter()
                        .map(|(k, v)| {
                            (
                                k.as_str().unwrap_or_default().to_owned(),
                                v.as_str().unwrap_or_default().to_owned(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            pairs.sort();
            Json::Object(
                pairs
                    .into_iter()
                    .map(|(k, v)| (k, Json::String(v)))
                    .collect(),
            )
        }
        Shape::List => {
            let items = d.get_field_by_name("items").expect("items");
            Json::Array(
                m.get_field(&items)
                    .as_list()
                    .unwrap_or_default()
                    .iter()
                    .map(|v| value_to_json(&items, v))
                    .collect(),
            )
        }
        Shape::Union => {
            let Some(chosen) = d.fields().find(|f| m.has_field(f)) else {
                return Json::Object(Map::new());
            };
            let mut out =
                match message_to_json(m.get_field(&chosen).as_message().expect("a variant")) {
                    Json::Object(o) => o,
                    _ => Map::new(),
                };
            let mut with_kind = Map::new();
            with_kind.insert(
                "kind".into(),
                Json::String(variant(&chosen).unwrap_or_default()),
            );
            with_kind.append(&mut out);
            Json::Object(with_kind)
        }
        Shape::Group => {
            let mut out = Map::new();
            for f in d.fields() {
                if let Some(oneof) = f.containing_oneof().filter(is_nullable) {
                    if !m.has_field(&f) {
                        continue;
                    }
                    let value = if f.name().ends_with("_null") {
                        Json::Null
                    } else {
                        value_to_json(&f, &m.get_field(&f))
                    };
                    out.insert(oneof_key(&oneof), value);
                } else if m.has_field(&f) {
                    out.insert(
                        f.json_name().to_owned(),
                        value_to_json(&f, &m.get_field(&f)),
                    );
                }
            }
            Json::Object(out)
        }
    }
}

fn value_to_json(field: &FieldDescriptor, value: &Value) -> Json {
    match value {
        Value::F64(v) => number(*v),
        Value::Bool(v) => Json::Bool(*v),
        Value::String(v) => Json::String(v.clone()),
        Value::U32(v) => Json::from(*v),
        Value::EnumNumber(n) => {
            let Kind::Enum(e) = field.kind() else {
                return Json::Null;
            };
            let lit = literal(&e, *n).unwrap_or_default();
            if is_numeric(&e) {
                lit.parse::<f64>().map(number).unwrap_or(Json::Null)
            } else {
                Json::String(lit)
            }
        }
        Value::Message(m) => message_to_json(m),
        Value::List(items) => Json::Array(items.iter().map(|v| value_to_json(field, v)).collect()),
        _ => Json::Null,
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn problem(path: &str, message: impl Into<String>) -> Problem {
    Problem {
        path: path.to_owned(),
        message: message.into(),
    }
}

fn as_object<'a>(json: &'a Json, path: &str) -> Result<&'a Map<String, Json>, Problem> {
    json.as_object()
        .ok_or_else(|| problem(path, "an object was expected"))
}

fn as_f64(json: &Json, path: &str) -> Result<f64, Problem> {
    json.as_f64()
        .ok_or_else(|| problem(path, "a number was expected"))
}

fn message_from_json(
    d: &MessageDescriptor,
    json: &Json,
    path: &str,
) -> Result<DynamicMessage, Problem> {
    let mut m = DynamicMessage::new(d.clone());
    match shape(d) {
        Shape::Tuple => {
            let items = json
                .as_array()
                .ok_or_else(|| problem(path, "an array of numbers was expected"))?;
            if items.len() != d.fields().len() {
                return Err(problem(
                    path,
                    format!(
                        "{} numbers were expected, not {}",
                        d.fields().len(),
                        items.len()
                    ),
                ));
            }
            for (f, item) in d.fields().zip(items) {
                m.set_field(&f, Value::F64(as_f64(item, path)?));
            }
        }
        Shape::NumberRecord => {
            let records = d.fields().next().expect("the stops");
            let entry_d = records.kind().as_message().expect("a stop").clone();
            let mut stops = Vec::new();
            for (key, value) in as_object(json, path)? {
                let k: f64 = key
                    .parse()
                    .map_err(|_| problem(path, format!("the key {key:?} is not a number")))?;
                stops.push((k, as_f64(value, &format!("{path}[{key}]"))?));
            }
            // Written by the key, so that every port writes a record in the same bytes.
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut list = Vec::new();
            for (k, v) in stops {
                let mut entry = DynamicMessage::new(entry_d.clone());
                let mut fields = entry_d.fields();
                entry.set_field(&fields.next().expect("key"), Value::F64(k));
                entry.set_field(&fields.next().expect("value"), Value::F64(v));
                list.push(Value::Message(entry));
            }
            m.set_field(&records, Value::List(list));
        }
        Shape::StringRecord => {
            let entries = d.fields().next().expect("the entries");
            let mut map = std::collections::HashMap::new();
            for (key, value) in as_object(json, path)? {
                let v = value
                    .as_str()
                    .ok_or_else(|| problem(&join(path, key), "a string was expected"))?;
                map.insert(MapKey::String(key.clone()), Value::String(v.to_owned()));
            }
            m.set_field(&entries, Value::Map(map));
        }
        Shape::List => {
            let items_field = d.get_field_by_name("items").expect("items");
            let items = json
                .as_array()
                .ok_or_else(|| problem(path, "an array was expected"))?;
            let values = items
                .iter()
                .enumerate()
                .map(|(i, item)| scalar_or_message(&items_field, item, &format!("{path}[{i}]")))
                .collect::<Result<Vec<_>, _>>()?;
            m.set_field(&items_field, Value::List(values));
        }
        Shape::Union => {
            let object = as_object(json, path)?;
            let kind = object
                .get("kind")
                .and_then(Json::as_str)
                .ok_or_else(|| problem(path, "a kind was expected"))?;
            let chosen = d
                .fields()
                .find(|f| variant(f).as_deref() == Some(kind))
                .ok_or_else(|| problem(&join(path, "kind"), format!("no kind {kind:?}")))?;
            let mut rest = object.clone();
            rest.remove("kind");
            let variant_d = chosen.kind().as_message().expect("a variant").clone();
            m.set_field(
                &chosen,
                Value::Message(message_from_json(&variant_d, &Json::Object(rest), path)?),
            );
        }
        Shape::Group => {
            for (key, value) in as_object(json, path)? {
                let here = join(path, key);
                let nullable = d.oneofs().find(|o| is_nullable(o) && oneof_key(o) == *key);
                if let Some(oneof) = nullable {
                    let member = |suffix: &str| {
                        oneof
                            .fields()
                            .find(|f| f.name().ends_with(suffix))
                            .expect("a nullable member")
                    };
                    if value.is_null() {
                        m.set_field(&member("_null"), Value::EnumNumber(0));
                    } else {
                        let f = member("_value");
                        m.set_field(&f, scalar_or_message(&f, value, &here)?);
                    }
                    continue;
                }
                let f = d
                    .fields()
                    .find(|f| {
                        f.json_name() == key && f.containing_oneof().filter(is_nullable).is_none()
                    })
                    .ok_or_else(|| problem(&here, "no such setting"))?;
                m.set_field(&f, scalar_or_message(&f, value, &here)?);
            }
        }
    }
    Ok(m)
}

fn scalar_or_message(f: &FieldDescriptor, json: &Json, path: &str) -> Result<Value, Problem> {
    Ok(match f.kind() {
        Kind::Double => Value::F64(as_f64(json, path)?),
        Kind::Bool => Value::Bool(
            json.as_bool()
                .ok_or_else(|| problem(path, "true or false was expected"))?,
        ),
        Kind::String => Value::String(
            json.as_str()
                .ok_or_else(|| problem(path, "a string was expected"))?
                .to_owned(),
        ),
        Kind::Enum(e) => {
            let lit = if is_numeric(&e) {
                number_key(as_f64(json, path)?)
            } else {
                json.as_str()
                    .ok_or_else(|| problem(path, "a string was expected"))?
                    .to_owned()
            };
            Value::EnumNumber(
                enum_number(&e, &lit)
                    .ok_or_else(|| problem(path, format!("{lit:?} is not one of the values")))?,
            )
        }
        Kind::Message(d) => Value::Message(message_from_json(&d, json, path)?),
        other => return Err(problem(path, format!("a {other:?} is not a setting"))),
    })
}
