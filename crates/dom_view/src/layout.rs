//! Lays out the boxes: blocks, flex and grid containers through taffy, text and tables here.

mod table;

use taffy::{
    AlignContentKeyword, AvailableSpace, AxisStaticEdge, AxisStaticPosition, Baselines,
    BlockContext, CacheTree, LayoutBlockContainer, LayoutContainingBlock, LayoutFlexboxContainer,
    LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree, MaybeResolve, OofCandidate,
    OofPositioningArea, Point, Rect, ResolveOrZero, RunMode, Size, SizingMode, TraversePartialTree,
    compute_block_align_content_offset, compute_block_layout, compute_cached_layout,
    compute_flexbox_layout, compute_grid_layout, compute_hidden_layout, compute_leaf_layout,
    compute_oof_layout, compute_root_layout, style::CalcHandle,
};

use crate::{
    boxes::{BoxId, BoxTree, Content},
    inline::{AtomSize, InlineContent, Line, LineWidth},
    style::{BoxStyle, Display, LayoutStyle, resolve_calc},
    text::TextMeasurer,
};

/// Lays out what changed since the last time.
pub(crate) fn lay_out(tree: &mut BoxTree, text: TextMeasurer<'_>, available: Size<AvailableSpace>) {
    let Some(root) = tree.root() else {
        return;
    };
    compute_root_layout(&mut Pass { tree, text }, root.into(), available);
}

struct Pass<'a, 'b> {
    tree: &'a mut BoxTree,
    text: TextMeasurer<'b>,
}

/// The space that padding and border take.
fn insets(style: &LayoutStyle, basis: Option<f32>) -> (Rect<f32>, Rect<f32>) {
    (
        style.padding.resolve_or_zero(basis, resolve_calc),
        style.border.resolve_or_zero(basis, resolve_calc),
    )
}

