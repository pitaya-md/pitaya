//! What keys mean, before anything is done with them.

use gpui::Keystroke;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Char(char),
    Ctrl(char),
    Escape,
    Enter,
    Backspace,
    Delete,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

impl Key {
    /// A key that types a character by itself.
    pub fn typed(keystroke: &Keystroke) -> Option<Self> {
        let modifiers = &keystroke.modifiers;
        if modifiers.platform || modifiers.control {
            return None;
        }
        let mut characters = keystroke.key_char.as_ref()?.chars();
        let character = characters.next()?;
        (characters.next().is_none()).then_some(Self::Char(character))
    }

    /// A key that types no text. Characters come as text, which also has those that an input method
    /// or a dead key makes.
    pub fn special(keystroke: &Keystroke) -> Option<Self> {
        let modifiers = &keystroke.modifiers;
        if modifiers.platform || modifiers.alt || modifiers.shift {
            return None;
        }
        if modifiers.control {
            return match keystroke.key.as_str() {
                "[" | "c" => Some(Self::Escape),
                key => {
                    let mut characters = key.chars();
                    let character = characters.next()?;
                    (characters.next().is_none()).then_some(Self::Ctrl(character))
                }
            };
        }
        Some(match keystroke.key.as_str() {
            "escape" => Self::Escape,
            "enter" => Self::Enter,
            "backspace" => Self::Backspace,
            "delete" => Self::Delete,
            "tab" => Self::Tab,
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            "home" => Self::Home,
            "end" => Self::End,
            "pageup" => Self::PageUp,
            "pagedown" => Self::PageDown,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VisualKind {
    Chars,
    Lines,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    ToggleCase,
    Lowercase,
    Uppercase,
}

/// A search for a character in a line, by `f`, `F`, `t` or `T`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FindChar {
    pub character: char,
    pub is_forward: bool,
    /// Whether it stops beside the character.
    pub is_till: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    Left,
    Right,
    /// Like left and right, but on to the next line.
    Back,
    Forward,
    Up,
    Down,
    /// By rows on the screen, of which a line has many when it wraps.
    RowUp,
    RowDown,
    LineStart,
    FirstNonblank,
    /// The first character of the line that is `count - 1` lines below.
    CurrentLine,
    PreviousLine,
    NextLine,
    LineEnd,
    LastNonblank,
    Word {
        is_big: bool,
    },
    WordBack {
        is_big: bool,
    },
    WordEnd {
        is_big: bool,
    },
    WordEndBack {
        is_big: bool,
    },
    Char(FindChar),
    RepeatChar {
        is_reversed: bool,
    },
    /// The line with the number, or else the last one.
    GoTo,
    GoToFirst,
    Bracket,
    Paragraph,
    ParagraphBack,
    Sentence,
    SentenceBack,
    Screen(Place),
    /// Asks what to search for.
    Search {
        is_forward: bool,
    },
    RepeatSearch {
        is_reversed: bool,
    },
    SearchWord {
        is_forward: bool,
        is_whole: bool,
    },
    Mark {
        name: char,
        by_line: bool,
    },
}

/// Which text between two places a motion covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extent {
    /// Without the character that is last in the text.
    Exclusive,
    Inclusive,
    Lines,
}

impl Motion {
    pub fn extent(self) -> Extent {
        match self {
            Self::Up
            | Self::Down
            | Self::CurrentLine
            | Self::PreviousLine
            | Self::NextLine
            | Self::GoTo
            | Self::GoToFirst
            | Self::Screen(_)
            | Self::Mark { by_line: true, .. } => Extent::Lines,
            Self::LineEnd
            | Self::LastNonblank
            | Self::WordEnd { .. }
            | Self::WordEndBack { .. }
            | Self::Bracket => Extent::Inclusive,
            Self::Char(find) if find.is_forward => Extent::Inclusive,
            _ => Extent::Exclusive,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectKind {
    Word { is_big: bool },
    Sentence,
    Paragraph,
    Quotes(char),
    Brackets(char, char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Object {
    pub kind: ObjectKind,
    /// Whether it holds what is around the text too, such as the quotes.
    pub is_around: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Motion(Motion),
    Lines,
    Object(Object),
    Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InsertAt {
    Caret,
    AfterCaret,
    FirstNonblank,
    LineEnd,
    NewLineBelow,
    NewLineAbove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scroll {
    HalfPage { is_down: bool },
    Page { is_down: bool },
    Line { is_down: bool },
    Caret(Place),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verb {
    Move(Motion),
    Operate(Operator, Target),
    Insert(InsertAt),
    /// `R`, which types over the text.
    Overwrite,
    SelectObject(Object),
    Replace(char),
    ToggleCase,
    Join {
        has_space: bool,
    },
    /// Adds the count to a number, or takes it away.
    Add {
        is_negative: bool,
    },
    Paste {
        is_after: bool,
    },
    Undo,
    Redo,
    Repeat,
    Visual(VisualKind),
    LastVisual,
    SwapEnds,
    SetMark(char),
    Scroll(Scroll),
    CommandLine,
    Record(char),
    Play(char),
    WalkJumps {
        is_back: bool,
    },
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Command {
    pub register: Option<char>,
    pub count: Option<usize>,
    pub verb: Verb,
}

impl Command {
    pub fn count(&self) -> usize {
        self.count.unwrap_or(1)
    }

    /// Whether `.` does it again.
    pub fn is_change(&self) -> bool {
        match self.verb {
            Verb::Operate(operator, _) => operator != Operator::Yank,
            Verb::Insert(_)
            | Verb::Overwrite
            | Verb::Replace(_)
            | Verb::ToggleCase
            | Verb::Join { .. }
            | Verb::Add { .. }
            | Verb::Paste { .. } => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// More keys have to come.
    Incomplete,
    Unknown,
}

/// The most that a count repeats, so that a typing error does not fill the memory.
const MAX_COUNT: usize = 10_000;

/// Reads the keys that were pressed since the last command.
pub(crate) fn parse(keys: &[Key], is_visual: bool) -> Result<Command, Stop> {
    let mut keys = Keys(keys);
    let (mut register, mut count) = (None, None);
    let mut key = keys.next()?;
    loop {
        match key {
            Key::Char('"') => register = Some(keys.character()?),
            Key::Char(digit @ '0'..='9') if digit != '0' || count.is_some() => {
                count = Some(with_digit(count, digit));
            }
            _ => break,
        }
        key = keys.next()?;
    }
    let verb = keys.verb(key, is_visual, &mut count)?;
    Ok(Command {
        register,
        count,
        verb,
    })
}

fn with_digit(count: Option<usize>, digit: char) -> usize {
    let digit = digit.to_digit(10).unwrap_or_default() as usize;
    (count.unwrap_or_default() * 10 + digit).min(MAX_COUNT)
}

struct Keys<'a>(&'a [Key]);

impl Keys<'_> {
    fn next(&mut self) -> Result<Key, Stop> {
        let (first, rest) = self.0.split_first().ok_or(Stop::Incomplete)?;
        self.0 = rest;
        Ok(*first)
    }

    fn character(&mut self) -> Result<char, Stop> {
        match self.next()? {
            Key::Char(character) => Ok(character),
            Key::Enter => Ok('\n'),
            Key::Tab => Ok('\t'),
            _ => Err(Stop::Unknown),
        }
    }

    fn verb(&mut self, key: Key, is_visual: bool, count: &mut Option<usize>) -> Result<Verb, Stop> {
        if is_visual && let Some(verb) = self.visual_verb(key)? {
            return Ok(verb);
        }
        if let Some(motion) = self.motion(key)? {
            return Ok(Verb::Move(motion));
        }
        let operate = |operator, target| Ok(Verb::Operate(operator, target));
        let Key::Char(character) = key else {
            return Ok(match key {
                Key::Escape => Verb::Leave,
                Key::Delete => Verb::Operate(Operator::Delete, Target::Motion(Motion::Right)),
                Key::Ctrl('r') => Verb::Redo,
                Key::Ctrl('v') => Verb::Visual(VisualKind::Block),
                Key::Ctrl('a') => Verb::Add { is_negative: false },
                Key::Ctrl('x') => Verb::Add { is_negative: true },
                Key::Ctrl('d') => Verb::Scroll(Scroll::HalfPage { is_down: true }),
                Key::Ctrl('u') => Verb::Scroll(Scroll::HalfPage { is_down: false }),
                Key::Ctrl('f') | Key::PageDown => Verb::Scroll(Scroll::Page { is_down: true }),
                Key::Ctrl('b') | Key::PageUp => Verb::Scroll(Scroll::Page { is_down: false }),
                Key::Ctrl('e') => Verb::Scroll(Scroll::Line { is_down: true }),
                Key::Ctrl('y') => Verb::Scroll(Scroll::Line { is_down: false }),
                Key::Ctrl('o') => Verb::WalkJumps { is_back: true },
                Key::Ctrl('i') | Key::Tab => Verb::WalkJumps { is_back: false },
                _ => return Err(Stop::Unknown),
            });
        };
        if let Some(operator) = self.operator(character)? {
            return self.operation(operator, character, count);
        }
        match character {
            'x' => operate(Operator::Delete, Target::Motion(Motion::Right)),
            'X' => operate(Operator::Delete, Target::Motion(Motion::Left)),
            'D' => operate(Operator::Delete, Target::Motion(Motion::LineEnd)),
            'C' => operate(Operator::Change, Target::Motion(Motion::LineEnd)),
            's' => operate(Operator::Change, Target::Motion(Motion::Right)),
            'S' => operate(Operator::Change, Target::Lines),
            'Y' => operate(Operator::Yank, Target::Lines),
            'i' => Ok(Verb::Insert(InsertAt::Caret)),
            'a' => Ok(Verb::Insert(InsertAt::AfterCaret)),
            'I' => Ok(Verb::Insert(InsertAt::FirstNonblank)),
            'A' => Ok(Verb::Insert(InsertAt::LineEnd)),
            'o' => Ok(Verb::Insert(InsertAt::NewLineBelow)),
            'O' => Ok(Verb::Insert(InsertAt::NewLineAbove)),
            'R' => Ok(Verb::Overwrite),
            'r' => Ok(Verb::Replace(self.character()?)),
            '~' => Ok(Verb::ToggleCase),
            'J' => Ok(Verb::Join { has_space: true }),
            'p' => Ok(Verb::Paste { is_after: true }),
            'P' => Ok(Verb::Paste { is_after: false }),
            'u' => Ok(Verb::Undo),
            '.' => Ok(Verb::Repeat),
            'v' => Ok(Verb::Visual(VisualKind::Chars)),
            'V' => Ok(Verb::Visual(VisualKind::Lines)),
            'm' => Ok(Verb::SetMark(self.character()?)),
            ':' => Ok(Verb::CommandLine),
            'q' => match self.character()? {
                name if name.is_ascii_alphanumeric() || name == '"' => Ok(Verb::Record(name)),
                _ => Err(Stop::Unknown),
            },
            '@' => Ok(Verb::Play(self.character()?)),
            'z' => match self.character()? {
                'z' | '.' => Ok(Verb::Scroll(Scroll::Caret(Place::Middle))),
                't' | '\n' => Ok(Verb::Scroll(Scroll::Caret(Place::Top))),
                'b' | '-' => Ok(Verb::Scroll(Scroll::Caret(Place::Bottom))),
                _ => Err(Stop::Unknown),
            },
            'g' => match self.character()? {
                'v' => Ok(Verb::LastVisual),
                'J' => Ok(Verb::Join { has_space: false }),
                _ => Err(Stop::Unknown),
            },
            _ => Err(Stop::Unknown),
        }
    }

    /// Keys that mean something else while text is selected.
    fn visual_verb(&mut self, key: Key) -> Result<Option<Verb>, Stop> {
        let operate = |operator| Verb::Operate(operator, Target::Selection);
        Ok(Some(match key {
            Key::Delete | Key::Backspace => operate(Operator::Delete),
            Key::Char(character) => match character {
                'x' | 'X' | 'd' | 'D' => operate(Operator::Delete),
                'c' | 'C' | 's' | 'S' => operate(Operator::Change),
                'y' | 'Y' => operate(Operator::Yank),
                '>' => operate(Operator::Indent),
                '<' => operate(Operator::Outdent),
                '~' => operate(Operator::ToggleCase),
                'u' => operate(Operator::Lowercase),
                'U' => operate(Operator::Uppercase),
                'o' | 'O' => Verb::SwapEnds,
                'i' | 'a' => Verb::SelectObject(self.object(character == 'a')?),
                'I' => Verb::Insert(InsertAt::Caret),
                'A' => Verb::Insert(InsertAt::AfterCaret),
                _ => return Ok(None),
            },
            _ => return Ok(None),
        }))
    }

    fn operator(&mut self, character: char) -> Result<Option<Operator>, Stop> {
        Ok(Some(match character {
            'd' => Operator::Delete,
            'c' => Operator::Change,
            'y' => Operator::Yank,
            '>' => Operator::Indent,
            '<' => Operator::Outdent,
            'g' => {
                let operator = match self.0.first().ok_or(Stop::Incomplete)? {
                    Key::Char('~') => Operator::ToggleCase,
                    Key::Char('u') => Operator::Lowercase,
                    Key::Char('U') => Operator::Uppercase,
                    _ => return Ok(None),
                };
                self.next()?;
                operator
            }
            _ => return Ok(None),
        }))
    }

    /// What comes after an operator: the operator again for whole lines, an object or a motion.
    fn operation(
        &mut self,
        operator: Operator,
        first: char,
        count: &mut Option<usize>,
    ) -> Result<Verb, Stop> {
        let mut own_count = None;
        let mut key = self.next()?;
        while let Key::Char(digit @ '0'..='9') = key
            && (digit != '0' || own_count.is_some())
        {
            own_count = Some(with_digit(own_count, digit));
            key = self.next()?;
        }
        if let Some(own) = own_count {
            *count = Some((count.unwrap_or(1) * own).min(MAX_COUNT));
        }
        let last = match operator {
            Operator::ToggleCase => '~',
            Operator::Lowercase => 'u',
            Operator::Uppercase => 'U',
            _ => first,
        };
        let target = match key {
            Key::Char(character) if character == last => Target::Lines,
            Key::Char(character @ ('i' | 'a')) => Target::Object(self.object(character == 'a')?),
            key => Target::Motion(self.motion(key)?.ok_or(Stop::Unknown)?),
        };
        Ok(Verb::Operate(operator, target))
    }

    fn object(&mut self, is_around: bool) -> Result<Object, Stop> {
        let kind = match self.character()? {
            'w' => ObjectKind::Word { is_big: false },
            'W' => ObjectKind::Word { is_big: true },
            's' => ObjectKind::Sentence,
            'p' => ObjectKind::Paragraph,
            quote @ ('"' | '\'' | '`') => ObjectKind::Quotes(quote),
            '(' | ')' | 'b' => ObjectKind::Brackets('(', ')'),
            '[' | ']' => ObjectKind::Brackets('[', ']'),
            '{' | '}' | 'B' => ObjectKind::Brackets('{', '}'),
            '<' | '>' => ObjectKind::Brackets('<', '>'),
            _ => return Err(Stop::Unknown),
        };
        Ok(Object { kind, is_around })
    }

    fn motion(&mut self, key: Key) -> Result<Option<Motion>, Stop> {
        let character = match key {
            Key::Char(character) => character,
            Key::Left => return Ok(Some(Motion::Left)),
            Key::Right => return Ok(Some(Motion::Right)),
            Key::Up => return Ok(Some(Motion::Up)),
            Key::Down => return Ok(Some(Motion::Down)),
            Key::Home => return Ok(Some(Motion::LineStart)),
            Key::End => return Ok(Some(Motion::LineEnd)),
            Key::Backspace => return Ok(Some(Motion::Back)),
            Key::Enter => return Ok(Some(Motion::NextLine)),
            _ => return Ok(None),
        };
        Ok(Some(match character {
            'h' => Motion::Left,
            'l' => Motion::Right,
            ' ' => Motion::Forward,
            'k' => Motion::Up,
            'j' => Motion::Down,
            '0' => Motion::LineStart,
            '^' => Motion::FirstNonblank,
            '_' => Motion::CurrentLine,
            '-' => Motion::PreviousLine,
            '+' => Motion::NextLine,
            '$' => Motion::LineEnd,
            'w' | 'W' => Motion::Word {
                is_big: character == 'W',
            },
            'b' | 'B' => Motion::WordBack {
                is_big: character == 'B',
            },
            'e' | 'E' => Motion::WordEnd {
                is_big: character == 'E',
            },
            'f' | 'F' | 't' | 'T' => Motion::Char(FindChar {
                character: self.character()?,
                is_forward: character.is_lowercase(),
                is_till: character.eq_ignore_ascii_case(&'t'),
            }),
            ';' => Motion::RepeatChar { is_reversed: false },
            ',' => Motion::RepeatChar { is_reversed: true },
            'G' => Motion::GoTo,
            '%' => Motion::Bracket,
            '}' => Motion::Paragraph,
            '{' => Motion::ParagraphBack,
            ')' => Motion::Sentence,
            '(' => Motion::SentenceBack,
            'H' => Motion::Screen(Place::Top),
            'M' => Motion::Screen(Place::Middle),
            'L' => Motion::Screen(Place::Bottom),
            '/' => Motion::Search { is_forward: true },
            '?' => Motion::Search { is_forward: false },
            'n' => Motion::RepeatSearch { is_reversed: false },
            'N' => Motion::RepeatSearch { is_reversed: true },
            '*' | '#' => Motion::SearchWord {
                is_forward: character == '*',
                is_whole: true,
            },
            '`' | '\'' => Motion::Mark {
                name: self.character()?,
                by_line: character == '\'',
            },
            'g' => {
                let motion = match self.0.first().ok_or(Stop::Incomplete)? {
                    Key::Char('g') => Motion::GoToFirst,
                    Key::Char('j') | Key::Down => Motion::RowDown,
                    Key::Char('k') | Key::Up => Motion::RowUp,
                    Key::Char('_') => Motion::LastNonblank,
                    Key::Char('e') => Motion::WordEndBack { is_big: false },
                    Key::Char('E') => Motion::WordEndBack { is_big: true },
                    Key::Char(star @ ('*' | '#')) => Motion::SearchWord {
                        is_forward: *star == '*',
                        is_whole: false,
                    },
                    _ => return Ok(None),
                };
                self.next()?;
                motion
            }
            _ => return Ok(None),
        }))
    }
}
