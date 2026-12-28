//! WinHTTP HTTPS update client, SHA-256 download verification, and atomic
//! `.old`/`.new` standalone binary self-replacement.

use apocra_app::update::{
    LATEST_RELEASE_URL, MAX_BINARY_BYTES, MAX_CHECKSUMS_BYTES, MAX_RELEASE_JSON_BYTES, ReleaseInfo,
    Sha256, parse_release_json, parse_release_json_with_prefix, parse_sha256sums,
};
use std::ffi::{OsString, c_void};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

const CONNECT_TIMEOUT_MS: i32 = 5_000;
const SEND_TIMEOUT_MS: i32 = 5_000;
const METADATA_RECV_TIMEOUT_MS: i32 = 10_000;
const BINARY_RECV_TIMEOUT_MS: i32 = 30_000;
const MAX_REDIRECTS: usize = 5;
const READ_CHUNK_BYTES: usize = 32 * 1024;

/// Returns the API URL to query and, when running in local loopback test mode
/// (`cfg(test)` or the `test-update-loopback` feature), the allowed
/// `(download_prefix, html_prefix)` pair.
///
/// Production builds always query [`LATEST_RELEASE_URL`] over HTTPS.
pub fn update_api_url() -> (String, Option<(String, String)>) {
    #[cfg(any(test, feature = "test-update-loopback"))]
    if let Ok(url) = std::env::var("APOCRA_UPDATE_URL")
        && let Some(origin) = loopback_origin(&url)
    {
        return (
            url,
            Some((format!("{origin}/download/"), format!("{origin}/tag/"))),
        );
    }
    (LATEST_RELEASE_URL.to_owned(), None)
}

#[cfg(any(test, feature = "test-update-loopback"))]
fn loopback_origin(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://127.0.0.1:")?;
    let port_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let port = &rest[..port_end];
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port_num: u16 = port.parse().ok()?;
    if port_num == 0 {
        return None;
    }
    Some(format!("http://127.0.0.1:{port}"))
}

/// Best-effort cleanup of `<exe>.old` and `<exe>.new` left beside the running
/// executable by a previous update.
pub fn cleanup_stale_binaries() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let _ = fs::remove_file(exe_with_suffix(&exe, ".old"));
    let _ = fs::remove_file(exe_with_suffix(&exe, ".new"));
}

/// Appends `suffix` (e.g. `".old"` or `".new"`) to the full file path without
/// replacing `.exe`.
pub fn exe_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Fetches and validates the latest stable release metadata from GitHub (or the
/// loopback test URL when `APOCRA_UPDATE_URL` points to `http://127.0.0.1:`).
pub fn fetch_latest_release() -> Result<ReleaseInfo, &'static str> {
    let (api_url, prefixes) = update_api_url();
    fetch_latest_release_from(&api_url, prefixes.as_ref())
}

fn fetch_latest_release_from(
    api_url: &str,
    prefixes: Option<&(String, String)>,
) -> Result<ReleaseInfo, &'static str> {
    let loopback = prefixes.is_some();
    let mut body = Vec::new();
    http_get(
        api_url,
        METADATA_RECV_TIMEOUT_MS,
        MAX_RELEASE_JSON_BYTES as u64,
        true,
        loopback,
        |chunk| {
            body.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    match prefixes {
        Some((download_prefix, html_prefix)) => {
            parse_release_json_with_prefix(&body, download_prefix, html_prefix)
        }
        None => parse_release_json(&body),
    }
}

/// Downloads `SHA256SUMS.txt` and `release.asset_url`, streaming the binary to
/// `dest_new` while verifying the `MZ` PE header and exact SHA-256 digest.
///
/// Removes `dest_new` on any error.
pub fn download_and_verify(release: &ReleaseInfo, dest_new: &Path) -> Result<(), &'static str> {
    let (_, prefixes) = update_api_url();
    let loopback = prefixes.is_some();
    download_and_verify_impl(release, dest_new, loopback)
}

