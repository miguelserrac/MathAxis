//! Servidor MCP de MathAxis y estado compartido con la ventana.

pub mod config;
pub mod hub;

pub use config::McpConfig;
pub use hub::{Hub, LogEntry, ServerState};
