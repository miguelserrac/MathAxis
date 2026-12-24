//! Preferencias del usuario, independientes del proyecto.

use mathaxis_core::Lang;
use mathaxis_mcp::config::config_dir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuChoice {
    #[default]
    High,
    Low,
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
