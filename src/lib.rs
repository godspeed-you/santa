//! Santa — minimal universal package repository manager.
//!
//! One binary. Multiple package formats. Zero external runtime dependencies.

pub mod api;
pub mod backend;
pub mod backup;
pub mod catalog;
pub mod cli;
pub mod client;
pub mod config;
pub mod conn;
pub mod error;
pub mod faults;
pub mod fsutil;
pub mod http;
pub mod limits;
pub mod log;
pub mod manager;
pub mod openpgp;
pub mod serve;
pub mod tls;
pub mod util;
