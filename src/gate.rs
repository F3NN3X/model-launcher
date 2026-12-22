//! Lets other devices use the model. The engines only listen on this computer
//! and ask for no key, so this stands before them: it listens on the network,
//! checks the key and passes on the model's own addresses, `/v1/…`, and
//! nothing else, such as an engine's page or its controls.

use std::{
    io::{self, ErrorKind, Read as _, Write as _},
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::files;

/// How soon a closed gate is noticed by the connections through it.
const TICK: Duration = Duration::from_millis(500);
/// For the engine to take a connection, and for a device to say what it wants.
const PATIENCE: Duration = Duration::from_secs(10);
const LARGEST_HEAD: usize = 32 << 10;
const MOST_CONNECTIONS: usize = 64;

/// Headers that are not passed on: the key, what the engine must not believe,
/// and what is only between two neighbours.
const DROPPED: [&str; 13] = [
    "authorization",
    "x-api-key",
    "host",
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authorization",
    "upgrade",
    "origin",
    "referer",
    "forwarded",
    "via",
    "x-real-ip",
];

/// Where it listens, what it passes on to, and the key it asks for.
#[derive(Clone, PartialEq)]
pub struct Way {
    pub port: u16,
    pub to: u16,
    pub key: String,
}

/// Open until it is dropped, which also ends the connections through it.
pub struct Gate {
    way: Way,
    closed: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Gate {
    pub fn open(way: Way) -> io::Result<Self> {
        // Windows asks the user about a program that listens for others.
        let address = if files::is_test_run() {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        Self::open_on(address, way)
    }

    fn open_on(address: Ipv4Addr, mut way: Way) -> io::Result<Self> {
        let listener = TcpListener::bind((address, way.port))?;
        way.port = listener.local_addr()?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let thread = {
            let (way, closed) = (way.clone(), closed.clone());
            thread::spawn(move || listen(&listener, &way, &closed))
        };
        Ok(Self {
            way,
            closed,
            listener: Some(thread),
        })
    }

    pub fn way(&self) -> &Way {
        &self.way
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.closed.store(true, SeqCst);
        // Wakes the listener, which then sees that it is closed.
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, self.way.port));
        if TcpStream::connect_timeout(&own, TICK).is_ok()
            && let Some(listener) = self.listener.take()
        {
            let _ = listener.join();
        }
    }
}

/// This computer's address in the network it reaches others through.
pub fn own_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Sends nothing: it only makes Windows choose the way. The address is one
    // reserved for documentation.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}

/// Counts a connection for as long as it lives.
struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

fn listen(listener: &TcpListener, way: &Way, closed: &Arc<AtomicBool>) {
    let open = Arc::new(AtomicUsize::new(0));
    for device in listener.incoming() {
        if closed.load(SeqCst) {
            return;
        }
        let Ok(mut device) = device else {
            // Such as too many open sockets, which passes.
            thread::sleep(TICK);
            continue;
        };
        let count = open.fetch_add(1, SeqCst);
        let counted = Counted(open.clone());
        if count >= MOST_CONNECTIONS {
            let _ = device.set_write_timeout(Some(TICK));
            refuse(
                &mut device,
                "503 Service Unavailable",
                "Too many connections",
            );
            continue;
        }
        let (way, closed) = (way.clone(), closed.clone());
        thread::spawn(move || {
            let _counted = counted;
            let _ = serve(device, &way, &closed);
        });
    }
}

/// One request and its answer; the connection then ends.
fn serve(mut device: TcpStream, way: &Way, closed: &Arc<AtomicBool>) -> io::Result<()> {
    device.set_read_timeout(Some(TICK))?;
    device.set_write_timeout(Some(PATIENCE * 6))?;
    let from = device.peer_addr()?.ip();
    let Some((head, body)) = read_head(&mut device, closed)? else {
        refuse(
            &mut device,
            "400 Bad Request",
            "The request was not understood",
        );
        return Ok(());
    };
    let head = match admit(&head, way, from) {
        Ok(head) => head,
        Err((status, why)) => {
            refuse(&mut device, status, why);
            return Ok(());
        }
    };
    let engine = SocketAddr::from((Ipv4Addr::LOCALHOST, way.to));
    let Ok(mut engine) = TcpStream::connect_timeout(&engine, PATIENCE) else {
        refuse(&mut device, "502 Bad Gateway", "The server is not running");
        return Ok(());
    };
    engine.set_read_timeout(Some(TICK))?;
    engine.write_all(head.as_bytes())?;
    engine.write_all(&body)?;

    let upload = {
        let (device, engine, closed) = (device.try_clone()?, engine.try_clone()?, closed.clone());
        thread::spawn(move || pass_on(device, engine, &closed))
    };
    pass_on(engine, device, closed);
    let _ = upload.join();
    Ok(())
}

/// Pass on what `from` sends until either side is done, and then end both: the
/// engine stops writing an answer that nobody waits for.
fn pass_on(mut from: TcpStream, mut to: TcpStream, closed: &AtomicBool) {
    let mut buffer = vec![0; 64 << 10];
    while !closed.load(SeqCst) {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if to.write_all(&buffer[..read]).is_err() {
                    break;
                }
            }
            Err(err) if is_only_late(&err) => {}
            Err(_) => break,
        }
    }
    let _ = to.shutdown(Shutdown::Both);
    let _ = from.shutdown(Shutdown::Both);
}

