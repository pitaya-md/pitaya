use css::Color;
use import::Findings;
use serde_json::{Map, Value};

use crate::Finding;

/// Where the graph was left, which is not a choice of how it looks.
const STATE: [&str; 2] = ["close", "scale"];
const OPEN_SECTION: &str = "collapse-";

/// What the person chose for the graph of Obsidian. Absent is what the file does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    /// In the language of Obsidian's search, as those of the groups are.
    pub search: Option<String>,
    pub tags: Option<bool>,
    pub attachments: Option<bool>,
    pub existing_only: Option<bool>,
    pub orphans: Option<bool>,
    pub groups: Vec<GraphGroup>,
    pub arrows: Option<bool>,
    pub text_fade: Option<f64>,
    pub node_size: Option<f64>,
    pub link_thickness: Option<f64>,
    pub center_force: Option<f64>,
    pub repel_force: Option<f64>,
    pub link_force: Option<f64>,
    pub link_distance: Option<f64>,
}

/// The files that a search finds, in one color.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphGroup {
    pub search: String,
    pub color: Color,
}

impl Graph {
    pub(crate) fn read(saved: &Map<String, Value>, findings: &mut Findings<Finding>) -> Self {
        let mut graph = Self::default();
        for (name, value) in saved {
            if STATE.contains(&&**name) || name.starts_with(OPEN_SECTION) {
                continue;
            }
            let is_read = match &**name {
                "search" => set(&mut graph.search, value.as_str().map(str::to_owned)),
                "showTags" => set(&mut graph.tags, value.as_bool()),
                "showAttachments" => set(&mut graph.attachments, value.as_bool()),
                "hideUnresolved" => set(&mut graph.existing_only, value.as_bool()),
                "showOrphans" => set(&mut graph.orphans, value.as_bool()),
                "showArrow" => set(&mut graph.arrows, value.as_bool()),
                "textFadeMultiplier" => set(&mut graph.text_fade, value.as_f64()),
                "nodeSizeMultiplier" => set(&mut graph.node_size, value.as_f64()),
                "lineSizeMultiplier" => set(&mut graph.link_thickness, value.as_f64()),
                "centerStrength" => set(&mut graph.center_force, value.as_f64()),
                "repelStrength" => set(&mut graph.repel_force, value.as_f64()),
                "linkStrength" => set(&mut graph.link_force, value.as_f64()),
                "linkDistance" => set(&mut graph.link_distance, value.as_f64()),
                "colorGroups" => match value.as_array() {
                    Some(groups) => {
                        for group in groups {
                            match GraphGroup::read(group) {
                                Some(group) => graph.groups.push(group),
                                None => findings.add(Finding::GraphOption, group.to_string()),
                            }
                        }
                        true
                    }
                    None => false,
                },
                _ => false,
            };
            if !is_read {
                findings.add(Finding::GraphOption, name);
            }
        }
        graph
    }
}

fn set<T>(option: &mut Option<T>, value: Option<T>) -> bool {
    *option = value;
    option.is_some()
}

impl GraphGroup {
    fn read(group: &Value) -> Option<Self> {
        let color = group.get("color")?;
        let rgb = u32::try_from(color.get("rgb")?.as_u64()?).ok()?;
        let alpha = color.get("a").and_then(Value::as_f64).unwrap_or(1.);
        Some(Self {
            search: group.get("query")?.as_str()?.to_owned(),
            color: Color::rgba(rgb, alpha.clamp(0., 1.) as f32),
        })
    }
}
