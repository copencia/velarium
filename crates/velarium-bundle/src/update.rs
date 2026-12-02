use crate::error::Error;
use crate::fields::{CapabilityName, Timestamp};
use crate::manifest::Manifest;

/// What a host should do with a verified bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDecision {
    /// Install the offered bundle. `added_capabilities` lists capabilities
    /// the offered bundle requests that the installed one did not (all of
    /// them for a first install); a host should not grant these without the
    /// same consent it requires for a first install.
    Install {
        added_capabilities: Vec<CapabilityName>,
    },
    /// The offered bundle has the installed version: nothing to do.
    UpToDate,
}

/// Decides whether `offered`, which must already have passed
/// [`crate::verify_manifest`] or [`crate::verify_bundle_dir`], may replace
/// `installed` (`None` for a first install), at time `now`.
///
/// Checked in order:
///
/// 1. `now` must be before `offered.expires`, even when nothing would be
///    installed: an expired offer means the update source may be frozen;
/// 2. the application id must not change;
/// 3. an older version is a rollback and is refused;
/// 4. the origin must not change, since that would move the app's storage
///    and its ADR 0002 grants to a different origin;
/// 5. the same version is up to date only if the signed manifest is identical.
///    Publishers must bump the version for every manifest change.
///
/// `installed` should be the highest version this host has ever trusted for
/// the app, persisted by the host, so that uninstalling and reinstalling an
/// older bundle is also seen as a rollback.
pub fn check_update(
    installed: Option<&Manifest>,
    offered: &Manifest,
    now: Timestamp,
) -> Result<UpdateDecision, Error> {
    if now >= offered.expires() {
        return Err(Error::Expired {
            expires: offered.expires().to_string(),
            now: now.to_string(),
        });
    }
    let Some(installed) = installed else {
        return Ok(UpdateDecision::Install {
            added_capabilities: offered.capabilities().to_vec(),
        });
    };
    if installed.app_id() != offered.app_id() {
        return Err(Error::WrongApp {
            expected: installed.app_id().to_string(),
            found: offered.app_id().to_string(),
        });
    }
    if offered.version() < installed.version() {
        return Err(Error::Rollback {
            installed: installed.version().to_string(),
            offered: offered.version().to_string(),
        });
    }
    if installed.origin() != offered.origin() {
        return Err(Error::OriginChanged {
            installed: installed.origin().to_string(),
            offered: offered.origin().to_string(),
        });
    }
    if offered.version() == installed.version() {
        return if offered == installed {
            Ok(UpdateDecision::UpToDate)
        } else {
            Err(Error::VersionConflict(offered.version().to_string()))
        };
    }
    Ok(UpdateDecision::Install {
        added_capabilities: offered
            .capabilities()
            .iter()
            .filter(|c| !installed.capabilities().contains(c))
            .cloned()
            .collect(),
    })
}
