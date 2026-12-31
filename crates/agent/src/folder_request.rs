use agent_tools::ToolError;
use language_model::{Call, Item, Tool};
use serde_json::json;
use vault::VaultPath;

use crate::Pip;

pub const ASK_FOR_FOLDER: &str = "ask_for_folder";
const REFUSED: &str = "The user did not give you a folder. Go on without it, and do not ask again.";

/// Pip wants to read a folder that is closed. Only a person can answer, so the turn ends until then.
pub(crate) struct FolderRequest {
    call: String,
    folder: String,
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: ASK_FOR_FOLDER.to_owned(),
        description: "Asks the user to let you read one folder, for this conversation only. Use it \
            when what you need is in none of the places that you can read. Say in one sentence before \
            it what you look for."
            .to_owned(),
        schema: json!({
            "type": "object",
            "properties": {
                "folder": {
                    "type": "string",
                    "description": "Its path, or the name that the user would know it by."
                }
            },
            "required": ["folder"],
            "additionalProperties": false
        }),
    }
}

fn given(folder: &VaultPath) -> String {
    format!(
        "You can read `{folder}` now, with all that is below it, in this conversation only. `recall` \
         searches there too."
    )
}

impl Pip {
    /// The folder that Pip asks for, as the model wrote it. It may not exist.
    pub fn asks_for(&self) -> Option<&str> {
        self.requests.front().map(|request| request.folder.as_str())
    }

    /// The person gave this folder, or nothing. [`Pip::go_on`] continues once no request is left.
    pub fn answer_request(&mut self, folder: Option<VaultPath>) -> Result<(), ToolError> {
        let given = folder.as_ref().map(given);
        if let Some(folder) = folder {
            self.toolbox.lent().add(folder)?;
        }
        if let Some(request) = self.requests.pop_front() {
            self.close_request(request.call, given);
        }
        while let Some(request) = self.requests.pop_front() {
            match self.reaches(&request.folder) {
                Some(answer) => self.close_request(request.call, Some(answer)),
                None => {
                    self.requests.push_front(request);
                    break;
                }
            }
        }
        Ok(())
    }

    /// Keeps the call for the person, or answers it when they have nothing to decide.
    pub(crate) fn request_folder(&mut self, call: Call) {
        let folder = call.arguments.get("folder").and_then(|name| name.as_str());
        let Some(folder) = folder.map(str::trim).filter(|name| !name.is_empty()) else {
            self.conversation.items.push(Item::Result {
                call: call.id,
                text: "Error: `folder` is missing.".to_owned(),
                worked: false,
            });
            return;
        };
        match self.reaches(folder) {
            Some(answer) => self.close_request(call.id, Some(answer)),
            None => self.requests.push_back(FolderRequest {
                call: call.id,
                folder: folder.to_owned(),
            }),
        }
    }

    fn reaches(&self, folder: &str) -> Option<String> {
        let folder = VaultPath::parse(folder.trim_matches('/')).ok()?;
        self.toolbox.reaches(&folder).then(|| given(&folder))
    }

    fn close_request(&mut self, call: String, answer: Option<String>) {
        self.conversation.items.push(Item::Result {
            call,
            worked: answer.is_some(),
            text: answer.unwrap_or_else(|| REFUSED.to_owned()),
        });
    }
}
