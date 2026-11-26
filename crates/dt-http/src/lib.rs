//! A small blocking HTTPS client. Callers run it on their own worker thread; nothing here
//! starts threads or keeps state until a `Client` is created.

use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// Sent with every request. It names the product only, never the user or machine.
pub const USER_AGENT: &str = concat!("DuskTerm/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("network error: {0}")]
    Network(#[from] ureq::Error),
    #[error("the server answered {status}: {body}")]
    Status { status: u16, body: String },
    #[error("reading the answer failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("the answer is larger than {0} bytes")]
    TooLarge(u64),
    /// The client's cancel flag was set.
    #[error("cancelled")]
    Cancelled,
}

/// How long [`Client::get_once`] and [`Client::post_bytes`] wait for each single read.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The answer of [`Client::get_once`], which never follows redirects itself.
#[derive(Debug)]
pub enum Answer {
    Body(Vec<u8>),
    /// A `3xx` answer with the `Location` it names, as sent.
    Redirect(String),
}

/// `http://` with a loopback host and nothing else in the authority: no userinfo, and after
/// the host only an optional `:digits` port, then `/` or the end.
#[must_use]
pub fn loopback_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    if authority.contains('@') || !(after.is_empty() || after.starts_with('/')) {
        return false;
    }
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
        authority.strip_prefix(host).is_some_and(|port| {
            port.is_empty()
                || port.strip_prefix(':').is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
    })
}

/// One HTTP agent with connection reuse and the system's certificate store.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    /// Set from another thread to stop [`Client::get_once`] and [`Client::post_bytes`] at
    /// their next read.
    cancel: Option<Arc<AtomicBool>>,
}

/// A streamed answer, read line by line (server-sent events and JSON lines).
pub struct Lines {
    reader: BufReader<ureq::BodyReader<'static>>,
}

impl Iterator for Lines {
    type Item = Result<String, HttpError>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => {
                let trimmed = line.trim_end_matches(['\r', '\n']).len();
                line.truncate(trimmed);
                Some(Ok(line))
            }
            Err(error) => Some(Err(error.into())),
        }
    }
}

/// A streamed answer body from [`Client::get_stream`].
pub struct Body {
    length: Option<u64>,
    reader: ureq::BodyReader<'static>,
}