impl Pass<'_, '_> {
    fn compute(
        &mut self,
        node: taffy::NodeId,
        inputs: LayoutInput,
        block_context: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return compute_hidden_layout(self, node);
        }
        compute_cached_layout(self, node, inputs, |pass, node, inputs| {
            let id = BoxId::from(node);
            let layout_box = &pass.tree[id];
            let mut output = match layout_box.content {
                Content::Inline(_) => pass.inline(id, inputs),
                Content::Table => table::compute(pass, id, inputs),
                Content::Boxes if layout_box.children.is_empty() => pass.empty(id, inputs),
                Content::Boxes => match layout_box.display {
                    Display::Flex | Display::InlineFlex => {
                        compute_flexbox_layout(pass, node, inputs)
                    }
                    Display::Grid | Display::InlineGrid => compute_grid_layout(pass, node, inputs),
                    Display::Block | Display::ListItem | Display::Inline => {
                        compute_block_layout(pass, node, inputs, block_context)
                    }
                    _ => compute_block_layout(pass, node, inputs, None),
                },
                _ => pass.replaced(id, inputs),
            };
            if inputs.run_mode == RunMode::PerformLayout {
                compute_oof_layout(pass, node, &mut output);
            }
            output
        })
    }

    fn empty(&mut self, id: BoxId, inputs: LayoutInput) -> LayoutOutput {
        let style = self.tree[id].layout_style();
        // A flex or grid container never lets margins through.
        compute_leaf_layout(inputs, style, resolve_calc, |_, _| Size::ZERO)
    }

    /// The size of an image or a control: what its style says, in its own proportions as far as
    /// the style leaves a side open.
    fn replaced(&mut self, id: BoxId, inputs: LayoutInput) -> LayoutOutput {
        let layout_box = &self.tree[id];
        let style = layout_box.layout_style();
        let natural = layout_box.natural_size.unwrap_or(Size::ZERO);
        let ratio = style.aspect_ratio.or_else(|| {
            let keeps_ratio = matches!(layout_box.content, Content::Image | Content::Svg);
            (keeps_ratio && natural.height > 0.0).then(|| natural.width / natural.height)
        });
        let parent = inputs.parent_size;
        let (padding, border) = insets(style, parent.width);
        let around = (padding + border).sum_axes();
        let outside = if style.box_sizing == taffy::BoxSizing::ContentBox {
            around
        } else {
            Size::ZERO
        };
        let has_styles = inputs.sizing_mode == SizingMode::InherentSize;
        let resolve = |size: Size<taffy::Dimension>| {
            let size = size.maybe_resolve(parent, resolve_calc);
            size.zip_map(outside, |size, outside| {
                size.filter(|_| has_styles).map(|size| size + outside)
            })
        };
        let limits = |size: Size<taffy::LengthPercentageAuto>| {
            let size = size.maybe_resolve(parent, resolve_calc);
            size.zip_map(outside, |size, outside| {
                size.filter(|_| has_styles).map(|size| size + outside)
            })
        };
        let clamp = |value: f32, min: Option<f32>, max: Option<f32>| {
            value
                .min(max.unwrap_or(f32::INFINITY))
                .max(min.unwrap_or(0.0))
        };
        let (own, min, max) = (
            resolve(style.size),
            limits(style.min_size),
            limits(style.max_size),
        );
        let known = inputs.known_dimensions;
        let width = known.width.or(own.width);
        let height = known.height.or(own.height);
        let to_height =
            |width: f32| ratio.map(|ratio| (width - around.width).max(0.0) / ratio + around.height);
        let to_width = |height: f32| {
            ratio.map(|ratio| (height - around.height).max(0.0) * ratio + around.width)
        };
        let natural = natural + around;
        let clamp_width = |width| clamp(width, min.width, max.width);
        let clamp_height = |height| clamp(height, min.height, max.height);
        let size = match (width, height) {
            (Some(width), Some(height)) => Size {
                width: known.width.unwrap_or_else(|| clamp_width(width)),
                height: known.height.unwrap_or_else(|| clamp_height(height)),
            },
            (Some(width), None) => {
                let width = known.width.unwrap_or_else(|| clamp_width(width));
                Size {
                    width,
                    height: clamp_height(to_height(width).unwrap_or(natural.height)),
                }
            }
            (None, Some(height)) => {
                let height = known.height.unwrap_or_else(|| clamp_height(height));
                Size {
                    width: clamp_width(to_width(height).unwrap_or(natural.width)),
                    height,
                }
            }
            (None, None) => {
                let width = clamp_width(natural.width);
                let height = clamp_height(if width == natural.width {
                    natural.height
                } else {
                    to_height(width).unwrap_or(natural.height)
                });
                Size {
                    width: if height == natural.height {
                        width
                    } else {
                        clamp_width(to_width(height).unwrap_or(width))
                    },
                    height,
                }
            }
        };
        LayoutOutput::from_outer_size(Size {
            width: size.width.max(around.width),
            height: size.height.max(around.height),
        })
    }

    /// Runs `with` on the text of a box together with the rest of the boxes.
    fn with_inline<R>(
        &mut self,
        id: BoxId,
        with: impl FnOnce(&mut Self, &mut InlineContent) -> R,
    ) -> Option<R> {
        let layout_box = self.tree.get_mut(id);
        let Content::Inline(content) = &mut layout_box.content else {
            return None;
        };
        let mut content = std::mem::take(content);
        let result = with(self, &mut content);
        self.tree.get_mut(id).content = Content::Inline(content);
        Some(result)
    }

    fn inline(&mut self, id: BoxId, inputs: LayoutInput) -> LayoutOutput {
        self.with_inline(id, |pass, content| pass.inline_content(id, content, inputs))
            .unwrap_or(LayoutOutput::HIDDEN)
    }

    fn inline_content(
        &mut self,
        id: BoxId,
        content: &mut InlineContent,
        inputs: LayoutInput,
    ) -> LayoutOutput {
        let style = self.tree[id].style.clone();
        let (padding, border) = insets(&style.layout, inputs.parent_size.width);
        let inset = padding + border;
        let mut atoms = Vec::new();
        let mut lines = Vec::new();
        let mut placed_width = 0.0;
        let mut output =
            compute_leaf_layout(inputs, &style.layout, resolve_calc, |known, available| {
                let known_width = known.width.map(|width| width - inset.horizontal_axis_sum());
                let line_width = match (known_width, available.width) {
                    (Some(width), _) => LineWidth::Definite(width),
                    (None, AvailableSpace::Definite(width)) => LineWidth::Definite(width),
                    (None, AvailableSpace::MinContent) => LineWidth::Min,
                    (None, AvailableSpace::MaxContent) => LineWidth::Max,
                };
                atoms = self.atoms(content, line_width, inputs.run_mode);
                let width = match line_width {
                    LineWidth::Definite(width) => width.max(0.0),
                    LineWidth::Min | LineWidth::Max => {
                        content.measure(&style, line_width, 0.0, &atoms, &mut self.text)
                    }
                };
                let (placed, new_lines) = content.place(&style, width, &atoms, &mut self.text);
                lines = new_lines;
                placed_width = width;
                Size {
                    width: placed.width,
                    height: placed.height,
                }
            });
        let inner_width = output.size.width - inset.horizontal_axis_sum();
        if inputs.run_mode == RunMode::PerformLayout && (inner_width - placed_width).abs() > 0.01 {
            atoms = self.atoms(content, LineWidth::Definite(inner_width), inputs.run_mode);
            (_, lines) = content.place(&style, inner_width, &atoms, &mut self.text);
        }
        let height = lines.last().map_or(0.0, |line| line.top + line.height);
        let free = output.size.height - inset.vertical_axis_sum() - height;
        let align = style.layout.align_content;
        let offset = if align.keyword == AlignContentKeyword::Normal {
            0.0
        } else {
            compute_block_align_content_offset(align, free)
        };
        output.baselines = Baselines {
            first: lines.first().map(|line| inset.top + offset + line.baseline),
            last: lines.last().map(|line| inset.top + offset + line.baseline),
        };
        if inputs.run_mode == RunMode::PerformLayout {
            let origin = Point {
                x: inset.left,
                y: inset.top,
            };
            self.place_atoms(content, &lines, origin, inner_width, &mut output);
            content.lines = lines;
            for (offset, id) in &content.floating {
                let (x, y) = content.position(*offset);
                output.oof_candidates.push(OofCandidate {
                    node: (*id).into(),
                    order: 0,
                    position: self.tree[*id].style.layout.position,
                    static_position: Point {
                        x: AxisStaticPosition::from_edge(origin.x + x, AxisStaticEdge::Start),
                        y: AxisStaticPosition::from_edge(origin.y + y, AxisStaticEdge::Start),
                    },
                });
            }
            output.oof_positioning_area = Some(positioning_area(output.size, border));
            self.tree.get_mut(id).content_offset = offset;
        }
        output
    }

    /// The sizes of the boxes among the text.
    fn atoms(
        &mut self,
        content: &InlineContent,
        width: LineWidth,
        run_mode: RunMode,
    ) -> Vec<AtomSize> {
        let (basis, available) = match width {
            LineWidth::Definite(width) => (Some(width), AvailableSpace::Definite(width)),
            LineWidth::Min => (None, AvailableSpace::MinContent),
            LineWidth::Max => (None, AvailableSpace::MaxContent),
        };
        let ids: Vec<_> = content.atoms.iter().map(|atom| atom.id).collect();
        ids.into_iter()
            .map(|id| {
                let style = self.tree[id].style.clone();
                let margin = style.layout.margin.resolve_or_zero(basis, resolve_calc);
                let output = self.compute(
                    id.into(),
                    LayoutInput {
                        run_mode,
                        parent_size: Size {
                            width: basis,
                            height: None,
                        },
                        available_space: Size {
                            width: match available {
                                AvailableSpace::Definite(width) => AvailableSpace::Definite(
                                    (width - margin.horizontal_axis_sum()).max(0.0),
                                ),
                                other => other,
                            },
                            height: AvailableSpace::MaxContent,
                        },
                        ..table::INPUT
                    },
                    None,
                );
                let height = output.size.height + margin.vertical_axis_sum();
                let baseline = match self.tree[id].display {
                    Display::InlineBlock if style.scroll.y.clips() => None,
                    Display::InlineBlock => output.baselines.last.or(output.baselines.first),
                    _ => output.baselines.first,
                };
                AtomSize {
                    width: output.size.width + margin.horizontal_axis_sum(),
                    height,
                    ascent: baseline.map_or(height, |baseline| margin.top + baseline),
                }
            })
            .collect()
    }

    fn place_atoms(
        &mut self,
        content: &InlineContent,
        lines: &[Line],
        origin: Point<f32>,
        width: f32,
        output: &mut LayoutOutput,
    ) {
        for fragment in lines.iter().flat_map(|line| &line.fragments) {
            let crate::inline::FragmentKind::Atom(atom) = fragment.kind else {
                continue;
            };
            let id = content.atoms[atom].id;
            let style = self.tree[id].style.clone();
            let margin = style
                .layout
                .margin
                .resolve_or_zero(Some(width), resolve_calc);
            let (padding, border) = insets(&style.layout, Some(width));
            // The box was laid out when its size was asked for, so this comes from the cache.
            let mut atom = self.compute(
                id.into(),
                LayoutInput {
                    run_mode: RunMode::PerformLayout,
                    parent_size: Size {
                        width: Some(width),
                        height: None,
                    },
                    available_space: Size {
                        width: AvailableSpace::Definite(
                            (width - margin.horizontal_axis_sum()).max(0.0),
                        ),
                        height: AvailableSpace::MaxContent,
                    },
                    ..table::INPUT
                },
                None,
            );
            let location = Point {
                x: origin.x + fragment.x + margin.left,
                y: origin.y + fragment.y + margin.top,
            };
            let layout = &mut self.tree.get_mut(id).layout;
            *layout = taffy::Layout {
                location,
                size: atom.size,
                padding,
                border,
                margin,
                ..taffy::Layout::new()
            };
            atom.oof_candidates.translate(location);
            output.oof_candidates.append(&mut atom.oof_candidates);
        }
    }
}

