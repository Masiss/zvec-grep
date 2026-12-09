//! Bounded evidence-expansion research harness (RAG candidate pilot).
//!
//! Parses C# project facts and selected SQL definitions to expand search seeds
//! with source evidence. Test-only: no production path calls into it.

mod csharp_facts;
mod expand;
mod sql_facts;
