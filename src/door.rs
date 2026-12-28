//! Stands at the server's port, before the engines. It sends each request to the
//! server that has the model it names, here or on another computer. If that is
//! started on request, the request waits here meanwhile. It also knows how long
//! nobody has asked a model for anything.

use std::{
    io::{self, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_channel::Sender;
use serde_json::json;

use crate::{
    live::{self, Live},
    relay::{self, Counted, PATIENCE, Side, TICK},
    remote::{self, Remote},
    request,
    watch::{Entry, Watch},
};

/// Loading a very large model from a slow disk.
const LONGEST_START: Duration = Duration::from_secs(900);
const POLL: Duration = Duration::from_millis(100);
const MOST_CONNECTIONS: usize = 256;

/// Where requests for a model go.
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// It is not loaded.
    Nowhere,
    /// The engine on this port.
    Port(u16),
    Remote(Remote),
}

/// A model that is served, or would be.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub id: String,
    pub context: u32,
    pub to: To,
    /// Whether apps may start it while it is not loaded.
    pub on_request: bool,
}

struct Line {
    route: Route,
    /// Why the last start failed, for the requests that waited for it.
    failure: Option<String>,
    used: Instant,
    /// Requests under way, where each has a connection of its own.
    busy: usize,
    waiting: usize,
}

impl Line {
    fn new(route: Route) -> Self {
        Self {
            route,
            failure: None,
            used: Instant::now(),
            busy: 0,
            waiting: 0,
        }
    }
}

/// The first one also gets what names no model that is known.
#[derive(Default)]
struct State(Mutex<Vec<Line>>, OnceLock<Arc<Watch>>, OnceLock<Arc<Live>>);

impl State {
    /// A panic elsewhere leaves nothing half done in it.
    fn lines(&self) -> MutexGuard<'_, Vec<Line>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Do something with the line of `id`, if it is still there.
    fn on<T>(&self, id: &str, f: impl FnOnce(&mut Line) -> T) -> Option<T> {
        self.lines()
            .iter_mut()
            .find(|line| line.route.id == id)
            .map(f)
    }

    /// Whether each request has to be looked into.
    fn is_routed(&self) -> bool {
        match &self.lines()[..] {
            // One that is not loaded may turn out to be elsewhere.
            [only] => !matches!(only.route.to, To::Port(_)),
            lines => !lines.is_empty(),
        }
    }

    /// Look at a request, if the user wants that.
    fn watched(&self, path: &str) -> Option<Arc<Entry>> {
        let watch = self.1.get().filter(|watch| watch.is_on())?;
        Some(Arc::new(watch.begin(path)))
    }

    /// Show a request in the live window, if that is open.
    fn live(&self, path: &str, head: &str) -> Option<Arc<live::Entry>> {
        self.2.get()?.begin(path, head).map(Arc::new)
    }

    fn id_for(&self, name: Option<&str>) -> String {
        let lines = self.lines();
        let named = lines
            .iter()
            .find(|line| Some(line.route.id.as_str()) == name);
        named
            .or(lines.first())
            .map_or(String::new(), |line| line.route.id.clone())
    }

    /// As the engines list them. They name the context differently.
    fn models(&self) -> String {
        let lines = self.lines();
        // The others would only be refused.
        let served = |line: &&Line| line.route.on_request || line.route.to != To::Nowhere;
        let models = lines.iter().filter(served).map(|line| {
            json!({
                "id": line.route.id,
                "object": "model",
                "owned_by": "local",
                "max_model_len": line.route.context,
                "context_length": line.route.context,
            })
        });
        json!({ "object": "list", "data": models.collect::<Vec<_>>() }).to_string()
    }
}

/// Counts something of a line for as long as it lives.
struct Count {
    state: Arc<State>,
    id: String,
    of: fn(&mut Line) -> &mut usize,
}