fn download_and_verify_impl(
    release: &ReleaseInfo,
    dest_new: &Path,
    loopback: bool,
) -> Result<(), &'static str> {
    let mut sums_bytes = Vec::new();
    http_get(
        &release.checksums_url,
        METADATA_RECV_TIMEOUT_MS,
        MAX_CHECKSUMS_BYTES as u64,
        false,
        loopback,
        |chunk| {
            sums_bytes.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    let sums_text =
        std::str::from_utf8(&sums_bytes).map_err(|_| "Invalid checksums file encoding.")?;
    let expected = parse_sha256sums(sums_text, &release.asset_name)
        .ok_or("Checksum missing for this release.")?;

    let mut file = File::create(dest_new).map_err(|_| "Could not create update file.")?;
    let mut hasher = Sha256::new();
    let mut header = [0u8; 2];
    let mut header_len = 0usize;

    let download_result = http_get(
        &release.asset_url,
        BINARY_RECV_TIMEOUT_MS,
        MAX_BINARY_BYTES,
        false,
        loopback,
        |chunk| {
            if header_len < 2 {
                let take = (2 - header_len).min(chunk.len());
                header[header_len..header_len + take].copy_from_slice(&chunk[..take]);
                header_len += take;
            }
            hasher.update(chunk);
            file.write_all(chunk)
                .map_err(|_| "Could not write update file.")
        },
    );

    let result = (|| {
        download_result?;
        file.flush().map_err(|_| "Could not flush update file.")?;
        drop(file);
        if header_len < 2 || header != *b"MZ" {
            return Err("Downloaded file is not a valid Windows executable.");
        }
        let actual = hasher.finalize_hex();
        if actual != expected {
            return Err("Checksum verification failed.");
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(dest_new);
    }
    result
}

/// Replaces `current_exe` with `new_exe` via an `.old` rename with rollback on
/// failure. Removes `new_exe` if the swap fails.
pub fn swap_binaries(current_exe: &Path, new_exe: &Path) -> Result<(), &'static str> {
    let old_exe = exe_with_suffix(current_exe, ".old");
    if let Err(e) = fs::remove_file(&old_exe)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        let _ = fs::remove_file(new_exe);
        return Err("Could not remove previous backup binary.");
    }
    if fs::rename(current_exe, &old_exe).is_err() {
        let _ = fs::remove_file(new_exe);
        return Err("Could not move current binary aside.");
    }
    if fs::rename(new_exe, current_exe).is_err() {
        let _ = fs::rename(&old_exe, current_exe);
        let _ = fs::remove_file(new_exe);
        return Err("Could not install updated binary.");
    }
    Ok(())
}

/// Spawns the updated binary at `current_exe` with `args`.
pub fn relaunch(current_exe: &Path, args: &[OsString]) -> Result<(), &'static str> {
    std::process::Command::new(current_exe)
        .args(args)
        .spawn()
        .map_err(|_| "Updated, but could not restart Apocra.")?;
    Ok(())
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }

    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

struct ParsedUrl {
    secure: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str, loopback: bool) -> Result<ParsedUrl, &'static str> {
    let (secure, default_port, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, 443u16, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        #[cfg(any(test, feature = "test-update-loopback"))]
        if loopback {
            (false, 80u16, r)
        } else {
            return Err("Unsupported URL scheme.");
        }
        #[cfg(not(any(test, feature = "test-update-loopback")))]
        {
            let _ = (r, loopback);
            return Err("Unsupported URL scheme.");
        }
    } else {
        return Err("Unsupported URL scheme.");
    };

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let after_authority = rest[authority_end..]
        .split('#')
        .next()
        .unwrap_or(&rest[authority_end..]);
    let path_and_query = match after_authority.as_bytes().first() {
        Some(b'/') => after_authority.to_owned(),
        Some(b'?') => format!("/{after_authority}"),
        _ => "/".to_owned(),
    };

    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || authority.chars().any(char::is_whitespace)
    {
        return Err("Invalid URL authority.");
    }
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        if h.is_empty() || p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Invalid URL port.");
        }
        let port_num: u16 = p.parse().map_err(|_| "Invalid URL port.")?;
        if port_num == 0 {
            return Err("Invalid URL port.");
        }
        (h.to_owned(), port_num)
    } else {
        (authority.to_owned(), default_port)
    };
    if host.is_empty() {
        return Err("Empty URL host.");
    }
    if !is_allowed_host(&host, secure, loopback) {
        return Err("Blocked untrusted update URL.");
    }
    #[cfg(any(test, feature = "test-update-loopback"))]
    let require_tls_443 = !loopback;
    #[cfg(not(any(test, feature = "test-update-loopback")))]
    let require_tls_443 = true;
    if require_tls_443 && (!secure || port != 443) {
        return Err("Blocked untrusted update URL.");
    }
    Ok(ParsedUrl {
        secure,
        host,
        port,
        path_and_query,
    })
}

