//! Editor de fórmulas: árbol de edición, teclas, maquetación y control de egui.

pub mod edit;
pub mod latex;
pub mod layout;
pub mod metrics;
pub mod tree;
pub mod widget;

pub use edit::{Editor, Key};
pub use layout::{layout, Layout};
pub use tree::{parse, to_text, Cursor, Node, Seq};
