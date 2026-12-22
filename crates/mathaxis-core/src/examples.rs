//! Proyectos de ejemplo incrustados en el ejecutable.

use crate::{project, strings::S, Document};

pub struct Example {
    /// Identificador estable, también para el servidor MCP.
    pub id: &'static str,
    pub name: S,
    json: &'static str,
}

impl Example {
    pub fn document(&self) -> Document {
        // Las pruebas abren todos los ejemplos.
        project::from_json(self.json).unwrap_or_default()
    }
}

pub fn find(id: &str) -> Option<&'static Example> {
    ALL.iter().find(|e| e.id == id)
}

macro_rules! examples {
    ($($id:literal $name:ident,)*) => {
        pub const ALL: &[Example] = &[$(Example {
            id: $id,
            name: S::$name,
            json: include_str!(concat!("../examples/", $id, ".mathaxis")),
        },)*];
    };
}

examples! {
    "plano-tangente" ExTangent,
    "silla-de-montar" ExSaddle,
    "toro-parametrico" ExTorus,
    "helice" ExHelix,
    "esfera-y-giroide" ExGyroid,
    "cardioide-polar" ExCardioid,
    "solido-de-revolucion" ExRevolution,
    "campo-vectorial" ExField,
    "transformacion-lineal" ExTransform,
    "atractor-de-lorenz" ExLorenz,
    "pendulo-doble" ExPendulum,
    "depredador-presa" ExPredator,
    "bifurcacion-logistica" ExLogistic,
}
