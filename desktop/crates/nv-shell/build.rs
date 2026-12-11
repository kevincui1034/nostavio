//! Tauri's build step: the app's own commands are listed here, so each one needs a permission
//! in `capabilities/` before a page may call it (`allow-host-call`...).
//!
//! The UI is built separately (`npm run build` in `desktop/ui`). With the default
//! `custom-protocol` feature Tauri embeds `desktop/ui/dist` at compile time; when it is missing a
//! placeholder page is written so `cargo build --workspace` never fails for want of a UI build.

const COMMANDS: &[&str] = &[
    "host_call",
    "host_state",
    "host_list",
    "host_switch",
    "host_forget",
    "host_pair",
    "host_pair_cancel",
    "pick_file",
    "pick_files",
    "open_pdf",
    "open_path",
    "open_url",
    "save_file",
    "term_attach",
    "term_detach",
    "takeover_open",
    "takeover_frames",
    // In-app updates (`src/updates.rs`); granted to the main window only (`capabilities/main.json`).
    "update_state",
    "update_check",
    "update_download",
    "update_cancel",
    "update_install",
];

const PLACEHOLDER: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Nostavio</title>\
<body style=\"font:14px system-ui;background:#dcecf3;color:#152d3b;padding:2rem\">\
<p>The window's UI is not built. Run <code>npm run build</code> in <code>desktop/ui</code>, then build again.</p></body></html>\n";

fn main() {
    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
    if !dist.join("index.html").exists() {
        let _ = std::fs::create_dir_all(&dist);
        let _ = std::fs::write(dist.join("index.html"), PLACEHOLDER);
    }
    println!("cargo:rerun-if-changed=../../ui/dist");
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .unwrap_or_else(|e| panic!("tauri build step: {e:#}"));
}