fn positioning_area(size: Size<f32>, border: Rect<f32>) -> OofPositioningArea {
    OofPositioningArea {
        size: size - border.sum_axes(),
        offset: Point {
            x: border.left,
            y: border.top,
        },
    }
}

impl TraversePartialTree for Pass<'_, '_> {
    type ChildIter<'a>
        = std::iter::Map<std::iter::Copied<std::slice::Iter<'a, BoxId>>, fn(BoxId) -> taffy::NodeId>
    where
        Self: 'a;

    fn child_ids(&self, node: taffy::NodeId) -> Self::ChildIter<'_> {
        let children = &self.tree[node.into()].children;
        children.iter().copied().map(taffy::NodeId::from)
    }

    fn child_count(&self, node: taffy::NodeId) -> usize {
        self.tree[node.into()].children.len()
    }

    fn get_child_id(&self, node: taffy::NodeId, index: usize) -> taffy::NodeId {
        self.tree[node.into()].children[index].into()
    }
}

impl CacheTree for Pass<'_, '_> {
    fn cache_get(&self, node: taffy::NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.tree[node.into()].cache.get(input)
    }

    fn cache_store(&mut self, node: taffy::NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.tree.get_mut(node.into()).cache.store(input, output);
    }

    fn cache_clear(&mut self, node: taffy::NodeId) {
        self.tree.get_mut(node.into()).cache.clear();
    }
}

