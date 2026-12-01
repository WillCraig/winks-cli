//! Command-line client for the Winks link shortener.
#![forbid(unsafe_code)]

mod cli;
mod client;
mod config;
mod error;
mod import;
mod keychain;
mod model;
mod ops;
mod output;
mod qr_render;
mod query;
mod system;
mod target_url;
mod token;
mod upgrade;
mod validate;

pub const SCHEMA_VERSION: u32 = 1;
pub const SKILL_MD: &str = include_str!("../skills/winks/SKILL.md");

pub fn execute() -> i32 {
    cli::execute()
}
