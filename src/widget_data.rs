use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Number,
    Image,
}

impl FieldKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Text => "Texto",
            Self::Number => "Número",
            Self::Image => "Imagen (URL)",
        }
    }

    fn discord_type(&self) -> u64 {
        match self {
            Self::Text => 1,
            Self::Number => 2,
            Self::Image => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DynamicField {
    pub name: String,
    pub kind: FieldKind,
    pub value: String,
}

fn first_config(value: &Value) -> Option<&Value> {
    value
        .as_array()
        .and_then(|items| items.first())
        .or(Some(value))
}

pub fn config_metadata(value: &Value) -> Option<(String, String)> {
    let config = first_config(value)?;
    let id = config.get("config_id")?.as_str()?.to_owned();
    let status = config
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("desconocido")
        .to_owned();
    Some((id, status))
}

pub fn extract_fields(value: &Value) -> (Vec<DynamicField>, Vec<String>) {
    let mut found = BTreeMap::<String, FieldKind>::new();
    let mut errors = Vec::new();
    let configs: Vec<&Value> = value
        .as_array()
        .map(|items| items.iter().collect())
        .unwrap_or_else(|| vec![value]);

    for config in configs {
        let Some(surfaces) = config.get("surfaces").and_then(Value::as_object) else {
            continue;
        };
        for (surface_name, surface) in surfaces {
            let Some(components) = surface.get("components").and_then(Value::as_object) else {
                continue;
            };
            for (component_name, component) in components {
                let Some(fields) = component.get("fields").and_then(Value::as_object) else {
                    continue;
                };
                for (field_name, field) in fields {
                    if field.get("value_type").and_then(Value::as_str) != Some("data") {
                        continue;
                    }
                    let Some(name) = field.get("value").and_then(Value::as_str) else {
                        continue;
                    };
                    if name.trim().is_empty() {
                        continue;
                    }
                    let presentation = field
                        .get("presentation_type")
                        .and_then(Value::as_str)
                        .unwrap_or("text");
                    let kind = match presentation {
                        "image" => FieldKind::Image,
                        "text" => FieldKind::Text,
                        _ => FieldKind::Number,
                    };
                    if let Some(previous) = found.get(name) {
                        if previous != &kind {
                            errors.push(format!(
                                "El campo «{name}» usa tipos incompatibles en {surface_name}.{component_name}.{field_name}."
                            ));
                        }
                    } else {
                        found.insert(name.to_owned(), kind);
                    }
                }
            }
        }
    }

    let fields = found
        .into_iter()
        .map(|(name, kind)| DynamicField {
            name,
            kind,
            value: String::new(),
        })
        .collect();
    (fields, errors)
}

pub fn sample_json(fields: &[DynamicField]) -> Value {
    let dynamic = fields
        .iter()
        .map(|field| {
            let value = match field.kind {
                FieldKind::Number => field
                    .value
                    .trim()
                    .parse::<f64>()
                    .map(Value::from)
                    .unwrap_or_else(|_| Value::String(field.value.clone())),
                _ => Value::String(field.value.clone()),
            };
            json!({
                "type": field.kind.discord_type(),
                "name": field.name,
                "value": value,
            })
        })
        .collect::<Vec<_>>();
    json!({ "data": { "dynamic": dynamic } })
}

pub fn validate_sample(sample: &Value, specs: &[DynamicField]) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(entries) = sample
        .get("data")
        .and_then(|data| data.get("dynamic"))
        .and_then(Value::as_array)
    else {
        return vec!["Falta el arreglo data.dynamic en el JSON de muestra.".to_owned()];
    };

    let expected: HashMap<&str, &DynamicField> = specs
        .iter()
        .map(|field| (field.name.as_str(), field))
        .collect();
    let mut seen = HashSet::new();

    for entry in entries {
        let Some(name) = entry.get("name").and_then(Value::as_str) else {
            errors.push("Hay una entrada dinámica sin nombre.".to_owned());
            continue;
        };
        if !seen.insert(name) {
            errors.push(format!("El campo «{name}» aparece más de una vez."));
        }
        let Some(spec) = expected.get(name) else {
            errors.push(format!(
                "El campo «{name}» no existe en la configuración del widget."
            ));
            continue;
        };
        let actual_type = entry.get("type").and_then(Value::as_u64);
        if actual_type != Some(spec.kind.discord_type()) {
            errors.push(format!(
                "«{name}» debe usar type {} ({}).",
                spec.kind.discord_type(),
                spec.kind.label()
            ));
        }
        let Some(value) = entry.get("value") else {
            errors.push(format!("«{name}» no contiene un valor."));
            continue;
        };
        match spec.kind {
            FieldKind::Text => {
                if value.as_str().is_none_or(|text| text.trim().is_empty()) {
                    errors.push(format!("«{name}» necesita un texto."));
                }
            }
            FieldKind::Number => {
                if !value.is_number() {
                    errors.push(format!("«{name}» necesita un valor numérico."));
                }
            }
            FieldKind::Image => {
                let valid = value.as_str().is_some_and(|url| {
                    let lower = url.to_ascii_lowercase();
                    lower.starts_with("https://") || lower.starts_with("http://")
                });
                if !valid {
                    errors.push(format!("«{name}» necesita una URL HTTP o HTTPS."));
                }
            }
        }
    }

    for field in specs {
        if !seen.contains(field.name.as_str()) {
            errors.push(format!("Falta el campo dinámico «{}».", field.name));
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_discord_sample_shape() {
        let fields = vec![DynamicField {
            name: "nivel".to_owned(),
            kind: FieldKind::Number,
            value: "42".to_owned(),
        }];
        let sample = sample_json(&fields);
        assert_eq!(sample["data"]["dynamic"][0]["type"], 2);
        assert_eq!(sample["data"]["dynamic"][0]["value"], 42.0);
    }

    #[test]
    fn reports_missing_fields() {
        let specs = vec![DynamicField {
            name: "nombre".to_owned(),
            kind: FieldKind::Text,
            value: String::new(),
        }];
        let errors = validate_sample(&json!({"data":{"dynamic":[]}}), &specs);
        assert_eq!(errors.len(), 1);
    }
}