fn is_only_late(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

/// The request up to its empty line, and what came after that; `None` if it
/// does not come to one.
fn read_head(device: &mut TcpStream, closed: &AtomicBool) -> io::Result<Option<(String, Vec<u8>)>> {
    let started = Instant::now();
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        match device.read(&mut buffer) {
            Ok(0) => return Ok(None),
            Ok(read) => bytes.extend_from_slice(&buffer[..read]),
            Err(err) if is_only_late(&err) => {}
            Err(err) => return Err(err),
        }
        if let Some(end) = bytes.windows(4).position(|four| four == b"\r\n\r\n") {
            let body = bytes.split_off(end + 4);
            bytes.truncate(end);
            return Ok(String::from_utf8(bytes).ok().map(|head| (head, body)));
        }
        if bytes.len() > LARGEST_HEAD || started.elapsed() > PATIENCE || closed.load(SeqCst) {
            return Ok(None);
        }
    }
}

type Refusal = (&'static str, &'static str);

/// The head to send to the engine, or why the request goes no further.
fn admit(head: &str, way: &Way, from: IpAddr) -> Result<String, Refusal> {
    const UNCLEAR: Refusal = ("400 Bad Request", "The request was not understood");
    let mut lines = head.split("\r\n");
    let request = lines.next().unwrap_or_default();
    let headers = lines
        .map(|line| {
            let (name, value) = line.split_once(':')?;
            // An odd name could mean one thing here and another to the engine.
            let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
            let is_clear = !name.is_empty()
                && name.chars().all(is_plain)
                && !value.contains(['\r', '\n', '\0']);
            is_clear.then(|| (name.to_ascii_lowercase(), value.trim()))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(UNCLEAR)?;
    let lengths = headers
        .iter()
        .filter(|(name, _)| name == "content-length" || name == "transfer-encoding");
    if lengths.count() > 1 || request.contains(['\r', '\n', '\0']) {
        return Err(UNCLEAR);
    }

    let given = headers
        .iter()
        .find_map(|(name, value)| match name.as_str() {
            "authorization" => {
                let (kind, key) = value.split_once(' ')?;
                kind.eq_ignore_ascii_case("bearer").then(|| key.trim())
            }
            "x-api-key" => Some(*value),
            _ => None,
        });
    if !given.is_some_and(|given| is_same(given, &way.key)) {
        return Err(("401 Unauthorized", "The key is missing or wrong"));
    }

    let mut words = request.split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1" | "HTTP/1.0"), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return Err(UNCLEAR);
    };
    let path = target.split('?').next().unwrap_or_default();
    // What an engine could read as another path is not worth guessing about.
    let is_model = path.starts_with("/v1/")
        && !path.contains("..")
        && !path.contains("//")
        && !path.contains(['%', '\\', ';', '#']);
    if !is_model || !["GET", "POST", "DELETE"].contains(&method) {
        return Err(("404 Not Found", "Only the addresses under /v1/ are shared"));
    }

    let kept = headers.iter().filter(|(name, _)| {
        !DROPPED.contains(&name.as_str())
            && !name.starts_with("x-forwarded-")
            && !name.starts_with("sec-")
    });
    let mut out = format!("{method} {target} HTTP/1.1\r\n");
    for (name, value) in kept {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    // Tells Basalt that this is not from this computer, whose requests may name
    // any file on it. One request only, so that the next is checked too.
    out.push_str(&format!(
        "host: 127.0.0.1:{}\r\nx-forwarded-for: {from}\r\nconnection: close\r\n\r\n",
        way.to
    ));
    Ok(out)
}

/// Takes as long wherever they differ, so that time tells nothing of the key.
fn is_same(given: &str, key: &str) -> bool {
    let differ = given
        .bytes()
        .zip(key.bytes())
        .fold(0, |differ, (a, b)| differ | (a ^ b));
    !key.is_empty() && given.len() == key.len() && differ == 0
}

/// In the form that both OpenAI's and Anthropic's clients read.
fn refuse(device: &mut TcpStream, status: &str, why: &str) {
    let body = format!(r#"{{"type":"error","error":{{"type":"launcher","message":"{why}"}}}}"#);
    let answer = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = device.write_all(answer.as_bytes());
    let _ = device.shutdown(Shutdown::Write);
    // Closing with something unread would throw the answer away.
    let mut rest = [0; 4096];
    for _ in 0..64 {
        if !device.read(&mut rest).is_ok_and(|read| read > 0) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    const DEVICE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 7));

    fn way(port: u16, to: u16) -> Way {
        Way {
            port,
            to,
            key: "secret".into(),
        }
    }

    fn status(head: &str) -> &'static str {
        admit(head, &way(0, 1), DEVICE).unwrap_err().0
    }

    #[test]
    fn a_request_with_the_key_goes_on_without_it() {
        let head = "POST /v1/messages?beta=true HTTP/1.1\r\nHost: pc:8082\r\nX-Api-Key: secret\r\nOrigin: http://x\r\nX-Forwarded-For: 127.0.0.1\r\nConnection: keep-alive\r\nContent-Length: 2";
        assert_eq!(
            admit(head, &way(0, 8081), DEVICE).unwrap(),
            "POST /v1/messages?beta=true HTTP/1.1\r\ncontent-length: 2\r\nhost: 127.0.0.1:8081\r\nx-forwarded-for: 192.168.1.7\r\nconnection: close\r\n\r\n"
        );
        let bearer = "GET /v1/models HTTP/1.1\r\nAuthorization: Bearer secret";
        assert!(admit(bearer, &way(0, 1), DEVICE).is_ok());
    }

    #[test]
    fn anything_else_is_refused() {
        let with = |request: &str| format!("{request} HTTP/1.1\r\nAuthorization: Bearer secret");
        assert!(status("GET /v1/models HTTP/1.1").starts_with("401"));
        for key in ["Bearer wrong!", "Bearer secre", "Bearer ", "secret"] {
            let head = format!("GET /v1/models HTTP/1.1\r\nAuthorization: {key}");
            assert!(status(&head).starts_with("401"), "{key}");
        }
        for request in [
            "GET /",
            "POST /unload",
            "GET /metrics",
            "POST /v1/../unload",
            "POST /v1/%2e%2e/unload",
            "POST /v1//unload",
            "CONNECT /v1/x",
        ] {
            assert!(status(&with(request)).starts_with("404"), "{request}");
        }
        for extra in [
            "Content-Length: 1\r\nTransfer-Encoding: chunked",
            "Content-Length: 1\r\nContent-Length: 2",
            "Transfer-Encoding : chunked",
            " folded: x",
            "no colon",
        ] {
            let head = format!("{}\r\n{extra}", with("POST /v1/messages"));
            assert!(status(&head).starts_with("400"), "{extra}");
        }
        let no_key = Way {
            key: String::new(),
            ..way(0, 1)
        };
        let head = "GET /v1/models HTTP/1.1\r\nX-Api-Key: ";
        assert!(admit(head, &no_key, DEVICE).is_err());
    }

    fn ask(port: u16, request: &str) -> String {
        let mut device = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        device.set_read_timeout(Some(PATIENCE)).unwrap();
        device.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = device.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn requests_pass_until_it_is_closed() {
        let engine = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let to = engine.local_addr().unwrap().port();
        let (saw, seen) = mpsc::channel();
        thread::spawn(move || {
            let mut device = engine.accept().unwrap().0;
            let mut bytes = Vec::new();
            let mut buffer = [0; 512];
            while !bytes.ends_with(b"hello") {
                let read = device.read(&mut buffer).unwrap();
                bytes.extend_from_slice(&buffer[..read]);
            }
            saw.send(String::from_utf8(bytes).unwrap()).unwrap();
            device.write_all(b"HTTP/1.1 200 OK\r\n\r\nhi").unwrap();
        });
        let gate = Gate::open_on(Ipv4Addr::LOCALHOST, way(0, to)).unwrap();
        let port = gate.way().port;
        let request =
            "POST /v1/messages HTTP/1.1\r\nX-Api-Key: secret\r\nContent-Length: 5\r\n\r\nhello";
        assert!(ask(port, request).ends_with("hi"));
        assert!(!seen.recv().unwrap().contains("secret"));
        // The engine is gone now.
        assert!(ask(port, request).contains("502"));
        assert!(ask(port, "GET /v1/models HTTP/1.1\r\n\r\n").contains("401"));
        drop(gate);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }
}
