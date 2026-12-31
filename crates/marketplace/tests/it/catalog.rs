use marketplace::{Browse, Catalog, GroupKind, Kind, ListError, Refusal, Sort};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::support::{FakeWeb, calendar, item};

fn groups(catalog: &Catalog, installed: Option<&str>) -> Vec<GroupKind> {
    let browse = Browse {
        kind: Kind::Plugin,
        query: "cal",
        sort: Sort::default(),
        installed: &[],
    };
    let groups = catalog.browse(&browse, |_| installed.map(str::to_owned));
    groups.iter().map(|group| group.kind).collect()
}

fn block(versions: &Value) -> Value {
    json!({ "id": "calendar", "reason": "It lies", "versions": versions })
}

#[test]
fn what_the_marketplace_takes_back_is_refused() {
    let mut web = FakeWeb::new();
    web.items(&[item("1.1.0", &[])]);
    let catalog = web.catalog();
    let plugin = calendar(&catalog, Kind::Plugin);
    assert_eq!(catalog.check_listed(plugin), Ok(()));
    assert_eq!(catalog.update(plugin, "1.0.0"), Some("1.1.0"));
    assert_eq!(catalog.update(plugin, "1.1.0"), None);
    assert_eq!(groups(&catalog, None), [GroupKind::Available]);
    assert_eq!(groups(&catalog, Some("1.0.0")), [GroupKind::Updates]);

    web.blocks(&json!([block(&json!(["0.9.0"])), block(&json!(["1.1.0"]))]));
    let catalog = web.catalog();
    let plugin = calendar(&catalog, Kind::Plugin);
    assert_eq!(catalog.update(plugin, "1.0.0"), None);
    assert_eq!(catalog.check(plugin, "1.0.0"), Ok(()));
    let refusal = catalog.check_listed(plugin).unwrap_err();
    assert!(matches!(refusal, Refusal::Version { .. }));

    let everything = json!({ "id": "calendar", "reason": "It lies" });
    web.blocks(&json!([block(&json!(["0.9.0"])), everything]));
    let catalog = web.catalog();
    let refusal = catalog.check(calendar(&catalog, Kind::Plugin), "1.0.0");
    assert!(matches!(refusal, Err(Refusal::Removed { .. })));
    assert_eq!(groups(&catalog, None), []);
    assert_eq!(groups(&catalog, Some("1.0.0")), [GroupKind::Installed]);

    web.blocks(&json!([{ "id": "calendar" }]));
    let refusal = web.package(Kind::Plugin).unwrap_err();
    assert!(
        refusal.to_string().contains("could not be read"),
        "{refusal}"
    );
}

#[test]
fn what_the_author_took_down_is_not_offered() {
    let mut web = FakeWeb::new();
    let mut gone = item("1.1.0", &[]);
    gone["available"] = json!(false);
    web.items(&[gone]);
    let catalog = web.catalog();
    let plugin = calendar(&catalog, Kind::Plugin);
    assert_eq!(catalog.update(plugin, "1.0.0"), None);
    let refusal = catalog.check_listed(plugin).unwrap_err();
    assert!(matches!(refusal, Refusal::Unavailable(_)));
    assert_eq!(groups(&catalog, Some("1.0.0")), [GroupKind::Installed]);
}

#[test]
fn the_last_lists_stay_when_the_web_does_not_answer() {
    let mut web = FakeWeb::new();
    web.items(&[item("1.0.0", &[])]);
    web.blocks(&json!([block(&json!(["1.0.0"]))]));
    let catalog = web.catalog();
    assert_eq!(Catalog::saved(web.lists.path()).unwrap(), catalog);

    web.lose_blocks();
    let catalog = web.catalog();
    let refusal = catalog.check_listed(calendar(&catalog, Kind::Plugin));
    assert_eq!(refusal, Err(Refusal::NoBlockList));
    let saved = Catalog::saved(web.lists.path()).unwrap();
    let refusal = saved.check_listed(calendar(&saved, Kind::Plugin));
    assert!(matches!(refusal, Err(Refusal::Version { .. })));
}

#[test]
fn items_that_this_app_cannot_use_are_left_out() {
    let mut web = FakeWeb::new();
    let with = |field: &str, value: Value| {
        let mut item = item("1.0.0", &[]);
        item[field] = value;
        item
    };
    web.items(&[
        with("id", json!("../notes")),
        with("id", json!(".hidden")),
        with("repository", json!("ana/../../b")),
        with("repository", json!("https://elsewhere.dev/ana/a")),
        with("tag", json!("../../b")),
        with("permissions", json!(["everything"])),
        with("kind", json!("template")),
        json!("text"),
        with("name", json!("Good")),
    ]);
    let catalog = web.catalog();
    let known: Vec<_> = catalog.entries(Kind::Plugin).map(|it| &it.name).collect();
    assert_eq!(known, ["Good"]);

    web.put_newer_format();
    let error = Catalog::fetch(&web, web.lists.path()).unwrap_err();
    assert!(matches!(error, ListError::Format), "{error}");
}