impl Body {
    /// The length the server announced, if any. The bytes read may still differ from it.
    #[must_use]
    pub fn length(&self) -> Option<u64> {
        self.length
    }
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reader.read(buf)
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    #[must_use]
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .user_agent(USER_AGENT)
            .timeout_connect(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            cancel: None,
        }
    }

    /// The same client, stopped by `cancel`: once it is set, [`Client::get_once`] and
    /// [`Client::post_bytes`] fail with [`HttpError::Cancelled`] before a request and between
    /// the reads of an answer. A read already waiting still waits up to [`READ_TIMEOUT`].
    #[must_use]
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Whether the cancel flag given to [`Client::with_cancel`] is set.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::Relaxed))
    }

    fn check_cancel(&self) -> Result<(), HttpError> {
        if self.cancelled() {
            Err(HttpError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// GETs `url` and returns the body, up to `limit` bytes. `progress` gets the bytes read so
    /// far and the announced length.
    ///
    /// # Errors
    /// Network failures, a non-success status, or a body larger than `limit`.
    pub fn get(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: u64,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, HttpError> {
        let mut request = self.agent.get(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = request.call()?;
        let response = check(response)?;
        let total = response.body().content_length();
        if total.is_some_and(|total| total > limit) {
            return Err(HttpError::TooLarge(limit));
        }
        let mut reader = response
            .into_body()
            .into_with_config()
            .limit(limit)
            .reader();
        let mut data =
            Vec::with_capacity(usize::try_from(total.unwrap_or(0).min(limit)).unwrap_or(0));
        let mut chunk = vec![0; 64 * 1024];
        loop {
            let read = reader.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..read]);
            progress(data.len() as u64, total);
        }
        Ok(data)
    }

    /// GETs `url` and returns the body as a stream, for answers too large to hold in memory.
    ///
    /// The stream has no size limit of its own: the caller caps what it reads, for example
    /// with [`Read::take`]. `read_timeout` bounds every single read from the network, so a
    /// server that stops sending fails the read with [`std::io::ErrorKind::TimedOut`] instead
    /// of blocking the caller forever; a slow but steady answer is never cut.
    ///
    /// # Errors
    /// Network failures or a non-success status.
    pub fn get_stream(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        read_timeout: Duration,
    ) -> Result<Body, HttpError> {
        let mut request = self
            .agent
            .get(url)
            .config()
            .timeout_per_read(Some(read_timeout))
            .build();
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = check(request.call()?)?;
        let length = response.body().content_length();
        Ok(Body {
            length,
            reader: response.into_body().into_reader(),
        })
    }

    /// GETs `url` once, without following redirects, and returns the body up to `limit` bytes
    /// or the redirect's target. Every read waits at most [`READ_TIMEOUT`].
    ///
    /// # Errors
    /// Network failures, a non-success status other than a redirect, or a body larger than
    /// `limit`.
    pub fn get_once(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: u64,
    ) -> Result<Answer, HttpError> {
        self.check_cancel()?;
        let mut request = self
            .agent
            .get(url)
            .config()
            .max_redirects(0)
            .timeout_per_read(Some(READ_TIMEOUT))
            .build();
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = request.call()?;
        if response.status().is_redirection()
            && let Some(location) = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
        {
            return Ok(Answer::Redirect(location.to_owned()));
        }
        self.read_limited(check(response)?, limit).map(Answer::Body)
    }

    /// POSTs a binary body and returns the answer, up to `limit` bytes. Redirects are not
    /// followed (a `3xx` is an error) and every read waits at most [`READ_TIMEOUT`].
    ///
    /// # Errors
    /// Network failures, a non-success status, or an answer larger than `limit`.
    pub fn post_bytes(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        limit: u64,
    ) -> Result<Vec<u8>, HttpError> {
        self.check_cancel()?;
        let mut request = self
            .agent
            .post(url)
            .config()
            .max_redirects(0)
            .timeout_per_read(Some(READ_TIMEOUT))
            .build();
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.read_limited(check(request.send(body)?)?, limit)
    }

    /// GETs `url` as text, up to `limit` bytes.
    ///
    /// # Errors
    /// As `get`, or when the body is not UTF-8.
    pub fn get_text(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: u64,
    ) -> Result<String, HttpError> {
        let data = self.get(url, headers, limit, |_, _| {})?;
        String::from_utf8(data).map_err(|error| {
            HttpError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, error))
        })
    }

    /// Sends a JSON body with `method` (`POST`, `PATCH` or `PUT`) and returns the answer's text,
    /// up to `limit` bytes.
    ///
    /// # Errors
    /// Network failures, a non-success status, or an unsupported method.
    pub fn send_json(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        limit: u64,
    ) -> Result<String, HttpError> {
        let mut request = match method {
            "POST" => self.agent.post(url),
            "PATCH" => self.agent.patch(url),
            "PUT" => self.agent.put(url),
            other => {
                return Err(HttpError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsupported method {other}"),
                )));
            }
        }
        .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = check(request.send(body)?)?;
        Ok(response
            .into_body()
            .with_config()
            .limit(limit)
            .read_to_string()?)
    }

    /// POSTs a JSON body and returns the answer as a stream of lines.
    ///
    /// # Errors
    /// Network failures or a non-success status, with the start of the error body.
    pub fn post_json_lines(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        timeout: Duration,
    ) -> Result<Lines, HttpError> {
        let mut request = self
            .agent
            .post(url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = request.send(body)?;
        let response = check(response)?;
        Ok(Lines {
            reader: BufReader::new(response.into_body().into_reader()),
        })
    }
}

impl Client {
    /// Reads a whole answer body, refusing one larger than `limit`, and stopping between reads
    /// once the cancel flag is set.
    fn read_limited(
        &self,
        response: ureq::http::Response<ureq::Body>,
        limit: u64,
    ) -> Result<Vec<u8>, HttpError> {
        let total = response.body().content_length();
        if total.is_some_and(|total| total > limit) {
            return Err(HttpError::TooLarge(limit));
        }
        let mut reader = response
            .into_body()
            .into_with_config()
            .limit(limit.saturating_add(1))
            .reader()
            .take(limit.saturating_add(1));
        let mut data =
            Vec::with_capacity(usize::try_from(total.unwrap_or(0).min(limit)).unwrap_or(0));
        let mut chunk = vec![0; 64 * 1024];
        loop {
            self.check_cancel()?;
            let read = match reader.read(&mut chunk) {
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            if read == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..read]);
            if data.len() as u64 > limit {
                return Err(HttpError::TooLarge(limit));
            }
        }
        Ok(data)
    }
}

/// Turns a non-success answer into an error with the start of its body.
fn check(
    response: ureq::http::Response<ureq::Body>,
) -> Result<ureq::http::Response<ureq::Body>, HttpError> {
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(response);
    }
    let body = response
        .into_body()
        .with_config()
        .limit(4096)
        .read_to_string()
        .unwrap_or_default();
    tracing::debug!(status, "http request failed");
    Err(HttpError::Status { status, body })
}
