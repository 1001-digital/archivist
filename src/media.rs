//! Normalize artwork references at import. Only bare, validated IPFS paths go to Kubo.
use crate::kubo;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose};
use std::{net::IpAddr, time::Duration};
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;

pub fn external(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

pub fn location(s: &str) -> &'static str {
    if s.starts_with("data:") || s.starts_with("inline:") {
        "Onchain"
    } else if external(s) {
        match Url::parse(s)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
        {
            Some(host)
                if host == "arweave.net" || host.ends_with(".arweave.net") || host == "ar.io" =>
            {
                "Arweave"
            }
            _ => "Web",
        }
    } else if s.is_empty() {
        "Unavailable"
    } else {
        "IPFS"
    }
}

pub fn inline(s: &str, limit: u64) -> Result<Vec<u8>> {
    let (tag, data) = s.split_once(',').context("Invalid data URI")?;
    ensure!(tag.starts_with("data:"), "Expected a data URI");
    let raw = percent_encoding::percent_decode_str(data).collect::<Vec<_>>();
    let bytes = if tag.to_ascii_lowercase().ends_with(";base64") {
        let data = raw
            .into_iter()
            .filter(|b| !b.is_ascii_whitespace())
            .collect::<Vec<_>>();
        let data = data
            .strip_suffix(b"==")
            .or_else(|| data.strip_suffix(b"="))
            .unwrap_or(&data);
        general_purpose::STANDARD_NO_PAD
            .decode(data)
            .or_else(|_| general_purpose::URL_SAFE_NO_PAD.decode(data))?
    } else {
        raw
    };
    ensure!(
        bytes.len() as u64 <= limit,
        "Embedded file exceeds size limit"
    );
    Ok(bytes)
}

fn web_url(u: &Url) -> bool {
    matches!(u.scheme(), "https" | "http")
        && u.host().is_some()
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
}

pub fn resolve(raw: &str, base: Option<&str>) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("data:") {
        return Some(raw.to_owned());
    }
    if let Some(path) = kubo::path(raw) {
        return Some(path);
    }
    if let Some(path) = raw
        .strip_prefix("ar://")
        .or_else(|| raw.strip_prefix("arweave://"))
    {
        let id = path.split(['/', '?', '#']).next()?;
        if id.len() != 43
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return None;
        }
        return resolve(&format!("https://arweave.net/{path}"), None);
    }
    let url = if raw.starts_with("//") {
        Url::parse(&format!("https:{raw}")).ok()?
    } else if let Ok(url) = Url::parse(raw) {
        url
    } else {
        let base = base?;
        if external(base) {
            Url::parse(base).ok()?.join(raw).ok()?
        } else {
            // URL joining handles ../ and percent escapes without leaving the CID.
            let (cid, tail) = base.split_once('/')?;
            if raw.contains('\\') || raw.contains(':') {
                return None;
            }
            let mut u = Url::parse("https://ipfs.invalid/").ok()?;
            u.set_path(&tail.replace('%', "%25"));
            let joined = u.join(raw).ok()?;
            return kubo::path(&format!("{cid}{}", joined.path()));
        }
    };
    if !web_url(&url) {
        return None;
    }
    kubo::path(url.as_str()).or_else(|| Some(url.into()))
}

// Filter the socket addresses actually handed to the connector. A second DNS
// lookup after a hostname check would allow a token to reach a local service.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, ..] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || a == 100 && (64..128).contains(&b)
                || a == 198 && (18..=19).contains(&b)
                || a == 192 && b == 0)
        }
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
        }
    }
}

#[derive(Debug)]
struct PublicResolver;
impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        if addresses.iter().all(|a| public(a.ip())) {
            Ok(addresses)
        } else {
            Err(ureq::Error::HostNotFound)
        }
    }
}

