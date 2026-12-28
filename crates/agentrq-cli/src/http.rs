// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! The one way this client speaks HTTP, behind a trait the tests replace.

use std::time::{Duration, Instant};

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// The waits before looking a host name up again, 15.5 s in all.
const LOOKUP_WAITS: [Duration; 5] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

/// An HTTP method this client sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Downloads and the release feed.
    Get,
    /// Every MCP message.
    Post,
    /// Ending an MCP session.
    Delete,
}

/// A request to send.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The method.
    pub method: Method,
    /// The absolute URL.
    pub url: &'a str,
    /// Headers, sent in order.
    pub headers: &'a [(String, String)],
    /// The body, if any.
    pub body: Option<&'a [u8]>,
}

/// A response, read whole.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    /// The HTTP status.
    pub status: u16,
    /// Headers, names lowercased.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Response {
    /// The first value of a header, by its lowercase name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the status is 2xx.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Sends a request and reads its response. A status is never an error here:
/// only failing to get one is, as a message naming why.
pub trait Transport {
    /// Send one request.
    fn send(&self, request: &Request<'_>) -> Result<Response, String>;
}

/// A [`Resolver`] that looks a failed name up again, so a short DNS outage
/// does not fail a command. Only the lookup is repeated: nothing has been sent
/// yet, so a request can never arrive twice.
#[derive(Debug)]
struct Retrying<R> {
    inner: R,
    sleep: fn(Duration),
}

impl<R: Resolver> Resolver for Retrying<R> {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let started = Instant::now();
        let mut waits = LOOKUP_WAITS.into_iter();
        let mut next = timeout;
        loop {
            let failed = match self.inner.resolve(uri, config, next) {
                Err(err @ (ureq::Error::Io(_) | ureq::Error::HostNotFound)) => err,
                other => return other,
            };
            let Some(wait) = waits.next() else {
                return Err(failed);
            };
            // A call with a deadline is never held past it.
            if !timeout.after.is_not_happening() {
                let left = timeout.after.saturating_sub(started.elapsed());
                if wait >= left {
                    return Err(failed);
                }
                next.after = left.saturating_sub(wait).into();
            }
            (self.sleep)(wait);
        }
    }
}

/// [`Transport`] over `ureq`, with rustls and the bundled Mozilla roots, the
/// same trust Node's `fetch` had in agentrq-ws.
#[derive(Debug, Clone)]
pub struct Ureq {
    agent: ureq::Agent,
    limit: u64,
}

/// How a [`Ureq`] transport behaves.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// Refuse plain `http`, redirects included.
    pub https_only: bool,
    /// The most a whole call may take, when bounded.
    pub timeout: Option<Duration>,
    /// The most a response body may be.
    pub limit: u64,
}

impl Settings {
    /// For the workspace server: no deadline, since `ask` waits an hour for
    /// the human, but a five-minute silence ends a call, as Node's `fetch`
    /// did. The server sends a comment every 25 s while a call runs.
    pub const SERVER: Self = Self {
        https_only: false,
        timeout: None,
        limit: 1 << 30,
    };
}

impl Ureq {
    /// A transport identifying itself as `user_agent`.
    pub fn new(user_agent: &str, settings: Settings) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .https_only(settings.https_only)
            .user_agent(user_agent)
            .timeout_global(settings.timeout)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(300)))
            .build();
        let resolver = Retrying {
            inner: DefaultResolver::default(),
            sleep: std::thread::sleep,
        };
        let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), resolver);
        Self {
            agent,
            limit: settings.limit,
        }
    }
}

