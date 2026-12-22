//! What the two ways in to an engine share: reading what a request wants, and
//! passing its bytes on. See `gate` for other devices and `door` for this one.

use std::{
    io::{self, ErrorKind, Read as _, Write as _},
    net::{Shutdown, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

/// How soon a connection notices that its way in was closed.
pub const TICK: Duration = Duration::from_millis(500);
/// For the engine to take a connection, and for a client to say what it wants.
pub const PATIENCE: Duration = Duration::from_secs(10);
const LARGEST_HEAD: usize = 32 << 10;

/// Counts a connection for as long as it lives.
pub struct Counted(Arc<AtomicUsize>);

impl Counted {
    /// `None` if there are `most` already.
    pub fn new(open: &Arc<AtomicUsize>, most: usize) -> Option<Self> {
        let counted = Self(open.clone());
        (open.fetch_add(1, SeqCst) < most).then_some(counted)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

pub fn is_only_late(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

/// The request up to its empty line, and what came after that; `None` if it
/// does not come to one.
pub fn read_head(
    client: &mut TcpStream,
    closed: &AtomicBool,
) -> io::Result<Option<(String, Vec<u8>)>> {
    let started = Instant::now();
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        match client.read(&mut buffer) {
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

/// Who sent a piece.
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Client,
    Engine,
}

/// Pass on what both sides send until either is done. `moved` is told of every
/// piece.
pub fn join(
    client: TcpStream,
    engine: TcpStream,
    closed: &Arc<AtomicBool>,
    moved: impl Fn(Side, &[u8]) + Clone + Send + 'static,
) -> io::Result<()> {
    let upload = {
        let (client, engine) = (client.try_clone()?, engine.try_clone()?);
        let (closed, moved) = (closed.clone(), moved.clone());
        std::thread::spawn(move || {
            pass_on(client, engine, &closed, |piece| moved(Side::Client, piece))
        })
    };
    pass_on(engine, client, closed, |piece| moved(Side::Engine, piece));
    let _ = upload.join();
    Ok(())
}

/// Ends both sides when either does: the engine then stops writing an answer
/// that nobody waits for.
fn pass_on(mut from: TcpStream, mut to: TcpStream, closed: &AtomicBool, moved: impl Fn(&[u8])) {
    let mut buffer = vec![0; 64 << 10];
    while !closed.load(SeqCst) {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                moved(&buffer[..read]);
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

/// In the form that both OpenAI's and Anthropic's clients read.
pub fn refuse(client: &mut TcpStream, status: &str, why: &str) {
    let error = serde_json::json!({
        "type": "error",
        "error": { "type": "launcher", "message": why },
    });
    answer(client, status, &error.to_string());
}

pub fn answer(client: &mut TcpStream, status: &str, json: &str) {
    let answer = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
        json.len()
    );
    let _ = client.write_all(answer.as_bytes());
    let _ = client.shutdown(Shutdown::Write);
    // Closing with something unread would throw the answer away.
    let mut rest = [0; 4096];
    for _ in 0..64 {
        if !client.read(&mut rest).is_ok_and(|read| read > 0) {
            break;
        }
    }
}
