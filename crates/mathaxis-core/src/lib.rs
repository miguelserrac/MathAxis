//! Núcleo de MathAxis: expresiones, álgebra simbólica, documento y proyectos.
//! No depende de la interfaz ni de la GPU.

pub mod calculus;
pub mod document;
pub mod examples;
pub mod expr;
pub mod interval;
pub mod lexer;
pub mod matrix;
pub mod model;
pub mod num;
pub mod parser;
pub mod poly;
pub mod presets;
pub mod print;
pub mod program;
pub mod project;
pub mod scalar;
pub mod simplify;
pub mod strings;
pub mod table;
pub mod zeros;

pub use document::{Command, Document, Session};
pub use expr::Expr;
pub use model::{Calc, Kind, Model};
pub use program::Program;
pub use strings::{Lang, Msg, S};
