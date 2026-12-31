use super::client;
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::Value;
use std::{io::Read, sync::Weak, time::Duration};
use ureq::http::{HeaderName, HeaderValue};
use url::Url;

/// Store a base URL so callers may paste either a server URL or its RPC root.
pub fn endpoint(input: &str) -> Result<String> {
    let input = input.trim();
    let invalid = "Enter an HTTPS Kubo URL, or use HTTP on localhost.";
    let (scheme, target) = input.split_once("://").ok_or_else(|| anyhow!(invalid))?;
    let authority = target.split('/').next().unwrap_or_default();
    ensure!(
        !authority.is_empty()
            && !authority.contains('@')
            && !input.contains(['\\', '?', '#'])
            && !input.chars().any(|c| c.is_control() || c.is_whitespace()),
        "Use a Kubo URL without credentials, spaces, a query or a fragment."
    );
    let u = Url::parse(input).map_err(|_| anyhow!(invalid))?;
    ensure!(
        u.has_host()
            && scheme.eq_ignore_ascii_case(u.scheme())
            && u.username().is_empty()
            && u.password().is_none()
            && u.port() != Some(0)
            && (u.scheme() == "https"
                || u.scheme() == "http"
                    && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))),
        "{invalid}"
    );
    // Reject ambiguous paths before the URL parser or a reverse proxy can
    // normalize them into a different service on the same origin.
    for raw in target.split('/').skip(1) {
        let segment = percent_encoding::percent_decode_str(raw).decode_utf8_lossy();
        ensure!(
            !matches!(segment.as_ref(), "." | "..")
                && !segment.contains(['/', '\\'])
                && !segment.chars().any(char::is_control),
            "Use the base path of the Kubo API."
        );
    }
    let base = u.as_str().trim_end_matches('/');
    let base = base
        .strip_suffix("/api/v0")
        .unwrap_or(base)
        .trim_end_matches('/');
    ensure!(!base.ends_with("/api/v0"), "Use a single Kubo API root.");
    Ok(base.to_owned())
}

#[derive(Clone)]
pub struct Node {
    pub url: String,
    auth: Option<(HeaderName, HeaderValue)>,
    session: Option<Weak<()>>,
    agent: ureq::Agent,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("authenticated", &self.auth.is_some())
            .finish_non_exhaustive()
    }
}

impl Node {
    pub fn local(url: String) -> Self {
        Self {
            url,
            auth: None,
            session: None,
            agent: client(30),
        }
    }

    pub fn with_session(mut self, session: Weak<()>) -> Self {
        self.session = Some(session);
        self
    }

    pub fn connect(url: String, auth: Option<(String, String)>) -> Result<Self> {
        let url = endpoint(&url)?;
        let auth = match auth {
            None => None,
            Some((name, value)) => {
                let name =
                    HeaderName::try_from(name).map_err(|_| anyhow!("Invalid credential header"))?;
                let mut value =
                    HeaderValue::try_from(value).map_err(|_| anyhow!("Invalid credential"))?;
                ensure!(!value.is_empty(), "Missing credential");
                value.set_sensitive(true);
                Some((name, value))
            }
        };
        Ok(Self {
            auth,
            ..Self::local(url)
        })
    }

    #[cfg(test)]
    pub fn with_test_ca(mut self, pem: &[u8]) -> Result<Self> {
        use ureq::tls::{Certificate, RootCerts, TlsConfig};
        let roots = RootCerts::new_with_certs(&[Certificate::from_pem(pem)?]);
        self.agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .tls_config(TlsConfig::builder().root_certs(roots).build())
            .build()
            .into();
        Ok(self)
    }

