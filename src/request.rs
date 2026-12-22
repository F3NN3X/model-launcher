//! Looking into a request that has to be sent on to one of several servers:
//! which model it is for, and what the head has to say then.

use std::{
    io::{self, Read as _, Write as _},
    net::TcpStream,
    ops::Range,
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    time::Instant,
};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::relay::{PATIENCE, is_only_late};

/// Pictures and long conversations fit many times.
const LARGEST_BODY: usize = 256 << 20;

/// What only concerns two neighbours, or changes with the body.
const HOP: [&str; 6] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "transfer-encoding",
    "content-length",
    "expect",
];

pub fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (given, value) = line.split_once(':')?;
        given.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// The head without the headers in `drop`, and with those in `add`.
fn edited(head: &str, drop: &[&str], add: &[(&str, String)]) -> String {
    let mut lines = head.split("\r\n");
    let mut out = format!("{}\r\n", lines.next().unwrap_or_default());
    for line in lines {
        let name = line.split(':').next().unwrap_or_default();
        if !drop.iter().any(|gone| name.eq_ignore_ascii_case(gone)) {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    for (name, value) in add {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    out
}

/// The head of a request that is the only one on its connection, so that the
/// next one can go elsewhere. With `body` its length is given anew.
pub fn alone(head: &str, body: Option<usize>, drop: &[&str], add: &[(&str, String)]) -> String {
    let mut add = add.to_vec();
    add.push(("connection", "close".into()));
    match body {
        Some(length) => {
            add.push(("content-length", length.to_string()));
            edited(head, &[&HOP, drop].concat(), &add)
        }
        // Whatever follows is passed on as it comes.
        None => edited(head, &[&HOP[..3], drop].concat(), &add),
    }
}

/// All of the body, of which `start` came with the head; or why not.
pub fn read_body(
    client: &mut TcpStream,
    head: &str,
    start: Vec<u8>,
    closed: &AtomicBool,
) -> io::Result<Result<Vec<u8>, &'static str>> {
    const BROKEN: &str = "The request was not understood";
    if header(head, "expect").is_some_and(|value| value.eq_ignore_ascii_case("100-continue")) {
        client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let mut source = Source {
        client,
        bytes: start,
        closed,
    };
    let is_chunked = header(head, "transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    if !is_chunked {
        let length = match header(head, "content-length").map(str::parse::<usize>) {
            None => 0,
            Some(Ok(length)) if length <= LARGEST_BODY => length,
            Some(Ok(_)) => return Ok(Err("The request is too large")),
            Some(Err(_)) => return Ok(Err(BROKEN)),
        };
        if !source.fill(length)? {
            return Ok(Err(BROKEN));
        }
        source.bytes.truncate(length);
        return Ok(Ok(source.bytes));
    }

    let (mut body, mut at) = (Vec::new(), 0);
    loop {
        let end = loop {
            let line = source.bytes[at..].windows(2).position(|two| two == b"\r\n");
            if let Some(length) = line {
                break at + length;
            }
            // A size takes a few digits.
            if source.bytes.len() - at > 1024 || !source.fill(source.bytes.len() + 1)? {
                return Ok(Err(BROKEN));
            }
        };
        let size = std::str::from_utf8(&source.bytes[at..end]).unwrap_or_default();
        let size = size.split(';').next().unwrap_or_default().trim();
        let Ok(size) = usize::from_str_radix(size, 16) else {
            return Ok(Err(BROKEN));
        };
        if size == 0 {
            return Ok(Ok(body));
        }
        if size > LARGEST_BODY - body.len() {
            return Ok(Err("The request is too large"));
        }
        let start = end + 2;
        if !source.fill(start + size + 2)? {
            return Ok(Err(BROKEN));
        }
        body.extend_from_slice(&source.bytes[start..start + size]);
        at = start + size + 2;
        // What was read is not kept twice.
        source.bytes.drain(..at);
        at = 0;
    }
}

struct Source<'a> {
    client: &'a mut TcpStream,
    bytes: Vec<u8>,
    closed: &'a AtomicBool,
}

impl Source<'_> {
    /// Read until there are `length` bytes; whether that worked.
    fn fill(&mut self, length: usize) -> io::Result<bool> {
        let mut heard = Instant::now();
        let mut buffer = vec![0; 64 << 10];
        while self.bytes.len() < length {
            match self.client.read(&mut buffer) {
                Ok(0) => return Ok(false),
                Ok(read) => {
                    self.bytes.extend_from_slice(&buffer[..read]);
                    heard = Instant::now();
                }
                Err(err) if is_only_late(&err) => {}
                Err(err) => return Err(err),
            }
            if self.closed.load(SeqCst) || heard.elapsed() > PATIENCE * 3 {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// The model that the body asks for, and where in it the name is.
pub fn model_of(body: &[u8]) -> Option<(String, Range<usize>)> {
    #[derive(Deserialize)]
    struct Asked<'a> {
        #[serde(borrow)]
        model: Option<&'a RawValue>,
    }
    let text = std::str::from_utf8(body).ok()?;
    let raw = serde_json::from_str::<Asked>(text).ok()?.model?.get();
    let name = serde_json::from_str(raw).ok()?;
    // `raw` is a part of `text`.
    let start = raw.as_ptr() as usize - text.as_ptr() as usize;
    Some((name, start..start + raw.len()))
}

/// The body with the name at `place` replaced, and all else as it was.
pub fn with_model(body: &[u8], place: Range<usize>, name: &str) -> Vec<u8> {
    let name = serde_json::Value::from(name).to_string();
    [&body[..place.start], name.as_bytes(), &body[place.end..]].concat()
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};

    use super::*;

    #[test]
    fn only_the_name_of_the_model_changes() {
        let body = r#"{"messages":[{"model":"no"}], "temperature":0.10, "model" : "a\"b","z":1}"#;
        let (name, place) = model_of(body.as_bytes()).unwrap();
        assert_eq!(name, "a\"b");
        let after = with_model(body.as_bytes(), place, "llama3:8b");
        assert_eq!(
            String::from_utf8(after).unwrap(),
            r#"{"messages":[{"model":"no"}], "temperature":0.10, "model" : "llama3:8b","z":1}"#
        );
        for none in ["", "{}", "[1]", r#"{"model":3}"#] {
            assert!(model_of(none.as_bytes()).is_none(), "{none}");
        }
    }

    #[test]
    fn a_head_is_made_for_one_request() {
        let head = "POST /v1/x HTTP/1.1\r\nHost: a\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\nX: 1";
        assert_eq!(
            alone(head, Some(5), &["host"], &[("host", "b:1".into())]),
            "POST /v1/x HTTP/1.1\r\nX: 1\r\nhost: b:1\r\nconnection: close\r\ncontent-length: 5\r\n\r\n"
        );
        let passed = alone(head, None, &[], &[]);
        assert!(passed.contains("Transfer-Encoding") && !passed.contains("keep-alive"));
    }

    /// The body as read when `sent` comes in pieces after the head.
    fn read(head: &str, sent: &'static [u8]) -> Result<Vec<u8>, &'static str> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let sending = std::thread::spawn(move || {
            for piece in sent.chunks(7) {
                client.write_all(piece).unwrap();
                client.flush().unwrap();
            }
        });
        let mut server = listener.accept().unwrap().0;
        let body = read_body(&mut server, head, Vec::new(), &AtomicBool::new(false)).unwrap();
        sending.join().unwrap();
        body
    }

    #[test]
    fn a_body_is_read_whole_however_it_is_sent() {
        let whole = Ok(b"hello, wide world".to_vec());
        assert_eq!(
            read(
                "POST / HTTP/1.1\r\nContent-Length: 17",
                b"hello, wide world"
            ),
            whole
        );
        let chunked = "POST / HTTP/1.1\r\ntransfer-encoding: chunked";
        let sent = b"7\r\nhello, \r\nA;x=1\r\nwide world\r\n0\r\n\r\n";
        assert_eq!(read(chunked, sent), whole);
        assert!(read(chunked, b"zz\r\n").is_err());
        assert!(read("POST / HTTP/1.1\r\nContent-Length: 20", b"short").is_err());
        assert_eq!(read("GET / HTTP/1.1", b""), Ok(Vec::new()));
    }
}
