//! Integrarea cu desktopul: tot ce se poate decide fără Tauri.
//!
//! Aici e doar logică pură (ușor de testat): ce combinații de taste acceptăm,
//! ce înseamnă un link `natrix://`, ce arată tray-ul și overlay-ul, când merită
//! o notificare. Legarea de sistem (pluginurile Tauri) e în `src-tauri`.

pub mod badge;
pub mod journal;
pub mod link;
pub mod notice;
pub mod overlay;
pub mod shortcuts;
pub mod view;