impl LayoutPartialTree for Pass<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;
    type CustomIdent = std::sync::Arc<str>;

    fn get_core_container_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }

    fn resolve_calc_value(&self, value: CalcHandle, basis: f32) -> f32 {
        resolve_calc(value, basis)
    }

    fn set_unrounded_layout(&mut self, node: taffy::NodeId, layout: &taffy::Layout) {
        self.tree.get_mut(node.into()).layout = *layout;
    }

    fn compute_child_layout(&mut self, node: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        self.compute(node, inputs, None)
    }
}

impl LayoutContainingBlock for Pass<'_, '_> {
    type OofItemStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;

    fn get_oof_item_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }

    fn clear_hoisted_children(&mut self, node: taffy::NodeId) {
        self.tree.get_mut(node.into()).hoisted.clear();
    }

    fn add_hoisted_children(&mut self, node: taffy::NodeId, hoisted: &[taffy::NodeId]) {
        let hoisted = hoisted.iter().copied().map(BoxId::from);
        for id in hoisted.clone() {
            self.tree.get_mut(id).hoisted_in = Some(node.into());
        }
        self.tree.get_mut(node.into()).hoisted.extend(hoisted);
    }
}

impl LayoutFlexboxContainer for Pass<'_, '_> {
    type FlexboxContainerStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }

    fn get_flexbox_child_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }
}

impl LayoutGridContainer for Pass<'_, '_> {
    type GridContainerStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;

    fn get_grid_container_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }

    fn get_grid_child_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }
}

impl LayoutBlockContainer for Pass<'_, '_> {
    type BlockContainerStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a LayoutStyle
    where
        Self: 'a;

    fn get_block_container_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }

    fn get_block_child_style(&self, node: taffy::NodeId) -> &LayoutStyle {
        self.tree[node.into()].layout_style()
    }

    fn compute_block_child_layout(
        &mut self,
        node: taffy::NodeId,
        inputs: LayoutInput,
        block_context: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.compute(node, inputs, block_context)
    }
}

/// How far down the content of a table cell starts.
fn cell_offset(style: &BoxStyle, free: f32) -> f32 {
    use crate::style::VerticalAlign;

    match style.vertical_align {
        VerticalAlign::Middle => (free / 2.0).max(0.0),
        VerticalAlign::Bottom | VerticalAlign::TextBottom => free.max(0.0),
        _ => 0.0,
    }
}
