//! Núcleo de MathAxis: expresiones, álgebra simbólica, documento y proyectos.
//! No depende de la interfaz ni de la GPU.

pub mod build;
pub mod calculus;
pub mod colormap;
pub mod complex;
pub mod data;
pub mod document;
pub mod drag;
pub mod examples;
pub mod expr;
pub mod gauss;
pub mod geo;
pub mod integrate;
pub mod interval;
pub mod latex;
pub mod lexer;
pub mod limit;
pub mod matrix;
pub mod model;
pub mod num;
pub mod parser;
pub mod poly;
pub mod presets;
pub mod print;
pub mod program;
pub mod project;
pub mod rational;
pub mod scalar;
pub mod series;
pub mod simplify;
pub mod solve;
pub mod steps;
pub mod strings;
pub mod table;
pub mod trig;
pub mod zeros;

pub use document::{Command, Document, Session};
pub use expr::Expr;
pub use geo::Geo;
pub use model::{Calc, Kind, Model};
pub use program::Program;
pub use strings::{Lang, Msg, S};
