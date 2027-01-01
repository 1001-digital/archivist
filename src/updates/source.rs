//! Rune verifies signed targets and persists the release sequence. Archivist also
//! constrains the unsigned parts of the feed (URLs, notes and delivery policy).
use super::{BUNDLE, VERSION};
use rune_update::{
    feed::{CheckCtx, Feed, FeedOutcome, StaticJsonFeed, compare_semver},
    model::{Checksum, PayloadFormat, UpdateError},
    transport::{HttpRequest, HttpResponse, Transport, TransportError},
};
use std::{cmp::Ordering, sync::Mutex, time::Duration};
use url::Url;

#[derive(Clone, Debug)]
pub(super) struct Offer {
    pub version: String,
    pub notes: String,
    pub size: u64,
    pub digest: String,
}

pub(super) struct Source {
    pub(super) feed: StaticJsonFeed,
    pub(super) offer: Mutex<Option<Offer>>,
    pub(super) origin: String,
    pub(super) sequence: u64,
}

fn target() -> (&'static str, &'static str, PayloadFormat) {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("darwin-aarch64", "macos-arm64.zip", PayloadFormat::Zip),
        ("macos", "x86_64") => ("darwin-x86_64", "macos-amd64.zip", PayloadFormat::Zip),
        ("linux", "aarch64") => (
            "linux-arm64-zst",
            "linux-arm64.tar.zst",
            PayloadFormat::TarZst,
        ),
        ("linux", "x86_64") => (
            "linux-x64-zst",
            "linux-amd64.tar.zst",
            PayloadFormat::TarZst,
        ),
        _ => ("unsupported", "", PayloadFormat::RawBinary),
    }
}

impl Source {
    pub(super) fn new(origin: &str, sequence: u64) -> Self {
        Self {
            feed: StaticJsonFeed::new(format!("{origin}/archivist/stable/latest.json"))
                .with_expected_identity(BUNDLE, "archivist", "stable")
                .with_preferred_targets(vec![target().0.to_owned()]),
            offer: Mutex::default(),
            origin: origin.to_owned(),
            sequence,
        }
    }
}

impl Feed for Source {
    fn id(&self) -> &str {
        self.feed.id()
    }

    fn check(&self, ctx: &CheckCtx<'_>) -> Result<FeedOutcome, UpdateError> {
        let result = self.feed.check(ctx)?;
        if let FeedOutcome::Available(c) = &result {
            let (key, file, format) = target();
            let version = &c.offer.version;
            let invalid = || UpdateError::verification("Invalid Archivist update target");
            let payload = c.offer.payload.as_ref().ok_or_else(invalid)?;
            let Checksum::Sha256(hash) = payload.checksum else {
                return Err(invalid());
            };
            if c.app != BUNDLE
                || c.artifact != "archivist"
                || c.channel != "stable"
                || c.target_key != key
                || c.offer.sequence.unwrap_or_default() <= self.sequence
                || !super::stable(version)
                || compare_semver(version, VERSION) != Some(Ordering::Greater)
                || payload.format != format
                || !(1..=512 * 1024 * 1024).contains(&payload.size)
                || !payload.deltas.is_empty()
                || c.fallback.is_some()
                || payload.url
                    != format!(
                        "{}/archivist/releases/{version}/archivist-{file}",
                        self.origin
                    )
            {
                return Err(invalid());
            }
            // Only consumed after Platform::check has completed signature verification.
            self.offer.lock().unwrap().replace(Offer {
                version: version.clone(),
                size: payload.size,
                digest: hex::encode(hash),
                notes: c
                    .offer
                    .notes
                    .as_deref()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\n')
                    .take(1000)
                    .collect(),
            });
        }
        Ok(result)
    }
}

