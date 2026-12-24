//! Proyectos de ejemplo incrustados en el ejecutable.

use crate::{
    document::RowType,
    project,
    strings::{Lang, S},
    Document,
};

/// Apartado de la galería.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Graph,
    Visual,
    Geometry,
    Calculus,
    Algebra,
    Dynamics,
    Data,
}

impl Group {
    pub const ALL: [Group; 7] = [
        Group::Graph,
        Group::Visual,
        Group::Geometry,
        Group::Calculus,
        Group::Algebra,
        Group::Dynamics,
        Group::Data,
    ];

    pub fn name(self) -> S {
        match self {
            Group::Graph => S::TabGraph,
            Group::Visual => S::VisualGroup,
            Group::Geometry => S::TabGeometry,
            Group::Calculus => S::TabCalculus,
            Group::Algebra => S::TabAlgebra,
            Group::Dynamics => S::TabDynamics,
            Group::Data => S::TabData,
        }
    }
}

pub struct Example {
    /// Identificador estable, también para el servidor MCP.
    pub id: &'static str,
    pub name: S,
    pub group: Group,
    /// Qué enseña o qué se puede probar en él.
    pub note: S,
    json: &'static str,
}

impl Example {
    /// El proyecto, con su título y su nota en este idioma.
    pub fn document(&self, l: Lang) -> Document {
        // Las pruebas abren todos los ejemplos.
        let mut d = project::from_json(self.json).unwrap_or_default();
        d.title = self.name.text(l).into();
        let note = d.expressions.iter_mut().find(|r| r.kind == RowType::Note);
        if let Some(r) = note {
            r.input = self.note.text(l).into();
        }
        d
    }
}

pub fn find(id: &str) -> Option<&'static Example> {
    ALL.iter().find(|e| e.id == id)
}

macro_rules! examples {
    ($($id:literal $group:ident $name:ident $note:ident,)*) => {
        pub const ALL: &[Example] = &[$(Example {
            id: $id,
            name: S::$name,
            group: Group::$group,
            note: S::$note,
            json: include_str!(concat!("../examples/", $id, ".mathaxis")),
        },)*];
    };
}

examples! {
    "plano-tangente" Calculus ExTangent ExTangentNote,
    "silla-de-montar" Graph ExSaddle ExSaddleNote,
    "toro-parametrico" Graph ExTorus ExTorusNote,
    "helice" Graph ExHelix ExHelixNote,
    "esfera-y-giroide" Visual ExGyroid ExGyroidNote,
    "cardioide-polar" Graph ExCardioid ExCardioidNote,
    "familia-de-ondas" Graph ExFamily ExFamilyNote,
    "ondas-estacionarias" Graph ExStanding ExStandingNote,
    "coloreado-de-dominio" Graph ExDomain ExDomainNote,
    "conjunto-de-mandelbrot" Graph ExMandelbrot ExMandelbrotNote,
    "conjunto-de-julia" Graph ExJulia ExJuliaNote,
    "raices-y-fractal-de-newton" Graph ExNewtonFractal ExNewtonFractalNote,
    "mapa-de-curvatura" Visual ExCurvature ExCurvatureNote,
    "curva-de-viviani" Visual ExViviani ExVivianiNote,
    "secciones-de-un-toro" Visual ExSections ExSectionsNote,
    "recta-de-euler" Geometry ExEuler ExEulerNote,
    "elipse-como-lugar" Geometry ExEllipse ExEllipseNote,
    "solidos-platonicos" Geometry ExPlatonic ExPlatonicNote,
    "solido-de-revolucion" Calculus ExRevolution ExRevolutionNote,
    "sumas-de-riemann" Calculus ExRiemann ExRiemannNote,
    "taylor-y-fourier" Calculus ExSeries ExSeriesNote,
    "metodo-de-newton" Calculus ExNewton ExNewtonNote,
    "puntos-criticos" Calculus ExCritical ExCriticalNote,
    "triedro-de-frenet" Calculus ExFrenet ExFrenetNote,
    "campo-vectorial" Calculus ExField ExFieldNote,
    "flujo-por-una-esfera" Calculus ExFlux ExFluxNote,
    "transformacion-lineal" Algebra ExTransform ExTransformNote,
    "sistema-de-tres-planos" Algebra ExPlanes ExPlanesNote,
    "gram-schmidt" Algebra ExGram ExGramNote,
    "atractor-de-lorenz" Dynamics ExLorenz ExLorenzNote,
    "pendulo-doble" Dynamics ExPendulum ExPendulumNote,
    "depredador-presa" Dynamics ExPredator ExPredatorNote,
    "bifurcacion-logistica" Dynamics ExLogistic ExLogisticNote,
    "telarana-logistica" Dynamics ExCobweb ExCobwebNote,
    "cuencas-de-atraccion" Dynamics ExBasins ExBasinsNote,
    "seccion-de-poincare" Dynamics ExPoincare ExPoincareNote,
    "ecuacion-del-calor" Dynamics ExHeat ExHeatNote,
    "membrana-vibrante" Dynamics ExMembrane ExMembraneNote,
    "ajuste-de-un-modelo" Data ExFit ExFitNote,
    "nube-y-plano" Data ExCloud ExCloudNote,
    "muestra-aleatoria" Data ExSample ExSampleNote,
    "distribucion-normal" Data ExNormal ExNormalNote,
}
