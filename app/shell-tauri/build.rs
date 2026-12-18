//! Writes `tauri.conf.json` from `core-product` (rule N1: the product name and
//! identifier live in one place), then runs Tauri's build step.

#![allow(clippy::print_stdout)] // build scripts talk to Cargo on stdout

use std::path::Path;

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
                "csp": "default-src 'self'; connect-src 'self' ws://127.0.0.1:*; style-src 'self' 'unsafe-inline'; img-src 'self' data:"
            }
        },
        "bundle": { "active": false, "icon": ["icons/icon.png"] }
    });
    let text = serde_json::to_string_pretty(&conf).unwrap_or_default();
    let path = Path::new("tauri.conf.json");
    if std::fs::read_to_string(path).ok().as_deref() != Some(text.as_str())
        && let Err(e) = std::fs::write(path, text)
    {
        println!("cargo::error=cannot write tauri.conf.json: {e}");
        return;
    }
    println!("cargo::rerun-if-changed=build.rs");
    // The built UI is embedded: rebuild the shell whenever it changes.
    println!("cargo::rerun-if-changed=../ui/dist");
    tauri_build::build();
}