impl Transport for Source {
    fn get(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let policy = || TransportError::Policy("Untrusted update location".into());
        let url = Url::parse(&req.url).map_err(|_| policy())?;
        if url.origin().ascii_serialization() != self.origin
            || !url.username().is_empty()
            || url.password().is_some()
            || !url.path().starts_with("/archivist/")
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(policy());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            // ureq tries addresses in order. Don't spend the download budget
            // waiting for an unreachable IPv6 route before trying IPv4.
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(req.timeout.unwrap_or(Duration::from_secs(300))))
            .build()
            .into();
        let mut request = agent.get(&req.url);
        for (k, v) in &req.headers {
            request = request.header(k, v);
        }
        let response = request
            .call()
            .map_err(|e| TransportError::Network(e.to_string()))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) && status != 304 {
            return Err(TransportError::RedirectRefused(
                "Update host redirected the request".into(),
            ));
        }
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().into(), v.to_str().ok()?.into())))
            .collect();
        Ok(HttpResponse {
            status,
            headers,
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune_update::{
        config::UpdaterConfig,
        engine::UpdateEngine,
        model::{InstallKind, TargetArch, TargetOs, TargetPlatform},
        packaging::manifest::{
            ManifestBuildInput, TargetArtifactInput, build_and_sign_manifest, generate_keypair,
            sha256_checksum,
        },
        store::FileUpdateStore,
        trust::TrustPolicy,
    };
    use std::{io::Cursor, sync::Arc};

    const ORIGIN: &str = "https://downloads.example.org";
    const RELEASE: &str = "4294967294.0.0";

    struct Fixture(String);
    impl Transport for Fixture {
        fn get(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
            assert_eq!(req.url, format!("{ORIGIN}/archivist/stable/latest.json"));
            Ok(HttpResponse {
                status: 200,
                headers: vec![],
                body: Box::new(Cursor::new(self.0.clone())),
            })
        }
    }

    #[test]
    fn verify_release_before_offering_it_and_remember_sequence_across_restarts() {
        let home = tempfile::tempdir().unwrap();
        let key = generate_keypair().unwrap();
        let platform = TargetPlatform {
            os: if cfg!(target_os = "macos") {
                TargetOs::Macos
            } else {
                TargetOs::Linux
            },
            arch: if cfg!(target_arch = "aarch64") {
                TargetArch::Aarch64
            } else {
                TargetArch::X86_64
            },
            install: if cfg!(target_os = "macos") {
                InstallKind::MacosApp
            } else {
                InstallKind::Linux(rune_update::model::LinuxPkgKind::Unpacked)
            },
        };
        let build = |sequence, data: &[u8], signed: bool| {
            build_and_sign_manifest(
                &ManifestBuildInput {
                    app: BUNDLE.into(),
                    artifact: "archivist".into(),
                    channel: "stable".into(),
                    sequence,
                    version: RELEASE.into(),
                    rollout_percent: 100,
                    required: false,
                    notes: Some("New features".into()),
                    targets: vec![TargetArtifactInput {
                        target_key: target().0.into(),
                        url: format!(
                            "{ORIGIN}/archivist/releases/{RELEASE}/archivist-{}",
                            target().1
                        ),
                        size: data.len() as u64,
                        checksum: sha256_checksum(data),
                        patches: vec![],
                    }],
                },
                signed.then(|| key.secret_key()),
            )
            .unwrap()
        };
        let check = |manifest| {
            let config = UpdaterConfig::new("Archivist", VERSION).with_trust(TrustPolicy {
                ed25519_public_keys: vec![key.public_key],
                enforce_monotonic_sequence: true,
                ..Default::default()
            });
            let source = Arc::new(Source::new(ORIGIN, 10));
            let engine = UpdateEngine::new(
                config,
                source.clone(),
                Arc::new(Fixture(manifest)),
                Arc::new(FileUpdateStore::new(home.path().join("store.json"))),
            );
            match engine.check_feed(platform, &[])? {
                FeedOutcome::Available(_) => Ok(source.offer.lock().unwrap().take().unwrap()),
                _ => Err(UpdateError::verification("No matching update")),
            }
        };
        let release = build(12, b"payload", true);
        assert!(check(build(12, b"payload", false)).is_err());
        assert!(check(build(10, b"payload", true)).is_err());
        assert!(check(release.replace(ORIGIN, "https://other.invalid")).is_err());
        assert!(check(release.replace(RELEASE, "4294967294.0.1")).is_err());
        let approved = check(release.clone()).unwrap();
        assert_eq!(approved.version, RELEASE);
        assert_eq!(approved.size, 7);
        assert_eq!(approved.notes, "New features");
        assert!(check(build(11, b"payload", true)).is_err());
        assert!(check(build(12, b"other", true)).is_err());
        assert!(check(release).is_ok());
    }
}
