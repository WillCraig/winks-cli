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
include!(concat!(env!("OUT_DIR"), "/version.rs"));
pub const SKILL_MD: &str = include_str!(concat!(env!("OUT_DIR"), "/skill.md"));

pub fn execute() -> i32 {
    cli::execute()
}

#[cfg(test)]
mod tests {
    use super::VERSION;

    #[test]
    fn version_is_three_numbers() {
        // Computed MAJOR.MINOR.PATCH, or the unknown-history fallback.
        let core = VERSION.split('+').next().unwrap_or("");
        let parts: Vec<&str> = core.split('.').collect();
        assert_eq!(parts.len(), 3, "{VERSION}");
        assert!(
            parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())),
            "{VERSION}"
        );
        assert!(
            VERSION.ends_with("+unknown") || !VERSION.contains('+'),
            "{VERSION}"
        );
    }
}
