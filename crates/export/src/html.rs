use std::{cell::RefCell, iter::once};

use base64ct::{Base64, Encoding};
use css::{Color, ColorScheme};
use formula::{Allowance, Display};
use html_escape::{encode_double_quoted_attribute, encode_text};
use markdown::Alignment;
use mermaid::Canceller;
use theme::{TextLook, Theme};

use crate::{
    diagram::{Artist, DrawnDiagram, PictureLink, instead},
    page::{Block, Callout, Inline, List, Page, Picture, Style, Table, Target},
};

const STYLES: &str = include_str!("page.css");

/// Keeps a page from running a script and from asking the web for anything, should something in it
/// ever try to.
const POLICY: &str = "default-src 'none'; img-src data:; style-src 'unsafe-inline'";

/// The page as an HTML file that needs no other file, in the light look of the app.
///
/// Takes a while when the page has diagrams, so call it from a background thread. After
/// [`Canceller::cancel`] it returns soon, and the file is not complete.
pub fn html(page: &Page, canceller: &Canceller) -> String {
    file(page, Artist::new(canceller.clone()))
}

/// Like [`html`], with the source of a Mermaid diagram in place of its picture. The code that draws
/// them is larger than the whole core of the phone.
pub fn html_with_mermaid_source(page: &Page) -> String {
    file(page, Artist::without_mermaid(Canceller::default()))
}

fn file(page: &Page, artist: Artist) -> String {
    let title = encode_text(&page.title);
    let starts_with_title =
        matches!(page.blocks.first(), Some(Block::Heading(heading)) if heading.level == 1);
    let heading = match starts_with_title {
        true => String::new(),
        false => format!("<h1>{title}</h1>\n"),
    };
    let content = content(page, artist);
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>\n{}{STYLES}</style>\n</head>\n\
         <body>\n<main>\n{heading}{content}</main>\n</body>\n</html>\n",
        variables(),
    )
}

/// What the page shows below its title, for a page that something else puts around it. As slow as
/// [`html`].
pub fn fragment(page: &Page, canceller: &Canceller) -> String {
    content(page, Artist::new(canceller.clone()))
}

fn content(page: &Page, artist: Artist) -> String {
    let writer = Writer {
        formulas: Allowance::default(),
        artist: RefCell::new(artist),
    };
    writer.blocks(&page.blocks) + &writer.footnotes(&page.footnotes)
}

/// The variables of the light theme that the styles use.
fn variables() -> String {
    let variables = Theme::builtin(ColorScheme::Light).css_variables();
    let callouts = |name: &str| name.starts_with("--callout-");
    let used = variables
        .iter()
        .filter(|(name, _)| STYLES.contains(&format!("var({name})")) || callouts(name));
    let used: String = used
        .map(|(name, value)| format!("\t{name}: {value};\n"))
        .collect();
    format!(":root {{\n\tcolor-scheme: light;\n{used}}}\n")
}

/// Writes the content of one page.
struct Writer {
    formulas: Allowance,
    artist: RefCell<Artist>,
}

impl Writer {
    fn footnotes(&self, footnotes: &[Vec<Block>]) -> String {
        if footnotes.is_empty() {
            return String::new();
        }
        let items = footnotes.iter().enumerate().map(|(index, content)| {
            let number = index + 1;
            format!(
                "<li id=\"note:{number}\">{} <a href=\"#reference:{number}\">↩</a></li>\n",
                self.blocks(content)
            )
        });
        let items: String = items.collect();
        format!("<section class=\"footnotes\">\n<ol>\n{items}</ol>\n</section>\n")
    }

    fn blocks(&self, blocks: &[Block]) -> String {
        blocks.iter().map(|block| self.block(block)).collect()
    }

