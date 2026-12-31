use pretty_assertions::assert_eq;
use serde_json::{Map, Value, json};
use settings::{Hotkey, Overrides, Scope, SettingsFile, Shortcut};

fn hotkey(id: &str, scope: Scope, defaults: &[&str]) -> Hotkey {
    let sequence = |keys: &&str| keys.split(' ').map(shortcut).collect();
    Hotkey {
        id: id.into(),
        scope,
        defaults: defaults.iter().map(sequence).collect(),
    }
}

fn shortcut(text: &str) -> Shortcut {
    Shortcut::parse(text).unwrap()
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn keys(overrides: &Overrides, hotkey: &Hotkey) -> Vec<String> {
    let keys = overrides.keys(hotkey).into_iter();
    keys.map(|sequence| sequence.iter().map(ToString::to_string).collect::<Vec<_>>())
        .map(|sequence| sequence.join(" "))
        .collect()
}

#[test]
fn overrides_take_the_place_of_every_default() {
    let command = hotkey("a", Scope::Global, &["ctrl+tab", "mod+k mod+b"]);
    let effective = |stored| keys(&Overrides::read(&object(stored)), &command);
    assert_eq!(effective(json!({})), ["ctrl+tab", "mod+k mod+b"]);
    assert_eq!(effective(json!({"a": {"keys": "Mod+J"}})), ["mod+j"]);
    assert!(effective(json!({"a": {"keys": ""}})).is_empty());
    assert!(effective(json!({"a": {"keys": "mod+j", "enabled": false}})).is_empty());
    assert_eq!(
        effective(json!({"a": {"keys": 3, "enabled": true}})).len(),
        2
    );
}

#[test]
fn changes_only_the_commands_that_the_user_changed() {
    let new_note = hotkey("file.new", Scope::Global, &["mod+n"]);
    let find = hotkey("find", Scope::Editor, &["mod+f"]);
    let mut stored = object(json!({
        "plugin:gone": {"keys": "mod+u", "enabled": true},
        "file.new": {"keys": 7, "note": "mine"},
        "odd": null,
    }));
    Overrides::change(&mut stored, |overrides| {
        overrides.assign(&new_note, Some(shortcut("mod+shift+n")));
        overrides.assign(&find, None);
    });
    let gone = json!({"keys": "mod+u", "enabled": true});
    assert_eq!(
        Value::Object(stored.clone()),
        json!({
            "plugin:gone": gone,
            "file.new": {"keys": "mod+shift+n", "note": "mine", "enabled": true},
            "odd": null,
            "find": {"keys": "", "enabled": true},
        })
    );

    Overrides::change(&mut stored, |overrides| {
        overrides.assign(&new_note, Some(shortcut("mod+n")));
        overrides.reset("find");
    });
    assert_eq!(
        Value::Object(stored),
        json!({"plugin:gone": gone, "odd": null})
    );
}
