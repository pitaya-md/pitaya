//! The side of the child: it reads one file and answers questions about it until the pipe closes.

use crate::{
    draw::Drawer,
    fonts::Fonts,
    links::Destinations,
    memory::Memory,
    outline,
    page::PageSize,
    protocol::{Failure, Reply, Request, read_frame, write_frame},
    reader::MAX_MEMORY,
    text,
};
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, page::Page};
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    process,
    sync::mpsc::{Receiver, channel},
    thread,
    time::Duration,
};

const MEMORY_CHECK: Duration = Duration::from_millis(50);

type Asked = (Request, Vec<u8>);

/// Reads the file that comes through the standard input until that closes. The app calls it before
/// anything else when it was started with [`CHILD_ARGUMENT`](crate::CHILD_ARGUMENT). The argument
/// after that one says how many bytes of memory the child may use before it ends itself.
pub fn run_as_child(max_memory: Option<OsString>) {
    let max_memory = max_memory.and_then(|bytes| bytes.to_str()?.parse::<usize>().ok());
    let max_memory = max_memory.unwrap_or(MAX_MEMORY);
    let fonts = shut_in().map(|(fonts, memory)| {
        thread::spawn(move || {
            loop {
                if memory.used().is_none_or(|used| used > max_memory) {
                    process::exit(3);
                }
                thread::sleep(MEMORY_CHECK);
            }
        });
        fonts
    });
    let fonts = fonts.map_err(|_| Failure::Unprotected);
    // Nobody waits for a page any more when the app is gone, so even one that is half drawn ends.
    if serve(io::stdin(), io::stdout(), fonts, || process::exit(0)).is_err() {
        process::exit(1);
    }
}

/// Opens what reading needs, and then keeps this process from everything else.
fn shut_in() -> io::Result<(Fonts, Memory)> {
    let needed = (Fonts::open(), Memory::open()?);
    sandbox::enter()?;
    Ok(needed)
}

/// Without fonts it reads nothing and answers why. `on_close` runs when the input ends, while the
/// last question may still be worked on.
pub(crate) fn serve(
    mut input: impl Read + Send + 'static,
    mut output: impl Write,
    fonts: Result<Fonts, Failure>,
    on_close: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let (sender, asked) = channel::<Asked>();
    thread::spawn(move || {
        while let Ok(frame) = read_frame(&mut input, usize::MAX) {
            if sender.send(frame).is_err() {
                return;
            }
        }
        drop(sender);
        on_close();
    });
    let Ok((Request::Open { password }, file)) = asked.recv() else {
        return Ok(());
    };
    let fonts = match fonts {
        Ok(fonts) => fonts,
        Err(failure) => return write_frame(&mut output, &Reply::Failed(failure), &[]),
    };
    let opened = catch_unwind(|| Pdf::new_with_password(file, &password));
    let failure = match opened {
        Ok(Ok(pdf)) => return answer(&pdf, &fonts, &asked, &mut output),
        Ok(Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected))) => {
            Failure::NeedsPassword
        }
        Ok(Err(LoadPdfError::Decryption(_))) => Failure::UnknownEncryption,
        Ok(Err(LoadPdfError::Invalid)) | Err(_) => Failure::Damaged,
    };
    write_frame(&mut output, &Reply::Failed(failure), &[])
}

fn answer(
    pdf: &Pdf,
    fonts: &Fonts,
    asked: &Receiver<Asked>,
    output: &mut impl Write,
) -> io::Result<()> {
    let pages: &[Page] = pdf.pages();
    let sizes = pages.iter().map(|page| {
        let (width, height) = page.render_dimensions();
        PageSize { width, height }.sane()
    });
    let sizes = sizes.collect::<Vec<_>>();
    if sizes.is_empty() {
        return write_frame(output, &Reply::Failed(Failure::Damaged), &[]);
    }
    write_frame(output, &Reply::Opened { pages: sizes }, &[])?;
    let mut drawer = Drawer::new(fonts);
    let destinations = Destinations::new(pdf);
    while let Ok((request, _)) = asked.recv() {
        let failure = match request {
            Request::Outline => Failure::Outline,
            Request::Open { .. } | Request::Draw { .. } | Request::Text { .. } => Failure::Page,
        };
        let done = catch_unwind(AssertUnwindSafe(|| match request {
            Request::Open { .. } => None,
            Request::Draw { page, size } => {
                let picture = drawer.draw(pages.get(page)?, size);
                Some((Reply::Drawn { size }, picture))
            }
            Request::Text { page } => {
                let text = text::read(pages.get(page)?, &drawer, &destinations);
                Some((Reply::Text(text), Vec::new()))
            }
            Request::Outline => {
                let entries = outline::read(&destinations);
                Some((Reply::Outline(entries), Vec::new()))
            }
        }));
        if done.is_err() {
            drawer = Drawer::new(fonts);
        }
        let failed = (Reply::Failed(failure), Vec::new());
        let (reply, body) = done.ok().flatten().unwrap_or(failed);
        write_frame(output, &reply, &body)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_stays_closed_when_the_system_cannot_protect_it() {
        let open = Request::Open {
            password: String::new(),
        };
        let (mut question, mut answer) = (Vec::new(), Vec::new());
        write_frame(&mut question, &open, b"%PDF-1.7").unwrap();
        let question = io::Cursor::new(question);
        serve(question, &mut answer, Err(Failure::Unprotected), || {}).unwrap();
        let (reply, _) = read_frame::<Reply>(&mut answer.as_slice(), 0).unwrap();
        assert!(matches!(reply, Reply::Failed(Failure::Unprotected)));
    }
}
