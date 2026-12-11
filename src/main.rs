#[expect(dead_code, reason = "consumed by page assembly, in a later commit")]
mod config;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by page assembly, in a later commit")
)]
mod lower;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by page assembly, in a later commit")
)]
mod man;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by page assembly, in a later commit")
)]
mod roff;

use std::io;
use std::process::ExitCode;

use config::Config;
use env_logger::Builder;
use log::LevelFilter;
use mdbook_renderer::{MDBOOK_VERSION, RenderContext};
use semver::{Version, VersionReq};

fn main() -> ExitCode {
    init_logger();

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// mdBook invokes the renderer with the destination directory already
/// created and as the working directory, so there is no setup to do here
fn run() -> anyhow::Result<()> {
    let ctx = RenderContext::from_json(io::stdin().lock())?;

    // A mismatch is worth flagging, but the JSON interface is stable enough
    // within a release series that refusing to run would be unhelpful
    if !is_compatible(MDBOOK_VERSION, &ctx.version)? {
        log::warn!(
            "mdbook-madman was built against mdBook {MDBOOK_VERSION}, but is being called from {}",
            ctx.version
        );
    }

    let config = Config::from_book(&ctx.config)?;
    log::debug!("Configuration: {config:#?}");

    Ok(())
}

/// Is the calling mdBook's version semver-compatible with the one we were
/// built against?
fn is_compatible(ours: &str, theirs: &str) -> Result<bool, semver::Error> {
    Ok(VersionReq::parse(ours)?.matches(&Version::parse(theirs)?))
}

fn init_logger() {
    let mut builder = Builder::new();

    match std::env::var("RUST_LOG") {
        Ok(filters) => builder.parse_filters(&filters),
        Err(_) => builder.filter(None, LevelFilter::Info),
    };

    builder.init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_minor_series_is_compatible() {
        assert!(is_compatible("0.5.4", "0.5.4").unwrap());
        assert!(is_compatible("0.5.4", "0.5.9").unwrap());
    }

    #[test]
    fn older_patch_or_newer_minor_is_incompatible() {
        assert!(!is_compatible("0.5.4", "0.5.3").unwrap());
        assert!(!is_compatible("0.5.4", "0.6.0").unwrap());
    }

    #[test]
    fn unparsable_version_is_an_error() {
        assert!(is_compatible("0.5.4", "not a version").is_err());
    }
}
