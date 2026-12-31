//! What the app runs with a hidden argument, as a program of its own for the tests of this crate.

fn main() {
    pdf::run_as_child(std::env::args_os().nth(1));
}
