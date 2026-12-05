//! Persistent index tables and their coordinated lifecycle.
mod directories;
mod entities;
mod files;
mod fragments;
pub(crate) mod graph;
pub(crate) mod health;
pub(crate) mod manifest;
mod path;
pub(crate) mod read_session;
mod record;
mod store;

pub(crate) use self::store::load_schema;
pub(crate) mod types;
pub(crate) mod zvec;

pub(crate) use store::IndexStore;
