//! The Hub reads one local snapshot. Only the interactive real backend enables
//! publication, so a mock scene cannot replace the user's account status.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use serde::Serialize;

use super::{AccountUi, Lyra};

#[derive(Serialize, PartialEq, Eq)]
struct Status {
    signed_in: bool,
    playback_ready: bool,
    library_ready: bool,
    storefront: Option<String>,
    // Lyra has no verified email in its restored credentials. Never use form text.
    account_hint: Option<String>,
}

#[derive(Serialize)]
struct Snapshot<'a> {
    #[serde(flatten)]
    status: &'a Status,
    updated_unix: u64,
}

#[derive(Default)]
pub(super) struct Publisher {
    pub(super) directory: Option<PathBuf>,
    last: Option<Status>,
    pub(super) playback_ready: bool,
}

impl Publisher {
    fn publish(&mut self, status: Status) {
        let Some(directory) = &self.directory else {
            return;
        };
        if self.last.as_ref() == Some(&status) {
            return;
        }
        // Serialize auth transitions in their UI delivery order. A rename in
        // the same directory publishes all six fields in one operation.
        let write = || -> io::Result<()> {
            fs::create_dir_all(directory)?;
            let mut temp = tempfile::NamedTempFile::new_in(directory)?;
            let snapshot = Snapshot {
                status: &status,
                updated_unix: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            };
            temp.as_file_mut()
                .write_all(&serde_json::to_vec(&snapshot)?)?;
            temp.persist(directory.join("ecosystem-status.json"))?;
            Ok(())
        };
        match write() {
            Ok(()) => self.last = Some(status),
            Err(e) => log::warn!("Could not publish Lyra account status: {e}"),
        }
    }
}

impl Lyra {
    pub fn enable_ecosystem_status(&mut self) {
        if !self.be.mock && !self.sync {
            self.settings.hub.directory = dirs::state_dir().map(|dir| dir.join("lyra"));
        }
    }

    pub(super) fn publish_account_status(&mut self) {
        let settings = &mut self.settings;
        let library_ready =
            settings.creds.signed_in() && matches!(settings.account, AccountUi::SignedIn { .. });
        let playback_ready = settings.hub.playback_ready;
        let sf = &settings.creds.storefront;
        let storefront =
            (library_ready && sf.len() == 2 && sf.bytes().all(|b| b.is_ascii_alphabetic()))
                .then(|| sf.to_ascii_lowercase());
        settings.hub.publish(Status {
            // A library expiry requests sign-in again even if FairPlay survives.
            signed_in: library_ready || (playback_ready && !self.session_expired),
            playback_ready,
            library_ready,
            storefront,
            account_hint: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Backend;

    #[test]
    fn only_real_interactive_launches_enable_publication() {
        let mut demo = Lyra::new(Backend::mock(), Default::default());
        demo.enable_ecosystem_status();
        assert!(demo.settings.hub.directory.is_none());
    }
}
