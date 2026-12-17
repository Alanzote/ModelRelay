//! Short-lived loopback-only forwarding fixture. The peer owns the protocol.
use std::{fs, io, io::Write, net::TcpListener, net::TcpStream, path::Path, thread, time::*};

fn main() {
    let mut marker = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("launched")
        .unwrap();
    marker.write_all(b"x").unwrap();
    let ports = fs::read_to_string("ports").unwrap();
    let mut ports = ports.split_whitespace().map(|s| {
        let addr = s.parse::<std::net::SocketAddr>().unwrap();
        assert!(addr.ip().is_loopback());
        addr
    });
    let bind = ports.next().unwrap();
    let peer = ports.next().unwrap();
    thread::sleep(Duration::from_millis(350));
    let listener = TcpListener::bind(bind).unwrap();
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(50) && !Path::new("exit").exists() {
        if let Ok((mut a, _)) = listener.accept() {
            thread::spawn(move || {
                a.set_nonblocking(false).unwrap();
                if a.peek(&mut [0]).unwrap_or(0) == 0 {
                    return;
                }
                let mut b = TcpStream::connect(peer).unwrap();
                let (mut c, mut d) = (a.try_clone().unwrap(), b.try_clone().unwrap());
                thread::spawn(move || {
                    let _ = io::copy(&mut c, &mut d);
                    let _ = d.shutdown(std::net::Shutdown::Write);
                });
                let _ = io::copy(&mut b, &mut a);
                let _ = a.shutdown(std::net::Shutdown::Write);
            });
        }
        thread::sleep(Duration::from_millis(10));
    }
    fs::write("done", b"").unwrap();
}
