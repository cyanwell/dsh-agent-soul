//! Standalone offline reader, identical to the desktop kernel's --echo-decision mode.
#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    echo_decision::review_stream(std::io::stdin().lock(), std::io::stdout().lock())
}
