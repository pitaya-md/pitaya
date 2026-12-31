use formula::{Allowance, Display, FormulaError, draw};

#[test]
fn everyday_formulas_are_drawn_whole() {
    for source in [
        "x^2",
        r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
        r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
        r"f(x) = \begin{cases} x^2 & \text{se } x \ge 0 \\ -x & \text{caso contrário} \end{cases}",
        r"\begin{align} a &= b + c \\ d &= e \end{align}",
        r"\left( \begin{array}{c:c} \mathbb{R} & \mathcal{L} \\ \hdashline \hat{x} & \vec{v} \end{array} \right)",
        r"\newcommand{\norm}[1]{\lVert #1 \rVert} \norm{v} \xrightarrow{f} \boldsymbol{\alpha}",
        r"\ce{2H2 + O2 -> 2H2O}",
    ] {
        for display in [Display::Inline, Display::Block] {
            let formula = draw(source, display).unwrap_or_else(|error| panic!("{source}: {error}"));
            assert!(!formula.shapes.is_empty(), "{source}");
        }
    }
}

#[test]
fn hostile_formulas_end_soon_and_break_nothing() {
    let nested = |open: &str, close: &str| {
        let depth = 9_000 / (open.len() + close.len());
        format!("{}x{}", open.repeat(depth), close.repeat(depth))
    };
    for source in [
        nested("{", "}"),
        nested(r"\sqrt{", "}"),
        nested(r"\left(", r"\right)"),
        nested(r"\frac{1}{", "}"),
        nested("x^{", "}"),
        r"\def\a{\a\a}\a".to_owned(),
        r"\def\a{\text\a\a}\a".to_owned(),
        r"\rule{999999999em}{1em}".to_owned(),
        r"\includegraphics{file:///etc/passwd}".to_owned(),
        "x+".repeat(100_000),
        r"\frac{1".to_owned(),
    ] {
        let start: String = source.chars().take(30).collect();
        assert!(draw(&source, Display::Block).is_err(), "{start}");
    }
    assert_eq!(draw("{}", Display::Inline), Err(FormulaError::Empty));
}

/// Rows of dashes, over a cell that is `width` ems wide.
fn dashes(rows: usize, width: usize) -> String {
    let rows = r"\hdashline\\".repeat(rows);
    format!(r"\begin{{array}}{{c}}\rule{{{width}em}}{{1em}}\\{rows}\end{{array}}")
}

#[test]
fn formulas_that_are_too_large_together_stop() {
    let allowance = Allowance::default();
    let source = dashes(2, 1_500);
    let drawn = (0..1_000).take_while(|_| allowance.draw(&source, Display::Block).is_ok());
    assert!((20..1_000).contains(&drawn.count()));
    let result = allowance.draw("x", Display::Inline);
    assert_eq!(result, Err(FormulaError::TooLarge));
}

#[test]
fn nested_formulas_need_little_room_on_the_stack_of_the_caller() {
    let nested = format!("{}x{}", r"\frac{1}{".repeat(30), "}".repeat(30));
    let caller = std::thread::Builder::new().stack_size(128 * 1024);
    let caller = caller.spawn(move || draw(&nested, Display::Block).is_ok());
    assert!(caller.unwrap().join().unwrap());
}
