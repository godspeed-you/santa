//! Santa — minimal universal package repository manager.
//!
//! One binary. Multiple package formats. Zero external runtime dependencies.

pub mod backend;
pub mod backup;
pub mod catalog;
pub mod config;
pub mod error;
pub mod faults;
pub mod fsutil;
pub mod limits;
pub mod manager;
pub mod openpgp;
pub mod util;
