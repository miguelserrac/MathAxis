//! Servidor MCP de MathAxis y estado compartido con la ventana.

pub mod config;
pub mod host;
pub mod hub;
pub mod paths;
pub mod server;
pub mod tools;

pub use config::McpConfig;
pub use host::Host;
pub use hub::{Hub, LogEntry, Request, ServerState};
pub use server::McpServer;
