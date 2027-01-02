use super::{
    BUNDLE, Status, VERSION,
    source::{Offer, Source},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rune_update::{
    config::UpdaterConfig,
    machine::Target,
    platform::{Platform, PlatformBuilder, Report},
    trust::{SignatureMode, TrustPolicy},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use url::Url;

pub(super) const ORIGIN: Option<&str> = option_env!("ARCHIVIST_UPDATE_ORIGIN");

pub(super) struct Runtime {
    platform: Arc<dyn Platform>,
    source: Arc<Source>,
    pub dir: PathBuf,
    install: PathBuf,
}

pub(super) fn trusted_origin(origin: &str) -> bool {
    let Ok(url) = Url::parse(origin) else {
        return false;
    };
    url.origin().ascii_serialization() == origin && url.scheme() == "https"
}

fn config(dir: &Path) -> Result<UpdaterConfig> {
    let key = STANDARD.decode(option_env!("ARCHIVIST_UPDATE_PUBLIC_KEY").unwrap_or_default())?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| anyhow::anyhow!("Missing update verification key"))?;
    let trust = TrustPolicy {
        ed25519_public_keys: vec![key],
        enforce_monotonic_sequence: true,
        signature_mode: SignatureMode::Required,
        #[cfg(target_os = "macos")]
        mac_team: rune_update::MacTeamPolicy::WithCertificate {
            teams: vec![
                option_env!("ARCHIVIST_MAC_TEAM_ID")
                    .context("Missing Developer ID team")?
                    .to_owned(),
            ],
            certificate: rune_update::MacCertificate::DeveloperId,
        },
        ..Default::default()
    };
    let mut cfg = UpdaterConfig::new("Archivist", VERSION)
        .with_updates_dir(dir)
        .with_trust(trust);
    cfg.bundle_id = BUNDLE.into();
    cfg.install_on_quit = false;
    cfg.auto_check = false;
    // Linux uses RUNE_STAGE_WARM during its mandatory channel and version probe.
    cfg.prewarm = cfg!(target_os = "linux");
    cfg.gui_exe_names = vec!["archivist".into()];
    cfg.excluded_sibling_binaries = vec!["ipfs".into()];
    cfg.validate()?;
    Ok(cfg)
}

#[cfg(target_os = "linux")]
fn linux_config(cfg: &UpdaterConfig) -> rune_update::linux::LinuxUpdateConfig {
    rune_update::linux::LinuxUpdateConfig::from_updater(cfg)
        .with_user_data_sentinel("library.sqlite")
        .with_user_data_sentinel("kubo")
}

impl Runtime {
    pub fn open(root: &Path) -> Result<Result<Self, Status>> {
        let exe = std::env::current_exe()?.canonicalize()?;
        #[cfg(target_os = "linux")]
        if rune_update::linux::detect::is_externally_managed(&exe) {
            return Ok(Err(Status::Managed));
        }
        #[cfg(target_os = "macos")]
        if rune_update::macos::updates_disabled_by_policy(BUNDLE) {
            return Ok(Err(Status::Managed));
        }
        let origin = ORIGIN.context("Missing download host")?;
        ensure!(trusted_origin(origin), "Invalid download host");
        let sequence = option_env!("ARCHIVIST_UPDATE_SEQUENCE")
            .unwrap_or_default()
            .parse::<u64>()?;
        ensure!(
            sequence > 0 && super::stable(VERSION),
            "Invalid release version"
        );
        let dir = root.canonicalize()?.join("updates");
        let cfg = config(&dir)?;
        let source = Arc::new(Source::new(origin, sequence));
        let builder = PlatformBuilder::new(&exe, cfg.clone())
            .feed(source.clone())
            .transport(source.clone());

        #[cfg(target_os = "linux")]
        let (install, builder) = {
            use rune_update::linux::{InstallKind, detect_install};
            let linux = linux_config(&cfg);
            match detect_install(&exe, &linux) {
                Some(InstallKind::UnpackedInPlace { root, .. }) => (root, builder.linux(linux)),
                Some(InstallKind::Deb | InstallKind::Rpm) => return Ok(Err(Status::Managed)),
                _ => return Ok(Err(Status::Portable)),
            }
        };
        #[cfg(target_os = "macos")]
        let (install, builder) = {
            use rune_update::macos::{
                MacUpdateConfig, bundle_root_from_exe, check_replaceable_reason,
            };
            let Some(app) = bundle_root_from_exe(&exe) else {
                return Ok(Err(Status::Portable));
            };
            if check_replaceable_reason(&app, "Archivist").is_err() {
                return Ok(Err(Status::Portable));
            }
            (
                app,
                builder.macos(MacUpdateConfig {
                    require_gatekeeper: Some(true),
                    version_key: "ArchivistVersion".into(),
                    ..Default::default()
                }),
            )
        };
        if dir.starts_with(&install) || install.starts_with(root.canonicalize()?) {
            return Ok(Err(Status::Portable));
        }
        fs::create_dir_all(&dir)?;
        let Some(platform) = builder.build() else {
            return Ok(Err(Status::Portable));
        };
        ensure!(platform.version() == VERSION, "Installed version mismatch");
        Ok(Ok(Self {
            platform,
            source,
            dir,
            install,
        }))
    }

    pub fn check(&self) -> Result<Option<Offer>> {
        let target = self.platform.check().map_err(anyhow::Error::msg)?;
        match target {
            None => Ok(None),
            Some(Target::Restart(version)) => {
                let offer = self
                    .source
                    .offer
                    .lock()
                    .unwrap()
                    .take()
                    .context("Missing update metadata")?;
                ensure!(offer.version == version, "Release version mismatch");
                Ok(Some(offer))
            }
            Some(_) => anyhow::bail!("This installation needs a manual update."),
        }
    }

    pub fn stage(&self, size: u64, digest: &str, report: Report<'_>) -> Result<()> {
        for dir in [&self.dir, &self.install] {
            let stat = rustix::fs::statvfs(dir)?;
            ensure!(
                stat.f_bavail.saturating_mul(stat.f_frsize) >= size.saturating_mul(4),
                "Insufficient space to unpack the update"
            );
        }
        self.platform.stage(report).map_err(anyhow::Error::msg)?;
        ensure!(
            self.platform.staged_digest().as_deref() == Some(digest),
            "Unexpected staged update"
        );
        Ok(())
    }

    pub fn install(&self, digest: &str, tag: String, node: crate::kubo::Node) -> Result<()> {
        ensure!(
            self.platform.is_install_intact()
                && self.platform.has_staged()
                && self.platform.staged_digest().as_deref() == Some(digest),
            "Update no longer ready"
        );
        write_checkpoint(&self.dir, tag, &node)?;
        self.platform.install().map_err(anyhow::Error::msg)
    }

    pub fn failed(&self) -> bool {
        self.platform.take_last_apply_failure().is_some()
    }
}

pub(super) fn write_checkpoint(dir: &Path, tag: String, node: &crate::kubo::Node) -> Result<()> {
    let checkpoint = super::Checkpoint {
        tag,
        peer: node.id()?,
    };
    fs::write(dir.join("restart.json"), serde_json::to_vec(&checkpoint)?)?;
    Ok(())
}

pub(super) fn supervise() -> Result<()> {
    use rune_update::apply::{self, ApplyHostConfig};
    let root = crate::profile_dir();
    let dir = root.join("updates");
    let cfg = config(&dir)?;
    let host = ApplyHostConfig::new(move || Some(root));
    #[cfg(target_os = "linux")]
    let host = host.with_linux(move || linux_config(&cfg));
    #[cfg(target_os = "macos")]
    let host = host.with_macos(move || rune_update::macos::SupervisorOptions {
        gui_exe_names: cfg.gui_exe_names,
        excluded_sibling_binaries: cfg.excluded_sibling_binaries,
        // Allow Kubo's startup check to finish before the first frame deadline.
        first_frame_timeout: std::time::Duration::from_secs(30),
        ..Default::default()
    });
    apply::run_if_asked_with(host);
    anyhow::bail!("Update supervisor failed to start")
}

#[test]
fn origin_is_a_bare_https_origin() {
    assert!(trusted_origin("https://downloads.example.org"));
    for origin in [
        "http://localhost",
        "https://u@host",
        "https://host/path",
        "data:text/plain,x",
    ] {
        assert!(!trusted_origin(origin));
    }
}
