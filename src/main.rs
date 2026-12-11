mod assemble;
mod config;
mod lower;
mod man;
mod roff;

use std::process::ExitCode;
use std::{env, fs, io};

use anyhow::Context;
use config::Config;
use env_logger::Builder;
use jiff::Timestamp;
use jiff::tz::Offset;
use log::LevelFilter;
use man::Date;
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

    let options = lower::Options::new(&ctx.config, &config);
    let date = build_date(
        env::var("SOURCE_DATE_EPOCH").ok().as_deref(),
        Timestamp::now(),
    )?;

    for manpage in assemble::assemble(&config, &ctx.book, &options, Some(date))? {
        let path = ctx.destination.join(&manpage.filename);
        fs::write(&path, roff::render(&manpage.document))
            .with_context(|| format!("Could not write {}", path.display()))?;
        log::info!("Wrote {}", path.display());
    }

    Ok(())
}

/// The date for the title line: per `SOURCE_DATE_EPOCH`, if set, for
/// reproducible builds; otherwise today, in UTC
fn build_date(source_date_epoch: Option<&str>, now: Timestamp) -> anyhow::Result<Date> {
    let timestamp = match source_date_epoch {
        None => now,
        Some(epoch) => {
            let seconds = epoch
                .trim()
                .parse()
                .with_context(|| format!("SOURCE_DATE_EPOCH is not a number: {epoch:?}"))?;
            Timestamp::from_second(seconds).context("SOURCE_DATE_EPOCH is out of range")?
        }
    };

    Ok(Offset::UTC.to_datetime(timestamp).date())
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

    #[test]
    fn build_date_prefers_source_date_epoch() {
        let now = Timestamp::from_second(1_800_000_000).unwrap();

        assert_eq!(
            build_date(Some("1700000000"), now).unwrap(),
            jiff::civil::date(2023, 11, 14)
        );
        assert_eq!(
            build_date(None, now).unwrap(),
            jiff::civil::date(2027, 1, 15)
        );
        assert!(build_date(Some("yesterday"), now).is_err());
    }
}
