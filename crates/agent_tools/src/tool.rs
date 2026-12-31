use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Call, ToolError};

/// What a call leaves behind, which decides how much a person should be asked about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Reads,
    /// Changes memories at once. The person reviews and can undo it.
    WritesMemory,
    /// Changes nothing until the person accepts.
    Suggests,
}

/// One thing that an agent can do. `Input` refuses fields that `schema` does not have.
pub(crate) trait Tool {
    type Input: DeserializeOwned;

    const NAME: &'static str;
    const TITLE: &'static str;
    const DESCRIPTION: &'static str;
    const EFFECT: Effect;

    fn schema() -> Value;

    fn run(call: &mut Call<'_>, input: Self::Input) -> Result<String, ToolError>;
}

/// A tool without its types, for whoever speaks to a model.
pub struct Definition {
    pub name: &'static str,
    /// For people.
    pub title: &'static str,
    /// For the model.
    pub description: &'static str,
    pub effect: Effect,
    schema: fn() -> Value,
    run: fn(&mut Call<'_>, Value) -> Result<String, ToolError>,
}

impl Definition {
    pub(crate) const fn of<T: Tool>() -> Self {
        Self {
            name: T::NAME,
            title: T::TITLE,
            description: T::DESCRIPTION,
            effect: T::EFFECT,
            schema: T::schema,
            run: |call, arguments| {
                let input = serde_json::from_value(arguments)
                    .map_err(|error| ToolError::Arguments(error.to_string()))?;
                T::run(call, input)
            },
        }
    }

    /// The JSON Schema of the arguments.
    pub fn schema(&self) -> Value {
        (self.schema)()
    }

    pub(crate) fn run(&self, call: &mut Call<'_>, arguments: Value) -> Result<String, ToolError> {
        (self.run)(call, arguments)
    }
}
