//! The side of the app: it starts the child, asks it, and trusts nothing that comes back.

use crate::{
    CHILD_ARGUMENT,
    outline::{self, OutlineEntry},
    page::{PageSize, PageText, PixelSize},
    protocol::{Failure, Reply, Request, read_frame, write_frame},
};
use language::tr;
use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::Duration,
};

/// How long the child may work on one answer.
const PATIENCE: Duration = Duration::from_secs(20);
/// The memory that the child may use.
pub(crate) const MAX_MEMORY: usize = 2 * 1024 * 1024 * 1024;
const MAX_PAGES: usize = 100_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Failed(#[from] Failure),
    #[error("{}", tr!("reading this file took too long"))]
    TooSlow,
    #[error("{}", tr!("the reader of this file stopped"))]
    Stopped,
    #[error("{}", tr!("the reader of this file gave an answer that makes no sense"))]
    Nonsense,
    #[error("{}", tr!("the reader of PDF files cannot start: {error}", error = .0))]
    Start(io::Error),
}

impl Error {
    /// Whether the child is gone, so that only a new [`Reader`] helps.
    pub fn is_final(&self) -> bool {
        !matches!(self, Self::Failed(Failure::Page | Failure::Outline))
    }
}

/// How the child starts.
#[derive(Clone, Debug)]
pub enum Launch {
    Program {
        path: PathBuf,
        arguments: Vec<OsString>,
        patience: Duration,
        /// In bytes. It comes after the arguments.
        max_memory: usize,
    },
    /// On a thread of this process, for tests whose program cannot be the child.
    #[cfg(feature = "test-support")]
    Thread {
        /// A page that ends the reader as a crash does when it is drawn.
        dies_on: Option<usize>,
    },
}

impl Launch {
    /// Runs this program again with [`CHILD_ARGUMENT`].
    pub fn this_app() -> io::Result<Self> {
        Ok(Self::program(env::current_exe()?, [CHILD_ARGUMENT.into()]))
    }

    pub fn program(path: PathBuf, arguments: impl Into<Vec<OsString>>) -> Self {
        Self::Program {
            path,
            arguments: arguments.into(),
            patience: PATIENCE,
            max_memory: MAX_MEMORY,
        }
    }
}

/// The picture of a page, with blue, green, red and alpha for each pixel.
pub struct Drawing {
    pub size: PixelSize,
    pub pixels: Vec<u8>,
}

struct Question {
    request: Request,
    body: Vec<u8>,
    max_answer: usize,
}

type Answer = io::Result<(Reply, Vec<u8>)>;

/// One open file and the child that reads it. Its calls wait for the child, so they belong on a
/// thread in the background. The child ends together with it.
pub struct Reader {
    child: Option<Child>,
    questions: Sender<Question>,
    answers: Receiver<Answer>,
    patience: Duration,
    pages: Vec<PageSize>,
}

impl Reader {
    pub fn open(launch: &Launch, file: Vec<u8>, password: &str) -> Result<Self, Error> {
        let mut reader = Self::start(launch).map_err(Error::Start)?;
        let open = Request::Open {
            password: password.to_owned(),
        };
        let (reply, _) = reader.ask(open, file, 0)?;
        let Reply::Opened { pages } = reply else {
            return Err(Error::Nonsense);
        };
        if pages.is_empty() || pages.len() > MAX_PAGES {
            return Err(Error::Nonsense);
        }
        reader.pages = pages.into_iter().map(PageSize::sane).collect();
        Ok(reader)
    }

