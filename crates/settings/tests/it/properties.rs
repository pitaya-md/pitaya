//! Files that people and other programs edited: any JSON at all, in any place.

use proptest::{collection, prelude::*, sample::select};
use serde_json::{Map, Value};
use settings::{ColorScheme, DeviceSettings, FontFamily, SettingsFile, TabSize, VaultSettings};

fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        (-30i64..3000).prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        select(vec![
            "", "dark", "custom", "09:00", "99:99", "mod+k", "mod+", "at"
        ])
        .prop_map(Value::from),
        ".{0,8}".prop_map(Value::from),
    ];
    leaf.prop_recursive(2, 8, 4, |inner| {
        prop_oneof![
            collection::vec(inner.clone(), 0..3).prop_map(Value::from),
            object("[a-z]{0,4}", inner).prop_map(Value::Object),
        ]
    })
}

fn object(
    key: impl Strategy<Value = String>,
    value: impl Strategy<Value = Value>,
) -> impl Strategy<Value = Map<String, Value>> {
    collection::vec((key, value), 0..5).prop_map(|entries| entries.into_iter().collect())
}

/// An object with the sections and keys of the settings, and others.
fn edited(keys: &'static [&'static str]) -> impl Strategy<Value = Map<String, Value>> {
    let known = keys.iter().filter_map(|key| key.split_once('.'));
    let (sections, names): (Vec<_>, Vec<_>) = known.unzip();
    let section = prop_oneof![5 => select(sections).prop_map(str::to_owned), 1 => "[a-z]{1,4}"];
    let name = prop_oneof![5 => select(names).prop_map(str::to_owned), 1 => "[a-z]{1,4}"];
    let values = prop_oneof![
        5 => object(name, any_json()).prop_map(Value::Object),
        1 => any_json(),
    ];
    object(section, values)
}

/// `after` has everything of `before` except at the paths that changed.
fn assert_kept(before: &Map<String, Value>, after: &Map<String, Value>, changed: &[(&str, &str)]) {
    for (section, old) in before {
        let is_changed = |key: &str| changed.contains(&(section, key));
        match (old, &after[section]) {
            (Value::Object(old), Value::Object(new)) => {
                for (key, value) in old.iter().filter(|(key, _)| !is_changed(key)) {
                    assert_eq!(&new[key], value);
                }
            }
            (old, new) => {
                let is_replaced = changed.iter().any(|(changed, _)| changed == section);
                assert!(is_replaced || old == new);
            }
        }
    }
}

proptest! {
    #[test]
    fn a_change_touches_nothing_else(
        before in edited(VaultSettings::KEYS),
        scheme in select(vec![ColorScheme::Light, ColorScheme::Dark, ColorScheme::System]),
        size in 0f64..20.,
        font in "[A-Za-z ]{1,9}",
    ) {
        let mut after = before.clone();
        let change = |settings: &mut VaultSettings| {
            settings.appearance.color_scheme = scheme;
            settings.appearance.editor_font_family = FontFamily::named(&font);
            settings.editor.tab_size = TabSize::clamped(size);
        };
        let returned = VaultSettings::change(&mut after, change);
        let mut expected = VaultSettings::read(&before);
        change(&mut expected);
        prop_assert_eq!(&returned, &expected);
        prop_assert_eq!(&VaultSettings::read(&after), &expected);
        assert_kept(&before, &after, &[
            ("appearance", "colorscheme"),
            ("appearance", "editorFontFamily"),
            ("editor", "tabSize"),
        ]);

        let again = after.clone();
        VaultSettings::change(&mut after, change);
        prop_assert_eq!(after, again);
    }

    #[test]
    fn the_device_file_survives_a_change(before in edited(DeviceSettings::KEYS)) {
        let mut after = before.clone();
        DeviceSettings::change(&mut after, |settings| {
            settings.updates.auto_check = !settings.updates.auto_check;
        });
        prop_assert_ne!(DeviceSettings::read(&after), DeviceSettings::read(&before));
        assert_kept(&before, &after, &[("updates", "autoCheck")]);
    }
}
