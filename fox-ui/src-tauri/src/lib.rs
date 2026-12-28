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
        .invoke_handler(tauri::generate_handler![fox_versions])
        .run(tauri::generate_context!())
        .expect("error while running Fox Studio");
}
