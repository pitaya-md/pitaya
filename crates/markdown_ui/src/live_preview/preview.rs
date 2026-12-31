use super::{
    code::Uncolored,
    conflict::Versions,
    decorate::{DecoratedLink, decorate},
    widgets::{KeptSides, PreviewContext, WidgetKeys},
};
use crate::open_link::{LinkTarget, link_at, target_at, target_of};
use editor::{Bias, ClickableLink, DecorationError, DecorationSet, Snapshot, Transaction};
use markdown::{Block, BlockKind, CodeBlock, Document, Edit, Piece};
use std::ops::Range;

/// From this many links on, the whole note is decorated at once and not link by link.
const MANY_LINKS: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error(transparent)]
    Markdown(#[from] markdown::Error),
    #[error(transparent)]
    Decoration(#[from] DecorationError),
}

/// The decorations of one note. They depend on nothing but its text, the context and the callouts
/// that were folded by hand. The selections decide later which of them are active.
pub struct Preview {
    source: String,
    document: Document,
    decorations: DecorationSet,
    /// Where the callouts start that are not folded as their source says.
    toggled: Vec<usize>,
    context: PreviewContext,
    keys: WidgetKeys,
    uncolored: Uncolored,
    links: Vec<DecoratedLink>,
}

impl Preview {
    pub fn new(text: &Snapshot, context: PreviewContext) -> Result<Self, PreviewError> {
        let source = text.to_string();
        let document = Document::parse(&source)?;
        let mut preview = Self {
            source,
            document,
            decorations: DecorationSet::empty(text),
            toggled: Vec::new(),
            context,
            keys: WidgetKeys::default(),
            uncolored: Uncolored::default(),
            links: Vec::new(),
        };
        preview.redecorate_all()?;
        Ok(preview)
    }

    /// Follows a change. Only the pieces around it are parsed and decorated again.
    pub fn edit(&mut self, change: &Transaction) -> Result<(), PreviewError> {
        let changes = &change.changes;
        let (Some(first), Some(last)) = (changes.edits().first(), changes.edits().last()) else {
            return Ok(());
        };
        let replaced = first.range.start..last.range.end;
        let kept = self.source.len() - replaced.end;
        let inserted = replaced.start..change.after.len() - kept;
        self.source
            .replace_range(replaced.clone(), &change.after.slice(inserted.clone()));
        let reparsed = self.document.edit(
            &self.source,
            &Edit {
                range: replaced,
                inserted: inserted.len(),
            },
        )?;
        self.decorations = self.decorations.map(changes, &change.after);
        self.uncolored.map(changes);
        for toggled in &mut self.toggled {
            *toggled = changes.map_offset(*toggled, Bias::Right);
        }
        for link in &mut self.links {
            link.start = changes.map_offset(link.start, Bias::Right);
        }
        self.redecorate(reparsed.edited)?;
        for referring in reparsed.referring {
            self.redecorate(referring)?;
        }
        Ok(())
    }

    pub fn set_context(&mut self, context: PreviewContext) -> Result<(), PreviewError> {
        self.context = context;
        self.redecorate_all()
    }

    /// Whether another context has another answer about a link.
    pub(super) fn has_other_links(&self, context: &PreviewContext) -> bool {
        self.links.iter().any(|link| link.is_other_in(context))
    }

    /// Takes a context with the same look and the same answer about each link.
    pub(super) fn keep_links(&mut self, context: PreviewContext) {
        self.context = context;
    }

    /// Asks again which links lead to nothing. Only those with another answer are drawn again.
    pub fn check_links(&mut self, context: PreviewContext) -> Result<(), PreviewError> {
        self.context = context;
        let links = self.links.iter();
        let changed = links.filter(|link| link.is_other_in(&self.context));
        let changed: Vec<_> = changed.map(|link| link.start).collect();
        if changed.len() > MANY_LINKS {
            return self.redecorate_all();
        }
        for start in changed {
            self.redecorate(start..start)?;
        }
        Ok(())
    }

    /// Folds or unfolds the callout whose marker starts at `offset`. The note stays as it is.
    pub fn toggle_fold(&mut self, offset: usize) -> Result<(), PreviewError> {
        match self.toggled.iter().position(|toggled| *toggled == offset) {
            Some(index) => {
                self.toggled.swap_remove(index);
            }
            None => self.toggled.push(offset),
        }
        self.redecorate(offset..offset)
    }

    /// The link that the character at `offset` is part of. A plain click opens one that leads
    /// into the vault.
    pub(super) fn clickable_link_at(&self, offset: usize) -> Option<ClickableLink> {
        let (piece, link) = link_at(&self.source, &self.document, offset)?;
        let target = target_of(&self.source, &self.document, piece, link);
        Some(ClickableLink {
            range: piece.resolve(link.span),
            opens_on_click: target.is_some_and(|target| target.is_in_vault()),
        })
    }

    /// What the link that the character at `offset` is part of leads to.
    pub fn link_target_at(&self, offset: usize) -> Option<LinkTarget> {
        target_at(&self.source, &self.document, offset)
    }

    /// The code of the block that starts at `offset`, without the markers of quotes around it.
    pub fn code_at(&self, offset: usize) -> Option<String> {
        self.document
            .pieces_in(offset..offset)
            .find_map(|piece| find_code(piece, piece.blocks(), offset).map(|code| (piece, code)))
            .map(|(piece, code)| {
                let lines = code.lines.iter().map(|line| {
                    let text = &self.source[piece.resolve(line.span)];
                    " ".repeat(line.padding.into()) + text
                });
                lines.collect::<Vec<_>>().join("\n")
            })
    }

    /// The lines of the conflict that starts at `offset`, and what stays of them.
    pub(super) fn decided_conflict(
        &self,
        offset: usize,
        kept: KeptSides,
    ) -> Option<(Range<usize>, String)> {
        let frontmatter = self.document.frontmatter().into_iter();
        let in_properties = frontmatter.flat_map(|frontmatter| {
            let conflicts = frontmatter.conflicts(&self.source).into_iter();
            conflicts.map(|conflict| Versions::new(&conflict, |span| frontmatter.resolve(span)))
        });
        let pieces = self.document.pieces_in(offset..offset);
        let in_text = pieces.flat_map(|piece| {
            piece
                .blocks()
                .iter()
                .filter_map(move |block| match &block.kind {
                    BlockKind::Conflict(conflict) => {
                        Some(Versions::new(conflict, |span| piece.resolve(span)))
                    }
                    _ => None,
                })
        });
        let mut found = in_properties.chain(in_text);
        let versions = found.find(|versions| versions.start() == offset)?;
        Some(versions.keep(&self.source, kept))
    }

    pub(super) fn source(&self) -> &str {
        &self.source
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn decorations(&self) -> &DecorationSet {
        &self.decorations
    }

    /// Where the note starts after its frontmatter. Frontmatter that cannot be read counts as part
    /// of the note, so that it can be corrected.
    pub fn body_start(&self) -> usize {
        let Some(frontmatter) = self.document.frontmatter() else {
            return 0;
        };
        let end = frontmatter.range().end;
        let is_shown_elsewhere =
            frontmatter.properties().is_ok() && self.source[..end].ends_with('\n');
        if is_shown_elsewhere { end } else { 0 }
    }

    fn redecorate_all(&mut self) -> Result<(), PreviewError> {
        self.redecorate(0..self.source.len())
    }

    /// Widens `range` to the pieces it touches and the blank lines after them.
    fn pieces_around(&self, range: Range<usize>) -> Range<usize> {
        let touched = self.document.pieces_in(range.clone());
        let Range { start, end } = touched.fold(range, |range, piece| {
            let piece = piece.range();
            range.start.min(piece.start)..range.end.max(piece.end)
        });
        let len = self.source.len();
        let next = self
            .document
            .pieces_in(end..len)
            .map(|piece| piece.range().start)
            .find(|next| *next > end);
        start..next.unwrap_or(len)
    }

    /// Decorates the pieces that `range` touches again.
    fn redecorate(&mut self, range: Range<usize>) -> Result<(), PreviewError> {
        let range = self.pieces_around(range);
        let is_inside = |start: usize| {
            range.contains(&start) || start == range.end && start == self.source.len()
        };
        let replaced = self
            .decorations
            .touching(range.clone())
            .filter(|old| is_inside(old.range().start));
        self.keys.reuse(replaced);
        let decorated = decorate(
            &self.source,
            &self.document,
            range.clone(),
            &self.toggled,
            &self.context,
            &mut self.keys,
        );
        self.toggled
            .retain(|toggled| !is_inside(*toggled) || decorated.folds.contains(toggled));
        self.links.retain(|link| !is_inside(link.start));
        self.links.extend(decorated.links);
        self.uncolored.add(range.clone(), decorated.code);
        self.decorations = self.decorations.splice(range, decorated.decorations)?;
        Ok(())
    }

    /// What was decorated since the last call and has no colors yet.
    pub(super) fn take_uncolored(&mut self) -> Uncolored {
        std::mem::take(&mut self.uncolored)
    }
}

fn find_code<'a>(
    piece: Piece<'a>,
    blocks: impl IntoIterator<Item = &'a Block>,
    offset: usize,
) -> Option<&'a CodeBlock> {
    blocks.into_iter().find_map(|block| {
        let range = piece.resolve(block.span);
        match &block.kind {
            BlockKind::Code(code) if range.start == offset => Some(code),
            _ if range.start <= offset && offset < range.end => {
                let children: Vec<_> = piece.children(block).collect();
                find_code(piece, children, offset)
            }
            _ => None,
        }
    })
}
