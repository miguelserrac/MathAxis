//! Lo que las herramientas necesitan de la aplicación: dibujar y exportar.

use mathaxis_core::{document::View, table::Table, Document, Lang, Model};
use mathaxis_numeric::{answer::Answer, Control};
use std::path::{Path, PathBuf};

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
    ThreeMf,
    Glb,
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
    pub objects: usize,
    pub triangles: usize,
    /// Dimensiones en milímetros.
    pub size: [f64; 3],
    pub watertight: bool,
    /// Región a la que se ha limitado una superficie infinita.
    pub region: Option<[[f64; 2]; 3]>,
}

/// Lo que se mueve en una animación.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// Giro de la cámara, en grados.
    Turn(f64),
    Sweep {
        name: String,
        from: f64,
        to: f64,
        back: bool,
    },
    /// Sistemas dinámicos y EDP; sin límites, de principio a fin.
    Run {
        system: Option<String>,
        from: Option<f64>,
        to: Option<f64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Film {
    Gif,
    Apng,
    /// Un PNG por fotograma.
    Frames,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Movie {
    pub motion: Motion,
    pub seconds: f64,
    pub fps: u32,
    pub film: Film,
}

/// Archivo que la aplicación escribe por su cuenta, poco a poco.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportRequest {
    Image(Shot),
    /// Vista 2D en vectores.
    Svg(Shot),
    Movie(Shot, Movie),
    Report {
        title: String,
        lang: Lang,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportFile {
    /// Archivo escrito, o el primero de una secuencia.
    pub path: PathBuf,
    pub bytes: u64,
    pub pixels: Option<[u32; 2]>,
    pub frames: Option<u32>,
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
    /// Escribe un archivo con una imagen, una animación o el informe.
    fn export(
        &self,
        doc: &Document,
        r: &ExportRequest,
        path: &Path,
        ctl: &Control,
    ) -> Result<ExportFile, String>;
    /// Vista que encuadra todo lo visible, o solo las filas `rows`.
    fn fit(&self, doc: &Document, rows: Option<&[usize]>) -> Option<View>;
    /// Malla de una fila o, con `None`, de todas las visibles.
    fn mesh(
        &self,
        doc: &Document,
        row: Option<usize>,
        r: &MeshRequest,
        ctl: &Control,
    ) -> Result<MeshFile, String>;
    fn table(&self, doc: &Document, r: &TableRequest, ctl: &Control) -> Result<Table, String>;
    /// Fila en LaTeX y, si se da, su resultado línea a línea.
    fn latex(&self, m: &Model, input: &str, result: Option<&Answer>) -> (String, Vec<String>);
}
