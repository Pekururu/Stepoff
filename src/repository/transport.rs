use super::*;

pub(super) async fn download_autoconfig(
    source_url: &str,
) -> Result<RepositoryEndpoint, RepositoryError> {
    let parsed =
        Url::parse(source_url).map_err(|error| RepositoryError::InvalidUrl(error.to_string()))?;
    if parsed.scheme() == "ftp" {
        return ftp_endpoint(&parsed);
    }
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(RepositoryError::InsecureUrl);
    }

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|error| RepositoryError::Download(error.to_string()))?;

    let direct = fetch_async_bytes(&client, &parsed, MAX_AUTOCONFIG_SIZE).await;
    if let Ok(bytes) = &direct {
        if swifty::looks_like_json(bytes) {
            return swifty::decode_repo_json(bytes, &parsed, source_url);
        }
        if let Ok(endpoint) = decode_autoconfig(bytes, source_url) {
            return Ok(endpoint);
        }
    }

    // If the user gave a base URL (e.g. `https://mods.unit.org` or
    // `https://mods.unit.org/swifty/`), probe `repo.json` (Swifty) first, then
    // `.a3s/autoconfig` (Arma3Sync).
    let lower_path = parsed.path().to_ascii_lowercase();
    if !lower_path.ends_with("/repo.json") {
        let mut swifty_url = swifty::repo_base_url(&parsed);
        {
            let mut segments = swifty_url.path_segments_mut().map_err(|_| {
                RepositoryError::InvalidUrl("repository URL cannot contain paths".into())
            })?;
            segments.pop_if_empty();
            segments.push("repo.json");
        }
        if let Ok(bytes) = fetch_async_bytes(&client, &swifty_url, MAX_AUTOCONFIG_SIZE).await
            && swifty::looks_like_json(&bytes)
        {
            return swifty::decode_repo_json(&bytes, &swifty_url, source_url);
        }
    }
    if !lower_path.ends_with("/autoconfig") && !lower_path.ends_with("/repo.json") {
        let mut a3s_url = parsed.clone();
        a3s_url.set_query(None);
        a3s_url.set_fragment(None);
        if let Ok(mut segments) = a3s_url.path_segments_mut() {
            segments.pop_if_empty();
            segments.push(".a3s");
            segments.push("autoconfig");
        }
        if let Ok(bytes) = fetch_async_bytes(&client, &a3s_url, MAX_AUTOCONFIG_SIZE).await
            && let Ok(endpoint) = decode_autoconfig(&bytes, source_url)
        {
            return Ok(endpoint);
        }
    }

    match direct {
        Ok(bytes) => decode_autoconfig(&bytes, source_url),
        Err(error) => Err(error),
    }
}

async fn fetch_async_bytes(
    client: &reqwest::Client,
    url: &Url,
    limit: usize,
) -> Result<Vec<u8>, RepositoryError> {
    let mut request = client.get(url.clone());
    if !url.username().is_empty() {
        let user = percent_encoding::percent_decode_str(url.username())
            .decode_utf8()
            .map_err(|error| RepositoryError::InvalidUrl(error.to_string()))?;
        let pass = percent_encoding::percent_decode_str(url.password().unwrap_or_default())
            .decode_utf8()
            .map_err(|error| RepositoryError::InvalidUrl(error.to_string()))?;
        request = request.basic_auth(user.as_ref(), Some(pass.as_ref()));
    }
    let mut response = request
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| RepositoryError::Download(error.to_string()))?;
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(RepositoryError::TooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| RepositoryError::Download(error.to_string()))?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(RepositoryError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// `ftp://login:password@host:port/folder` names the repository itself: there
/// is no auto-config to ask. Imported Arma3Sync repositories use this.
pub(super) fn ftp_endpoint(url: &Url) -> Result<RepositoryEndpoint, RepositoryError> {
    let plain = |text: &str| {
        percent_encoding::percent_decode_str(text)
            .decode_utf8()
            .map(|text| text.into_owned())
            .map_err(|error| RepositoryError::InvalidUrl(error.to_string()))
    };
    let host = url
        .host_str()
        .ok_or_else(|| RepositoryError::InvalidUrl("no host".into()))?;
    let login = match plain(url.username())? {
        login if login.is_empty() => "anonymous".to_owned(),
        login => login,
    };
    Ok(RepositoryEndpoint {
        info: RepositoryInfo {
            name: host.to_owned(),
            protocol: "FTP".into(),
            host: format!("{host}{}", plain(url.path().trim_end_matches('/'))?),
            port: url.port().map(i32::from),
            path: None,
            anonymous: login.eq_ignore_ascii_case("anonymous"),
            source_url: crate::repository_store::shown_address(url.as_str()),
        },
        servers: Vec::new(),
        password: plain(url.password().unwrap_or_default())?,
        login,
        swifty: None,
    })
}

pub(super) fn make_transfer_endpoint(
    endpoint: &RepositoryEndpoint,
) -> Result<TransferEndpoint, RepositoryError> {
    let protocol = match endpoint.info.protocol.as_str() {
        "FTP" => TransferProtocol::Ftp,
        "HTTP" => TransferProtocol::Http,
        "HTTPS" => TransferProtocol::Https,
        "SWIFTY_HTTPS" => TransferProtocol::SwiftyHttps,
        "SWIFTY_HTTP" => TransferProtocol::SwiftyHttp,
        protocol => {
            return Err(RepositoryError::Unsupported(format!(
                "transfer protocol {protocol} is not implemented yet"
            )));
        }
    };
    let default_port = match protocol {
        TransferProtocol::Ftp => 21,
        TransferProtocol::Https | TransferProtocol::SwiftyHttps => 443,
        TransferProtocol::Http | TransferProtocol::SwiftyHttp => 80,
    };
    Ok(TransferEndpoint {
        protocol,
        host: endpoint.info.host.clone(),
        port: endpoint.info.port.unwrap_or(default_port),
        login: endpoint.login.clone(),
        password: endpoint.password.clone(),
        swifty: endpoint.swifty.clone(),
    })
}

pub(super) fn http_client(https_only: bool) -> Result<reqwest::blocking::Client, RepositoryError> {
    http_client_builder(https_only)
        .build()
        .map_err(|error| RepositoryError::Transfer(error.to_string()))
}

fn http_client_builder(https_only: bool) -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder()
        .connect_timeout(HTTPS_CONNECT_TIMEOUT)
        // For blocking responses this is applied to each network read, so a
        // healthy large download can run for hours while a stalled one stops.
        .timeout(HTTPS_READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if https_only && attempt.url().scheme() != "https" {
                attempt.error("HTTPS repository redirected to an insecure URL")
            } else if attempt.url().scheme() != "https" && attempt.url().scheme() != "http" {
                attempt.error("repository redirected to an unsupported URL scheme")
            } else if attempt.previous().len() >= 10 {
                attempt.error("too many repository redirects")
            } else {
                attempt.follow()
            }
        }))
}

