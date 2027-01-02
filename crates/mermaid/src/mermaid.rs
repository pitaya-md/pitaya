//! Turns Mermaid diagrams into SVG in the colors of the app.

mod fonts;
mod formulas;
mod look;
mod sealed;
mod words;

use language::tr;
use merman::{
    MermaidEngine, OperationControl, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgRequest,
    svg::{SvgEnvironment, SvgPipeline, TextStyle},
};
use std::{sync::Arc, time::Duration};

pub use fonts::render_with_fonts;
use formulas::Formulas;
pub use look::Look;
use sealed::Sealed;
pub use words::{Told, Words};

language::translations!();

/// The language of the code blocks that hold diagrams.
pub const LANGUAGE: &str = "mermaid";
/// The app gives up on a diagram that takes longer.
const PATIENCE: Duration = Duration::from_secs(10);
const LONGEST_MESSAGE: usize = 180;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// What is wrong with the text, in one line.
    #[error("{0}")]
    Invalid(String),
    #[error("{}", tr!("the diagram could not be drawn"))]
    Failed,
}

/// A picture of a diagram, which reaches nothing outside of itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Svg {
    pub markup: String,
    pub width: f64,
    pub height: f64,
    pub links: Vec<Link>,
    before_formulas: Option<BeforeFormulas>,
}

/// The markup with a letter in the place of each formula, and the source of each.
#[derive(Clone, Debug, PartialEq)]
struct BeforeFormulas {
    markup: String,
    sources: Arc<[String]>,
}

impl Svg {
    /// What the diagram says. It takes about half as long as drawing it.
    pub fn read(&self) -> Result<Told, Error> {
        match &self.before_formulas {
            Some(before) => words::read(&before.markup, &before.sources),
            None => words::read(&self.markup, &[]),
        }
    }
}

/// A part of a picture that leads somewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// As the author of the diagram wrote it. It can lead anywhere.
    pub address: String,
    /// Left, top, right and bottom, in parts of the width and the height of the picture.
    pub area: [f32; 4],
}

/// Ends the work on a diagram that nobody waits for any more.
#[derive(Clone, Debug, Default)]
pub struct Canceller(OperationControl);

impl Canceller {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }

    /// For one of several diagrams. It ends with this one, and after `limit` at the latest.
    pub fn child(&self, limit: Duration) -> Self {
        Self(self.0.child().with_deadline(limit.min(PATIENCE)))
    }
}

impl Svg {
    /// The part of the picture inside of an area: left, top, right and bottom.
    pub fn part(&self, area: [f64; 4]) -> Option<String> {
        sealed::showing(&self.markup, (self.width, self.height), area)
    }
}

/// A piece of text whose width the layout needs to know.
#[derive(Clone, Copy, Debug)]
pub struct Font<'a> {
    pub family: &'a str,
    pub size: f64,
    pub weight: &'a str,
}

/// Draws a diagram. `None` when the text holds none. This can take seconds and needs
/// a large stack. The library may panic.
pub fn render(
    source: &str,
    look: &Look,
    canceller: &Canceller,
    measure: impl Fn(&str, Font) -> Option<f64> + Send + Sync + 'static,
) -> Result<Option<Svg>, Error> {
    if source.trim().is_empty() {
        return Ok(None);
    }
    let taken = Formulas::take(source, &look.font_family, &measure)?;
    let (source, formulas) = match &taken {
        Some((text, formulas)) => (text.as_str(), formulas.clone()),
        None => (source, Formulas::default()),
    };
    let measure = Arc::new(move |text: &str, font: Font| formulas.measure(text, font, &measure));
    let family = look.font_family.clone();
    let environment = SvgEnvironment::deterministic().with_line_width_measurer({
        let measure = measure.clone();
        move |text, style: &TextStyle| {
            let font = Font {
                family: style.font_family.as_deref().unwrap_or(&family),
                size: style.font_size,
                weight: style.font_weight.as_deref().unwrap_or("normal"),
            };
            measure(text, font)
        }
    });
    let place = |markup: String, corner| match &taken {
        Some((_, formulas)) => formulas.place(&markup, corner, &look.font_family, &*measure),
        None => Ok(markup),
    };
    let formulas = taken.as_ref().map(|(_, formulas)| formulas);
    draw(source, look, canceller, environment, formulas, place)
}

fn draw(
    source: &str,
    look: &Look,
    canceller: &Canceller,
    environment: SvgEnvironment,
    formulas: Option<&Formulas>,
    finish: impl FnOnce(String, (f64, f64)) -> Result<String, Error>,
) -> Result<Option<Svg>, Error> {
    let config = SourcePresentationConfig::from_value(look.config());
    let engine = MermaidEngine::new().with_site_config(config);
    let request = SvgRequest {
        environment,
        pipeline: Some(SvgPipeline::resvg_safe()),
        ..Default::default()
    };
    let control = canceller.0.clone().with_deadline(PATIENCE);
    let output = Renderer::new()
        .with_presentation_engine(engine)
        .render(RenderRequest::svg(source, control, request))
        .map_err(|error| Error::Invalid(first_line(&error.to_string())))?;
    let RenderOutput::Svg(Some(output)) = output else {
        return Ok(None);
    };
    let Sealed {
        markup,
        size,
        corner,
        addresses,
    } = sealed::seal(output.svg());
    let (width, height) = size.ok_or(Error::Failed)?;
    let before_formulas = formulas.map(|formulas| BeforeFormulas {
        markup: markup.clone(),
        sources: formulas.sources(),
    });
    let markup = finish(markup, corner)?;
    let places = if addresses.is_empty() {
        Vec::new()
    } else {
        sealed::places(&markup).map_err(|_| Error::Failed)?
    };
    let links = places.into_iter().filter_map(|(number, area)| {
        let address = addresses.get(number)?.clone();
        Some(Link { address, area })
    });
    Ok(Some(Svg {
        links: links.collect(),
        markup,
        width,
        height,
        before_formulas,
    }))
}

fn first_line(message: &str) -> String {
    let line = message.lines().find(|line| !line.trim().is_empty());
    let line = line
        .unwrap_or(tr!("the diagram cannot be read").as_str())
        .trim();
    if line.chars().count() <= LONGEST_MESSAGE {
        return line.to_owned();
    }
    let start: String = line.chars().take(LONGEST_MESSAGE - 1).collect();
    start + "…"
}
