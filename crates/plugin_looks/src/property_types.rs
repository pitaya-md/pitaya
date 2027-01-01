//! The types of properties that plugins declare.

use std::sync::Arc;

use plugin_host::{EncodedProperty, Plugin};
use properties::{
    BaseType, CustomPropertyType, InvalidValue, PropertyCodec, PropertyType, PropertyTypes, Value,
    from_json, to_json,
};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::{shown_name, shown_reason};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WrittenType {
    #[serde(rename = "type")]
    name: String,
    base_type: String,
    display_name: String,
    icon: String,
}

/// A type of property as a plugin declares it.
#[derive(Clone, Debug)]
pub struct DeclaredType {
    /// The name in the declaration, which the plugin knows it by.
    name: String,
    base: BaseType,
    display_name: String,
    icon: String,
}

impl DeclaredType {
    /// Leaves out what is no type.
    pub fn all(declared: &Json) -> Vec<Self> {
        let declared = declared.as_array().into_iter().flatten();
        let read = declared.filter_map(|declared| {
            let read = WrittenType::deserialize(declared)
                .map_err(|error| error.to_string())
                .and_then(Self::read);
            read.inspect_err(|error| log::warn!("a type of property is left out: {error}"))
                .ok()
        });
        read.collect()
    }

    fn read(written: WrittenType) -> Result<Self, String> {
        let name = written.name;
        if name.trim().is_empty() {
            return Err("it has no name".to_owned());
        }
        let base = base_type(&written.base_type)
            .ok_or_else(|| format!("{name} has an unknown base \"{}\"", written.base_type))?;
        let display_name = match shown_name(&written.display_name) {
            empty if empty.is_empty() => shown_name(&name),
            display_name => display_name,
        };
        Ok(Self {
            display_name,
            icon: written.icon.trim_start_matches("lucide-").to_owned(),
            name,
            base,
        })
    }
}

fn base_type(name: &str) -> Option<BaseType> {
    let PropertyType::BuiltIn(built_in) = PropertyType::parse(name) else {
        return None;
    };
    let info = built_in.info();
    (!info.read_only && info.base != BaseType::Tags).then_some(info.base)
}

struct PluginCodec {
    plugin: Arc<Plugin>,
    name: String,
    base: BaseType,
}

/// Whether a property of this base can store the value. Its format is up to the plugin.
fn is_stored_by(base: BaseType, value: &Value) -> bool {
    match base {
        BaseType::Number => match value {
            Value::Integer(_) => true,
            Value::Float(number) => number.is_finite(),
            _ => false,
        },
        BaseType::Checkbox => matches!(value, Value::Bool(_)),
        _ => matches!(value, Value::String(_)),
    }
}

fn wanted(base: BaseType) -> &'static str {
    match base {
        BaseType::Number => "a number",
        BaseType::Checkbox => "true or false",
        _ => "text",
    }
}

impl PropertyCodec for PluginCodec {
    fn encode(&self, value: Value) -> Result<Value, InvalidValue> {
        let call = self.plugin.encode_property(&self.name, &to_json(&value));
        let plugin = self.plugin.id();
        let reason = match call.wait_blocking() {
            Ok(EncodedProperty::Valid(value)) => {
                let value = from_json(&value);
                if is_stored_by(self.base, &value) {
                    return Ok(value);
                }
                let wanted = wanted(self.base);
                format!("{plugin} turned the value into something that is not {wanted}")
            }
            Ok(EncodedProperty::Invalid(reason)) => reason,
            Err(error) => format!("{plugin} could not check the value: {error}"),
        };
        Err(InvalidValue::Rejected(shown_reason(&reason)))
    }
}

/// The built-in types and those that these plugins declare.
pub fn property_types<'a>(
    declared: impl IntoIterator<Item = (&'a Arc<Plugin>, &'a [DeclaredType])>,
) -> PropertyTypes {
    let mut types = PropertyTypes::default();
    for (plugin, declared) in declared {
        for declared in declared {
            let added = types.register(CustomPropertyType {
                name: format!("{}:{}", plugin.id(), declared.name.trim()),
                base: declared.base,
                display_name: declared.display_name.clone(),
                icon: declared.icon.clone(),
                read_only: false,
                codec: Arc::new(PluginCodec {
                    plugin: plugin.clone(),
                    name: declared.name.clone(),
                    base: declared.base,
                }),
            });
            if let Err(error) = added {
                log::warn!("a type of property of {} is left out: {error}", plugin.id());
            }
        }
    }
    types
}
