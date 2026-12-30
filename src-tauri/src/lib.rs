use filljournal_calc::{engine_status, summarize_fill, FillInput, FillSummary};
use serde::{Deserialize, Serialize};

/// Status payload returned to the frontend over Tauri IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub app_name: String,
    pub app_version: String,
    pub ipc_transport: String,
    pub calc_status: String,
    pub sample_summary: FillSummary,
}

/// Builds a deterministic status payload using the calculation crate placeholder.
pub fn build_app_status() -> Result<AppStatus, String> {
    let sample_summary = summarize_fill(FillInput {
        gross_pnl_cents: 12_500,
        commission_cents: 450,
        fees_cents: 125,
    })
    .map_err(|err| err.to_string())?;

    Ok(AppStatus {
        app_name: "FillJournal".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        ipc_transport: "tauri-ipc".to_string(),
        calc_status: engine_status().to_string(),
        sample_summary,
    })
}

/// Tauri IPC command invoked by the frontend window.
#[tauri::command]
fn get_app_status() -> Result<AppStatus, String> {
    build_app_status()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![get_app_status])
        .run(tauri::generate_context!())
        .expect("error while running FillJournal desktop application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_app_status_returns_expected_payload() {
        let status = get_app_status().expect("status command should succeed");

        assert_eq!(status.app_name, "FillJournal");
        assert_eq!(status.app_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(status.ipc_transport, "tauri-ipc");
        assert_eq!(status.calc_status, "filljournal-calc placeholder ready");
        assert_eq!(status.sample_summary.net_pnl_cents, 11_925);
    }

    #[test]
    fn app_status_serializes_with_camel_case_keys() {
        let status = build_app_status().expect("status should build");
        let json = serde_json::to_value(&status).expect("status should serialize");

        assert_eq!(json["appName"], "FillJournal");
        assert_eq!(json["ipcTransport"], "tauri-ipc");
        assert_eq!(json["sampleSummary"]["netPnlCents"], 11_925);
    }
}
