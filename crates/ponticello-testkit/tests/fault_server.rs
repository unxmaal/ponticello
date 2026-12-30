use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use ponticello_testkit::fault_server::{FaultServer, Reply};

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into()
}

// A plain socket, to see exactly which bytes arrive and when the server closes.
fn connect(server: &FaultServer) -> TcpStream {
    let url = server.url();
    let mut stream = TcpStream::connect(url.strip_prefix("http://").unwrap()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    stream
}

fn head(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while !bytes.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    String::from_utf8(bytes).unwrap()
}

fn hundred() -> Reply {
    Reply::new(200)
        .header("Content-Length", "100")
        .body((0..100).collect())
}

#[test]
fn it_sends_what_was_queued() {
    let server = FaultServer::start().unwrap();
    server.push(
        Reply::new(200)
            .header("X-First", "one")
            .header("Content-Type", "audio/mpeg")
            .body(b"the body".to_vec()),
    );
    let mut reply = agent().get(server.url()).call().unwrap();
    assert_eq!(reply.status(), 200);
    assert_eq!(reply.headers()["x-first"], "one");
    assert_eq!(reply.headers()["content-type"], "audio/mpeg");
    assert!(!reply.headers().contains_key("content-length"));
    assert_eq!(reply.body_mut().read_to_vec().unwrap(), b"the body");
}

#[test]
fn it_records_requests() {
    let server = FaultServer::start().unwrap();
    server.push(Reply::new(200));
    server.push(Reply::new(200));
    let agent = agent();
    agent
        .get(format!("{}/first?a=1", server.url()))
        .header("X-Mark", "Here")
        .call()
        .unwrap();
    agent
        .post(format!("{}/second", server.url()))
        .send("id=tr-y")
        .unwrap();
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/first?a=1");
    assert_eq!(requests[0].header("x-mark"), Some("Here"));
    assert_eq!(requests[0].body, b"");
    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].path, "/second");
    assert_eq!(requests[1].header("Content-Length"), Some("7"));
    assert_eq!(requests[1].body, b"id=tr-y");
}

#[test]
fn it_can_cut_a_body() {
    let server = FaultServer::start().unwrap();
    server.push(hundred().cut_after(10));
    let mut stream = connect(&server);
    assert!(head(&mut stream).contains("Content-Length: 100\r\n"));
    let mut body = Vec::new();
    stream.read_to_end(&mut body).unwrap();
    assert_eq!(body, (0..10).collect::<Vec<u8>>());
}

#[test]
fn it_can_stall() {
    let server = FaultServer::start().unwrap();
    server.push(hundred().stall_after(10));
    let mut stream = connect(&server);
    head(&mut stream);
    let mut body = [0; 10];
    stream.read_exact(&mut body).unwrap();
    assert_eq!(body.to_vec(), (0..10).collect::<Vec<u8>>());

    // Silence: neither a byte nor the end of the stream.
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let error = stream.read(&mut body).unwrap_err();
    assert!(matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut
    ));

    drop(server);
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert_eq!(stream.read(&mut body).unwrap(), 0);
}

#[test]
fn an_empty_queue_is_500() {
    let server = FaultServer::start().unwrap();
    let result = agent().get(server.url()).call();
    assert!(matches!(result, Err(ureq::Error::StatusCode(500))));
}
