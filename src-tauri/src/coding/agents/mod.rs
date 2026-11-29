//! Agents Layer — workers scheduled by the Council (or ambient recommend for the Vibe Layer).
//!
//! Workers only: propose ideas, implement an agreed plan, run verify. No queue policy and no
//! commit decision live here.

pub mod diversity;
pub mod implement;
pub mod llm;
pub mod recommender;
pub mod verify;
