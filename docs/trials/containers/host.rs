// trial only: host <dir> <cpus> <mib> [plain|replace] [relaxed|full] [share]
use krun::*;
use std::{env, path::Path};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = env::args().collect();
    let d = Path::new(&a[1]);
    let get = |i: usize, x: &str| a.get(i).cloned().unwrap_or_else(|| x.to_owned());
    let (i, o, e) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut dev = MmioDeviceManager::new();
    let mut c = ConsoleDevice::builder();
    use std::os::fd::AsFd;
    c.add_default_console(Some(i.as_fd()), Some(o.as_fd()), Some(e.as_fd()))?;
    dev.add(c.build()?);
    dev.add(FsDevice::new("/dev/root", &d.join("root"))?);
    if let Some(s) = a.get(6) { let mut f = FsDevice::new("share", Path::new(s))?; f.set_cache_policy(CachePolicy::Auto)?; dev.add(f); }
    let mut b = BlockDevice::new("data", &d.join("data.img"), DiskFormat::Raw)?;
    b.set_sync_mode(if get(5, "full") == "full" { SyncMode::Full } else { SyncMode::Relaxed });
    b.set_parallel_reads(true);
    dev.add(b);
    if d.join("vol.img").exists() { let mut v = BlockDevice::new("vol", &d.join("vol.img"), DiskFormat::Raw)?; v.set_sync_mode(if env::var("VOL").as_deref() == Ok("relaxed") { SyncMode::Relaxed } else { SyncMode::Full }); v.set_parallel_reads(true); dev.add(v); }
    dev.add(NetDevice::new_unixgram_path("net0", &d.join("net.sock"), [0x5a,0x94,0xef,0xe4,0x0c,0xee], 0, NetFlags::VFKIT)?);
    let mut v = VsockDevice::new(3, TsiFlags::empty())?;
    v.add_unix_port(1024, &d.join("ctl.sock"), true);
    v.add_unix_port(1025, &d.join("docker.sock"), true);
    v.add_unix_port(1026, &d.join("port.sock"), true);
    dev.add(v);
    dev.add(RngDevice::new()?);
    let mut bal = BalloonDevice::new()?;
    if get(4, "replace") == "replace" { bal.set_free_page_reporting_mode(FreePageReportingMode::Replace); }
    dev.add(bal);
    let mut p = Payload::load_krunfw()?;
    p.append_cmdline("init=/trial-init");
    if let Ok(x) = env::var("EXTRA") { p.append_cmdline(&x); }
    let mut m = VmmBuilder::new();
    m.vcpus(get(2, "4").parse()?)?.ram_mib(get(3, "8192").parse()?)?.payload(p).devices(dev).shutdown_support(true);
    m.build()?.run_and_exit()?;
    Ok(())
}
