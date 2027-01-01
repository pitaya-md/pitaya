//! What a person chose for the graph, and how this computer keeps it.

use std::path::Path;

use css::Color;
use gpui::App;
use graph::Forces;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, de::DeserializeOwned};
use serde_json::Value;
use theme::parse_option_color;
use workspace::AppStore;

pub(crate) const DEPTH: std::ops::RangeInclusive<u8> = 1..=5;
pub(crate) const TEXT_FADE: std::ops::RangeInclusive<f64> = -3.0..=3.;
pub(crate) const SIZE: std::ops::RangeInclusive<f64> = 0.1..=5.;
pub(crate) const PART: std::ops::RangeInclusive<f64> = 0.0..=1.;
pub(crate) const REPEL: std::ops::RangeInclusive<f64> = 0.0..=20.;
pub(crate) const DISTANCE: std::ops::RangeInclusive<f64> = 30.0..=500.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    /// In the language of [`search::Filter`]. It can be wrong while somebody types it.
    pub search: String,
    pub tags: bool,
    pub attachments: bool,
    pub existing_only: bool,
    pub orphans: bool,
    /// The first one that has a file gives it its color.
    pub groups: Vec<Group>,
    pub arrows: bool,
    /// Below zero, names show from farther away.
    pub text_fade: f64,
    /// How many times larger than usual nodes are.
    pub node_size: f64,
    pub link_thickness: f64,
    pub center_force: f64,
    pub repel_force: f64,
    pub link_force: f64,
    pub link_distance: f64,
}

/// Which links lead from the note to what shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LocalLinks {
    pub depth: u8,
    pub incoming: bool,
    pub outgoing: bool,
    /// Also the links between notes that are as far away.
    pub neighbors: bool,
}

impl Default for LocalLinks {
    fn default() -> Self {
        Self {
            depth: 1,
            incoming: true,
            outgoing: true,
            neighbors: false,
        }
    }
}

impl LocalLinks {
    pub(crate) fn read(saved: Value) -> Self {
        let links: Self = read_known(saved);
        let depth = links.depth.clamp(*DEPTH.start(), *DEPTH.end());
        Self { depth, ..links }
    }
}

/// The files that a search finds, in one color.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub search: String,
    #[serde(serialize_with = "write_color", deserialize_with = "read_color")]
    pub color: Color,
}

/// An option that cannot be read is as if it was never chosen, and the others stay.
fn read_known<T: DeserializeOwned + Default>(saved: Value) -> T {
    let Value::Object(saved) = saved else {
        return T::default();
    };
    let mut known = serde_json::Map::new();
    for (name, value) in saved {
        let alone = Value::from_iter([(name.clone(), value.clone())]);
        match serde_json::from_value::<T>(alone) {
            Ok(_) => _ = known.insert(name, value),
            Err(error) => log::warn!("the option {name} of the graph cannot be read: {error}"),
        }
    }
    serde_json::from_value(known.into()).unwrap_or_default()
}

impl Default for Options {
    fn default() -> Self {
        let forces = Forces::default();
        Self {
            search: String::new(),
            tags: false,
            attachments: false,
            existing_only: false,
            orphans: true,
            groups: Vec::new(),
            arrows: false,
            text_fade: 0.,
            node_size: 1.,
            link_thickness: 1.,
            center_force: forces.center.into(),
            repel_force: forces.repel.into(),
            link_force: forces.link.into(),
            link_distance: forces.distance.into(),
        }
    }
}

impl Options {
    pub(crate) fn read(saved: Value) -> Self {
        read_known::<Self>(saved).within_limits()
    }

    /// What the graph of a note starts with: the looks of the whole one, and no filter.
    pub(crate) fn for_local(self) -> Self {
        let Options {
            search,
            tags,
            attachments,
            existing_only,
            orphans,
            ..
        } = Self::default();
        Self {
            search,
            tags,
            attachments,
            existing_only,
            orphans,
            ..self
        }
    }

    /// What a person chose for the graph of the vault in `root`.
    pub fn of_vault(root: &Path, cx: &App) -> Self {
        Self::read(AppStore::graph(root, cx).unwrap_or_default())
    }

    /// A graph of this vault that is open changes too.
    pub fn save(self, root: &Path, cx: &mut App) {
        AppStore::set_graph(root, self.within_limits().write(), cx);
    }

    pub(crate) fn write(&self) -> Option<Value> {
        if *self == Self::default() {
            return None;
        }
        let written = serde_json::to_value(self);
        written
            .inspect_err(|error| log::error!("the options of the graph cannot be kept: {error}"))
            .ok()
    }

    /// Everything as it was at first, except for the groups, which took work to make.
    pub(crate) fn restored(&self) -> Self {
        Self {
            groups: self.groups.clone(),
            ..Self::default()
        }
    }

    /// With every number where the graph can use it.
    pub fn within_limits(self) -> Self {
        let keep = |value: f64, range: std::ops::RangeInclusive<f64>| {
            value.clamp(*range.start(), *range.end())
        };
        Self {
            text_fade: keep(self.text_fade, TEXT_FADE),
            node_size: keep(self.node_size, SIZE),
            link_thickness: keep(self.link_thickness, SIZE),
            center_force: keep(self.center_force, PART),
            repel_force: keep(self.repel_force, REPEL),
            link_force: keep(self.link_force, PART),
            link_distance: keep(self.link_distance, DISTANCE),
            ..self
        }
    }

    pub(crate) fn forces(&self) -> Forces {
        Forces {
            center: self.center_force as f32,
            repel: self.repel_force as f32,
            link: self.link_force as f32,
            distance: self.link_distance as f32,
        }
    }

    /// Whether both show the same nodes, in the same groups.
    pub(crate) fn asks_the_same(&self, other: &Self) -> bool {
        let filters = |options: &Self| {
            (
                options.tags,
                options.attachments,
                options.existing_only,
                options.orphans,
            )
        };
        let (groups, others) = (self.groups.iter(), other.groups.iter());
        self.search == other.search
            && filters(self) == filters(other)
            && groups
                .map(|group| &group.search)
                .eq(others.map(|group| &group.search))
    }
}

fn write_color<S: Serializer>(color: &Color, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(color)
}

fn read_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
    let text = String::deserialize(deserializer)?;
    parse_option_color(&text).ok_or_else(|| de::Error::custom("this is not a color"))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn what_cannot_be_read_leaves_the_other_options() {
        let options = Options {
            search: "path:work".to_owned(),
            groups: vec![Group {
                search: "tag:urgent".to_owned(),
                color: Color::rgb(0xe5484d),
            }],
            node_size: 2.5,
            ..Options::default()
        };
        let mut saved = options.write().unwrap();
        assert_eq!(Options::read(saved.clone()), options);
        saved["tags"] = json!("yes");
        saved["repelForce"] = json!(9_000);
        saved["ofALaterVersion"] = json!({});
        let expected = Options {
            repel_force: *REPEL.end(),
            ..options
        };
        assert_eq!(Options::read(saved.clone()), expected);
        saved["groups"] = json!([{ "search": "a", "color": "nothing" }]);
        assert_eq!(Options::read(saved).groups, []);
        assert_eq!(Options::read(json!(3)), Options::default());
        assert_eq!(Options::default().write(), None);
    }
}
