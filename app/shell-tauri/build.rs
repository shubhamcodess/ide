//! Writes `tauri.conf.json` from `core-product` (rule N1: the product name and
//! identifier live in one place), then runs Tauri's build step.

#![allow(clippy::print_stdout)] // build scripts talk to Cargo on stdout

use std::path::Path;

/// What the page may load and where it may send anything: only what came with the
/// app, and the daemon, whose port the window puts in place of `*` (ADR-0148).
const POLICY: &str = "default-src 'none'; script-src 'self'; worker-src 'self'; font-src 'self'; \
    connect-src ipc: http://ipc.localhost ws://127.0.0.1:*; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; media-src blob:; frame-src 'none'; object-src 'none'; \
    base-uri 'none'; form-action 'none'";

fn main() {
    let conf = serde_json::json!({
        "$schema": "https://schema.tauri.app/config/2",
        "productName": core_product::DISPLAY_NAME,
        "identifier": core_product::BUNDLE_ID,
        "version": core_product::VERSION,
        "build": { "devUrl": "http://localhost:5174", "frontendDist": "../ui/dist" },
        "app": {
            "withGlobalTauri": true,
            "windows": [],
            "security": {
                "csp": POLICY
            }
        },
        // `release.mjs` switches packaging on and adds the daemon.
        "bundle": { "active": false, "icon": ["icons/icon.png"] },
        // `endpoints` stays empty: `src/updates.rs` makes the address of the channel.
        "plugins": { "updater": {
            "endpoints": [],
            "requireSignedVersion": true,
            "address": core_product::UPDATE_ADDRESS,
            "pubkey": core_product::UPDATE_KEY,
            "spare": core_product::UPDATE_KEY_SPARE,
            "page": core_product::WEBSITE
        } }
    });
    let text = serde_json::to_string_pretty(&conf).unwrap_or_default();
    let path = Path::new("tauri.conf.json");
    if std::fs::read_to_string(path).ok().as_deref() != Some(text.as_str())
        && let Err(e) = std::fs::write(path, text)
    {
        println!("cargo::error=cannot write tauri.conf.json: {e}");
        return;
    }
    // macOS asks the person before a program may hear them, and ends one that
    // does not say what for. A bundle has this in a file; here it is in the program.
    println!("cargo::rerun-if-changed=Info.plist");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!("cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{dir}/Info.plist");
    }
    println!("cargo::rerun-if-changed=build.rs");
    // The built UI is embedded: rebuild the shell whenever it changes.
    println!("cargo::rerun-if-changed=../ui/dist");
    tauri_build::build();
}
