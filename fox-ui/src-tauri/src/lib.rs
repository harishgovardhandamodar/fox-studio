//! Fox Studio desktop shell (Tauri v2).
//!
//! The same frontend bundle (dist/) is served by fox-agentd on
//! 127.0.0.1:5170 in headless/web mode; here Tauri embeds it. The only
//! native command exposed today is a health/version probe — all control
//! plane traffic goes over the fox-agentd HTTP/SSE API (:5171), keeping
//! the desktop and web builds behaviourally identical. fox-agentd is the
//! sidecar: it serves `/api/runs/stream` plus the `/sse/ebf|wallets|ledger|
//! approvals|execution/{run_id}` bridge endpoints, so no second SSE binary
//! (or port) is needed.

pub mod hic_signer;

#[tauri::command]
fn fox_versions() -> serde_json::Value {
    serde_json::json!({
        "shell": "tauri-2",
        "fox_core": "0.1.0",
        "spectrum_levels": ["L0", "L1", "L2", "L3", "L4", "L5"],
    })
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        use tauri::Emitter;
                        let _ = app.emit("fox://toggle-palette", ());
                    }
                })
                .build(),
        )
        .setup(|app| {
            use tauri::Manager;
            use tauri_plugin_global_shortcut::GlobalShortcutExt;
            // System-wide: Alt+Space toggles the command palette even
            // when Fox Studio is in the background (macOS Cmd+Space is
            // Spotlight's, hence Alt).
            let _ = app.global_shortcut().register("Alt+Space");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            fox_versions,
            hic_signer::hic_get_or_create_operator_key,
            hic_signer::hic_sign_challenge
        ])
        .run(tauri::generate_context!())
        .expect("error while running Fox Studio");
}