#[cfg(test)]
fn https_client_builder() -> reqwest::blocking::ClientBuilder {
    http_client_builder(true)
}

pub(super) fn https_resource_url(
    endpoint: &TransferEndpoint,
    remote_path: &str,
) -> Result<Url, RepositoryError> {
    let expected_scheme = if matches!(
        endpoint.protocol,
        TransferProtocol::Http | TransferProtocol::SwiftyHttp
    ) {
        "http"
    } else {
        "https"
    };
    let default_port = if expected_scheme == "http" { 80 } else { 443 };
    let host = endpoint.host.trim();
    let base = if host.contains("://") {
        host.to_owned()
    } else {
        format!("{expected_scheme}://{host}")
    };
    let mut url = Url::parse(&base)
        .map_err(|error| RepositoryError::Transfer(format!("invalid repository host: {error}")))?;
    if url.scheme() != expected_scheme || url.cannot_be_a_base() {
        return Err(RepositoryError::Transfer(format!(
            "repository host is not a valid {} URL",
            expected_scheme.to_ascii_uppercase()
        )));
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(RepositoryError::Transfer(
            "repository host contains unsupported URL parts".into(),
        ));
    }
    let port = u16::try_from(endpoint.port)
        .map_err(|_| RepositoryError::Transfer("invalid repository port".into()))?;
    if port != default_port {
        url.set_port(Some(port))
            .map_err(|_| RepositoryError::Transfer("invalid repository port".into()))?;
    }
    {
        let mut segments = url.path_segments_mut().map_err(|_| {
            RepositoryError::Transfer("repository host cannot contain paths".into())
        })?;
        segments.pop_if_empty();
        segments.extend(remote_path.split('/').filter(|segment| !segment.is_empty()));
    }
    Ok(url)
}

pub(super) fn http_request(
    client: &reqwest::blocking::Client,
    endpoint: &TransferEndpoint,
    remote_path: &str,
    range: Option<&str>,
) -> Result<reqwest::blocking::Response, RepositoryError> {
    let url = https_resource_url(endpoint, remote_path)?;
    let mut request = client
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity");
    if let Some(range) = range {
        request = request.header(reqwest::header::RANGE, range);
    }
    if !endpoint.login.is_empty() {
        request = request.basic_auth(&endpoint.login, Some(&endpoint.password));
    }
    request
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| match error.status() {
            Some(reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::GONE) => {
                RepositoryError::NotFound(remote_path.to_owned())
            }
            _ => RepositoryError::Transfer(format!("{remote_path}: {error}")),
        })
}

pub(super) fn https_request(
    client: &reqwest::blocking::Client,
    endpoint: &TransferEndpoint,
    remote_path: &str,
) -> Result<reqwest::blocking::Response, RepositoryError> {
    http_request(client, endpoint, remote_path, None)
}

pub(super) fn fetch_http_bytes(
    client: &reqwest::blocking::Client,
    endpoint: &TransferEndpoint,
    remote_path: &str,
    max_size: usize,
) -> Result<Vec<u8>, RepositoryError> {
    let response = http_request(client, endpoint, remote_path, None)?;
    if response
        .content_length()
        .is_some_and(|size| size > max_size as u64)
    {
        return Err(RepositoryError::TooLarge);
    }
    let mut bytes = Vec::new();
    response
        .take(max_size as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| RepositoryError::Transfer(format!("{remote_path}: {error}")))?;
    if bytes.len() > max_size {
        return Err(RepositoryError::TooLarge);
    }
    Ok(bytes)
}

pub(super) fn fetch_https_bytes(
    client: &reqwest::blocking::Client,
    endpoint: &TransferEndpoint,
    remote_path: &str,
    max_size: usize,
) -> Result<Vec<u8>, RepositoryError> {
    fetch_http_bytes(client, endpoint, remote_path, max_size)
}

const SERVER_INFO: &str = ".a3s/serverinfo";

pub(super) fn fetch_repository_metadata(
    endpoint: &TransferEndpoint,
) -> Result<(SyncManifest, Vec<PublishedModset>), RepositoryError> {
    if let Some(swifty) = &endpoint.swifty {
        return swifty::fetch_swifty_metadata(endpoint, swifty);
    }
    if matches!(
        endpoint.protocol,
        TransferProtocol::Https | TransferProtocol::Http
    ) {
        let client = http_client(endpoint.protocol == TransferProtocol::Https)?;
        let manifest_bytes = fetch_http_bytes(&client, endpoint, ".a3s/sync", MAX_MANIFEST_SIZE)?;
        let events_bytes = fetch_http_bytes(&client, endpoint, ".a3s/events", MAX_AUTOCONFIG_SIZE)?;
        let info = fetch_http_bytes(&client, endpoint, SERVER_INFO, MAX_AUTOCONFIG_SIZE);
        let mut manifest = decode_manifest(&manifest_bytes)?;
        manifest.kept_folders = info.and_then(|bytes| decode_kept_folders(&bytes)).ok();
        return Ok((manifest, decode_events(&events_bytes)?));
    }

    let mut ftp = connect_ftp(endpoint)?;
    let manifest_bytes = fetch_ftp_bytes(&mut ftp, ".a3s/sync", MAX_MANIFEST_SIZE)?;
    let events_bytes = fetch_ftp_bytes(&mut ftp, ".a3s/events", MAX_AUTOCONFIG_SIZE)?;
    let info = fetch_ftp_bytes(&mut ftp, SERVER_INFO, MAX_AUTOCONFIG_SIZE);
    let _ = ftp.quit();
    let mut manifest = decode_manifest(&manifest_bytes)?;
    manifest.kept_folders = info.and_then(|bytes| decode_kept_folders(&bytes)).ok();
    Ok((manifest, decode_events(&events_bytes)?))
}

fn fetch_ftp_bytes(
    ftp: &mut FtpStream,
    path: &str,
    limit: usize,
) -> Result<Vec<u8>, RepositoryError> {
    ftp.retr(path, |reader| {
        let mut bytes = Vec::new();
        reader
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(FtpError::ConnectionError)?;
        if bytes.len() > limit {
            return Err(as_ftp_io_error(RepositoryError::TooLarge));
        }
        Ok(bytes)
    })
    .map_err(|error| RepositoryError::Transfer(error.to_string()))
}