pub fn download(uri: &str, limit: u64, seconds: u64) -> Result<(Vec<u8>, String)> {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build();
    let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), PublicResolver);
    let mut url = Url::parse(uri)?;
    for _ in 0..5 {
        ensure!(web_url(&url), "Invalid artwork address");
        let mut response = agent.get(url.as_str()).call()?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get("location")
                .context("Missing redirect")?
                .to_str()?;
            let next = url.join(location)?;
            ensure!(
                next.scheme() == "https" || url.scheme() == "http",
                "Insecure redirect"
            );
            url = next;
            continue;
        }
        ensure!(response.status().is_success(), "Artwork unavailable");
        let bytes = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()?;
        return Ok((bytes, url.into()));
    }
    bail!("Too many redirects")
}

// Keep large embedded SVGs and HTML out of the frequently rewritten catalog.
pub fn store_inline(root: &std::path::Path, uri: &mut String) -> Result<()> {
    use sha3::Digest;
    if !uri.starts_with("data:") {
        return Ok(());
    }
    let body = inline(uri, 64 << 20)?;
    let key = hex::encode(sha3::Sha3_256::digest(&body));
    let dir = root.join("inline");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(&key);
    if !path.is_file() {
        let temp = dir.join(format!(
            "{}.part",
            getrandom::u64().map_err(|_| anyhow::anyhow!("No system randomness"))?
        ));
        std::fs::write(&temp, &body)?;
        std::fs::rename(temp, path)?;
    }
    *uri = format!("inline:{key}");
    Ok(())
}

pub fn read(root: &std::path::Path, uri: &str, limit: u64) -> Result<Vec<u8>> {
    if let Some(key) = uri.strip_prefix("inline:") {
        ensure!(
            key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid asset key"
        );
        let file = root.join("inline").join(key);
        ensure!(
            std::fs::metadata(&file)?.len() <= limit,
            "Image exceeds preview limit"
        );
        return Ok(std::fs::read(file)?);
    }
    if uri.starts_with("data:") {
        return inline(uri, limit);
    }
    Ok(download(uri, limit, if limit > 16 << 20 { 90 } else { 15 })?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_and_relative_assets() {
        let tx = "aBcd0123456789_aBcd0123456789-aBcd012345678";
        assert_eq!(
            resolve(&format!("ar://{tx}/meta.json"), None).unwrap(),
            format!("https://arweave.net/{tx}/meta.json")
        );
        assert_eq!(
            resolve("../art.png", Some("https://example.org/items/1")).unwrap(),
            "https://example.org/art.png"
        );
        let cid = "QmUNLLsPACCz1vLxQVkXqqLX5R1X345qqfHbsf67hvA3Nn";
        assert_eq!(
            resolve("../img/a%20b", Some(&format!("{cid}/metadata/1"))).unwrap(),
            format!("{cid}/img/a b")
        );
        for bad in [
            "ar://bad",
            "file:///etc/hosts",
            "https://user:pass@site.tld/",
            "javascript:alert(1)",
            "http://127.0.0.1:5001/",
        ] {
            assert!(resolve(bad, None).is_none());
        }
        assert_eq!(
            inline("data:image/svg+xml,%3Csvg%2F%3E", 128).unwrap(),
            b"<svg/>"
        );
        assert_eq!(inline("data:text/html;base64,SGk%3D", 3).unwrap(), b"Hi");
        assert!(inline("data:,abc", 2).is_err());
    }
    #[test]
    fn public_downloads_cannot_reach_loopback_or_private_networks() {
        for ip in [
            "127.0.0.1",
            "192.168.1.1",
            "10.0.0.1",
            "0.0.0.0",
            "169.254.169.254",
            "100.64.1.2",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fd00::1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(download("http://127.0.0.1/", 12, 1).is_err());
    }
}

#[test]
#[ignore = "fetch a small PNG from a public Arweave transaction"]
fn example_metadata_arweave() {
    let path = resolve("ar://HNrSPoJLkzNDXSWwREhYbI6jy-wvCsv2TPT1TrQfhXo", None).unwrap();
    let (body, url) = download(&path, 4096, 12).unwrap();
    assert_eq!(location(&url), "Arweave");
    assert_eq!(crate::viewer::mime("", &body), "image/png");
}
