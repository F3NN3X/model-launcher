//! Stands at the server's port while it is started on request: a request for the
//! model waits here while the engine starts on a port of its own, and is then
//! passed on. It also knows how long nobody has asked for anything.

use std::{
    io::{self, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering::SeqCst},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_channel::Sender;
use serde_json::json;

use crate::{
    apps::MODEL_ID,
    relay::{self, Counted, PATIENCE, TICK},
};

/// Loading a very large model from a slow disk.
const LONGEST_START: Duration = Duration::from_secs(900);
const POLL: Duration = Duration::from_millis(100);
const MOST_CONNECTIONS: usize = 256;

struct State {
    /// The engine's port, once it answers; 0 before.
    engine: AtomicU16,
    /// Why the last start failed, for the requests that waited for it.
    failure: Mutex<Option<String>>,
    context: AtomicU32,
    used: Mutex<Instant>,
}

/// A panic elsewhere leaves nothing half done in these.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Open until it is dropped.
pub struct Door {
    port: u16,
    state: Arc<State>,
    closed: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Door {
    /// Every request that needs the engine to start sends a wake.
    pub fn open(port: u16, wakes: Sender<()>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let state = Arc::new(State {
            engine: AtomicU16::new(0),
            failure: Mutex::new(None),
            context: AtomicU32::new(0),
            used: Mutex::new(Instant::now()),
        });
        let thread = {
            let (state, closed) = (state.clone(), closed.clone());
            thread::spawn(move || listen(&listener, &state, &closed, &wakes))
        };
        Ok(Self {
            port,
            state,
            closed,
            listener: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The engine answers at `port` now, or nowhere.
    pub fn lead_to(&self, port: Option<u16>) {
        let before = self.state.engine.swap(port.unwrap_or(0), SeqCst);
        if before == 0 && port.is_some() {
            *lock(&self.state.used) = Instant::now();
        }
    }

    /// Tell the requests that wait that it did not start.
    pub fn fail(&self, why: String) {
        *lock(&self.state.failure) = Some(why);
    }

    /// What to say of the model while it is not loaded.
    pub fn set_context(&self, context: u32) {
        self.state.context.store(context, SeqCst);
    }

    /// Since the last byte of a request for the model or of its answer.
    pub fn quiet_for(&self) -> Duration {
        lock(&self.state.used).elapsed()
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.closed.store(true, SeqCst);
        // Wakes the listener, which then sees that it is closed.
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        if TcpStream::connect_timeout(&own, TICK).is_ok()
            && let Some(listener) = self.listener.take()
        {
            let _ = listener.join();
        }
    }
}

fn listen(
    listener: &TcpListener,
    state: &Arc<State>,
    closed: &Arc<AtomicBool>,
    wakes: &Sender<()>,
) {
    let open = Arc::new(AtomicUsize::new(0));
    for client in listener.incoming() {
        if closed.load(SeqCst) {
            return;
        }
        let Ok(mut client) = client else {
            thread::sleep(TICK);
            continue;
        };
        let Some(counted) = Counted::new(&open, MOST_CONNECTIONS) else {
            let _ = client.set_read_timeout(Some(TICK));
            relay::refuse(
                &mut client,
                "503 Service Unavailable",
                "Too many connections",
            );
            continue;
        };
        let (state, closed, wakes) = (state.clone(), closed.clone(), wakes.clone());
        thread::spawn(move || {
            let _counted = counted;
            let _ = serve(client, &state, &closed, &wakes);
        });
    }
}

#[derive(Debug, PartialEq)]
enum Asks {
    /// For the model to do something.
    Work,
    /// Which models there are.
    Models,
    Other,
    /// Work, but from a web page or for another computer's name.
    Foreign,
}

fn asks(head: &str) -> Asks {
    let mut lines = head.split("\r\n");
    let mut words = lines.next().unwrap_or_default().split(' ');
    let method = words.next().unwrap_or_default();
    let path = words.next().unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default();
    match method {
        "GET" if path == "/v1/models" => return Asks::Models,
        "POST" if path.starts_with("/v1/") => {}
        _ => return Asks::Other,
    }
    // Any web page may send requests here, and none should start a model.
    let is_here = |place: &str| {
        let host = place.rsplit_once(':').map_or(place, |(host, port)| {
            if port.bytes().all(|b| b.is_ascii_digit()) {
                host
            } else {
                place
            }
        });
        ["127.0.0.1", "localhost", "[::1]"].contains(&host.to_ascii_lowercase().as_str())
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let fine = match name.to_ascii_lowercase().as_str() {
            "host" => is_here(value),
            "origin" => value
                .split_once("://")
                .is_some_and(|(_, place)| is_here(place)),
            _ => true,
        };
        if !fine {
            return Asks::Foreign;
        }
    }
    Asks::Work
}

fn serve(
    mut client: TcpStream,
    state: &Arc<State>,
    closed: &Arc<AtomicBool>,
    wakes: &Sender<()>,
) -> io::Result<()> {
    client.set_read_timeout(Some(TICK))?;
    let Some((head, body)) = relay::read_head(&mut client, closed)? else {
        return Ok(());
    };
    let asks = asks(&head);
    if state.engine.load(SeqCst) == 0 {
        match asks {
            Asks::Models => {
                relay::answer(&mut client, "200 OK", &models(state.context.load(SeqCst)));
                return Ok(());
            }
            Asks::Foreign => {
                let why = "Only apps on this computer can start the model";
                relay::refuse(&mut client, "403 Forbidden", why);
                return Ok(());
            }
            Asks::Other => {
                let why = "The model is not loaded. A request for an answer starts it";
                relay::refuse(&mut client, "503 Service Unavailable", why);
                return Ok(());
            }
            Asks::Work => {
                if let Err(why) = wait_for_engine(&client, state, closed, wakes) {
                    relay::refuse(&mut client, "503 Service Unavailable", &why);
                    return Ok(());
                }
            }
        }
    }
    let engine = SocketAddr::from((Ipv4Addr::LOCALHOST, state.engine.load(SeqCst)));
    let Ok(mut engine) = TcpStream::connect_timeout(&engine, PATIENCE) else {
        relay::refuse(&mut client, "502 Bad Gateway", "The server does not answer");
        return Ok(());
    };
    engine.set_read_timeout(Some(TICK))?;
    // In one piece, as an engine would get it from the client.
    engine.write_all(&[head.as_bytes(), b"\r\n\r\n", &body].concat())?;
    let state = state.clone();
    // Looking at the page or the list of models does not keep it loaded.
    let is_work = asks == Asks::Work;
    let moved = move || {
        if is_work {
            *lock(&state.used) = Instant::now();
        }
    };
    moved();
    relay::join(client, engine, closed, moved)
}

fn wait_for_engine(
    client: &TcpStream,
    state: &State,
    closed: &AtomicBool,
    wakes: &Sender<()>,
) -> Result<(), String> {
    *lock(&state.failure) = None;
    if wakes.try_send(()).is_err() {
        return Err("Model Launcher is closing".into());
    }
    let started = Instant::now();
    client
        .set_nonblocking(true)
        .map_err(|err| err.to_string())?;
    let end = loop {
        if state.engine.load(SeqCst) != 0 {
            break Ok(());
        }
        if let Some(why) = lock(&state.failure).clone() {
            break Err(why);
        }
        // Nobody waits any more.
        let gone = matches!(client.peek(&mut [0]), Ok(0));
        if gone || closed.load(SeqCst) || started.elapsed() > LONGEST_START {
            break Err("The server did not start".into());
        }
        thread::sleep(POLL);
    };
    client
        .set_nonblocking(false)
        .map_err(|err| err.to_string())?;
    end
}

/// As the engines list it. They name the context differently.
fn models(context: u32) -> String {
    json!({
        "object": "list",
        "data": [{
            "id": MODEL_ID,
            "object": "model",
            "owned_by": "local",
            "max_model_len": context,
            "context_length": context,
        }],
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    #[test]
    fn only_apps_here_start_the_model() {
        let post = "POST /v1/messages?beta=true HTTP/1.1\r\n";
        let with = |more: &str| asks(&format!("{post}{more}"));
        assert_eq!(with("Host: 127.0.0.1:8081"), Asks::Work);
        assert_eq!(with("Host: localhost"), Asks::Work);
        assert_eq!(
            with("host: 127.0.0.1:1\r\nOrigin: http://localhost:3000"),
            Asks::Work
        );
        assert_eq!(with("Host: evil.test:8081"), Asks::Foreign);
        assert_eq!(
            with("Host: 127.0.0.1\r\nOrigin: https://evil.test"),
            Asks::Foreign
        );
        assert_eq!(with("Host: 127.0.0.1\r\nOrigin: null"), Asks::Foreign);
        assert_eq!(asks("GET /v1/models HTTP/1.1"), Asks::Models);
        assert_eq!(asks("GET /health HTTP/1.1"), Asks::Other);
    }

    fn ask(port: u16, request: &str) -> String {
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        client.set_read_timeout(Some(PATIENCE)).unwrap();
        client.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = client.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn a_request_waits_for_the_engine() {
        let engine = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let to = engine.local_addr().unwrap().port();
        thread::spawn(move || {
            let mut client = engine.accept().unwrap().0;
            let mut buffer = [0; 1024];
            let read = client.read(&mut buffer).unwrap();
            assert!(buffer[..read].starts_with(b"POST /v1/x"));
            client.write_all(b"HTTP/1.1 200 OK\r\n\r\nhi").unwrap();
        });
        let (wakes, woken) = async_channel::unbounded();
        let door = Door::open(0, wakes).unwrap();
        let port = door.port();
        door.set_context(123);
        assert!(ask(port, "GET /v1/models HTTP/1.1\r\n\r\n").contains(":123"));
        assert!(woken.is_empty());

        let request = "POST /v1/x HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n";
        let waiting = thread::spawn(move || ask(port, request));
        woken.recv_blocking().unwrap();
        door.fail("no room".into());
        assert!(waiting.join().unwrap().contains("no room"));

        let waiting = thread::spawn(move || ask(port, request));
        woken.recv_blocking().unwrap();
        door.lead_to(Some(to));
        assert!(waiting.join().unwrap().ends_with("hi"));
        assert!(door.quiet_for() < PATIENCE);
        drop(door);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }
}
