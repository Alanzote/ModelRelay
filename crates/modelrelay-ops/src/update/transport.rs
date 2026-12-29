//! HTTPS release discovery & streaming download transport (`ureq` + `rustls` + `ring`).
use crate::{
    OpsResult,
    fs_safe::digest,
    update::{
        manifest::{MAX_MANIFEST_BYTES, MAX_SIG_BYTES, ReleaseManifest, SemVer, validate_http_url},
        trust::{VerifiedSignature, verify_manifest_signature},
    },
};
use modelrelay_core::{UpdateChannel, version::VERSION};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use ureq::{
    Agent,
    tls::{Certificate, RootCerts, TlsConfig, TlsProvider},
};

pub const DEFAULT_GITHUB_REPO: &str = "Alanzote/ModelRelay";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const METADATA_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryEndpoints {
    pub web_base: String,
    pub api_base: String,
    pub repo: String,
    pub allow_loopback_http: bool,
}

impl Default for DiscoveryEndpoints {
    fn default() -> Self {
        Self {
            web_base: format!("https://github.com/{DEFAULT_GITHUB_REPO}"),
            api_base: format!("https://api.github.com/repos/{DEFAULT_GITHUB_REPO}"),
            repo: DEFAULT_GITHUB_REPO.to_owned(),
            allow_loopback_http: false,
        }
    }
}

impl DiscoveryEndpoints {
    /// Resolve production GitHub endpoints (or loopback override strictly in debug/test builds).
    pub fn resolve() -> OpsResult<Self> {
        #[cfg(any(test, debug_assertions))]
        {
            if let Ok(raw) = std::env::var("MODELRELAY_TEST_UPDATE_BASE_URL")
                && !raw.trim().is_empty()
            {
                let base = raw.trim().trim_end_matches('/').to_owned();
                validate_http_url(&base, &[], true)?;
                return Ok(Self {
                    web_base: base.clone(),
                    api_base: format!("{base}/api"),
                    repo: DEFAULT_GITHUB_REPO.to_owned(),
                    allow_loopback_http: true,
                });
            }
        }
        Ok(Self::default())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConditionalResponse {
    NotModified,
    Ok {
        bytes: Vec<u8>,
        etag: Option<String>,
    },
}

pub trait UpdateTransport {
    fn fetch_bytes(&self, url: &str, max_bytes: usize) -> OpsResult<Vec<u8>>;
    fn fetch_conditional(
        &self,
        url: &str,
        etag: Option<&str>,
        max_bytes: usize,
    ) -> OpsResult<ConditionalResponse>;
    fn download_file(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> OpsResult<(u64, String)>;
}

pub struct HttpTransport {
    metadata_agent: Agent,
    download_agent: Agent,
    allow_loopback_http: bool,
}

impl HttpTransport {
    pub fn new(allow_loopback_http: bool) -> OpsResult<Self> {
        let native = rustls_native_certs::load_native_certs();
        let certs: Vec<Certificate<'static>> = native
            .certs
            .into_iter()
            .map(|c| Certificate::from_der(c.as_ref()).to_owned())
            .collect();
        if certs.is_empty() && !allow_loopback_http {
            return Err(
                "no system root TLS certificates available for HTTPS verification".to_owned(),
            );
        }
        // Explicitly use `ring` to avoid CMake/NASM build-tool requirements of `aws-lc-sys` on Windows.
        #[allow(deprecated)]
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let tls_meta = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::new_with_certs(&certs))
            .unversioned_rustls_crypto_provider(Arc::clone(&crypto))
            .build();
        let tls_dl = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::new_with_certs(&certs))
            .unversioned_rustls_crypto_provider(crypto)
            .build();

        let ua = format!("ModelRelay/{VERSION}");
        let meta_cfg = Agent::config_builder()
            .https_only(!allow_loopback_http)
            .http_status_as_error(false)
            .user_agent(ua.clone())
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(METADATA_TIMEOUT))
            .max_redirects(5)
            .tls_config(tls_meta)
            .build();
        let dl_cfg = Agent::config_builder()
            .https_only(!allow_loopback_http)
            .http_status_as_error(false)
            .user_agent(ua)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(DOWNLOAD_TIMEOUT))
            .max_redirects(5)
            .tls_config(tls_dl)
            .build();
        Ok(Self {
            metadata_agent: Agent::new_with_config(meta_cfg),
            download_agent: Agent::new_with_config(dl_cfg),
            allow_loopback_http,
        })
    }

    fn read_bounded<R: Read>(mut reader: R, max_bytes: usize) -> OpsResult<Vec<u8>> {
        let mut buf = Vec::new();
        let mut limited = (&mut reader).take((max_bytes as u64) + 1);
        limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed reading HTTP response body: {e}"))?;
        if buf.len() > max_bytes {
            return Err(format!(
                "HTTP response exceeded {max_bytes}-byte safety cap"
            ));
        }
        Ok(buf)
    }
}

