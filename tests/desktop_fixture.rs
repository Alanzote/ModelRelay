//! Short-lived loopback-only forwarding fixture. The peer owns the protocol.
use std::{fs, io, io::Write, net::TcpListener, net::TcpStream, path::Path, thread, time::*};

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        param: usize,
    ) -> usize;
    fn PeekMessageW(msg: *mut usize, window: usize, low: u32, high: u32, remove: u32) -> i32;
}

fn main() {
    if let Some(arg) = std::env::args().nth(1) {
        let base = std::env::current_exe().unwrap();
        match arg.as_str() {
            "status" => {
                let file = if base.with_file_name("wrong").exists() {
                    "wrong"
                } else {
                    "runtime"
                };
                if let Ok(id) = fs::read_to_string(base.with_file_name(file)) {
                    println!(r#"{{"status":"running","pid":{id},"isDaemon":false}}"#);
                } else {
                    println!(r#"{{"status":"not-running"}}"#);
                }
                return;
            }
            "enable" | "disable" => {
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(base.with_file_name("commands"))
                    .unwrap()
                    .write_all(arg.as_bytes())
                    .unwrap();
                fs::write(base.with_file_name("action"), arg).unwrap();
                for _ in 0..100 {
                    if !base.with_file_name("action").exists() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                std::process::exit(1);
            }
            _ => {}
        }
    }
    if std::env::args().nth(1).as_deref() == Some("probe") {
        let base = std::env::current_exe().unwrap();
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(base.with_file_name("probed"))
            .unwrap();
        log.write_all(b"p").unwrap();
        if base.with_file_name("late").exists() && log.metadata().unwrap().len() > 1 {
            println!("[1]");
            return;
        }
        print!(
            "{}",
            fs::read_to_string(base.with_file_name("reply")).unwrap()
        );
        return;
    }
    if Path::new("require-service").exists() {
        assert_eq!(
            std::env::args().skip(1).collect::<Vec<_>>(),
            ["--run-as-service"]
        );
        fs::write("service", b"verified").unwrap();
    }
    let class: Vec<_> = "Static".encode_utf16().chain([0]).collect();
    // Hidden top-level system control with the fixture's own message queue.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0x80000000,
            0,
            0,
            1,
            1,
            0,
            0,
            0,
            0,
        )
    };
    assert_ne!(window, 0);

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
    let listen = || {
        let socket = TcpListener::bind(bind).unwrap();
        socket.set_nonblocking(true).unwrap();
        socket
    };
    let mut listener = (!Path::new("offline").exists()).then(listen);
    fs::write("runtime", std::process::id().to_string()).unwrap();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(50) && !Path::new("exit").exists() {
        let mut msg = [0usize; 16];
        // MSG fits in the aligned buffer; accept only WM_CLOSE for our window.
        if unsafe { PeekMessageW(msg.as_mut_ptr(), window, 0x10, 0x10, 1) } != 0 {
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open("closed")
                .unwrap()
                .write_all(b"c")
                .unwrap();
            if !Path::new("ignore").exists() {
                break;
            }
        }
        if let Ok(action) = fs::read_to_string("action") {
            match action.as_str() {
                "enable" => listener = Some(listen()),
                "disable" => listener = None,
                _ => continue,
            }
            fs::remove_file("action").unwrap();
        }
        if let Some(socket) = &listener
            && let Ok((mut a, _)) = socket.accept()
        {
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