impl Count {
    fn new(state: &Arc<State>, id: &str, of: fn(&mut Line) -> &mut usize) -> Self {
        state.on(id, |line| *of(line) += 1);
        Self {
            state: state.clone(),
            id: id.into(),
            of,
        }
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        self.state.on(&self.id, |line| {
            let count = (self.of)(line);
            *count = count.saturating_sub(1);
            line.used = Instant::now();
        });
    }
}

/// Open until it is dropped.
pub struct Door {
    port: u16,
    state: Arc<State>,
    closed: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Door {
    /// Every request that needs a model to start sends that model's id.
    pub fn open(port: u16, wakes: Sender<String>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let state = Arc::<State>::default();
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

    /// Tell `watch` and `live` of the requests while they are on.
    pub fn show_to(&self, watch: &Arc<Watch>, live: &Arc<Live>) {
        let _ = self.state.1.set(watch.clone());
        let _ = self.state.2.set(live.clone());
    }

    /// The models from now on, the one for all other names first.
    pub fn set(&self, routes: Vec<Route>) {
        let mut lines = self.state.lines();
        let mut before = std::mem::take(&mut *lines);
        *lines = routes
            .into_iter()
            .map(|route| {
                let was = before.iter().position(|line| line.route.id == route.id);
                let Some(was) = was else {
                    return Line::new(route);
                };
                let line = before.swap_remove(was);
                let is_up_now = line.route.to == To::Nowhere && route.to != To::Nowhere;
                Line {
                    used: if is_up_now { Instant::now() } else { line.used },
                    route,
                    ..line
                }
            })
            .collect();
    }

    /// Tell the requests that wait for `id` that it did not start.
    pub fn fail(&self, id: &str, why: String) {
        self.state.on(id, |line| line.failure = Some(why));
    }

    /// Since the last byte of a request for the model or of its answer; `None`
    /// while one is under way.
    pub fn quiet_for(&self, id: &str) -> Option<Duration> {
        self.state
            .on(id, |line| (line.busy == 0).then(|| line.used.elapsed()))
            .unwrap_or(Some(Duration::ZERO))
    }

    /// Whether requests wait for `id` to start.
    pub fn is_awaited(&self, id: &str) -> bool {
        self.state.on(id, |line| line.waiting > 0) == Some(true)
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
    wakes: &Sender<String>,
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
    let mut words = head.lines().next().unwrap_or_default().split(' ');
    let method = words.next().unwrap_or_default();
    let path = words.next().unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default();
    match method {
        "GET" if path == "/v1/models" => Asks::Models,
        // Any web page may send requests here, and none should start a model.
        "POST" if path.starts_with("/v1/") && is_foreign(head) => Asks::Foreign,
        "POST" if path.starts_with("/v1/") => Asks::Work,
        _ => Asks::Other,
    }
}

/// Whether a request is from a web page or for another computer's name.
fn is_foreign(head: &str) -> bool {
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
    head.split("\r\n").skip(1).any(|line| {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        let value = value.trim();
        !match name.to_ascii_lowercase().as_str() {
            "host" => is_here(value),
            "origin" => value
                .split_once("://")
                .is_some_and(|(_, place)| is_here(place)),
            _ => true,
        }
    })
}

fn serve(
    mut client: TcpStream,
    state: &Arc<State>,
    closed: &Arc<AtomicBool>,
    wakes: &Sender<String>,
) -> io::Result<()> {
    client.set_read_timeout(Some(TICK))?;
    let Some((head, mut body)) = relay::read_head(&mut client, closed)? else {
        return Ok(());
    };
    let asks = asks(&head);
    let is_work = asks == Asks::Work;
    let path = head.split([' ', '?']).nth(1).unwrap_or_default();
    let entry = if matches!(asks, Asks::Work | Asks::Foreign) {
        state.watched(path)
    } else {
        None
    };
    let live = is_work.then(|| state.live(path, &head)).flatten();
    let refuse = |client: &mut TcpStream, status: &str, why: &str| {
        // Before the app hears of it, so that it is there when it does.
        if let Some(entry) = &entry {
            entry.refused(status, why);
        }
        if let Some(live) = &live {
            live.refused(why);
        }
        relay::refuse(client, status, why);
    };
    // One that is watched also has to be the only one on its connection.
    let is_seen = entry.is_some() || live.is_some();
    let is_routed = state.is_routed() || is_seen;
    let mut named = None;
    if is_routed && is_work {
        body = match request::read_body(&mut client, &head, body, closed)? {
            Ok(body) => body,
            Err(why) => {
                refuse(&mut client, "400 Bad Request", why);
                return Ok(());
            }
        };
        named = request::model_of(&body);
    }
    let id = state.id_for(named.as_ref().map(|(name, _)| name.as_str()));
    let to = || state.on(&id, |line| line.route.to.clone());
    if let Some(entry) = &entry {
        let asked = named.as_ref().map(|(name, _)| name.clone());
        entry.is_for(asked, &id, body.len());
    }
    if let Some(live) = &live {
        live.is_for(&id, &body);
    }

    if asks == Asks::Models && (is_routed || to() == Some(To::Nowhere)) {
        relay::answer(&mut client, "200 OK", &state.models());
        return Ok(());
    }
    if to().is_none_or(|to| to == To::Nowhere) {
        match asks {
            Asks::Foreign => {
                let why = "Only apps on this computer can start the model";
                refuse(&mut client, "403 Forbidden", why);
                return Ok(());
            }
            Asks::Other | Asks::Models => {
                let why = "The model is not loaded. A request for an answer starts it";
                relay::refuse(&mut client, "503 Service Unavailable", why);
                return Ok(());
            }
            Asks::Work => {
                if let Err(why) = wait_for_engine(&client, state, &id, closed, wakes) {
                    refuse(&mut client, "503 Service Unavailable", &why);
                    return Ok(());
                }
            }
        }
    }

    // With several, each request has a connection of its own.
    let has_own = state.is_routed() || is_seen;
    let _busy = (is_work && has_own).then(|| Count::new(state, &id, |line| &mut line.busy));
    let length = is_work.then_some(body.len());
    let (engine, head) = match to() {
        Some(To::Port(port)) => {
            let engine = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            let is_upgrade = !is_work && request::header(&head, "upgrade").is_some();
            let head = if is_routed && !is_upgrade {
                request::alone(&head, length, &[], &[])
            } else {
                format!("{head}\r\n\r\n")
            };
            (TcpStream::connect_timeout(&engine, PATIENCE), head)
        }
        Some(To::Remote(remote)) => {
            let path = head.split(' ').nth(1).unwrap_or_default();
            if is_foreign(&head) || !path.starts_with("/v1/") {
                // Its key is for the user's apps, not for any web page.
                let why = "Only apps on this computer can use the model, at /v1/";
                refuse(&mut client, "403 Forbidden", why);
                return Ok(());
            }
            if !is_routed {
                // Switched to just now, so the request was not looked into.
                let why = "The model was just switched. Try again";
                refuse(&mut client, "503 Service Unavailable", why);
                return Ok(());
            }
            if let Some((_, place)) = named {
                body = request::with_model(&body, place, &remote.model);
            }
            let mut add = vec![("host", format!("{}:{}", remote.host, remote.port))];
            if let Some(key) = &remote.key {
                add.push(("authorization", format!("Bearer {key}")));
            }
            let own = [
                "host",
                "authorization",
                "x-api-key",
                "origin",
                "referer",
                "cookie",
            ];
            let length = is_work.then_some(body.len());
            let head = request::alone(&head, length, &own, &add);
            (remote::connect(&remote.host, remote.port, PATIENCE), head)
        }
        _ => (Err(io::ErrorKind::NotConnected.into()), String::new()),
    };
    let Ok(mut engine) = engine else {
        refuse(&mut client, "502 Bad Gateway", "The server does not answer");
        return Ok(());
    };
    engine.set_read_timeout(Some(TICK))?;
    // In one piece, as an engine would get it from the client.
    engine.write_all(&[head.as_bytes(), &body].concat())?;
    drop(body);
    let (state, id) = (state.clone(), id.clone());
    // Looking at the page or the list of models does not keep it loaded.
    let moved = move |side: Side, piece: &[u8]| {
        if is_work {
            state.on(&id, |line| line.used = Instant::now());
        }
        if side == Side::Client {
            return;
        }
        if let Some(entry) = &entry {
            entry.got(piece);
        }
        if let Some(live) = &live {
            live.got(piece);
        }
    };
    moved(Side::Client, &[]);
    relay::join(client, engine, closed, moved)
}

fn wait_for_engine(
    client: &TcpStream,
    state: &Arc<State>,
    id: &str,
    closed: &AtomicBool,
    wakes: &Sender<String>,
) -> Result<(), String> {
    const GONE: &str = "The model is not served any more";
    state.on(id, |line| line.failure = None).ok_or(GONE)?;
    let _waiting = Count::new(state, id, |line| &mut line.waiting);
    if wakes.try_send(id.into()).is_err() {
        return Err("Model Launcher is closing".into());
    }
    let started = Instant::now();
    client
        .set_nonblocking(true)
        .map_err(|err| err.to_string())?;
    let end = loop {
        let now = state.on(id, |line| {
            (line.route.to != To::Nowhere, line.failure.clone())
        });
        match now {
            None => break Err(GONE.into()),
            Some((true, _)) => break Ok(()),
            Some((_, Some(why))) => break Err(why),
            _ => {}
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
        let route = |id: &str, to| Route {
            id: id.into(),
            context: 123,
            to,
            on_request: true,
        };
        door.set(vec![route("my-model", To::Nowhere)]);
        assert!(ask(port, "GET /v1/models HTTP/1.1\r\n\r\n").contains(":123"));
        assert!(woken.is_empty());

        let request = "POST /v1/x HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n";
        let waiting = thread::spawn(move || ask(port, request));
        woken.recv_blocking().unwrap();
        door.fail("my-model", "no room".into());
        assert!(waiting.join().unwrap().contains("no room"));

        let waiting = thread::spawn(move || ask(port, request));
        woken.recv_blocking().unwrap();
        door.set(vec![route("my-model", To::Port(to))]);
        assert!(waiting.join().unwrap().ends_with("hi"));
        assert!(door.quiet_for("my-model").unwrap() < PATIENCE);
        drop(door);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }

    /// Answers one request with what it got.
    fn echo() -> u16 {
        let engine = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = engine.local_addr().unwrap().port();
        thread::spawn(move || {
            let mut client = engine.accept().unwrap().0;
            let mut buffer = [0; 4096];
            let read = client.read(&mut buffer).unwrap();
            let got = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let _ = client.write_all(format!("HTTP/1.1 200 OK\r\n\r\n{got}").as_bytes());
        });
        port
    }

    #[test]
    fn each_model_has_its_server() {
        let (wakes, woken) = async_channel::unbounded();
        let door = Door::open(0, wakes).unwrap();
        let port = door.port();
        let there = Remote {
            host: "127.0.0.1".into(),
            port: echo(),
            model: "llama3:8b".into(),
            key: Some("their-key".into()),
        };
        let route = |id: &str, to| Route {
            id: id.into(),
            context: 9,
            to,
            on_request: true,
        };
        door.set(vec![
            route("main", To::Port(echo())),
            route("other", To::Remote(there)),
            route("asleep", To::Nowhere),
        ]);
        let list = ask(port, "GET /v1/models HTTP/1.1\r\n\r\n");
        assert!(
            ["main", "other", "asleep"]
                .iter()
                .all(|id| list.contains(id))
        );

        let post = |model: &str, more: &str| {
            let body = format!(r#"{{"model":"{model}","n":1}}"#);
            let length = body.len();
            format!(
                "POST /v1/x HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer mine\r\nContent-Length: {length}\r\n{more}\r\n{body}"
            )
        };
        // A name that nobody has goes to the first, as it was sent.
        let got = ask(port, &post("gpt-x", ""));
        assert!(
            got.contains("gpt-x") && got.contains("Bearer mine"),
            "{got}"
        );
        assert!(got.contains("connection: close"), "{got}");
        let foreign = ask(port, &post("other", "Origin: https://evil.test\r\n"));
        assert!(!foreign.contains("their-key"), "{foreign}");
        let got = ask(port, &post("other", ""));
        assert!(got.contains(r#"{"model":"llama3:8b","n":1}"#), "{got}");
        assert!(
            got.contains("Bearer their-key") && !got.contains("mine"),
            "{got}"
        );

        assert!(woken.is_empty());
        let request = post("asleep", "");
        let waiting = thread::spawn(move || ask(port, &request));
        assert_eq!(woken.recv_blocking().unwrap(), "asleep");
        assert!(door.is_awaited("asleep") && !door.is_awaited("main"));
        door.fail("asleep", "no room".into());
        assert!(waiting.join().unwrap().contains("no room"));
        assert!(!door.is_awaited("asleep"));
    }

    #[test]
    fn requests_are_only_watched_while_that_is_on() {
        let (wakes, _woken) = async_channel::unbounded();
        let door = Door::open(0, wakes).unwrap();
        let watch = Arc::<Watch>::default();
        door.show_to(&watch, &Arc::default());
        let route = |to| Route {
            id: "mine".into(),
            context: 9,
            to,
            on_request: false,
        };
        let request = "POST /v1/x?a=1 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 15\r\n\r\n{\"model\":\"gpt\"}";
        door.set(vec![route(To::Port(echo()))]);
        ask(door.port(), request);
        assert!(watch.all().is_empty());

        watch.set(true);
        door.set(vec![route(To::Port(echo()))]);
        let got = ask(door.port(), request);
        assert!(got.contains("connection: close"), "{got}");
        // The connection ends a moment after the answer has come.
        let started = Instant::now();
        while watch.all()[0].total.is_none() && started.elapsed() < PATIENCE {
            thread::sleep(POLL);
        }
        let seen = watch.all().remove(0);
        assert_eq!((seen.path.as_str(), seen.sent), ("/v1/x", 15));
        assert_eq!(
            (seen.asked.as_deref(), seen.model.as_str()),
            (Some("gpt"), "mine")
        );
        assert_eq!((seen.status, seen.is_bad()), (Some(200), false));

        door.set(vec![route(To::Nowhere)]);
        ask(door.port(), &request.replace("localhost", "evil.test"));
        assert_eq!(watch.all()[0].status, Some(403));
    }

    #[test]
    fn a_lone_model_elsewhere_gets_whole_requests_and_none_from_web_pages() {
        let there = || {
            To::Remote(Remote {
                host: "127.0.0.1".into(),
                port: echo(),
                model: "llama3:8b".into(),
                key: Some("their-key".into()),
            })
        };
        let route = |to| Route {
            id: "mine".into(),
            context: 9,
            to,
            on_request: true,
        };
        let (wakes, woken) = async_channel::unbounded();
        let door = Door::open(0, wakes).unwrap();
        let port = door.port();
        door.set(vec![route(To::Nowhere)]);
        let waiting = thread::spawn(move || {
            let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            client.set_read_timeout(Some(PATIENCE)).unwrap();
            let head = "POST /v1/x HTTP/1.1\r\nHost: localhost\r\nContent-Length: 16\r\n\r\n";
            client.write_all(head.as_bytes()).unwrap();
            // The body comes on its own, after the door has read the head.
            thread::sleep(Duration::from_millis(200));
            client.write_all(br#"{"model":"mine"}"#).unwrap();
            let mut answer = String::new();
            let _ = client.read_to_string(&mut answer);
            answer
        });
        woken.recv_blocking().unwrap();
        door.set(vec![route(there())]);
        let got = waiting.join().unwrap();
        assert!(got.contains(r#"{"model":"llama3:8b"}"#), "{got}");

        door.set(vec![route(there())]);
        let got = ask(
            port,
            "GET /v1/files HTTP/1.1\r\nHost: evil.test:8081\r\n\r\n",
        );
        assert!(got.contains("403") && !got.contains("their-key"), "{got}");
    }
}
