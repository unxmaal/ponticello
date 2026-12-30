use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

enum Ending {
    Whole,
    Cut(usize),
    Stall(usize),
}

pub struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    ending: Ending,
}

impl Reply {
    pub fn new(status: u16) -> Reply {
        Reply {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            ending: Ending::Whole,
        }
    }

    // No header is added for you but "Connection: close", so a length can lie or be absent.
    pub fn header(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn body(mut self, body: Vec<u8>) -> Reply {
        self.body = body;
        self
    }

    pub fn cut_after(mut self, bytes: usize) -> Reply {
        self.ending = Ending::Cut(bytes);
        self
    }

    pub fn stall_after(mut self, bytes: usize) -> Reply {
        self.ending = Ending::Stall(bytes);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self
            .headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.as_str())
    }
}

#[derive(Default)]
struct Log {
    queue: VecDeque<Reply>,
    requests: Vec<Request>,
    stopped: bool,
}

#[derive(Default)]
struct Shared {
    log: Mutex<Log>,
    stop: Condvar,
    closing: AtomicBool,
}

impl Shared {
    fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().unwrap_or_else(|e| e.into_inner())
    }
}

type Connection = (TcpStream, JoinHandle<()>);

pub struct FaultServer {
    address: SocketAddr,
    shared: Arc<Shared>,
    acceptor: Option<JoinHandle<Vec<Connection>>>,
}

fn line(reader: &mut impl BufRead) -> Result<String> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_request(stream: &TcpStream) -> Result<Request> {
    let mut reader = BufReader::new(stream);
    let first = line(&mut reader)?;
    let mut parts = first.split(' ');
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return Err(Error::other("not a request"));
    };
    let mut request = Request {
        method: method.to_string(),
        path: path.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    loop {
        let header = line(&mut reader)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header
            .split_once(':')
            .ok_or_else(|| Error::other("bad header"))?;
        request
            .headers
            .push((name.to_string(), value.trim().to_string()));
    }
    // A chunked body is not read: better to fail loudly than to record an empty one.
    if request.header("transfer-encoding").is_some() {
        return Err(Error::other("chunked"));
    }
    let length = match request.header("content-length") {
        Some(value) => value.parse().map_err(Error::other)?,
        None => 0,
    };
    reader.take(length).read_to_end(&mut request.body)?;
    if request.body.len() as u64 != length {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok(request)
}

fn send(mut stream: &TcpStream, reply: &Reply) -> Result<()> {
    let mut head = format!("HTTP/1.1 {} Fake\r\n", reply.status);
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let end = match reply.ending {
        Ending::Whole => reply.body.len(),
        Ending::Cut(bytes) | Ending::Stall(bytes) => bytes.min(reply.body.len()),
    };
    stream.write_all(head.as_bytes())?;
    stream.write_all(&reply.body[..end])
}

fn serve(stream: &TcpStream, shared: &Shared) -> Result<()> {
    let request = read_request(stream)?;
    let reply = {
        let mut log = shared.log();
        log.requests.push(request);
        log.queue.pop_front()
    };
    let reply = reply.unwrap_or_else(|| Reply::new(500).header("Content-Length", "0"));
    send(stream, &reply)?;
    if let Ending::Stall(_) = reply.ending {
        let log = shared.log();
        drop(shared.stop.wait_while(log, |log| !log.stopped));
    }
    Ok(())
}

fn accept(listener: TcpListener, shared: Arc<Shared>) -> Vec<Connection> {
    let mut connections = Vec::new();
    for stream in listener.incoming() {
        if shared.closing.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = stream else { continue };
        // The second handle lets the server's drop wake a thread that is reading or writing.
        let Ok(handle) = stream.try_clone() else {
            continue;
        };
        let shared = shared.clone();
        let thread = thread::spawn(move || {
            // A client that goes away is part of what is being tested.
            let _ = serve(&stream, &shared);
            let _ = stream.shutdown(Shutdown::Write);
        });
        connections.push((handle, thread));
    }
    connections
}

impl FaultServer {
    pub fn start() -> Result<FaultServer> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let acceptor = Some(thread::spawn(move || accept(listener, theirs)));
        Ok(FaultServer {
            address,
            shared,
            acceptor,
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn push(&self, reply: Reply) {
        self.shared.log().queue.push_back(reply);
    }

    pub fn requests(&self) -> Vec<Request> {
        self.shared.log().requests.clone()
    }
}

impl Drop for FaultServer {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        // Wakes the acceptor. If that fails, leaving it behind is better than hanging.
        if TcpStream::connect(self.address).is_err() {
            return;
        }
        let Some(Ok(connections)) = self.acceptor.take().map(JoinHandle::join) else {
            return;
        };
        self.shared.log().stopped = true;
        self.shared.stop.notify_all();
        for (stream, thread) in connections {
            let _ = stream.shutdown(Shutdown::Both);
            let _ = thread.join();
        }
    }
}