    // Only Kubo requests carry a node's credential. Never attach it to the
    // shared HTTP client or follow redirects, including on CAR transfers.
    fn request(
        &self,
        op: &str,
        args: &[(&str, &str)],
        seconds: u64,
        upload: Option<(&str, &mut dyn Read)>,
    ) -> Result<ureq::Body> {
        // Queues, viewers and older snapshots can outlive the saved connection.
        // Never keep its session alive while a request is in flight.
        if let Some(session) = &self.session {
            ensure!(session.strong_count() > 0, "Kubo connection changed");
        }
        let mut req = self
            .agent
            .post(format!("{}/api/v0/{op}", self.url))
            .query_pairs(args.iter().copied())
            .config()
            .timeout_global(Some(Duration::from_secs(seconds)))
            .http_status_as_error(false)
            .build();
        if let Some((name, value)) = &self.auth {
            req = req.header(name.clone(), value.clone());
        }
        let response = match upload {
            None => req.send_empty(),
            Some((boundary, body)) => req
                .header(
                    "Content-Type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .send(ureq::SendBody::from_reader(body)),
        }
        .map_err(|e| match e {
            ureq::Error::Timeout(_) => anyhow!("Kubo {op}: request timed out"),
            ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
                anyhow!("Kubo {op}: TLS connection failed")
            }
            _ => anyhow!("Kubo {op}: connection failed"),
        })?;
        // A proxy can echo a credential in its error page or Location header.
        // Check the status before consuming or forwarding any response bytes.
        let status = response.status().as_u16();
        match status {
            200..=299 => Ok(response.into_body()),
            300..=399 => bail!("Kubo {op}: redirect refused. Use the final API URL."),
            401 | 403 => bail!(
                "Kubo {op}: access denied (HTTP {status}). Check credentials and permissions."
            ),
            _ => bail!("Kubo {op}: request failed (HTTP {status})"),
        }
    }

    pub fn read(
        &self,
        op: &str,
        args: &[(&str, &str)],
        limit: u64,
        seconds: u64,
    ) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.request(op, args, seconds, None)?
            .into_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|_| anyhow!("Kubo {op}: incomplete response"))?;
        ensure!(
            bytes.len() as u64 <= limit,
            "File exceeds the preview limit"
        );
        Ok(bytes)
    }

    pub fn rpc(&self, op: &str, args: &[(&str, &str)], seconds: u64) -> Result<Value> {
        serde_json::from_slice(&self.read(op, args, 64 << 20, seconds)?)
            .map_err(|_| anyhow!("Kubo {op}: invalid JSON response"))
    }

    pub fn cat_stream(&self, cid: &str) -> Result<impl Read> {
        Ok(self
            .request("cat", &[("arg", cid)], 600, None)?
            .into_reader())
    }

    pub fn cat_range(&self, cid: &str, offset: u64, length: u64) -> Result<impl Read> {
        let response = self.request(
            "cat",
            &[
                ("arg", cid),
                ("offset", &offset.to_string()),
                ("length", &length.to_string()),
            ],
            600,
            None,
        )?;
        Ok(response.into_reader().take(length))
    }

    /// Stream verified blocks between nodes. Import without pinning so the
    /// destination can apply the library's ownership tag.
    pub fn copy_from(&self, source: &Node, cid: &str, current: impl Fn() -> bool) -> Result<()> {
        let car = source
            .request(
                "dag/export",
                &[("arg", cid), ("offline", "true")],
                600,
                None,
            )?
            .into_reader();
        // The user may have disabled the destination while the source was
        // preparing its export. Recheck before sending credentials or blocks.
        ensure!(current(), "Copy cancelled");
        let boundary = format!(
            "archivist-{:016x}",
            getrandom::u64().map_err(|_| anyhow!("No system randomness"))?
        );
        let start = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"blocks.car\"\r\nContent-Type: application/vnd.ipld.car\r\n\r\n"
        );
        let end = format!("\r\n--{boundary}--\r\n");
        let mut payload = start.as_bytes().chain(car).chain(end.as_bytes());
        self.request(
            "dag/import",
            &[("pin-roots", "false")],
            600,
            Some((&boundary, &mut payload)),
        )?
        .read_to_vec()
        .map_err(|_| anyhow!("Kubo dag/import: invalid response"))?;
        Ok(())
    }
}
