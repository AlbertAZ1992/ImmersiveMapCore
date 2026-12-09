//! The check of a file against its schema: every number finite and in its
//! `range`, every enum one of its values, every union of one variant, every
//! curve of stops at distinct zooms, and whatever is written whole (a list's
//! item) complete.

use prost_reflect::{DynamicMessage, FieldDescriptor, Kind, ReflectMessage, Value};

use crate::StyleFile;
use crate::engine_json::number_key;
use crate::schema::{Shape, is_nullable, oneof_key, range, shape};

/// A value a file may not hold, at its path in the engine's settings
/// (`scene.groundFog.maximumOpacity[zoom 10]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Everything in the file the schema does not allow; none for a good file.
pub fn check(file: &StyleFile) -> Vec<Problem> {
    let mut problems = Vec::new();
    check_message(&file.settings, "", None, false, &mut problems);
    let mut names = std::collections::HashSet::new();
    for (i, asset) in file.assets.iter().enumerate() {
        let path = format!("assets[{i}]");
        if asset.name.is_empty() {
            problems.push(Problem {
                path,
                message: "an asset needs a name".into(),
            });
        } else if !names.insert(asset.name.as_str()) {
            problems.push(Problem {
                path,
                message: format!("a second asset named {:?}", asset.name),
            });
        }
    }
    problems
}

type Bounds = (Option<f64>, Option<f64>);

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

fn check_number(value: f64, bounds: Option<Bounds>, path: &str, problems: &mut Vec<Problem>) {
    if !value.is_finite() {
        problems.push(Problem {
            path: path.to_owned(),
            message: format!("{value} is not a finite number"),
        });
        return;
    }
    let Some((min, max)) = bounds else { return };
    let below = min.is_some_and(|m| value < m);
    let above = max.is_some_and(|m| value > m);
    if below || above {
        let message = match (min, max) {
            (Some(min), Some(max)) => format!("{value} is out of its range {min}…{max}"),
            (Some(min), None) => format!("{value} is out of its range: at least {min}"),
            (_, max) => format!(
                "{value} is out of its range: at most {}",
                max.unwrap_or_default()
            ),
        };
        problems.push(Problem {
            path: path.to_owned(),
            message,
        });
    }
}

/// `values_range`: the range of a curve's values, from the field holding it.
/// `complete`: the message is written whole, so every field must be there.
fn check_message(
    m: &DynamicMessage,
    path: &str,
    values_range: Option<Bounds>,
    complete: bool,
    problems: &mut Vec<Problem>,
) {
    let d = m.descriptor();
    match shape(&d) {
        Shape::Tuple => {
            for f in d.fields() {
                check_number(
                    m.get_field(&f).as_f64().unwrap_or(0.0),
                    range(&f),
                    &format!("{path}.{}", f.name()),
                    problems,
                );
            }
        }
        Shape::NumberRecord => {
            let records = d.fields().next().expect("the stops");
            let items = m.get_field(&records);
            let items = items.as_list().unwrap_or_default();
            let curve = d.name() == "ZoomCurve";
            if curve && items.is_empty() {
                problems.push(Problem {
                    path: path.to_owned(),
                    message: "a curve needs at least one stop".into(),
                });
            }
            let mut keys = Vec::new();
            for item in items {
                let entry = item.as_message().expect("a stop");
                let entry_d = entry.descriptor();
                let mut fields = entry_d.fields();
                let (key_field, value_field) =
                    (fields.next().expect("key"), fields.next().expect("value"));
                let key = entry.get_field(&key_field).as_f64().unwrap_or(0.0);
                let here = if curve {
                    format!("{path}[zoom {}]", number_key(key))
                } else {
                    format!("{path}[{}]", number_key(key))
                };
                check_number(key, range(&key_field), &here, problems);
                check_number(
                    entry.get_field(&value_field).as_f64().unwrap_or(0.0),
                    values_range,
                    &here,
                    problems,
                );
                if keys.contains(&key) {
                    problems.push(Problem {
                        path: here,
                        message: "a second stop at this zoom".into(),
                    });
                } else {
                    keys.push(key);
                }
            }
        }
        Shape::StringRecord => {}
        Shape::List => {
            let items_field = d.get_field_by_name("items").expect("items");
            for (i, item) in m
                .get_field(&items_field)
                .as_list()
                .unwrap_or_default()
                .iter()
                .enumerate()
            {
                check_value(&items_field, item, &format!("{path}[{i}]"), true, problems);
            }
        }
        Shape::Union => match d.fields().find(|f| m.has_field(f)) {
            Some(f) => check_value(&f, &m.get_field(&f), path, complete, problems),
            None => problems.push(Problem {
                path: path.to_owned(),
                message: "no kind is chosen".into(),
            }),
        },
        Shape::Group => {
            for f in d.fields() {
                if let Some(oneof) = f.containing_oneof().filter(is_nullable) {
                    let here = join(path, &oneof_key(&oneof));
                    if f.name().ends_with("_value") {
                        if m.has_field(&f) {
                            check_value(&f, &m.get_field(&f), &here, complete, problems);
                        } else if complete && !oneof.fields().any(|o| m.has_field(&o)) {
                            problems.push(Problem {
                                path: here,
                                message: "missing: it is written whole".into(),
                            });
                        }
                    }
                    continue;
                }
                let here = join(path, f.json_name());
                if m.has_field(&f) {
                    check_value(&f, &m.get_field(&f), &here, complete, problems);
                } else if complete {
                    problems.push(Problem {
                        path: here,
                        message: "missing: it is written whole".into(),
                    });
                }
            }
        }
    }
}

fn check_value(
    f: &FieldDescriptor,
    value: &Value,
    path: &str,
    complete: bool,
    problems: &mut Vec<Problem>,
) {
    match value {
        Value::F64(v) => check_number(*v, range(f), path, problems),
        Value::EnumNumber(n) => {
            if let Kind::Enum(e) = f.kind()
                && (*n == 0 || e.get_value(*n).is_none())
            {
                problems.push(Problem {
                    path: path.to_owned(),
                    message: format!("{n} is not one of {}'s values", e.name()),
                });
            }
        }
        Value::Message(m) => check_message(m, path, range(f), complete, problems),
        Value::List(items) => {
            for (i, item) in items.iter().enumerate() {
                check_value(f, item, &format!("{path}[{i}]"), complete, problems);
            }
        }
        _ => {}
    }
}