pub(super) fn connect_ftp(endpoint: &TransferEndpoint) -> Result<FtpStream, RepositoryError> {
    let port = u16::try_from(endpoint.port)
        .map_err(|_| RepositoryError::Transfer("invalid FTP port".into()))?;
    let (host, folder) = endpoint
        .host
        .split_once('/')
        .unwrap_or((&endpoint.host, ""));
    let address = (host, port)
        .to_socket_addrs()
        .map_err(|error| RepositoryError::Transfer(error.to_string()))?
        .next()
        .ok_or_else(|| RepositoryError::Transfer("host did not resolve".into()))?;
    let mut ftp = FtpStream::connect_timeout(address, Duration::from_secs(10))
        .map_err(|error| RepositoryError::Transfer(error.to_string()))?;
    ftp = ftp.passive_stream_builder(|address| {
        let stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(10))
            .map_err(FtpError::ConnectionError)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .map_err(FtpError::ConnectionError)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(20)))
            .map_err(FtpError::ConnectionError)?;
        Ok(stream)
    });
    ftp.get_ref()
        .set_read_timeout(Some(Duration::from_secs(20)))
        .map_err(|error| RepositoryError::Transfer(error.to_string()))?;
    ftp.get_ref()
        .set_write_timeout(Some(Duration::from_secs(20)))
        .map_err(|error| RepositoryError::Transfer(error.to_string()))?;
    ftp.login(&endpoint.login, &endpoint.password)
        .map_err(|error| RepositoryError::Transfer(error.to_string()))?;
    ftp.transfer_type(FileType::Binary)
        .map_err(|error| RepositoryError::Transfer(error.to_string()))?;
    if !folder.is_empty() {
        ftp.cwd(format!("/{folder}"))
            .map_err(|error| RepositoryError::Transfer(error.to_string()))?;
    }
    Ok(ftp)
}

/// Caps concurrent local `zsync` block-matching scans so 16 download workers do
/// not hold 16 multi-megabyte scan buffers and thrash the drive at once.
const MAX_PARALLEL_ZSYNC: usize = 3;

pub(super) struct ZsyncGate {
    active: Mutex<usize>,
    signal: Condvar,
}

impl ZsyncGate {
    fn new() -> Self {
        Self {
            active: Mutex::new(0),
            signal: Condvar::new(),
        }
    }

    fn acquire<'a>(
        &'a self,
        control: &SyncControl,
        failed: &AtomicBool,
    ) -> Result<ZsyncPermit<'a>, RepositoryError> {
        let mut guard = self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        while *guard >= MAX_PARALLEL_ZSYNC {
            control.checkpoint()?;
            if failed.load(Ordering::Acquire) {
                return Err(RepositoryError::Cancelled);
            }
            let (next, _) = self
                .signal
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap_or_else(|error| error.into_inner());
            guard = next;
        }
        *guard += 1;
        Ok(ZsyncPermit { gate: self })
    }
}

struct ZsyncPermit<'a> {
    gate: &'a ZsyncGate,
}

impl Drop for ZsyncPermit<'_> {
    fn drop(&mut self) {
        let mut guard = self
            .gate
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *guard = guard.saturating_sub(1);
        self.gate.signal.notify_one();
    }
}

/// Shared token-bucket bandwidth cap across concurrent download workers.
pub(super) struct BandwidthLimiter {
    max_bytes_per_sec: u64,
    state: Mutex<(f64, Instant)>,
}

impl BandwidthLimiter {
    fn from_kbps(kbps: Option<u32>) -> Option<Self> {
        let bytes_per_sec = u64::from(kbps.filter(|v| *v > 0)?).saturating_mul(1024);
        Some(Self {
            max_bytes_per_sec: bytes_per_sec,
            state: Mutex::new((bytes_per_sec as f64, Instant::now())),
        })
    }

    fn consume(
        &self,
        bytes: u64,
        control: &SyncControl,
        failed: &AtomicBool,
    ) -> Result<(), RepositoryError> {
        if bytes == 0 || self.max_bytes_per_sec == 0 {
            return Ok(());
        }
        let rate = self.max_bytes_per_sec as f64;
        let burst = rate.max(256.0 * 1024.0);
        loop {
            control.checkpoint()?;
            if failed.load(Ordering::Acquire) {
                return Err(RepositoryError::Cancelled);
            }
            let wait = {
                let mut guard = self.state.lock().unwrap_or_else(|error| error.into_inner());
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(guard.1).as_secs_f64();
                guard.0 = (guard.0 + elapsed * rate).min(burst);
                guard.1 = now;
                if guard.0 >= bytes as f64 {
                    guard.0 -= bytes as f64;
                    None
                } else {
                    let deficit = bytes as f64 - guard.0;
                    Some(Duration::from_secs_f64((deficit / rate).clamp(0.005, 0.05)))
                }
            };
            match wait {
                None => return Ok(()),
                Some(delay) => std::thread::sleep(delay),
            }
        }
    }
}

