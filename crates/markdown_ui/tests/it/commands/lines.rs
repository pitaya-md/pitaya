use super::run;
use markdown_ui::commands::{toggle_heading, toggle_task_done};
use pretty_assertions::assert_eq;

#[test]
fn lines_become_headings_and_text_again() {
    let toggle = |level, marked: &str| {
        run(
            |note, selections| toggle_heading(note, selections, level),
            marked,
        )
    };
    for (level, before, after) in [
        (1, "a‸b", "# a‸b"),
        (1, "# a‸b", "a‸b"),
        (2, "# a‸", "## a‸"),
        (2, "## a‸ ##", "a‸"),
        (3, "a\nb‸\nc", "a\n### b‸\nc"),
        (1, "‹a\n\nb‸", "# ‹a\n\n# b‸"),
        (1, "‹# a\nb‸", "# ‹a\n# b‸"),
        (1, "‸", "# ‸"),
        (1, "# ‸", "‸"),
        (2, "a‸\n===", "## a‸"),
        (1, "a‸\n===", "a‸"),
        (1, "- a‸", "- # a‸"),
        (1, "> a‸", "> # a‸"),
        (1, "- [ ] a‸", "- [ ] a‸"),
        (1, "```\na‸\n```", "```\na‸\n```"),
        (1, "---\na: b‸\n---\n", "---\na: b‸\n---\n"),
        (1, "a‸\r\nb", "# a‸\r\nb"),
    ] {
        let plain = |marked: &str| marked.replace(['‹', '‸'], "");
        let result = toggle(level, before);
        if before == "‹# a\nb‸" {
            assert_eq!(plain(&result), plain(after), "for {before:?}");
        } else {
            assert_eq!(result, after, "for {before:?}");
        }
    }
}

#[test]
fn tasks_are_checked_and_opened() {
    let today = markdown::Date::new(2026, 10, 11);
    for (before, after) in [
        ("- [ ] a‸ b", "- [x] a‸ b ✅ 2026-10-11"),
        ("- [x] a‸ b ✅ 2026-10-02", "- [ ] a‸ b"),
        ("‹- [ ] a\n- [x] b‸", "‹- [x] a ✅ 2026-10-11\n- [x] b‸"),
        (
            "- [ ] a‸ b 📅 2026-10-05 🔁 every week",
            "- [ ] a‸ b 📅 2026-10-12 🔁 every week",
        ),
        ("‹- [x] a\n- [x] b\n- c‸", "‹- [ ] a\n- [ ] b\n- c‸"),
        ("- a‸", "- [ ] a‸"),
        ("a‸", "- [ ] a‸"),
        ("> - [ ] a‸", "> - [x] a ✅ 2026-10-11‸"),
    ] {
        let done = run(|note, at| toggle_task_done(note, at, today), before);
        assert_eq!(done, after, "for {before:?}");
    }
}
