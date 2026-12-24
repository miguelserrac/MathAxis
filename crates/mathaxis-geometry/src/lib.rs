//! Muestreo de curvas, mallado, curvas de nivel y exportación de mallas.
//! No depende de la interfaz ni de la GPU.

pub mod curve;
pub mod extent;
pub mod field;
pub mod figure;
pub mod implicit2;
pub mod mesh;
pub mod net;
pub mod pick;
pub mod scene;
pub mod sheet;
pub mod surface;
pub mod ticks;
pub mod write;

pub use mesh::Mesh;