pub(super) fn stage_downloads<F>(
    endpoint: &TransferEndpoint,
    entries: &[&ManifestEntry],
    staging_root: &Directory,
    total_bytes: u64,
    control: &SyncControl,
    on_progress: &F,
) -> Result<u64, RepositoryError>
where
    F: Fn(SyncProgress) + Sync,
{
    let saved_limits = crate::launcher_options::load().ok();
    let configured_parallel = saved_limits
        .as_ref()
        .and_then(|s| s.max_parallel_downloads)
        .map(usize::from)
        .unwrap_or(MAX_PARALLEL_DOWNLOADS)
        .clamp(1, MAX_PARALLEL_DOWNLOADS);
    let worker_count = download_worker_count(entries.len()).min(configured_parallel);
    let limiter =
        BandwidthLimiter::from_kbps(saved_limits.as_ref().and_then(|s| s.max_download_kbps));
    // Largest first. Half the workers start at the small end, so the many small
    // files pass while the big ones fill the line.
    let queue = Mutex::new(
        entries
            .iter()
            .map(|entry| (*entry, 0_u32))
            .collect::<std::collections::VecDeque<_>>(),
    );
    let queue = || queue.lock().unwrap_or_else(|error| error.into_inner());
    let connected = AtomicUsize::new(0);
    let https = match endpoint.protocol {
        TransferProtocol::Ftp => None,
        TransferProtocol::Https | TransferProtocol::SwiftyHttps => Some(http_client(true)?),
        TransferProtocol::Http | TransferProtocol::SwiftyHttp => Some(http_client(false)?),
    };
    let completed_files = AtomicUsize::new(0);
    let downloaded_bytes = AtomicU64::new(0);
    let reused_bytes = AtomicU64::new(0);
    let failed = AtomicBool::new(false);
    let failure = Mutex::new(None::<RepositoryError>);
    let progress_gate = Mutex::new((0_u64, Instant::now()));
    let zsync_gate = ZsyncGate::new();

    on_progress(SyncProgress {
        phase: SyncPhase::Downloading,
        downloaded_bytes: 0,
        total_bytes,
        completed_files: 0,
        total_files: entries.len(),
        current_file: None,
    });

    let work = |small_first: bool| -> Result<(), RepositoryError> {
        let mut ftp = None;
        let mut refused = 0;
        loop {
            control.checkpoint()?;
            if failed.load(Ordering::Acquire) {
                break;
            }
            if https.is_none() && ftp.is_none() {
                match connect_ftp(endpoint) {
                    Ok(connection) => {
                        connected.fetch_add(1, Ordering::AcqRel);
                        ftp = Some(connection);
                    }
                    // Servers may limit connections; the others carry on.
                    Err(_) if connected.load(Ordering::Acquire) > 0 => break,
                    Err(error) => {
                        refused += 1;
                        if refused == MAX_ATTEMPTS {
                            return Err(error);
                        }
                        wait_to_retry(refused, control, &failed)?;
                        continue;
                    }
                }
                refused = 0;
            }
            let next = if small_first {
                queue().pop_back()
            } else {
                queue().pop_front()
            };
            let Some((entry, attempts)) = next else {
                break;
            };
            let result = if let Some(client) = &https {
                download_entry_https(
                    client,
                    endpoint,
                    entry,
                    staging_root,
                    total_bytes,
                    entries.len(),
                    control,
                    &failed,
                    &downloaded_bytes,
                    &reused_bytes,
                    &completed_files,
                    &progress_gate,
                    &zsync_gate,
                    limiter.as_ref(),
                    on_progress,
                )
            } else if let Some(ftp) = &mut ftp {
                download_entry(
                    ftp,
                    entry,
                    staging_root,
                    total_bytes,
                    entries.len(),
                    control,
                    &failed,
                    &downloaded_bytes,
                    &completed_files,
                    &progress_gate,
                    limiter.as_ref(),
                    on_progress,
                )
            } else {
                break;
            };
            if let Err(error) = result {
                control.checkpoint()?;
                let attempts = attempts + 1;
                if matches!(
                    error,
                    RepositoryError::Cancelled | RepositoryError::Local(_)
                ) || attempts == MAX_ATTEMPTS
                {
                    return Err(error);
                }
                // The connection is in an unknown state after a failure.
                if ftp.take().is_some() {
                    connected.fetch_sub(1, Ordering::AcqRel);
                }
                wait_to_retry(attempts, control, &failed)?;
                queue().push_front((entry, attempts));
            }
        }
        if let Some(mut ftp) = ftp {
            connected.fetch_sub(1, Ordering::AcqRel);
            let _ = ftp.quit();
        }
        Ok(())
    };
    // A file can return to the queue just after the last worker saw it empty.
    while !failed.load(Ordering::Acquire) && !queue().is_empty() {
        std::thread::scope(|scope| {
            let workers = (0..worker_count)
                .map(|index| {
                    let (work, failure, failed) = (&work, &failure, &failed);
                    scope.spawn(move || {
                        if let Err(error) = work(index % 2 == 1) {
                            if let Ok(mut first) = failure.lock()
                                && first.is_none()
                            {
                                *first = Some(error);
                            }
                            failed.store(true, Ordering::Release);
                        }
                    })
                })
                .collect::<Vec<_>>();
            for worker in workers {
                if worker.join().is_err() {
                    failed.store(true, Ordering::Release);
                    if let Ok(mut first) = failure.lock()
                        && first.is_none()
                    {
                        *first = Some(RepositoryError::Sync(
                            "a repository download worker stopped unexpectedly".into(),
                        ));
                    }
                }
            }
        });
    }

    let mut failure = failure
        .lock()
        .map_err(|_| RepositoryError::Sync("download state lock was poisoned".into()))?;
    if let Some(error) = failure.take() {
        Err(error)
    } else {
        Ok(reused_bytes.load(Ordering::Acquire))
    }
}

