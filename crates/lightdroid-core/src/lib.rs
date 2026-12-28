//! lightdroid-core: a fast, syntax-level code index for Android (Kotlin/Java + Gradle)
//! repositories. It never runs Gradle and never resolves types, which is what
//! keeps it fast on very large monorepos.

pub mod bazel;
pub mod checkout;
pub mod extract;
#[cfg(test)]
mod fuzz;
pub mod gradle;
pub mod index;
pub mod members;
pub mod packed;
pub mod query;
pub mod scan;
pub mod syntax;
