//! Headless screenshot of the db_client showcase on the Win-GUI backend
//! (Direct2D into an off-screen DIB — no window needed), the Windows twin
//! of `macos_db_client_capture.rs`, for visual-polish iteration against the
//! Electron reference. `#[ignore]`d since it writes a file rather than
//! asserting; run on a Windows host (`dell64`) with
//! `cargo test --features win,tui,tui-images --test win_db_client_capture -- --ignored --nocapture`
//! (cross-built via `cargo xwin test` per `docs/TESTING.md`).
//!
//! `DB_CLIENT_CAPTURE_WIDTH`/`_HEIGHT` (default 1200x760) set the window
//! size, `DB_CLIENT_CAPTURE_PATH` the output PNG (default
//! `db_client_capture_win.png` in the current directory), and
//! `DB_CLIENT_CAPTURE_OPEN_PALETTE=1` opens the Ctrl+K palette first.
#![cfg(all(target_os = "windows", feature = "win", feature = "tui-images"))]

#[allow(dead_code)]
#[path = "../examples/common/mod.rs"]
mod common;

use quadraui::win::testing::driver_with_shell;

fn env_u32(name: &str, default: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
#[ignore]
fn capture_db_client_png() {
    let app = common::db_client_app::DbClientApp::new();
    let config = app.config();
    let w = env_u32("DB_CLIENT_CAPTURE_WIDTH", 1200);
    let h = env_u32("DB_CLIENT_CAPTURE_HEIGHT", 760);
    let mut driver = driver_with_shell(app, config, w, h);
    driver.render();

    if std::env::var("DB_CLIENT_CAPTURE_OPEN_PALETTE").as_deref() == Ok("1") {
        driver.ctrl_char('k');
        driver.render();
    }

    // `WinDriver::screen` is the DIB as `[B, G, R, A]`; reorder to RGBA
    // and flatten onto opaque white the way the real window background
    // would read.
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px in driver.screen().chunks_exact(4) {
        let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
        let inv = 255 - a;
        rgba.push(r.saturating_add(inv));
        rgba.push(g.saturating_add(inv));
        rgba.push(b.saturating_add(inv));
        rgba.push(255);
    }
    let img = image::RgbaImage::from_raw(w, h, rgba)
        .expect("the DIB must be exactly width * height * 4 bytes");
    let out = std::env::var("DB_CLIENT_CAPTURE_PATH")
        .unwrap_or_else(|_| "db_client_capture_win.png".to_string());
    img.save(&out).expect("write png");
    eprintln!("wrote {out}");
}