impl UpdateTransport for HttpTransport {
    fn fetch_bytes(&self, url: &str, max_bytes: usize) -> OpsResult<Vec<u8>> {
        if !self.allow_loopback_http && !url.starts_with("https://") {
            return Err(format!("refusing non-HTTPS URL '{url}'"));
        }
        let resp = self
            .metadata_agent
            .get(url)
            .call()
            .map_err(|e| format!("HTTP request failed: {e}"))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(format!("unexpected HTTP status {status} from release host"));
        }
        Self::read_bounded(resp.into_body().into_reader(), max_bytes)
    }

    fn fetch_conditional(
        &self,
        url: &str,
        etag: Option<&str>,
        max_bytes: usize,
    ) -> OpsResult<ConditionalResponse> {
        if !self.allow_loopback_http && !url.starts_with("https://") {
            return Err(format!("refusing non-HTTPS URL '{url}'"));
        }
        let mut req = self
            .metadata_agent
            .get(url)
            .header("Accept", "application/vnd.github+json");
        if let Some(tag) = etag
            && !tag.is_empty()
        {
            req = req.header("If-None-Match", tag);
        }
        let resp = req
            .call()
            .map_err(|e| format!("GitHub API request failed: {e}"))?;
        let status = resp.status().as_u16();
        if status == 304 {
            return Ok(ConditionalResponse::NotModified);
        }
        if status != 200 {
            return Err(format!("unexpected GitHub API status {status}"));
        }
        let new_etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = Self::read_bounded(resp.into_body().into_reader(), max_bytes)?;
        Ok(ConditionalResponse::Ok {
            bytes,
            etag: new_etag,
        })
    }

    fn download_file(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> OpsResult<(u64, String)> {
        if !self.allow_loopback_http && !url.starts_with("https://") {
            return Err(format!("refusing non-HTTPS archive URL '{url}'"));
        }
        let resp = self
            .download_agent
            .get(url)
            .call()
            .map_err(|e| format!("archive download failed: {e}"))?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(format!(
                "unexpected HTTP status {status} downloading archive"
            ));
        }
        let content_len = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());
        if let Some(len) = content_len
            && len > max_bytes
        {
            return Err(format!(
                "archive content-length {len} exceeds {max_bytes}-byte safety cap"
            ));
        }

        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .map_err(|e| format!("cannot create {}: {e}", dest.display()))?;
        let mut reader = resp.into_body().into_reader();
        let mut buf = [0u8; 64 * 1024];
        let mut written: u64 = 0;

        let res = (|| -> OpsResult<()> {
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("archive stream read error: {e}"))?;
                if n == 0 {
                    break;
                }
                written = written
                    .checked_add(n as u64)
                    .ok_or_else(|| "archive size overflow".to_owned())?;
                if written > max_bytes {
                    return Err(format!("archive exceeded {max_bytes}-byte safety cap"));
                }
                file.write_all(&buf[..n])
                    .map_err(|e| format!("archive write error: {e}"))?;
                on_progress(written, content_len);
            }
            file.sync_all()
                .map_err(|e| format!("archive fsync error: {e}"))?;
            Ok(())
        })();
        drop(file);
        if let Err(e) = res {
            let _ = std::fs::remove_file(dest);
            return Err(e);
        }
        let sha = modelrelay_core::executable_hash(dest)
            .map_err(|_| "failed computing downloaded archive SHA-256".to_owned())?;
        Ok((written, sha))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateCacheDoc {
    pub schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_unix_s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_channel: Option<UpdateChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prerelease_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verified_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verified_manifest_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verified_sig_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Deserialize)]
struct GithubReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GithubReleaseSummary {
    tag_name: String,
    draft: bool,
    #[serde(default)]
    assets: Vec<GithubReleaseAsset>,
}

#[derive(Clone, Debug)]
pub struct DiscoveredRelease {
    pub manifest: ReleaseManifest,
    pub verified: VerifiedSignature,
    pub raw_manifest: Vec<u8>,
    pub raw_sig: Vec<u8>,
    pub etag: Option<String>,
    pub from_etag_cache: bool,
}

