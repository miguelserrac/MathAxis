//! Cálculo numérico de MathAxis: integrales, raíces, álgebra lineal y
//! sistemas dinámicos.

pub mod answer;
pub mod chart;
pub mod control;
pub mod exact;
pub mod fit;
pub mod linalg;
pub mod maps;
pub mod nonlinear;
pub mod ode;
pub mod phase;
pub mod quad;
pub mod radau;
pub mod roots;
pub mod series;
pub mod system;

pub use control::Control;