    fn block(&self, block: &Block) -> String {
        match block {
            Block::Paragraph(content) => format!("<p>{}</p>\n", self.inlines(content)),
            Block::Heading(heading) => format!(
                "<h{0} id=\"{1}\">{2}</h{0}>\n",
                heading.level,
                encode_double_quoted_attribute(&heading.id),
                self.inlines(&heading.content)
            ),
            Block::Rule => "<hr>\n".to_owned(),
            Block::Code(code) => format!("<pre><code>{}</code></pre>\n", encode_text(code)),
            Block::Math(source) => {
                let formula = self.formula(source, Display::Block);
                format!("<div class=\"math-block\">{formula}</div>\n")
            }
            Block::Diagram(it) => {
                let drawn = self.artist.borrow_mut().draw(it);
                match drawn {
                    Some(drawn) => format!("<p>{}</p>\n", linked_picture(&drawn)),
                    None => self.block(&instead(it)),
                }
            }
            Block::Quote(children) => {
                format!("<blockquote>\n{}</blockquote>\n", self.blocks(children))
            }
            Block::Callout(it) => self.callout(it),
            Block::List(it) => self.list(it),
            Block::Table(it) => self.table(it),
        }
    }

    fn callout(&self, callout: &Callout) -> String {
        let or_of_family = |color: Option<Color>, part: &str| match color {
            Some(color) => color.to_string(),
            None => format!("var(--callout-{}-{part})", callout.family),
        };
        let color = or_of_family(callout.color, "color");
        let ground = or_of_family(callout.background_color, "bg");
        format!(
            "<div class=\"callout\" style=\"background: {ground}\">\n\
         <div class=\"callout-title\" style=\"color: {color}\">{}</div>\n\
         {}</div>\n",
            self.inlines(&callout.title),
            self.blocks(&callout.children)
        )
    }

    fn list(&self, list: &List) -> String {
        let (opening, closing) = match list.start {
            None => ("<ul>".to_owned(), "</ul>"),
            Some(1) => ("<ol>".to_owned(), "</ol>"),
            Some(start) => (format!("<ol start=\"{start}\">"), "</ol>"),
        };
        let items = list.items.iter().map(|item| {
            let marker = match item.is_done {
                None => "<li>",
                Some(false) => "<li class=\"task\"><input type=\"checkbox\" disabled>",
                Some(true) => "<li class=\"task\"><input type=\"checkbox\" disabled checked>",
            };
            let content = item.children.iter().map(|child| match child {
                Block::Paragraph(content) if list.is_tight => self.inlines(content),
                child => self.block(child),
            });
            format!("{marker}{}</li>\n", content.collect::<String>())
        });
        format!("{opening}\n{}{closing}\n", items.collect::<String>())
    }

    fn table(&self, table: &Table) -> String {
        let row = |cells: &[Vec<Inline>], tag: &str| {
            let cells = cells
                .iter()
                .zip(&table.alignments)
                .map(|(cell, alignment)| {
                    let align = match alignment {
                        Alignment::None => "",
                        Alignment::Left => " style=\"text-align: left\"",
                        Alignment::Center => " style=\"text-align: center\"",
                        Alignment::Right => " style=\"text-align: right\"",
                    };
                    format!("<{tag}{align}>{}</{tag}>", self.inlines(cell))
                });
            let cells = once("<tr>".to_owned())
                .chain(cells)
                .chain(once("</tr>\n".to_owned()));
            cells.collect::<String>()
        };
        let rows: String = table.rows.iter().map(|cells| row(cells, "td")).collect();
        format!(
            "<table>\n<thead>\n{}</thead>\n<tbody>\n{rows}</tbody>\n</table>\n",
            row(&table.header, "th")
        )
    }

    fn inlines(&self, content: &[Inline]) -> String {
        content.iter().map(|inline| self.inline(inline)).collect()
    }

