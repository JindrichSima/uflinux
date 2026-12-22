//! Reusable Settings controls for the desktop and full Settings applications.
//! Only the standalone application includes full Settings pages and search.
#[path = "../../shared/app.rs"]
pub mod app;
#[path = "../../shared/append.rs"]
mod append;
#[path = "../../shared/auth.rs"]
mod auth;
#[path = "../../shared/metrics.rs"]
mod metrics;
#[path = "../../shared/pages/mod.rs"]
mod pages;
#[path = "../../shared/popup.rs"]
mod popup;
#[path = "../../shared/widgets.rs"]
mod widgets;

#[cfg(test)]
mod quick_tests;
