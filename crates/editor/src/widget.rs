use crate::view::Editor;
use gpui::{AnyElement, App, ElementId, Entity, Pixels, Size, TextStyle, Window, px, size};
use std::{fmt, ops::Range, sync::Arc};

/// An element that a decoration puts in the text.
///
/// Widgets with equal keys are the same widget: a new decoration set that repeats a key keeps the
/// element's state and its measured size. Keys must be unique within a decoration layer.
///
/// GPUI does not count the margins of an element that is laid out on its own, so space around a
/// widget has to be padding of its outermost element.
///
/// A click on a widget also puts the caret there. A part that handles clicks itself, such as a
/// check box, keeps them with [`InteractiveElement::block_mouse_except_scroll`].
///
/// [`InteractiveElement::block_mouse_except_scroll`]: gpui::InteractiveElement::block_mouse_except_scroll
#[derive(Clone)]
pub struct Widget {
    key: ElementId,
    estimated_size: Size<Pixels>,
    render: Arc<Render>,
    words: Option<Arc<Words>>,
}

type Words = dyn Fn(&mut App) -> String + Send + Sync;
type Render = dyn Fn(&WidgetContext, &mut Window, &mut App) -> AnyElement + Send + Sync;

/// Where a widget is being drawn.
pub struct WidgetContext {
    pub editor: Entity<Editor>,
    /// The text the widget replaces, or its position when it replaces nothing.
    pub range: Range<usize>,
    /// Whether a selection covers the widget.
    pub is_selected: bool,
    /// Whether the editor shows the text for reading. A plain click then opens a link.
    pub is_reading: bool,
    /// The width of the text column.
    pub available_width: Pixels,
    /// The style of the text around the widget.
    pub text_style: TextStyle,
}

impl Widget {
    pub fn new(
        key: impl Into<ElementId>,
        render: impl Fn(&WidgetContext, &mut Window, &mut App) -> AnyElement + Send + Sync + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            estimated_size: size(px(24.), px(24.)),
            render: Arc::new(render),
            words: None,
        }
    }

    /// What a screen reader reads in place of the text that the widget replaces. It is asked for
    /// in every frame, and only while there is a reader.
    pub fn read_as(self, words: impl Fn(&mut App) -> String + Send + Sync + 'static) -> Self {
        Self {
            words: Some(Arc::new(words)),
            ..self
        }
    }

    pub(crate) fn words(&self, cx: &mut App) -> Option<String> {
        self.words.as_ref().map(|words| words(cx))
    }

    /// The size to assume until the widget is drawn for the first time.
    pub fn estimated_size(self, estimated_size: Size<Pixels>) -> Self {
        Self {
            estimated_size,
            ..self
        }
    }

    pub fn key(&self) -> &ElementId {
        &self.key
    }

    pub(crate) fn estimate(&self) -> Size<Pixels> {
        self.estimated_size
    }

    pub(crate) fn render(
        &self,
        context: &WidgetContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        (self.render)(context, window, cx)
    }
}

impl PartialEq for Widget {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl fmt::Debug for Widget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Widget").field("key", &self.key).finish()
    }
}
