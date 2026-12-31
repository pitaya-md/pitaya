//! Time of one part of an answer that grows in a panel, with a list and a table.
//!
//! `cargo bench -p markdown_ui --bench reading_text [-- LETTERS]`
//!
//! A part counts until the frame with it is complete, and the one after it, which has the right height.

use gpui::{AppContext, HeadlessAppContext, px, size};
use markdown_ui::ReadingText;
use std::{
    error::Error,
    time::{Duration, Instant},
};

const ANSWER: &str = "## Monday\n\nThe **brain** chooses what to keep, and [does](https://example.org) \
so in `deep` sleep.\n\n- An item with *emphasis*\n- Another one that is long enough for two lines\n\n\
| Night | Hours | Kept |\n| --- | --- | --- |\n| First | 8 | Most of it |\n| Second | 4 | Little |\n\n";
const PART: usize = 24;

fn main() -> Result<(), Box<dyn Error>> {
    let letters = std::env::args()
        .skip(1)
        .find_map(|count| count.parse().ok());
    let answer = ANSWER.repeat(letters.unwrap_or(10_000) / ANSWER.len());
    let mut cx = HeadlessAppContext::new(gpui_platform::current_platform(true).text_system());
    cx.allow_parking();
    let window = cx.open_window(size(px(320.), px(800.)), |window, cx| {
        ui::init(cx);
        cx.new(|cx| ReadingText::for_interface("".into(), window, cx))
    })?;
    cx.run_until_parked();
    let mut times = Vec::new();
    for end in (PART..answer.len()).step_by(PART) {
        let begun = Instant::now();
        window.update(&mut cx, |reading, _, cx| {
            reading.set_text(answer[..end].to_owned().into(), cx);
        })?;
        for _ in 0..2 {
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        }
        cx.run_until_parked();
        times.push(begun.elapsed());
    }
    println!("{:16} {:>8} {:>8}", "times in ms", "median", "most");
    let quarter = times.len().div_ceil(4);
    for (index, times) in times.chunks_mut(quarter).enumerate() {
        times.sort_unstable();
        let ms = |time: Duration| time.as_secs_f64() * 1000.;
        let (middle, last) = (times[times.len() / 2], times[times.len() - 1]);
        let name = format!("quarter {}", index + 1);
        println!("{name:16} {:>8.2} {:>8.2}", ms(middle), ms(last));
    }
    Ok(())
}
