//! Fault injection points for tests (S-061, S-112).
//!
//! Compiled to no-ops unless the `fault-injection` feature is enabled (or in
//! unit tests). With the feature, `SANTA_FAULT=<point>` makes that point fail
//! with an error, and `SANTA_FAULT_MODE=abort` makes the process abort there
//! to simulate a crash. Release builds do not enable the feature.

use crate::error::Result;

/// Checks a fault point. `local` is an optional per-instance fault (used by
/// in-process tests so parallel tests do not interfere).
#[cfg(any(test, feature = "fault-injection"))]
pub fn point_with(local: Option<&str>, name: &str) -> Result<()> {
    let env = std::env::var("SANTA_FAULT").ok();
    let active = local.map(str::to_string).or(env);
    if active.as_deref() == Some(name) {
        if std::env::var("SANTA_FAULT_MODE").as_deref() == Ok("abort") {
            eprintln!("santa: injected crash at {name}");
            std::process::abort();
        }
        return Err(crate::error::Error::new(
            crate::error::Kind::Storage,
            "injected_fault",
            format!("injected fault at {name}"),
        ));
    }
    Ok(())
}

#[cfg(not(any(test, feature = "fault-injection")))]
#[inline(always)]
pub fn point_with(_local: Option<&str>, _name: &str) -> Result<()> {
    Ok(())
}

/// Counted fault (`SANTA_FAULT=<name>:<n>`): the number of times the caller
/// should inject its failure, or `None` when the fault is not active.
#[cfg(any(test, feature = "fault-injection"))]
pub fn count(name: &str) -> Option<usize> {
    let v = std::env::var("SANTA_FAULT").ok()?;
    let (n, k) = v.split_once(':')?;
    if n != name {
        return None;
    }
    k.parse().ok()
}

#[cfg(not(any(test, feature = "fault-injection")))]
#[inline(always)]
pub fn count(_name: &str) -> Option<usize> {
    None
}
