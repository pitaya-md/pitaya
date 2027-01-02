use std::path::Path;

use agent_setup::Plan;
use gpui::{
    App, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, relative,
};
use history_ui::change_row;
use language::tr;
use text_changes::Changes;
use ui::{Label, LabelSize, ThemeContext, ThemeFont, Tone, rems_from_px};

/// What would change outside the vault, word for word. Nothing when nothing would.
pub(crate) fn plan_view(plan: &Plan, home: &Path, cx: &App) -> Option<Div> {
    let (place, removed, added) = match plan {
        Plan::Nothing => return None,
        Plan::Edit(edit) => (
            shown_path(&edit.path, home),
            lines(&edit.removed),
            lines(&edit.added),
        ),
        Plan::Run(commands) => {
            let commands: String = commands
                .iter()
                .map(|command| lines(&command.text()))
                .collect();
            return Some(
                code(tr!("Runs this for you").to_string(), cx)
                    .child(text(commands.trim_end().to_owned(), cx)),
            );
        }
        Plan::Together(steps) => {
            let views = steps.iter().filter_map(|step| plan_view(step, home, cx));
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .children(views),
            );
        }
        Plan::Remove(path) => {
            return Some(
                code(shown_path(path, home), cx)
                    .child(text(tr!("Remove this file.").to_string(), cx)),
            );
        }
    };
    let rows = Changes::between(&removed, &added).rows;
    let rows = rows.iter().map(|row| change_row(row, cx));
    Some(code(place, cx).child(div().children(rows)))
}

/// Text to copy or to read, which may be long.
pub(crate) fn text(text: String, cx: &App) -> Div {
    div()
        .theme_font(&cx.theme().fonts.mono)
        .text_size(rems_from_px(12.))
        .line_height(relative(1.5))
        .child(text)
}

fn code(heading: String, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(8.))
        .p(rems_from_px(12.))
        .rounded(cx.theme().metrics.radius)
        .bg(cx.theme().colors.fill_quiet)
        .child(
            Label::new(heading)
                .size(LabelSize::Small)
                .tone(Tone::Secondary),
        )
}

/// Keeps what is long inside the dialog.
pub(crate) fn scrolled(content: Div) -> Div {
    div().child(
        div()
            .id("agents.code")
            .max_h(rems_from_px(260.))
            .overflow_y_scroll()
            .child(content),
    )
}

fn lines(text: &str) -> String {
    match text.is_empty() || text.ends_with('\n') {
        true => text.to_owned(),
        false => format!("{text}\n"),
    }
}

fn shown_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}
