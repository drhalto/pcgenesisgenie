use genie_core::Genie;
use serde_json::Value;

/// The single entry point the UI calls. Every command is implemented in `genie-core`.
#[tauri::command(async)]
fn genie(command: String, args: Option<Value>, state: tauri::State<'_, Genie>) -> Result<Value, String> {
    state.dispatch(&command, args.unwrap_or(Value::Null))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Genie::new())
        .invoke_handler(tauri::generate_handler![genie])
        .run(tauri::generate_context!())
        .expect("error while running PCGenesis Genie");
}