fn is_allowed_host(host: &str, secure: bool, loopback: bool) -> bool {
    #[cfg(any(test, feature = "test-update-loopback"))]
    if loopback {
        return host == "127.0.0.1";
    }
    #[cfg(not(any(test, feature = "test-update-loopback")))]
    let _ = loopback;
    if !secure {
        return false;
    }
    matches!(
        host.to_ascii_lowercase().as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    )
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn query_status_code(request: *mut c_void) -> Result<u32, &'static str> {
    let mut status: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err("Could not read HTTP status code.");
    }
    Ok(status)
}

fn query_location_header(request: *mut c_void) -> Result<String, &'static str> {
    let mut needed: u32 = 0;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            null(),
            null_mut(),
            &mut needed,
            null_mut(),
        );
    }
    if needed == 0 || needed > 16 * 1024 {
        return Err("Invalid redirect location header.");
    }
    let mut buf = vec![0u16; (needed as usize / 2) + 1];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            null(),
            buf.as_mut_ptr().cast(),
            &mut size,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err("Could not read redirect location header.");
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16(&buf[..len]).map_err(|_| "Invalid UTF-16 in redirect location.")
}

fn http_get<F>(
    initial_url: &str,
    recv_timeout_ms: i32,
    max_bytes: u64,
    accept_github_json: bool,
    loopback: bool,
    mut on_chunk: F,
) -> Result<(), &'static str>
where
    F: FnMut(&[u8]) -> Result<(), &'static str>,
{
    let user_agent = to_wide(&format!("Apocra/{}", env!("CARGO_PKG_VERSION")));
    let session = WinHttpHandle::new(unsafe {
        WinHttpOpen(
            user_agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })
    .ok_or("Could not initialize HTTP session.")?;

    let timeout_ok = unsafe {
        WinHttpSetTimeouts(
            session.raw(),
            CONNECT_TIMEOUT_MS,
            CONNECT_TIMEOUT_MS,
            SEND_TIMEOUT_MS,
            recv_timeout_ms,
        )
    };
    if timeout_ok == 0 {
        return Err("Could not configure HTTP timeouts.");
    }

    let mut url = initial_url.to_owned();
    let mut redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;

    for _ in 0..=MAX_REDIRECTS {
        let parsed = parse_url(&url, loopback)?;
        if !is_allowed_host(&parsed.host, parsed.secure, loopback) {
            return Err("Blocked untrusted update URL.");
        }

        let host_w = to_wide(&parsed.host);
        let connect = WinHttpHandle::new(unsafe {
            WinHttpConnect(session.raw(), host_w.as_ptr(), parsed.port, 0)
        })
        .ok_or("Could not connect to update server.")?;

        let verb_w = to_wide("GET");
        let path_w = to_wide(&parsed.path_and_query);
        let flags = WINHTTP_FLAG_REFRESH
            | if parsed.secure {
                WINHTTP_FLAG_SECURE
            } else {
                0
            };
        let request = WinHttpHandle::new(unsafe {
            WinHttpOpenRequest(
                connect.raw(),
                verb_w.as_ptr(),
                path_w.as_ptr(),
                null(),
                null(),
                null(),
                flags,
            )
        })
        .ok_or("Could not open HTTP request.")?;

        let policy_ok = unsafe {
            WinHttpSetOption(
                request.raw(),
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&raw mut redirect_policy).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if policy_ok == 0 {
            return Err("Could not configure secure redirect policy.");
        }

        let headers = if accept_github_json {
            to_wide("Accept: application/vnd.github+json\r\n")
        } else {
            Vec::new()
        };
        let (headers_ptr, headers_len) = if headers.is_empty() {
            (null(), 0u32)
        } else {
            (headers.as_ptr(), (headers.len() - 1) as u32)
        };

        let sent =
            unsafe { WinHttpSendRequest(request.raw(), headers_ptr, headers_len, null(), 0, 0, 0) };
        if sent == 0 {
            return Err("Could not send update request.");
        }

        let received = unsafe { WinHttpReceiveResponse(request.raw(), null_mut()) };
        if received == 0 {
            return Err("Could not receive update response.");
        }

        let status = query_status_code(request.raw())?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            url = query_location_header(request.raw())?;
            continue;
        }
        if status != 200 {
            return Err("Update server returned an error.");
        }

        let mut total = 0u64;
        let mut buf = vec![0u8; READ_CHUNK_BYTES];
        loop {
            let mut available: u32 = 0;
            let ok = unsafe { WinHttpQueryDataAvailable(request.raw(), &mut available) };
            if ok == 0 {
                return Err("Could not read update response.");
            }
            if available == 0 {
                return Ok(());
            }
            let want = (available as usize).min(buf.len()) as u32;
            let mut read: u32 = 0;
            let ok =
                unsafe { WinHttpReadData(request.raw(), buf.as_mut_ptr().cast(), want, &mut read) };
            if ok == 0 {
                return Err("Could not read update response.");
            }
            if read == 0 {
                return Ok(());
            }
            total = total
                .checked_add(u64::from(read))
                .ok_or("Update download exceeded size limit.")?;
            if total > max_bytes {
                return Err("Update download exceeded size limit.");
            }
            on_chunk(&buf[..read as usize])?;
        }
    }
    Err("Too many redirects while checking for updates.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn sha256_hex(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        h.finalize_hex()
    }

    fn spawn_server(
        responses: Vec<(u16, &'static str, Vec<u8>)>,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            for (status, content_type, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req_buf = [0u8; 4096];
                let _ = stream.read(&mut req_buf);
                let header = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    #[test]
    fn parse_url_rejects_spoofing_bad_ports_and_unlisted_hosts() {
        assert!(parse_url("https://github.com/grwna/password-manager", false).is_ok());
        assert!(parse_url("https://api.github.com/repos/grwna/password-manager", false).is_ok());
        assert!(parse_url("https://objects.githubusercontent.com/file", false).is_ok());
        assert!(parse_url("https://release-assets.githubusercontent.com/file", false).is_ok());

        // Plaintext HTTP and loopback disallowed when loopback is false.
        assert!(parse_url("http://github.com/grwna/password-manager", false).is_err());
        assert!(parse_url("http://127.0.0.1:8080/latest", false).is_err());
        assert!(parse_url("https://127.0.0.1/latest", false).is_err());

        // Wildcard subdomain rejected.
        assert!(parse_url("https://evil.githubusercontent.com/file", false).is_err());

        // Query, backslash, userinfo, and whitespace host spoofing rejected.
        assert!(parse_url("https://github.com?@evil.com/x", false).is_err());
        assert!(parse_url("https://github.com\\@evil.com/x", false).is_err());
        assert!(parse_url("https://evil.com\\github.com/x", false).is_err());
        assert!(parse_url("https://github.com@evil.com/x", false).is_err());
        assert!(parse_url("https://github.com /x", false).is_err());

        // Non-443, non-numeric, empty, and zero ports rejected.
        assert!(parse_url("https://github.com:8443/x", false).is_err());
        assert!(parse_url("https://github.com:abc/x", false).is_err());
        assert!(parse_url("https://github.com:/x", false).is_err());
        assert!(parse_url("https://github.com:0/x", false).is_err());
        assert!(parse_url("https://github.com:443/x", false).is_ok());
    }

    #[test]
    fn fetch_valid_newer_release_over_loopback() {
        let body = r#"{"tag_name":"v99.0.0","html_url":"PLACEHOLDER/tag/v99.0.0","assets":[{"name":"apocra-v99.0.0-windows-x86_64.exe","browser_download_url":"PLACEHOLDER/download/v99.0.0/apocra-v99.0.0-windows-x86_64.exe","size":1024},{"name":"SHA256SUMS.txt","browser_download_url":"PLACEHOLDER/download/v99.0.0/SHA256SUMS.txt","size":128}]}"#;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let origin = format!("http://127.0.0.1:{port}");
        let payload = body.replace("PLACEHOLDER", &origin);
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 4096];
            let _ = stream.read(&mut req_buf);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(payload.as_bytes());
        });

        let api_url = format!("{origin}/latest");
        let prefixes = (format!("{origin}/download/"), format!("{origin}/tag/"));
        let info = fetch_latest_release_from(&api_url, Some(&prefixes)).expect("fetch ok");
        assert_eq!(info.tag, "v99.0.0");
        assert_eq!(info.asset_name, "apocra-v99.0.0-windows-x86_64.exe");
        handle.join().unwrap();
    }

    #[test]
    fn fetch_http_500_returns_error() {
        let (origin, handle) = spawn_server(vec![(500, "text/plain", b"boom".to_vec())]);
        let api_url = format!("{origin}/latest");
        let prefixes = (format!("{origin}/download/"), format!("{origin}/tag/"));
        assert!(fetch_latest_release_from(&api_url, Some(&prefixes)).is_err());
        handle.join().unwrap();
    }

    #[test]
    fn download_tampered_sha256_deletes_new_file() {
        let exe_bytes = b"MZfake-binary-bytes".to_vec();
        let wrong_hash = "0".repeat(64);
        let sums = format!("{wrong_hash}  apocra-v99.0.0-windows-x86_64.exe\n");
        let (origin, handle) = spawn_server(vec![
            (200, "text/plain", sums.into_bytes()),
            (200, "application/octet-stream", exe_bytes),
        ]);
        let release = ReleaseInfo {
            version: apocra_app::update::Version::parse("99.0.0").unwrap(),
            tag: "v99.0.0".to_owned(),
            html_url: format!("{origin}/tag/v99.0.0"),
            asset_name: "apocra-v99.0.0-windows-x86_64.exe".to_owned(),
            asset_url: format!("{origin}/download/v99.0.0/apocra-v99.0.0-windows-x86_64.exe"),
            asset_size: 19,
            checksums_url: format!("{origin}/download/v99.0.0/SHA256SUMS.txt"),
            checksums_size: 100,
        };
        let dest = std::env::temp_dir().join(format!(
            "apocra-update-tampered-{}.exe.new",
            std::process::id()
        ));
        let res = download_and_verify_impl(&release, &dest, true);
        assert!(res.is_err());
        assert!(!dest.exists(), "tampered .new file must be deleted");
        handle.join().unwrap();
    }

    #[test]
    fn download_valid_binary_verifies_and_persists() {
        let exe_bytes = b"MZvalid-mock-executable-payload".to_vec();
        let digest = sha256_hex(&exe_bytes);
        let sums = format!("{digest}  apocra-v99.0.0-windows-x86_64.exe\n");
        let (origin, handle) = spawn_server(vec![
            (200, "text/plain", sums.into_bytes()),
            (200, "application/octet-stream", exe_bytes.clone()),
        ]);
        let release = ReleaseInfo {
            version: apocra_app::update::Version::parse("99.0.0").unwrap(),
            tag: "v99.0.0".to_owned(),
            html_url: format!("{origin}/tag/v99.0.0"),
            asset_name: "apocra-v99.0.0-windows-x86_64.exe".to_owned(),
            asset_url: format!("{origin}/download/v99.0.0/apocra-v99.0.0-windows-x86_64.exe"),
            asset_size: exe_bytes.len() as u64,
            checksums_url: format!("{origin}/download/v99.0.0/SHA256SUMS.txt"),
            checksums_size: 100,
        };
        let dest = std::env::temp_dir().join(format!(
            "apocra-update-valid-{}.exe.new",
            std::process::id()
        ));
        let _ = fs::remove_file(&dest);
        download_and_verify_impl(&release, &dest, true).expect("download ok");
        assert_eq!(fs::read(&dest).unwrap(), exe_bytes);
        let _ = fs::remove_file(&dest);
        handle.join().unwrap();
    }
}
