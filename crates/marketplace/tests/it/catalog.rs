use marketplace::{Browse, Catalog, GroupKind, Kind, Refusal, Sort};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::support::{FakeWeb, calendar};

fn groups(catalog: &Catalog, installed: Option<&str>) -> Vec<GroupKind> {
    let browse = Browse {
        kind: Kind::Plugin,
        query: "cal",
        sort: Sort::Votes,
        installed: &[],
    };
    let groups = catalog.browse(&browse, |_| installed.map(str::to_owned));
    groups.iter().map(|group| group.kind).collect()
}

#[test]
fn what_the_registry_takes_back_is_refused() {
    let mut web = FakeWeb::new();
    web.registry(
        "data/stats.json",
        &json!({ "plugins": { "calendar": { "latest": "v1.1.0" } }, "themes": {} }),
    );
    let catalog = web.catalog();
    let plugin = calendar(&catalog, Kind::Plugin);
    assert_eq!(catalog.check(plugin, None), Ok(()));
    assert_eq!(catalog.update(plugin, "1.0.0"), Some("1.1.0"));
    assert_eq!(catalog.update(plugin, "1.1.0"), None);
    assert_eq!(groups(&catalog, None), [GroupKind::Available]);
    assert_eq!(groups(&catalog, Some("1.0.0")), [GroupKind::Updates]);

    let block = |versions| json!([{ "kind": "plugin", "id": "calendar", "reason": "It lies", "versions": versions }]);
    web.registry("main/blocked.json", &block(json!(["1.1.0"])));
    let catalog = web.catalog();
    let plugin = calendar(&catalog, Kind::Plugin);
    assert_eq!(catalog.update(plugin, "1.0.0"), None);
    assert_eq!(catalog.check(plugin, Some("1.0.0")), Ok(()));
    let refusal = catalog.check(plugin, Some("v1.1.0")).unwrap_err();
    assert!(matches!(refusal, Refusal::Version { .. }));
    assert_eq!(catalog.check(calendar(&catalog, Kind::Theme), None), Ok(()));

    web.registry("main/blocked.json", &block(json!(null)));
    let catalog = web.catalog();
    let refusal = catalog.check(calendar(&catalog, Kind::Plugin), None);
    assert!(matches!(refusal, Err(Refusal::Removed { .. })));
    assert_eq!(groups(&catalog, None), []);
    assert_eq!(groups(&catalog, Some("1.0.0")), [GroupKind::Installed]);

    let versions = block(json!(["0.9.0"]))[0].clone();
    let everything = block(json!(null))[0].clone();
    let other = block(json!(["1.1.0"]))[0].clone();
    web.registry("main/blocked.json", &json!([versions, other]));
    let catalog = web.catalog();
    assert_eq!(
        catalog.update(calendar(&catalog, Kind::Plugin), "1.0.0"),
        None
    );
    web.registry("main/blocked.json", &json!([versions, everything]));
    let catalog = web.catalog();
    let refusal = catalog.check(calendar(&catalog, Kind::Plugin), None);
    assert!(matches!(refusal, Err(Refusal::Removed { .. })));
    assert_eq!(groups(&catalog, None), []);

    web.registry("main/blocked.json", &json!([{ "kind": "plugin" }]));
    let refusal = web.package(Kind::Plugin).unwrap_err();
    assert!(
        refusal.to_string().contains("could not be read"),
        "{refusal}"
    );
    web.remove("main/blocked.json");
    let catalog = web.catalog();
    let refusal = catalog.check(calendar(&catalog, Kind::Plugin), None);
    assert_eq!(refusal, Err(Refusal::NoBlockList));
}

#[test]
fn entries_that_name_other_places_are_left_out() {
    let mut web = FakeWeb::new();
    let entry = |id: &str, repo: &str| json!({ "id": id, "name": "A", "repo": repo });
    let list = json!([
        entry("../notes", "ana/a"),
        entry(".hidden", "ana/a"),
        entry("a", "ana/../../b"),
        entry("a", "https://elsewhere.dev/ana/a"),
        "text",
        entry("good", "https://github.com/ana/good.git"),
    ]);
    web.registry("main/plugins.json", &list);
    let catalog = web.catalog();
    let known = catalog.entries(Kind::Plugin);
    let known: Vec<_> = known
        .filter_map(|entry| Some(entry.repository.as_ref()?.page()))
        .collect();
    assert_eq!(known, ["https://github.com/ana/good"]);
}
