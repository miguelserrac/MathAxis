//! Dibujo de la escena 3D con wgpu y generación de WGSL.

pub mod camera;
pub mod capture;
pub mod field;
pub mod gpu;
pub mod post;
pub mod scene;
pub mod wgsl;

pub use camera::Eye;
pub use field::{Broken, Field, Fields};
pub use gpu::{Quality, Renderer};
pub use scene::{Item, Place, Scene, Shader, Shape};