    fn inline(&self, inline: &Inline) -> String {
        match inline {
            Inline::Text(text) => encode_text(text).into_owned(),
            Inline::Break => "<br>\n".to_owned(),
            Inline::Code(code) => format!("<code>{}</code>", encode_text(code)),
            Inline::Math(source) => self.formula(source, Display::Inline),
            Inline::Styled(style, content) => {
                let (opening, closing) = match style {
                    Style::Emphasis => ("<em>", "</em>"),
                    Style::Strong => ("<strong>", "</strong>"),
                    Style::Strikethrough => ("<del>", "</del>"),
                    Style::Highlight => ("<mark>", "</mark>"),
                    Style::Underline => ("<u>", "</u>"),
                    Style::Subscript => ("<sub>", "</sub>"),
                    Style::Superscript => ("<sup>", "</sup>"),
                    Style::Key => ("<kbd>", "</kbd>"),
                    Style::Small => ("<small>", "</small>"),
                    Style::Tag => ("<span class=\"tag\">", "</span>"),
                    Style::NoteLink => ("<span class=\"note-link\">", "</span>"),
                };
                format!("{opening}{}{closing}", self.inlines(content))
            }
            Inline::Looked(look, content) => {
                format!(
                    "<span style=\"{}\">{}</span>",
                    css(look),
                    self.inlines(content)
                )
            }
            Inline::Link(target, content) => {
                let (mark, target) = match target {
                    Target::Address(address) => ("", address),
                    Target::Heading(id) => ("#", id),
                };
                format!(
                    "<a href=\"{mark}{}\" rel=\"noreferrer\">{}</a>",
                    encode_double_quoted_attribute(target),
                    self.inlines(content)
                )
            }
            Inline::Picture(it) => picture(it, ""),
            Inline::Embed(name) => format!("<span class=\"embed\">{}</span>", encode_text(name)),
            Inline::Footnote { index, is_first } => {
                let number = index + 1;
                let id = match is_first {
                    true => format!(" id=\"reference:{number}\""),
                    false => String::new(),
                };
                format!("<sup{id}><a href=\"#note:{number}\">{number}</a></sup>")
            }
        }
    }

    /// The source, for one that cannot be drawn.
    fn formula(&self, source: &str, display: Display) -> String {
        match self.formulas.draw(source, display) {
            Ok(formula) => format!(
                "<span role=\"img\" aria-label=\"{}\">{}</span>",
                encode_double_quoted_attribute(source.trim()),
                formula.html()
            ),
            Err(_) => format!("<span class=\"math\">{}</span>", encode_text(source)),
        }
    }
}

fn css(look: &TextLook) -> String {
    let mut css = Vec::new();
    if let Some(color) = look.color {
        css.push(format!("color: {color}"));
    }
    if let Some(color) = look.background_color {
        css.push(format!("background-color: {color}"));
        css.push(format!("border-radius: {}px", look.corner_radius));
    }
    if let Some(weight) = look.weight {
        css.push(format!("font-weight: {weight}"));
    }
    if let Some(is_italic) = look.is_italic {
        let style = if is_italic { "italic" } else { "normal" };
        css.push(format!("font-style: {style}"));
    }
    if let Some(line) = look.line {
        let kind = if line.is_through {
            "line-through"
        } else {
            "underline"
        };
        let wave = if line.is_wavy { " wavy" } else { "" };
        let color = line
            .color
            .map_or_else(String::new, |color| format!(" {color}"));
        css.push(format!("text-decoration: {kind}{wave}{color}"));
    }
    css.join("; ")
}

/// A picture in an `img` cannot lead anywhere itself, so its links lie over it. They grow and shrink
/// with it, and carry their look along because a fragment has no style sheet.
fn linked_picture(diagram: &DrawnDiagram) -> String {
    if diagram.links.is_empty() {
        return picture(&diagram.picture, "");
    }
    let links = diagram.links.iter().map(|PictureLink { address, area }| {
        let [left, top, right, bottom] = area.map(|side| side * 100.);
        let address = encode_double_quoted_attribute(address);
        format!(
            "<a href=\"{address}\" rel=\"noreferrer\" title=\"{address}\" \
             aria-label=\"{address}\" style=\"position: absolute; left: {left:.2}%; \
             top: {top:.2}%; width: {:.2}%; height: {:.2}%\"></a>",
            right - left,
            bottom - top,
        )
    });
    format!(
        "<span style=\"position: relative; display: inline-block; max-width: 100%\">{}{}</span>",
        picture(&diagram.picture, " style=\"display: block\""),
        links.collect::<String>()
    )
}

fn picture(picture: &Picture, style: &str) -> String {
    let size = match picture.size {
        None => String::new(),
        Some((width, None)) => format!(" width=\"{width}\""),
        Some((width, Some(height))) => format!(" width=\"{width}\" height=\"{height}\""),
    };
    format!(
        "<img src=\"data:{};base64,{}\" alt=\"{}\"{size}{style}>",
        picture.format.media_type(),
        Base64::encode_string(&picture.bytes),
        encode_double_quoted_attribute(&picture.alt)
    )
}