    fn start(launch: &Launch) -> io::Result<Self> {
        match launch {
            Launch::Program {
                path,
                arguments,
                patience,
                max_memory,
            } => {
                let mut child = Command::new(path)
                    .args(arguments)
                    .arg(max_memory.to_string())
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()?;
                let pipes = child.stdin.take().zip(child.stdout.take());
                let (input, output) = pipes.ok_or(io::ErrorKind::BrokenPipe)?;
                Ok(Self::connect(Some(child), input, output, *patience))
            }
            #[cfg(feature = "test-support")]
            Launch::Thread { dies_on } => {
                use crate::fonts::Fonts;
                let (mut asked, ask) = io::pipe()?;
                let (answer, answered) = io::pipe()?;
                let (passed, mut pass) = io::pipe()?;
                let dies_on = *dies_on;
                thread::spawn(move || {
                    while let Ok((request, body)) = read_frame::<Request>(&mut asked, usize::MAX) {
                        let dies =
                            matches!(request, Request::Draw { page, .. } if Some(page) == dies_on);
                        if dies || write_frame(&mut pass, &request, &body).is_err() {
                            return;
                        }
                    }
                });
                thread::spawn(move || {
                    crate::child::serve(passed, answered, Ok(Fonts::open()), || {})
                });
                Ok(Self::connect(None, ask, answer, PATIENCE))
            }
        }
    }

    fn connect(
        child: Option<Child>,
        mut input: impl Write + Send + 'static,
        mut output: impl Read + Send + 'static,
        patience: Duration,
    ) -> Self {
        let (questions, asked) = channel::<Question>();
        let (answered, answers) = channel::<Answer>();
        thread::spawn(move || {
            while let Ok(question) = asked.recv() {
                let answer = write_frame(&mut input, &question.request, &question.body);
                let answer = answer.and_then(|()| read_frame(&mut output, question.max_answer));
                let is_over = answer.is_err();
                if answered.send(answer).is_err() || is_over {
                    return;
                }
            }
        });
        Self {
            child,
            questions,
            answers,
            patience,
            pages: Vec::new(),
        }
    }

    /// After an error that [is final](Error::is_final) every call fails.
    fn ask(
        &mut self,
        request: Request,
        body: Vec<u8>,
        max_answer: usize,
    ) -> Result<(Reply, Vec<u8>), Error> {
        let question = Question {
            request,
            body,
            max_answer,
        };
        self.questions.send(question).map_err(|_| Error::Stopped)?;
        let error = match self.answers.recv_timeout(self.patience) {
            Ok(Ok((Reply::Failed(failure), _))) => return Err(failure.into()),
            Ok(Ok(answer)) => return Ok(answer),
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => Error::Nonsense,
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => Error::Stopped,
            Err(RecvTimeoutError::Timeout) => Error::TooSlow,
        };
        self.stop();
        Err(error)
    }

    fn stop(&mut self) {
        self.questions = channel().0;
        if let Some(mut child) = self.child.take()
            && let Err(error) = child.kill().and_then(|()| child.wait())
        {
            log::warn!("the reader of a PDF file did not end: {error}");
        }
    }

    /// The sizes of all pages.
    pub fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    /// `size` comes from [`PageSize::pixels`].
    pub fn draw(&mut self, page: usize, size: PixelSize) -> Result<Drawing, Error> {
        let length = size.byte_len();
        match self.ask(Request::Draw { page, size }, Vec::new(), length)? {
            (Reply::Drawn { size: drawn }, pixels) if drawn == size && pixels.len() == length => {
                Ok(Drawing { size, pixels })
            }
            _ => Err(Error::Nonsense),
        }
    }

    pub fn text(&mut self, page: usize) -> Result<PageText, Error> {
        match self.ask(Request::Text { page }, Vec::new(), 0)? {
            (Reply::Text(text), _) if text.is_valid(self.pages.len()) => Ok(text),
            _ => Err(Error::Nonsense),
        }
    }

    /// The table of contents that the file brings along, or nothing.
    pub fn outline(&mut self) -> Result<Vec<OutlineEntry>, Error> {
        match self.ask(Request::Outline, Vec::new(), 0)? {
            (Reply::Outline(entries), _) if outline::is_valid(&entries, self.pages.len()) => {
                Ok(entries)
            }
            _ => Err(Error::Nonsense),
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop();
    }
}
