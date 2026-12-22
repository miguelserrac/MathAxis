//! Puente stdio de MathAxis.

fn main() {
    if std::env::args().any(|a| a == "--version") {
        println!("mathaxis-mcp {}", env!("CARGO_PKG_VERSION"));
    }
}