/// Fetch and cryptographically verify the latest release manifest for `channel`.
pub fn discover_release(
    transport: &dyn UpdateTransport,
    endpoints: &DiscoveryEndpoints,
    channel: UpdateChannel,
    cache: Option<&UpdateCacheDoc>,
    keyring: &[(String, [u8; 32])],
) -> OpsResult<DiscoveredRelease> {
    let (raw_manifest, raw_sig, etag, from_etag_cache) = match channel {
        UpdateChannel::Stable => {
            let manifest_url = format!(
                "{}/releases/latest/download/release-manifest.json",
                endpoints.web_base
            );
            let sig_url = format!(
                "{}/releases/latest/download/release-manifest.json.sig",
                endpoints.web_base
            );
            let raw_manifest = transport.fetch_bytes(&manifest_url, MAX_MANIFEST_BYTES)?;
            let raw_sig = transport.fetch_bytes(&sig_url, MAX_SIG_BYTES)?;
            (raw_manifest, raw_sig, None, false)
        }
        UpdateChannel::Prerelease => {
            let api_url = format!("{}/releases?per_page=10", endpoints.api_base);
            let cached_etag = cache.and_then(|c| c.prerelease_etag.as_deref());
            match transport.fetch_conditional(&api_url, cached_etag, MAX_MANIFEST_BYTES)? {
                ConditionalResponse::NotModified => {
                    let cached = cache.ok_or_else(|| {
                        "received 304 Not Modified without cached prerelease manifest".to_owned()
                    })?;
                    let raw_m = cached
                        .last_verified_manifest_json
                        .as_deref()
                        .ok_or_else(|| "cached manifest missing on 304".to_owned())?
                        .as_bytes()
                        .to_vec();
                    let raw_s = cached
                        .last_verified_sig_json
                        .as_deref()
                        .ok_or_else(|| "cached signature missing on 304".to_owned())?
                        .as_bytes()
                        .to_vec();
                    (raw_m, raw_s, cached.prerelease_etag.clone(), true)
                }
                ConditionalResponse::Ok { bytes, etag } => {
                    let releases: Vec<GithubReleaseSummary> = serde_json::from_slice(&bytes)
                        .map_err(|e| format!("invalid GitHub releases response: {e}"))?;
                    let mut best: Option<(SemVer, &GithubReleaseSummary)> = None;
                    for rel in &releases {
                        if rel.draft {
                            continue;
                        }
                        let Some(ver_str) = rel.tag_name.strip_prefix('v') else {
                            continue;
                        };
                        let Ok(sv) = SemVer::parse(ver_str) else {
                            continue;
                        };
                        if sv.has_build_metadata() {
                            continue;
                        }
                        let has_manifest =
                            rel.assets.iter().any(|a| a.name == "release-manifest.json");
                        let has_sig = rel
                            .assets
                            .iter()
                            .any(|a| a.name == "release-manifest.json.sig");
                        if !has_manifest || !has_sig {
                            continue;
                        }
                        if best.as_ref().is_none_or(|(b, _)| sv > *b) {
                            best = Some((sv, rel));
                        }
                    }
                    let (_, chosen) = best.ok_or_else(|| {
                        "no signed GitHub releases found for prerelease channel".to_owned()
                    })?;
                    let m_url = &chosen
                        .assets
                        .iter()
                        .find(|a| a.name == "release-manifest.json")
                        .unwrap()
                        .browser_download_url;
                    let s_url = &chosen
                        .assets
                        .iter()
                        .find(|a| a.name == "release-manifest.json.sig")
                        .unwrap()
                        .browser_download_url;
                    validate_http_url(
                        m_url,
                        &[
                            "github.com",
                            "objects.githubusercontent.com",
                            "release-assets.githubusercontent.com",
                        ],
                        endpoints.allow_loopback_http,
                    )?;
                    validate_http_url(
                        s_url,
                        &[
                            "github.com",
                            "objects.githubusercontent.com",
                            "release-assets.githubusercontent.com",
                        ],
                        endpoints.allow_loopback_http,
                    )?;
                    let raw_manifest = transport.fetch_bytes(m_url, MAX_MANIFEST_BYTES)?;
                    let raw_sig = transport.fetch_bytes(s_url, MAX_SIG_BYTES)?;
                    (raw_manifest, raw_sig, etag, false)
                }
            }
        }
    };

    let verified = verify_manifest_signature(&raw_manifest, &raw_sig, keyring)?;
    let manifest: ReleaseManifest = serde_json::from_slice(&raw_manifest)
        .map_err(|e| format!("malformed release-manifest.json: {e}"))?;
    manifest.validate(endpoints.allow_loopback_http)?;
    let _ = digest(&raw_manifest)?;
    Ok(DiscoveredRelease {
        manifest,
        verified,
        raw_manifest,
        raw_sig,
        etag,
        from_etag_cache,
    })
}