fn wait_to_retry(
    attempts: u32,
    control: &SyncControl,
    failed: &AtomicBool,
) -> Result<(), RepositoryError> {
    let end = Instant::now() + Duration::from_secs(1 << (attempts - 1));
    while Instant::now() < end {
        control.checkpoint()?;
        if failed.load(Ordering::Acquire) {
            return Err(RepositoryError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

enum FileDigest {
    Sha1(Sha1),
    Swifty(swifty::SwiftyPartHasher),
}

/// Hashes a file while it is written, so it need not be read back.
struct HashedFile {
    file: std::fs::File,
    digest: FileDigest,
}

impl HashedFile {
    fn create(
        root: &Directory,
        path: &Path,
        entry: &ManifestEntry,
    ) -> Result<Self, RepositoryError> {
        let digest = if entry.swifty_checksum.is_some() {
            FileDigest::Swifty(swifty::SwiftyPartHasher::new(&entry.swifty_parts))
        } else {
            FileDigest::Sha1(Sha1::new())
        };
        Ok(Self {
            file: root.create(path).map_err(local_error)?,
            digest,
        })
    }

    /// `stream_exact` has already checked the size.
    fn finish(mut self, entry: &ManifestEntry) -> Result<(), RepositoryError> {
        self.file.flush().map_err(local_error)?;
        let matches = match self.digest {
            FileDigest::Swifty(hasher) => match &entry.swifty_checksum {
                Some(expected) => {
                    let (hex, parts_ok) = hasher.finish();
                    parts_ok && hex.eq_ignore_ascii_case(expected)
                }
                None => entry.size == 0,
            },
            FileDigest::Sha1(digest) => match &entry.sha1 {
                Some(expected) => format!("{:x}", digest.finalize()).eq_ignore_ascii_case(expected),
                None => entry.size == 0,
            },
        };
        if matches {
            Ok(())
        } else {
            Err(RepositoryError::Outdated(
                entry.local_path.display().to_string(),
            ))
        }
    }
}

impl Write for HashedFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = self.file.write(bytes)?;
        match &mut self.digest {
            FileDigest::Sha1(digest) => digest.update(&bytes[..count]),
            FileDigest::Swifty(hasher) => hasher.update(&bytes[..count]),
        }
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

pub(super) fn stream_exact<R, W, B, A>(
    reader: &mut R,
    writer: &mut W,
    expected: u64,
    label: &str,
    mut before_read: B,
    mut after_write: A,
) -> Result<(), RepositoryError>
where
    R: Read + ?Sized,
    W: Write,
    B: FnMut() -> Result<(), RepositoryError>,
    A: FnMut(usize) -> Result<(), RepositoryError>,
{
    let mut received = 0_u64;
    let mut buffer = [0_u8; 256 * 1024];
    loop {
        before_read()?;
        let count = reader
            .read(&mut buffer)
            .map_err(|error| RepositoryError::Transfer(format!("{label}: {error}")))?;
        if count == 0 {
            break;
        }
        received = received.saturating_add(count as u64);
        if received > expected {
            return Err(RepositoryError::Outdated(label.to_owned()));
        }
        writer
            .write_all(&buffer[..count])
            .map_err(|error| RepositoryError::Sync(error.to_string()))?;
        after_write(count)?;
    }
    if received != expected {
        return Err(RepositoryError::Outdated(label.to_owned()));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn download_entry_https<F>(
    client: &reqwest::blocking::Client,
    endpoint: &TransferEndpoint,
    entry: &ManifestEntry,
    staging_root: &Directory,
    total_bytes: u64,
    total_files: usize,
    control: &SyncControl,
    failed: &AtomicBool,
    downloaded_bytes: &AtomicU64,
    reused_bytes: &AtomicU64,
    completed_files: &AtomicUsize,
    progress_gate: &Mutex<(u64, Instant)>,
    zsync_gate: &ZsyncGate,
    limiter: Option<&BandwidthLimiter>,
    on_progress: &F,
) -> Result<(), RepositoryError>
where
    F: Fn(SyncProgress) + Sync,
{
    let ready = staging_path(entry);
    let target = ready.with_extension("part");
    let remove_target = || match staging_root.remove_unsynced(&target) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(local_error(error)),
    };
    remove_target()?;
    let remote = entry.remote_path.to_string_lossy().replace('\\', "/");
    let current_file = entry.local_path.to_string_lossy().into_owned();
    emit_download_progress(
        downloaded_bytes,
        completed_files,
        total_bytes,
        total_files,
        &current_file,
        progress_gate,
        on_progress,
        true,
    )?;
    let before_read = || {
        control.checkpoint()?;
        if failed.load(Ordering::Acquire) {
            Err(RepositoryError::Cancelled)
        } else {
            Ok(())
        }
    };
    // Taken back out of the progress when this attempt fails.
    let counted = std::cell::Cell::new(0);
    let after_write = |count: u64| {
        if let Some(limiter) = limiter {
            limiter.consume(count, control, failed)?;
        }
        downloaded_bytes.fetch_add(count, Ordering::AcqRel);
        counted.set(counted.get() + count);
        emit_download_progress(
            downloaded_bytes,
            completed_files,
            total_bytes,
            total_files,
            &current_file,
            progress_gate,
            on_progress,
            false,
        )
    };

    if swifty::worth_trying_delta(endpoint, entry) {
        let _permit = zsync_gate.acquire(control, failed)?;
        let mut credit = swifty::DeltaCredit::default();
        let built = swifty::build_partial(
            client,
            endpoint,
            entry,
            staging_root,
            &target,
            control,
            &mut before_read.clone(),
            &mut credit,
            &mut after_write.clone(),
        )
        .and_then(|built| {
            if built {
                verify_entry(staging_root, &target, entry, control)?;
            }
            Ok(built)
        });
        match built {
            Ok(true) => {
                reused_bytes.fetch_add(credit.reused, Ordering::AcqRel);
                return finish_download(
                    staging_root,
                    &target,
                    &ready,
                    downloaded_bytes,
                    completed_files,
                    total_bytes,
                    total_files,
                    &current_file,
                    progress_gate,
                    on_progress,
                );
            }
            Err(RepositoryError::Cancelled) => return Err(RepositoryError::Cancelled),
            Ok(false) | Err(_) => {
                downloaded_bytes.fetch_sub(counted.take(), Ordering::AcqRel);
                remove_target()?;
            }
        }
    }

    if zsync::worth_trying(endpoint, entry) {
        let _permit = zsync_gate.acquire(control, failed)?;
        let mut credit = zsync::Credit::default();
        let built = zsync::build_partial(
            client,
            endpoint,
            entry,
            staging_root,
            &target,
            control,
            &mut before_read.clone(),
            &mut credit,
            &mut after_write.clone(),
        )
        .and_then(|built| {
            if built {
                verify_file(
                    staging_root,
                    &target,
                    entry.size,
                    entry.sha1.as_deref(),
                    control,
                )?;
            }
            Ok(built)
        });
        match built {
            Ok(true) => {
                reused_bytes.fetch_add(credit.reused, Ordering::AcqRel);
                return finish_download(
                    staging_root,
                    &target,
                    &ready,
                    downloaded_bytes,
                    completed_files,
                    total_bytes,
                    total_files,
                    &current_file,
                    progress_gate,
                    on_progress,
                );
            }
            Err(RepositoryError::Cancelled) => return Err(RepositoryError::Cancelled),
            // Anything else falls back to downloading the whole file.
            Ok(false) | Err(_) => {
                downloaded_bytes.fetch_sub(counted.take(), Ordering::AcqRel);
                remove_target()?;
            }
        }
    }

    let result = (|| {
        let mut file = HashedFile::create(staging_root, &target, entry)?;
        let mut response = https_request(client, endpoint, &remote).map_err(|error| {
            // The metadata came from the same server, so only this file is gone.
            match error {
                RepositoryError::NotFound(path) => RepositoryError::Outdated(path),
                error => error,
            }
        })?;
        if response
            .content_length()
            .is_some_and(|size| size != entry.size)
        {
            return Err(RepositoryError::Outdated(remote.clone()));
        }
        stream_exact(
            &mut response,
            &mut file,
            entry.size,
            &remote,
            before_read,
            |count| after_write(count as u64),
        )?;
        control.checkpoint()?;
        file.finish(entry)
    })();
    if let Err(error) = result {
        downloaded_bytes.fetch_sub(counted.take(), Ordering::AcqRel);
        return Err(error);
    }
    finish_download(
        staging_root,
        &target,
        &ready,
        downloaded_bytes,
        completed_files,
        total_bytes,
        total_files,
        &current_file,
        progress_gate,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_download<F>(
    staging_root: &Directory,
    target: &Path,
    ready: &Path,
    downloaded_bytes: &AtomicU64,
    completed_files: &AtomicUsize,
    total_bytes: u64,
    total_files: usize,
    current_file: &str,
    progress_gate: &Mutex<(u64, Instant)>,
    on_progress: &F,
) -> Result<(), RepositoryError>
where
    F: Fn(SyncProgress) + Sync,
{
    staging_root
        .rename_unsynced(target, ready)
        .map_err(local_error)?;
    completed_files.fetch_add(1, Ordering::AcqRel);
    emit_download_progress(
        downloaded_bytes,
        completed_files,
        total_bytes,
        total_files,
        current_file,
        progress_gate,
        on_progress,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn download_entry<F>(
    ftp: &mut FtpStream,
    entry: &ManifestEntry,
    staging_root: &Directory,
    total_bytes: u64,
    total_files: usize,
    control: &SyncControl,
    failed: &AtomicBool,
    downloaded_bytes: &AtomicU64,
    completed_files: &AtomicUsize,
    progress_gate: &Mutex<(u64, Instant)>,
    limiter: Option<&BandwidthLimiter>,
    on_progress: &F,
) -> Result<(), RepositoryError>
where
    F: Fn(SyncProgress) + Sync,
{
    let ready = staging_path(entry);
    let target = ready.with_extension("part");
    match staging_root.remove_unsynced(&target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(local_error(error)),
    }
    let mut file = HashedFile::create(staging_root, &target, entry)?;
    let remote = entry.remote_path.to_string_lossy().replace('\\', "/");
    let current_file = entry.local_path.to_string_lossy().into_owned();
    emit_download_progress(
        downloaded_bytes,
        completed_files,
        total_bytes,
        total_files,
        &current_file,
        progress_gate,
        on_progress,
        true,
    )?;

    // Taken back out of the progress when this attempt fails.
    let counted = std::cell::Cell::new(0);
    let mut other_size = false;
    let result = ftp
        .retr(&remote, |reader| {
            let streamed = stream_exact(
                reader,
                &mut file,
                entry.size,
                &remote,
                || {
                    control.checkpoint()?;
                    if failed.load(Ordering::Acquire) {
                        Err(RepositoryError::Cancelled)
                    } else {
                        Ok(())
                    }
                },
                |count| {
                    if let Some(limiter) = limiter {
                        limiter.consume(count as u64, control, failed)?;
                    }
                    downloaded_bytes.fetch_add(count as u64, Ordering::AcqRel);
                    counted.set(counted.get() + count as u64);
                    emit_download_progress(
                        downloaded_bytes,
                        completed_files,
                        total_bytes,
                        total_files,
                        &current_file,
                        progress_gate,
                        on_progress,
                        false,
                    )
                },
            );
            match streamed {
                // The server's reply tells whether this was the whole file.
                Err(RepositoryError::Outdated(_)) => {
                    other_size = true;
                    Ok(())
                }
                other => other.map_err(as_ftp_io_error),
            }
        })
        .map_err(|error| match error {
            FtpError::UnexpectedResponse(response)
                if response.status == suppaftp::Status::FileUnavailable =>
            {
                RepositoryError::Outdated(remote.clone())
            }
            // Everything listed arrived and there was more.
            _ if other_size && counted.get() == entry.size => {
                RepositoryError::Outdated(remote.clone())
            }
            error => RepositoryError::Transfer(format!("{remote}: {error}")),
        })
        .and_then(|()| match other_size {
            true => Err(RepositoryError::Outdated(remote.clone())),
            false => Ok(()),
        })
        .and_then(|()| control.checkpoint())
        .and_then(|()| file.finish(entry));
    if let Err(error) = result {
        downloaded_bytes.fetch_sub(counted.take(), Ordering::AcqRel);
        return Err(error);
    }
    finish_download(
        staging_root,
        &target,
        &ready,
        downloaded_bytes,
        completed_files,
        total_bytes,
        total_files,
        &current_file,
        progress_gate,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_download_progress<F>(
    downloaded_bytes: &AtomicU64,
    completed_files: &AtomicUsize,
    total_bytes: u64,
    total_files: usize,
    current_file: &str,
    progress_gate: &Mutex<(u64, Instant)>,
    on_progress: &F,
    force: bool,
) -> Result<(), RepositoryError>
where
    F: Fn(SyncProgress),
{
    let mut gate = progress_gate
        .lock()
        .map_err(|_| RepositoryError::Sync("download progress lock was poisoned".into()))?;
    let current_bytes = downloaded_bytes.load(Ordering::Acquire);
    if force
        || current_bytes.saturating_sub(gate.0) >= 1024 * 1024
        || gate.1.elapsed() >= Duration::from_millis(100)
    {
        on_progress(SyncProgress {
            phase: SyncPhase::Downloading,
            downloaded_bytes: current_bytes,
            total_bytes,
            completed_files: completed_files.load(Ordering::Acquire),
            total_files,
            current_file: Some(current_file.to_owned()),
        });
        *gate = (current_bytes, Instant::now());
    }
    Ok(())
}

pub(super) fn as_ftp_io_error(error: RepositoryError) -> FtpError {
    FtpError::ConnectionError(std::io::Error::other(error.to_string()))
}

pub(super) fn download_worker_count(file_count: usize) -> usize {
    file_count.clamp(1, MAX_PARALLEL_DOWNLOADS)
}

#[cfg(test)]
mod https_tests {
    use super::*;
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use std::{io::BufRead, net::TcpListener};

    #[test]
    fn https_metadata_and_full_file_recover_after_a_truncated_transfer() {
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
        let client = https_client_builder()
            .no_proxy()
            .add_root_certificate(reqwest::Certificate::from_der(cert.der()).unwrap())
            .build()
            .unwrap();
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
            )
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = TransferEndpoint {
            protocol: TransferProtocol::Https,
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port().into(),
            login: String::new(),
            password: String::new(),
            swifty: None,
        };
        let server = std::thread::spawn(move || {
            let metadata: &[u8] = include_bytes!("../../tests/fixtures/sync.gz");
            let responses: [(&str, usize, &[u8]); 3] = [
                ("/.a3s/sync", metadata.len(), metadata),
                ("/@Bravo/file.pbo", 5, b"br"),
                ("/@Bravo/file.pbo", 5, b"bravo"),
            ];
            for (path, length, body) in responses {
                let (socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let session = rustls::ServerConnection::new(config.clone()).unwrap();
                let mut stream = rustls::StreamOwned::new(session, socket);
                let mut reader = std::io::BufReader::new(&mut stream);
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                assert_eq!(request.trim_end(), format!("GET {path} HTTP/1.1"));
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                stream.write_all(body).unwrap();
                stream.conn.send_close_notify();
                stream.flush().unwrap();
            }
        });

        let metadata =
            fetch_https_bytes(&client, &endpoint, ".a3s/sync", MAX_MANIFEST_SIZE).unwrap();
        let manifest = decode_manifest(&metadata).unwrap();
        let entry = manifest
            .entries
            .iter()
            .find(|entry| entry.addon_name == "@Bravo")
            .unwrap();
        let destination = tempfile::tempdir().unwrap();
        let root = Directory::open(destination.path()).unwrap();
        root.write_atomic(&entry.local_path, b"prior").unwrap();
        let control = SyncControl::new();
        let plan = build_sync_plan_controlled(
            &manifest,
            &["@Bravo".to_owned()],
            &root,
            true,
            &control,
            &|_| {},
        )
        .unwrap();
        assert_eq!(plan.replacement_files, 1);
        let download = || {
            download_entry_https(
                &client,
                &endpoint,
                entry,
                &root,
                entry.size,
                1,
                &SyncControl::new(),
                &AtomicBool::new(false),
                &AtomicU64::new(0),
                &AtomicU64::new(0),
                &AtomicUsize::new(0),
                &Mutex::new((0, Instant::now())),
                &ZsyncGate::new(),
                None,
                &|_| {},
            )
        };
        assert!(download().is_err());
        assert!(!destination.path().join(staging_path(entry)).exists());
        assert_eq!(
            std::fs::read(destination.path().join(&entry.local_path)).unwrap(),
            b"prior"
        );
        download().unwrap();
        verify_file(
            &root,
            &staging_path(entry),
            entry.size,
            entry.sha1.as_deref(),
            &SyncControl::new(),
        )
        .unwrap();
        let result = download_and_install(
            &endpoint,
            &manifest,
            &plan,
            destination.path(),
            &root,
            &control,
            &|_| {},
        )
        .unwrap();
        assert_eq!(result.installed_files, 1);
        assert_eq!(
            std::fs::read(destination.path().join(&entry.local_path)).unwrap(),
            b"bravo"
        );
        server.join().unwrap();
    }
}

#[cfg(test)]
mod ftp_tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn server(contents: Vec<u8>) -> (TransferEndpoint, std::thread::JoinHandle<()>) {
        fixture_server(1, move |_| contents.clone())
    }

    fn fixture_server(
        sessions: usize,
        contents: impl Fn(&str) -> Vec<u8> + Send + 'static,
    ) -> (TransferEndpoint, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            for _ in 0..sessions {
                let (mut control, _) = listener.accept().unwrap();
                control
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(control.try_clone().unwrap());
                control.write_all(b"220 Fixture server\r\n").unwrap();
                let mut passive = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    match line.split_whitespace().next().unwrap_or("") {
                        "USER" => control.write_all(b"230 Logged in\r\n").unwrap(),
                        "TYPE" => control.write_all(b"200 Binary\r\n").unwrap(),
                        command @ ("PASV" | "EPSV") => {
                            let data = TcpListener::bind("127.0.0.1:0").unwrap();
                            let port = data.local_addr().unwrap().port();
                            let response = if command == "EPSV" {
                                format!("229 Entering Extended Passive Mode (|||{port}|)\r\n")
                            } else {
                                format!(
                                    "227 Entering Passive Mode (127,0,0,1,{},{})\r\n",
                                    port / 256,
                                    port % 256
                                )
                            };
                            control.write_all(response.as_bytes()).unwrap();
                            passive = Some(data);
                        }
                        "RETR" => {
                            control.write_all(b"150 Opening data\r\n").unwrap();
                            let (mut stream, _) = passive.take().unwrap().accept().unwrap();
                            stream
                                .set_write_timeout(Some(Duration::from_secs(3)))
                                .unwrap();
                            let (_, path) = line.trim_end().split_once(' ').unwrap();
                            let _ = stream.write_all(&contents(path.trim_start_matches('/')));
                            drop(stream);
                            let _ = control.write_all(b"226 Complete\r\n");
                        }
                        "QUIT" => {
                            let _ = control.write_all(b"221 Goodbye\r\n");
                            break;
                        }
                        _ => {
                            control.write_all(b"500 Unsupported\r\n").unwrap();
                        }
                    }
                }
            }
        });
        (
            TransferEndpoint {
                protocol: TransferProtocol::Ftp,
                host: "127.0.0.1".into(),
                port: i32::from(port),
                login: "anonymous".into(),
                password: String::new(),
                swifty: None,
            },
            worker,
        )
    }

    #[test]
    fn installs_updates_where_arma3sync_put_the_addon() {
        let (endpoint, ftp) = fixture_server(2, |path| match path {
            "Unit/Core/@Test/addons/a.pbo" => b"new".to_vec(),
            "Unit/Core/@Test/keys/b.bikey" => b"key".to_vec(),
            _ => panic!("unexpected FTP request for {path}"),
        });
        let nested = |file: &str, contents: &[u8]| ManifestEntry {
            remote_path: format!("Unit/Core/@Test/{file}").into(),
            local_path: format!("@Test/{file}").into(),
            addon_name: "@Test".into(),
            addon_remote_root: "Unit/Core/@Test".into(),
            size: contents.len() as u64,
            compressed_size: 0,
            sha1: Some(format!("{:x}", Sha1::digest(contents))),
            compressed: false,
            swifty_checksum: None,
            swifty_parts: Vec::new(),
        };
        let mut manifest = SyncManifest {
            kept_folders: None,
            summary: ManifestSummary {
                directories: 5,
                files: 2,
                total_bytes: 6,
                compressed_files: 0,
                addon_roots: 1,
                unhashed_files: 0,
            },
            entries: vec![
                nested("addons/a.pbo", b"new"),
                nested("keys/b.bikey", b"key"),
            ],
        };
        let destination = tempfile::tempdir().unwrap();
        let addon = destination.path().join("Unit/Core/@Test");
        std::fs::create_dir_all(addon.join("addons")).unwrap();
        std::fs::write(addon.join("addons/a.pbo"), b"old one").unwrap();
        manifest.place_addons(destination.path());

        let root = Directory::open(destination.path()).unwrap();
        let control = SyncControl::new();
        let selected = ["@Test".to_owned()];
        let plan = || {
            build_sync_plan_controlled(&manifest, &selected, &root, true, &control, &|_| {})
                .unwrap()
        };
        assert_eq!(plan().operations.len(), 2);
        // File by file, as the fixture server takes one connection at a time.
        for _ in 0..2 {
            let mut one = plan();
            one.operations.truncate(1);
            let path = destination.path();
            download_and_install(&endpoint, &manifest, &one, path, &root, &control, &|_| {})
                .unwrap();
        }
        assert_eq!(std::fs::read(addon.join("addons/a.pbo")).unwrap(), b"new");
        assert_eq!(std::fs::read(addon.join("keys/b.bikey")).unwrap(), b"key");
        assert!(!destination.path().join("@Test").exists(), "no second copy");
        assert!(plan().operations.is_empty());
        ftp.join().unwrap();
    }

    #[tokio::test]
    async fn checks_then_installs_only_the_selected_addon() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let downloads = Arc::new(AtomicUsize::new(0));
        let counter = downloads.clone();
        let (endpoint, ftp) = fixture_server(4, move |path| match path {
            ".a3s/sync" => include_bytes!("../../tests/fixtures/sync.gz").to_vec(),
            ".a3s/events" => include_bytes!("../../tests/fixtures/events.gz").to_vec(),
            ".a3s/serverinfo" => b"unreadable".to_vec(),
            "@Bravo/file.pbo" => {
                counter.fetch_add(1, Ordering::Relaxed);
                b"bravo".to_vec()
            }
            _ => panic!("unexpected FTP request for {path}"),
        });

        let mut metadata = Vec::new();
        flate2::read::GzDecoder::new(
            include_bytes!("../../tests/fixtures/autoconfig.gz").as_slice(),
        )
        .read_to_end(&mut metadata)
        .unwrap();
        for (original, fixture) in [
            ("repo.example.test", "127.0.0.1".to_owned()),
            ("21", endpoint.port.to_string()),
        ] {
            let serialized = |text: &str| {
                let mut bytes = vec![0x74];
                bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
                bytes.extend_from_slice(text.as_bytes());
                bytes
            };
            let old = serialized(original);
            let start = metadata
                .windows(old.len())
                .position(|value| value == old)
                .unwrap();
            metadata.splice(start..start + old.len(), serialized(&fixture));
        }
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(&metadata).unwrap();
        let body = gzip.finish().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/autoconfig", listener.local_addr().unwrap());
        let http = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        let destination = tempfile::tempdir().unwrap();
        let path = destination.path().to_path_buf();
        let selected = vec!["@Bravo".to_owned()];
        let plan = plan_sync(
            &url,
            selected.clone(),
            path.clone(),
            true,
            Arc::new(SyncControl::new()),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(plan.download_files, 1);
        assert_eq!(downloads.load(Ordering::Relaxed), 0);
        assert!(!path.join("@Bravo").exists());

        // Which files the repository protects is unknown, so none is deleted.
        let old = path.join("@Bravo/old.pbo");
        std::fs::create_dir(path.join("@Bravo")).unwrap();
        std::fs::write(&old, b"old").unwrap();
        let result = execute_sync(
            &url,
            selected.clone(),
            path.clone(),
            Arc::new(SyncControl::new()),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!((result.installed_files, result.deleted_files), (1, 0));
        assert!(old.exists());
        assert_eq!(
            std::fs::read(path.join("@Bravo/file.pbo")).unwrap(),
            b"bravo"
        );
        assert!(!path.join("@Alpha").exists());
        assert_eq!(downloads.load(Ordering::Relaxed), 1);

        let plan = plan_sync(
            &url,
            selected,
            path,
            true,
            Arc::new(SyncControl::new()),
            |_| {},
        )
        .await
        .unwrap();
        assert!(plan.operations.is_empty());
        assert_eq!(plan.extra_files.len(), 1);
        http.join().unwrap();
        ftp.join().unwrap();
    }

    #[test]
    fn ftp_rejects_oversized_and_truncated_files_before_installing() {
        for contents in [b"data".to_vec(), b"da".to_vec(), b"dataEXTRA".to_vec()] {
            let valid = contents == b"data";
            let (endpoint, worker) = server(contents);
            let mut ftp = connect_ftp(&endpoint).unwrap();
            let temp = tempfile::tempdir().unwrap();
            let root = Directory::open(temp.path()).unwrap();
            let entry = ManifestEntry {
                remote_path: "@Test/file".into(),
                local_path: "@Test/file".into(),
                addon_name: "@Test".into(),
                addon_remote_root: "@Test".into(),
                size: 4,
                compressed_size: 0,
                sha1: Some(format!("{:x}", Sha1::digest(b"data"))),
                compressed: false,
                swifty_checksum: None,
                swifty_parts: Vec::new(),
            };
            let result = download_entry(
                &mut ftp,
                &entry,
                &root,
                4,
                1,
                &SyncControl::new(),
                &AtomicBool::new(false),
                &AtomicU64::new(0),
                &AtomicUsize::new(0),
                &Mutex::new((0, Instant::now())),
                None,
                &|_| {},
            );
            assert_eq!(result.is_ok(), valid);
            assert!(valid || matches!(result, Err(RepositoryError::Outdated(_))));
            assert_eq!(root.read(&staging_path(&entry)).is_ok(), valid);
            if !valid {
                assert!(
                    root.read(&staging_path(&entry).with_extension("part"))
                        .unwrap()
                        .metadata()
                        .unwrap()
                        .len()
                        <= 4
                );
            }
            drop(ftp);
            worker.join().unwrap();
        }
    }

    #[test]
    fn bandwidth_limiter_and_http_protocol_urls() {
        let limiter = BandwidthLimiter::from_kbps(Some(1024)).unwrap();
        let control = SyncControl::new();
        let failed = AtomicBool::new(false);
        limiter.consume(4096, &control, &failed).unwrap();

        let endpoint = TransferEndpoint {
            protocol: TransferProtocol::Http,
            host: "mods.example.test/repo".into(),
            port: 8080,
            login: String::new(),
            password: String::new(),
            swifty: None,
        };
        let url = https_resource_url(&endpoint, ".a3s/sync").unwrap();
        assert_eq!(url.as_str(), "http://mods.example.test:8080/repo/.a3s/sync");
    }

    #[test]
    fn ftp_metadata_is_bounded_during_receipt() {
        let (endpoint, worker) = server(b"too much metadata".to_vec());
        let mut ftp = connect_ftp(&endpoint).unwrap();
        assert!(fetch_ftp_bytes(&mut ftp, ".a3s/sync", 4).is_err());
        drop(ftp);
        worker.join().unwrap();
    }

    #[test]
    fn reads_server_and_login_from_an_ftp_address() {
        let url = Url::parse("ftp://unit%20user:p%40ss%3Aw@example.test:2121/a%20b/mods/").unwrap();
        let endpoint = ftp_endpoint(&url).unwrap();
        assert_eq!(endpoint.info.host, "example.test/a b/mods");
        assert_eq!(endpoint.info.port, Some(2121));
        assert_eq!(
            (&*endpoint.login, &*endpoint.password),
            ("unit user", "p@ss:w")
        );
        assert!(!endpoint.info.source_url.contains("unit"));
        let plain = ftp_endpoint(&Url::parse("ftp://example.test").unwrap()).unwrap();
        assert_eq!(
            (&*plain.info.host, &*plain.login),
            ("example.test", "anonymous")
        );
    }
}
