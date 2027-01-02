//! Uses the window like a person: the pointer takes its time, and keys come one by one.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::bail;
use gpui::{
    AnyWindowHandle, App, AsyncApp, Bounds, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Role, ScrollDelta, ScrollEvent,
    Window, point, px,
};

use super::{pointer::Pointer, stage::Stage};

const FRAME: Duration = Duration::from_millis(8);
const LOOK: Duration = Duration::from_millis(20);
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Debug, thiserror::Error)]
#[error("the showcase was stopped")]
pub struct Stopped;

/// One thing in the window, by the name that a screen reader says.
#[derive(Clone, Debug)]
pub struct Thing {
    pub role: Role,
    pub name: String,
    pub bounds: Bounds<Pixels>,
}

pub struct Actor {
    window: AnyWindowHandle,
    stage: Rc<Stage>,
    pointer: Pointer,
    at: Cell<Point<Pixels>>,
    dice: Cell<u32>,
    /// 2 is twice as fast.
    speed: f32,
}

impl Actor {
    pub fn new(window: AnyWindowHandle, stage: Rc<Stage>, speed: f32) -> anyhow::Result<Self> {
        Ok(Self {
            window,
            stage,
            pointer: Pointer::new()?,
            at: Cell::new(point(px(900.), px(520.))),
            dice: Cell::new(0x9e37_79b9),
            speed,
        })
    }

    pub fn update<R>(
        &self,
        cx: &mut AsyncApp,
        update: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> anyhow::Result<R> {
        self.window.update(cx, |_, window, cx| update(window, cx))
    }

    /// Between 0 and 1, and the same in every showcase.
    fn chance(&self) -> f32 {
        let mut dice = self.dice.get();
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        self.dice.set(dice);
        (dice % 1_000) as f32 / 1_000.
    }

    pub async fn wait(&self, milliseconds: u64, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let rest = Duration::from_millis(milliseconds).div_f32(self.speed);
        self.rest(rest, cx).await
    }

    /// Takes as long at every speed.
    pub async fn rest(&self, rest: Duration, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let end = Instant::now() + rest;
        loop {
            if self.stage.is_stopped.get() {
                bail!(Stopped);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            cx.background_executor().timer(left.min(FRAME)).await;
        }
    }

    pub fn things(&self, cx: &mut AsyncApp) -> anyhow::Result<Vec<Thing>> {
        let scale = self.update(cx, |window, _| window.scale_factor())?;
        let tree = self.stage.tree.borrow();
        let nodes = tree.iter().flat_map(|tree| &tree.nodes);
        let things = nodes.filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            let at = |x: f64, y: f64| point(px(x as f32 / scale), px(y as f32 / scale));
            Some(Thing {
                role: node.role(),
                name: node.label().or(node.value())?.to_owned(),
                bounds: Bounds::from_corners(at(bounds.x0, bounds.y0), at(bounds.x1, bounds.y1)),
            })
        });
        Ok(things.collect())
    }

    /// Waits until it is there and no longer moves. Of several, the one in front counts.
    pub async fn find(
        &self,
        what: &str,
        cx: &mut AsyncApp,
        is_it: impl Fn(&Thing) -> bool,
    ) -> anyhow::Result<Thing> {
        let started = Instant::now();
        let mut before: Option<Thing> = None;
        loop {
            let things = self.things(cx)?;
            let found = things.iter().rfind(|thing| is_it(thing)).cloned();
            if let (Some(before), Some(found)) = (&before, &found)
                && before.bounds == found.bounds
            {
                return Ok(found.clone());
            }
            if started.elapsed() > PATIENCE {
                let names: Vec<_> = things
                    .iter()
                    .map(|thing| format!("{:?} {:?}", thing.role, thing.name))
                    .collect();
                bail!("found no {what}. The window has:\n  {}", names.join("\n  "));
            }
            before = found;
            self.rest(LOOK, cx).await?;
        }
    }

