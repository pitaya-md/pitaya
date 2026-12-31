use gpui::{
    ElementId, InteractiveElement, IntoElement, SharedString, StatefulInteractiveElement, Styled,
    accesskit::{Live, Node, Role},
    div,
};

/// Words that a screen reader says when they come up or change, and that nobody sees. Only the
/// words go in here: a reader would also say the names of buttons.
pub fn spoken(id: impl Into<ElementId>, words: impl Into<SharedString>) -> impl IntoElement {
    let words = words.into();
    div()
        .id(id)
        .absolute()
        .role(Role::Status)
        .a11y_synthetic_children(move |builder| {
            // Leaves the words to what is around them. An element cannot have this role.
            builder.parent_node().set_role(Role::GenericContainer);
            // macOS says the value, and the other systems take the name of a label from it.
            let mut node = Node::new(Role::Label);
            node.set_value(words.to_string());
            node.set_live(Live::Polite);
            let id = builder.synthetic_node_id("words");
            builder.push_child(id, node);
        })
}