impl Transport for Ureq {
    fn send(&self, request: &Request<'_>) -> Result<Response, String> {
        let method = match request.method {
            Method::Get => ureq::http::Method::GET,
            Method::Post => ureq::http::Method::POST,
            Method::Delete => ureq::http::Method::DELETE,
        };
        let mut builder = ureq::http::Request::builder()
            .method(method)
            .uri(request.url);
        for (name, value) in request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let sent = match request.body {
            Some(body) => builder.body(body.to_vec()).map(|req| self.agent.run(req)),
            None => builder.body(()).map(|req| self.agent.run(req)),
        };
        let mut response = sent
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
            })
            .collect();
        let body = response
            .body_mut()
            .with_config()
            .limit(self.limit)
            .read_to_vec()
            .map_err(|err| err.to_string())?;
        Ok(Response {
            status: response.status().as_u16(),
            headers,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    thread_local! {
        /// The waits a lookup asked for, instead of sleeping them.
        static SLEPT: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
    }

    fn record(wait: Duration) {
        SLEPT.with_borrow_mut(|slept| slept.push(wait));
    }

    /// A lookup that fails `failures` times, then resolves.
    #[derive(Debug, Default)]
    struct Flaky {
        failures: usize,
        tries: std::sync::atomic::AtomicUsize,
        not_found: bool,
        refused: bool,
        seen: std::sync::Mutex<Vec<NextTimeout>>,
    }

    impl Resolver for Flaky {
        fn resolve(
            &self,
            _: &ureq::http::Uri,
            _: &ureq::config::Config,
            timeout: NextTimeout,
        ) -> Result<ResolvedSocketAddrs, ureq::Error> {
            self.seen.lock().unwrap().push(timeout);
            let tried = self.tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.refused {
                Err(ureq::Error::BadUri("no".into()))
            } else if tried >= self.failures {
                Ok(self.empty())
            } else if self.not_found {
                Err(ureq::Error::HostNotFound)
            } else {
                Err(ureq::Error::Io(std::io::Error::other("try again")))
            }
        }
    }

    /// Looks `inner` up with `timeout` left, returning what came back, the
    /// timeouts the lookups were given and the waits between them.
    fn look_up(
        inner: Flaky,
        after: Option<Duration>,
    ) -> (Result<(), String>, Vec<NextTimeout>, Vec<Duration>) {
        SLEPT.with_borrow_mut(Vec::clear);
        let resolver = Retrying {
            inner,
            sleep: record,
        };
        let timeout = NextTimeout {
            after: after.map_or(NextTimeout::default().after, Into::into),
            ..NextTimeout::default()
        };
        let found = resolver
            .resolve(
                &ureq::http::Uri::from_static("https://ws.test/mcp"),
                &ureq::Agent::config_builder().build(),
                timeout,
            )
            .map(drop)
            .map_err(|err| err.to_string());
        let seen = resolver.inner.seen.into_inner().unwrap();
        (found, seen, SLEPT.with_borrow(Clone::clone))
    }

    #[test]
    fn a_name_that_fails_to_resolve_is_looked_up_again() {
        for not_found in [false, true] {
            let inner = Flaky {
                failures: 2,
                not_found,
                ..Flaky::default()
            };
            let (found, seen, slept) = look_up(inner, None);
            assert_eq!(found, Ok(()));
            assert_eq!(seen.len(), 3);
            assert!(seen.iter().all(|timeout| timeout.after.is_not_happening()));
            assert_eq!(slept, LOOKUP_WAITS[..2]);
        }
    }

    #[test]
    fn a_name_that_never_resolves_fails_after_every_wait() {
        let inner = Flaky {
            failures: usize::MAX,
            ..Flaky::default()
        };
        let (found, seen, slept) = look_up(inner, None);
        assert_eq!(found, Err("io: try again".to_owned()));
        assert_eq!(seen.len(), LOOKUP_WAITS.len() + 1);
        assert_eq!(slept, LOOKUP_WAITS);
    }

    #[test]
    fn a_refusal_that_is_not_a_lookup_failure_is_not_retried() {
        let inner = Flaky {
            refused: true,
            ..Flaky::default()
        };
        let (found, seen, slept) = look_up(inner, None);
        assert_eq!(found, Err("bad uri: no".to_owned()));
        assert_eq!(seen.len(), 1);
        assert_eq!(slept, []);
    }

    #[test]
    fn a_lookup_is_never_held_past_the_deadline() {
        let inner = Flaky {
            failures: usize::MAX,
            ..Flaky::default()
        };
        let deadline = Duration::from_millis(1400);
        let (found, seen, slept) = look_up(inner, Some(deadline));
        assert_eq!(found, Err("io: try again".to_owned()));
        // Half a second and a second fit; two more do not.
        assert_eq!(slept, LOOKUP_WAITS[..2]);
        // Each new lookup is given only what is left.
        assert_eq!(*seen[0].after, deadline);
        assert!(*seen[1].after <= deadline.saturating_sub(LOOKUP_WAITS[0]));
        assert!(*seen[2].after <= deadline.saturating_sub(LOOKUP_WAITS[1]));
    }

    #[test]
    fn a_transport_looks_a_failed_name_up_again() {
        let transport = Ureq::new(
            "t",
            Settings {
                https_only: false,
                timeout: Some(Duration::from_secs(1)),
                limit: 4,
            },
        );
        let started = Instant::now();
        let err = transport
            .send(&Request {
                method: Method::Get,
                url: "http://agentrq.invalid/",
                headers: &[],
                body: None,
            })
            .unwrap_err();
        assert_ne!(err, "");
        assert!(started.elapsed() >= LOOKUP_WAITS[0]);
    }

    #[test]
    fn a_response_finds_its_headers_and_knows_success() {
        let response = Response {
            status: 204,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: Vec::new(),
        };
        assert_eq!(response.header("content-type"), Some("text/plain"));
        assert_eq!(response.header("x"), None);
        assert!(response.is_success());
        assert!(
            !Response {
                status: 404,
                ..response.clone()
            }
            .is_success()
        );
        assert!(
            !Response {
                status: 199,
                ..response
            }
            .is_success()
        );
    }

    #[test]
    fn sends_every_method_with_headers_and_body_and_reads_the_answer() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", server.server_addr());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..3 {
                let mut request = server.recv().unwrap();
                let mut body = String::new();
                request.as_reader().read_to_string(&mut body).unwrap();
                let header = request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("x-test"))
                    .map(|h| h.value.to_string());
                seen.push((request.method().to_string(), header, body));
                let response = tiny_http::Response::from_string("answer")
                    .with_status_code(418)
                    .with_header("X-Reply: yes".parse::<tiny_http::Header>().unwrap());
                request.respond(response).unwrap();
            }
            seen
        });

        let transport = Ureq::new("agentrq-ws/test", Settings::SERVER);
        let headers = vec![("X-Test".to_owned(), "1".to_owned())];
        for (method, body) in [
            (Method::Post, Some(&b"{}"[..])),
            (Method::Get, None),
            (Method::Delete, None),
        ] {
            let response = transport
                .send(&Request {
                    method,
                    url: &url,
                    headers: &headers,
                    body,
                })
                .unwrap();
            assert_eq!(response.status, 418);
            assert_eq!(response.body, b"answer");
            assert_eq!(response.header("x-reply"), Some("yes"));
        }
        let seen = handle.join().unwrap();
        assert_eq!(
            seen[0],
            ("POST".to_owned(), Some("1".to_owned()), "{}".to_owned())
        );
        assert_eq!(seen[1].0, "GET");
        assert_eq!(seen[2].0, "DELETE");
    }

    #[test]
    fn failures_to_get_an_answer_are_messages() {
        let transport = Ureq::new(
            "t",
            Settings {
                https_only: true,
                timeout: Some(Duration::from_secs(5)),
                limit: 4,
            },
        );
        let refused = transport
            .send(&Request {
                method: Method::Get,
                url: "http://127.0.0.1:1/x",
                headers: &[],
                body: None,
            })
            .unwrap_err();
        assert_ne!(refused, "");
        let bad_header = vec![("bad header".to_owned(), "v".to_owned())];
        let invalid = transport
            .send(&Request {
                method: Method::Get,
                url: "https://x.test",
                headers: &bad_header,
                body: None,
            })
            .unwrap_err();
        assert_ne!(invalid, "");

        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/big", server.server_addr());
        let handle = std::thread::spawn(move || {
            let request = server.recv().unwrap();
            request
                .respond(tiny_http::Response::from_string("more than four"))
                .unwrap();
        });
        let small = Ureq::new(
            "t",
            Settings {
                https_only: false,
                timeout: None,
                limit: 4,
            },
        );
        let too_big = small
            .send(&Request {
                method: Method::Get,
                url: &url,
                headers: &[],
                body: None,
            })
            .unwrap_err();
        assert_ne!(too_big, "");
        handle.join().unwrap();
    }
}
