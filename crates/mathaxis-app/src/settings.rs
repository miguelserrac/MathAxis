//! Preferencias del usuario, independientes del proyecto.

use mathaxis_core::Lang;
use mathaxis_mcp::config::config_dir;
use mathaxis_render::Quality;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuChoice {
    #[default]
    High,
    Low,
}

/// Detalle con el que se dibujan el espacio y las imágenes del plano.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    Low,
    #[default]
    Medium,
    High,
}

impl Detail {
    /// Ajusta lo que se dibuja por fotograma. En la calidad normal no cambia
    /// nada; en la alta, el límite de instrucciones sigue por debajo de lo que
    /// haría reiniciar el controlador.
    pub fn apply(self, q: Quality) -> Quality {
        match self {
            Detail::Low => Quality {
                scale: q.scale * 0.7,
                budget: q.budget * 0.4,
                cells: q.cells / 2,
                fine: false,
                layers: q.layers / 2,
            },
            Detail::Medium => q,
            Detail::High => Quality {
                budget: q.budget * 1.6,
                cells: q.cells * 3 / 2,
                ..q
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub dark: bool,
    pub scale: f32,
    /// Tarjeta gráfica preferida; se aplica al reiniciar.
    pub gpu: GpuChoice,
    pub rows: bool,
    pub inspector: bool,
    pub bottom: bool,
    pub ribbon: bool,
    /// Guarda una copia de recuperación cada pocos segundos.
    pub autosave: bool,
    /// Los puntos que se arrastran se pegan a la rejilla y a los objetos.
    pub snap: bool,
    pub recent: Vec<PathBuf>,
    /// Pantalla de inicio al arrancar sin proyecto.
    pub welcome: bool,
    /// Cifras de los resultados aproximados.
    pub digits: usize,
    /// Los valores exactos con decimales finitos se escriben así.
    pub decimals: bool,
    pub detail: Detail,
    /// Colores de las filas que se distinguen con cualquier daltonismo.
    pub accessible: bool,
    pub contrast: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: Lang::Es,
            dark: true,
            scale: 1.0,
            gpu: GpuChoice::High,
            rows: true,
            inspector: true,
            bottom: false,
            ribbon: true,
            autosave: true,
            snap: true,
            recent: Vec::new(),
            welcome: true,
            digits: 7,
            decimals: false,
            detail: Detail::Medium,
            accessible: false,
            contrast: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let s: Self = std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            scale: if s.scale.is_finite() {
                s.scale.clamp(0.7, 2.0)
            } else {
                1.0
            },
            digits: s.digits.clamp(3, 15),
            ..s
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        std::fs::write(Self::path(), serde_json::to_vec_pretty(self)?)
    }

    pub fn remember(&mut self, p: &Path) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.to_owned());
        self.recent.truncate(8);
    }
}
