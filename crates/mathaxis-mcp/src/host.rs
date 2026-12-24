//! Lo que las herramientas necesitan de la aplicación: dibujar y exportar.

use mathaxis_core::{document::View, table::Table, Document, Model};
use mathaxis_numeric::{answer::Answer, Control};

/// Imagen pedida por un cliente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// Tamaño en puntos; `scale` lo multiplica en píxeles.
    pub size: [u32; 2],
    pub scale: f32,
    /// `None` usa el tema de la ventana.
    pub dark: Option<bool>,
    pub transparent: bool,
    /// Encuadra todo lo visible antes de dibujar, sin cambiar la vista.
    pub fit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshFormat {
    StlBinary,
    StlAscii,
    Obj,
}

/// Qué se hace con una superficie abierta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshSolid {
    Open,
    Thicken,
    Base,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshRequest {
    pub format: MeshFormat,
    /// Milímetros por unidad.
    pub scale: f64,
    /// Celdas por lado.
    pub cells: usize,
    pub solid: MeshSolid,
    /// Grosor de la lámina o de la base, en milímetros.
    pub thickness: f64,
    /// Parte que se exporta de una superficie infinita.
    pub region: Option<[[f64; 2]; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeshFile {
    pub bytes: Vec<u8>,
    pub triangles: usize,
    /// Dimensiones en milímetros.
    pub size: [f64; 3],
    pub watertight: bool,
    /// Región a la que se ha limitado una superficie infinita.
    pub region: Option<[[f64; 2]; 3]>,
}

/// Datos de una fila o de un sistema.
#[derive(Clone, Debug, PartialEq)]
pub struct TableRequest {
    /// Fila; `None` elige el único sistema dinámico.
    pub row: Option<usize>,
    pub from: f64,
    pub to: f64,
    pub rows: usize,
}

/// Aplicación que atiende las herramientas. Los errores van en inglés.
pub trait Host: Send + Sync + 'static {
    /// Dibuja el visor del documento y devuelve un PNG con su tamaño.
    fn capture(&self, doc: &Document, shot: &Shot) -> Result<(Vec<u8>, [u32; 2]), String>;
    /// Vista que encuadra todo lo visible, o solo las filas `rows`.
    fn fit(&self, doc: &Document, rows: Option<&[usize]>) -> Option<View>;
    fn mesh(
        &self,
        doc: &Document,
        row: usize,
        r: &MeshRequest,
        ctl: &Control,
    ) -> Result<MeshFile, String>;
    fn table(&self, doc: &Document, r: &TableRequest, ctl: &Control) -> Result<Table, String>;
    /// Fila en LaTeX y, si se da, su resultado línea a línea.
    fn latex(&self, m: &Model, input: &str, result: Option<&Answer>) -> (String, Vec<String>);
}
