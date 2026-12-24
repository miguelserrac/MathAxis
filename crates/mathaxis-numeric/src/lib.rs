//! Cálculo numérico de MathAxis: integrales, raíces, álgebra lineal y
//! sistemas dinámicos.

pub mod answer;
pub mod basins;
pub mod chart;
pub mod control;
pub mod exact;
pub mod fit;
pub mod fractal;
pub mod linalg;
pub mod lyapunov;
pub mod maps;
pub mod nonlinear;
pub mod ode;
pub mod pde;
pub mod phase;
pub mod quad;
pub mod radau;
pub mod roots;
pub mod series;
pub mod system;

pub use control::Control;
