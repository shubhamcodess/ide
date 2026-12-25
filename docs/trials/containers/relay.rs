// relay <tcp port> <unix socket>
use std::{env, io, net::*, os::unix::net::UnixStream, thread};
unsafe extern "C" { fn setsockopt(fd: i32, level: i32, name: i32, v: *const i32, len: u32) -> i32; }
fn big(fd: i32) { for name in [0x1001, 0x1002] { let v: i32 = 4 << 20; unsafe { setsockopt(fd, 0xffff, name, &v, 4); } } }
fn pump(mut a: impl io::Read, mut b: impl io::Write) { let mut buf = vec![0u8; 256 * 1024]; while let Ok(n) = a.read(&mut buf) { if n == 0 || b.write_all(&buf[..n]).is_err() { break } } }
unsafe extern "C" { fn recv(fd: i32, b: *mut u8, n: usize, flags: i32) -> isize; }
/// Reads what is there: waits for the first bytes, then takes all that is ready, so that the other side gets few large writes.
fn gather(from: i32, mut to: impl io::Write) {
    let mut buf = vec![0u8; 512 * 1024];
    loop {
        let mut n = 0usize; let mut spins = 0;
        loop {
            let r = unsafe { recv(from, buf.as_mut_ptr().add(n), buf.len() - n, if n == 0 { 0 } else { 0x80 }) };
            if r > 0 { n += r as usize; spins = 0; if n == buf.len() { break } } else if n == 0 { return } else if r < 0 && spins < 3 && n >= 65536 { spins += 1; thread::yield_now(); } else { break }
        }
        if to.write_all(&buf[..n]).is_err() { return }
    }
}
fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    for c in TcpListener::bind(("127.0.0.1", a[1].parse().unwrap()))?.incoming() {
        let (c, path) = (c?, a[2].clone());
        thread::spawn(move || { let Ok(u) = UnixStream::connect(path) else { return }; let _ = c.set_nodelay(true); if env::var("BIG").is_ok() { use std::os::fd::AsRawFd; big(u.as_raw_fd()); big(c.as_raw_fd()); }
            let (c2, u2) = (c.try_clone().unwrap(), u.try_clone().unwrap());
            thread::spawn(move || { pump(&c2, &u2); let _ = u2.shutdown(Shutdown::Write); }); { use std::os::fd::AsRawFd; gather(u.as_raw_fd(), &c); } let _ = c.shutdown(Shutdown::Both); });
    }
    Ok(())
}