    pub async fn named(&self, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Thing> {
        self.find(name, cx, |thing| thing.name == name).await
    }

    fn put(
        &self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        self.at.set(position);
        self.stage.keep_pointer(position);
        self.update(cx, |window, cx| {
            let on_screen = window.bounds().origin + position;
            let moved = self.pointer.move_to(on_screen, window.scale_factor());
            let input = MouseMoveEvent {
                position,
                pressed_button,
                modifiers: Modifiers::default(),
            };
            window.dispatch_event(PlatformInput::MouseMove(input), cx);
            moved
        })?
    }

    /// Goes there on a slight curve, fast in the middle and slow at the ends.
    async fn glide(
        &self,
        target: Point<Pixels>,
        pace: f32,
        pressed: Option<MouseButton>,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        let start = self.at.get();
        let way = target - start;
        let length = f32::from(way.x).hypot(f32::from(way.y));
        if length < 1. {
            return Ok(());
        }
        let time = (230. + 95. * (1. + length / 40.).log2()) * pace / self.speed;
        let bend = (self.chance() - 0.5) * 0.16;
        let aside = point(-way.y * bend, way.x * bend);
        let started = Instant::now();
        loop {
            let part = (started.elapsed().as_secs_f32() * 1_000. / time).min(1.);
            let done = part.powi(3) * (10. - 15. * part + 6. * part * part);
            let curve = 4. * done * (1. - done);
            self.put(start + way * done + aside * curve, pressed, cx)?;
            if part >= 1. {
                return Ok(());
            }
            self.rest(FRAME, cx).await?;
        }
    }

    pub fn at(&self) -> Point<Pixels> {
        self.at.get()
    }

    pub async fn go(&self, target: Point<Pixels>, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.glide(target, 1., None, cx).await
    }

    fn place_in(&self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        let width = f32::from(bounds.size.width);
        let across = match width > 160. {
            true => 50. + 60. * self.chance(),
            false => width * (0.42 + 0.16 * self.chance()),
        };
        let down = f32::from(bounds.size.height) * (0.42 + 0.16 * self.chance());
        bounds.origin + point(px(across), px(down))
    }

    pub async fn press(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.button(true, cx)?;
        self.wait(60, cx).await?;
        self.button(false, cx)
    }

    fn button(&self, is_down: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let position = self.at.get();
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        let input = match is_down {
            true => PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            false => PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                modifiers,
                click_count: 1,
            }),
        };
        self.update(cx, |window, cx| window.dispatch_event(input, cx))?;
        Ok(())
    }

    pub async fn click(&self, thing: &Thing, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.go(self.place_in(thing.bounds), cx).await?;
        self.wait(130, cx).await?;
        self.press(cx).await
    }

    pub async fn click_on(&self, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let thing = self.named(name, cx).await?;
        self.click(&thing, cx).await
    }

    pub async fn drag(
        &self,
        from: Point<Pixels>,
        to: Point<Pixels>,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        self.go(from, cx).await?;
        self.wait(180, cx).await?;
        self.button(true, cx)?;
        self.wait(120, cx).await?;
        let moved = self.glide(to, 1.5, Some(MouseButton::Left), cx).await;
        if moved.is_ok() {
            self.wait(260, cx).await?;
        }
        self.button(false, cx)?;
        moved
    }

    /// Scrolls what is under the pointer, like a finger on a trackpad.
    pub async fn scroll(&self, down: f32, time: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let (started, time) = (Instant::now(), time / self.speed);
        let mut scrolled = 0.;
        loop {
            let part = (started.elapsed().as_secs_f32() * 1_000. / time).min(1.);
            let done = part * part * (3. - 2. * part) * down;
            let input = ScrollEvent {
                position: self.at.get(),
                delta: ScrollDelta::Pixels(point(px(0.), px(scrolled - done))),
                ..ScrollEvent::default()
            };
            scrolled = done;
            self.update(cx, |window, cx| {
                window.dispatch_event(PlatformInput::Scroll(input), cx);
            })?;
            if part >= 1. {
                return Ok(());
            }
            self.rest(FRAME, cx).await?;
        }
    }

    /// The key together with Command, or with Control on Linux.
    pub fn shortcut(&self, key: &'static str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        self.update(cx, |window, cx| {
            let pressed = Keystroke {
                key: key.into(),
                modifiers: Modifiers::secondary_key(cx),
                ..Keystroke::default()
            };
            window.dispatch_keystroke(pressed, cx)
        })?;
        Ok(())
    }

    pub fn tap(&self, key: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        let pressed = Keystroke {
            key: key.to_owned(),
            ..Keystroke::default()
        };
        self.update(cx, |window, cx| window.dispatch_keystroke(pressed, cx))?;
        Ok(())
    }

    pub async fn write(&self, text: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
        for letter in text.chars() {
            let key = match letter {
                ' ' => "space".to_owned(),
                '\n' => "enter".to_owned(),
                letter => letter.to_lowercase().to_string(),
            };
            let keystroke = Keystroke {
                key,
                key_char: (letter != '\n').then(|| letter.to_string()),
                ..Keystroke::default()
            };
            self.update(cx, |window, cx| window.dispatch_keystroke(keystroke, cx))?;
            let rest = match letter {
                ' ' | ',' | '.' => 70.,
                '\n' => 260.,
                _ => 34.,
            };
            self.wait((rest + 46. * self.chance()) as u64, cx).await?;
        }
        Ok(())
    }

    /// When the first frame after that moment was handed to the system.
    pub async fn drawn_after(&self, moment: Instant, cx: &mut AsyncApp) -> anyhow::Result<Instant> {
        loop {
            match self.stage.drawn.get() {
                Some(drawn) if drawn > moment => return Ok(drawn),
                _ => self.look(cx).await?,
            }
        }
    }

    /// A short rest between two looks at something that is being timed.
    pub async fn look(&self, cx: &mut AsyncApp) -> anyhow::Result<()> {
        if self.stage.is_stopped.get() {
            bail!(Stopped);
        }
        cx.background_executor()
            .timer(Duration::from_micros(200))
            .await;
        Ok(())
    }
}
