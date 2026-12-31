use rustc_hash::FxHashMap;

use super::{CustomDeclaration, CustomValue};

pub(super) struct Component {
    pub(super) members: Vec<usize>,
    pub(super) is_cyclic: bool,
}

const UNVISITED: usize = usize::MAX;

struct Frame {
    node: usize,
    next_edge: usize,
}

/// Tarjan's strongly connected components, dependencies before dependents. It keeps its own stack
/// because a stylesheet chooses how long the dependency chains are.
pub(super) fn dependency_order(declarations: &[CustomDeclaration<'_>]) -> Vec<Component> {
    let edges = dependencies(declarations);
    let mut order = vec![UNVISITED; declarations.len()];
    let mut low = vec![0; declarations.len()];
    let mut is_open = vec![false; declarations.len()];
    let mut open = Vec::new();
    let mut visited = 0;
    let mut components = Vec::new();
    let mut frames = Vec::new();

    for root in 0..declarations.len() {
        if order[root] != UNVISITED {
            continue;
        }
        frames.push(Frame {
            node: root,
            next_edge: 0,
        });
        while let Some(frame) = frames.last_mut() {
            let node = frame.node;
            if order[node] == UNVISITED {
                order[node] = visited;
                low[node] = visited;
                visited += 1;
                open.push(node);
                is_open[node] = true;
            }
            if let Some(&target) = edges[node].get(frame.next_edge) {
                frame.next_edge += 1;
                if order[target] == UNVISITED {
                    frames.push(Frame {
                        node: target,
                        next_edge: 0,
                    });
                } else if is_open[target] {
                    low[node] = low[node].min(order[target]);
                }
                continue;
            }
            frames.pop();
            if let Some(parent) = frames.last() {
                low[parent.node] = low[parent.node].min(low[node]);
            }
            if low[node] != order[node] {
                continue;
            }
            let mut members = Vec::new();
            while let Some(member) = open.pop() {
                is_open[member] = false;
                members.push(member);
                if member == node {
                    break;
                }
            }
            let is_cyclic = members.len() > 1 || edges[node].contains(&node);
            components.push(Component { members, is_cyclic });
        }
    }
    components
}

fn dependencies(declarations: &[CustomDeclaration<'_>]) -> Vec<Vec<usize>> {
    let has_references = declarations.iter().any(|declaration| {
        matches!(declaration.value, CustomValue::Template(template) if template.has_references())
    });
    if !has_references {
        return vec![Vec::new(); declarations.len()];
    }
    let indices: FxHashMap<_, _> = declarations
        .iter()
        .enumerate()
        .map(|(index, declaration)| (declaration.name.as_ref(), index))
        .collect();
    declarations
        .iter()
        .map(|declaration| {
            let mut targets = Vec::new();
            if let CustomValue::Template(template) = declaration.value {
                template.each_reference(&mut |name| {
                    if let Some(index) = indices.get(name.as_ref()) {
                        targets.push(*index);
                    }
                });
            }
            targets
        })
        .collect()
}
