// Suppress extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        if let Err(e) = modeldock_lib::mcp::run_mcp_stdio() {
            eprintln!("ModelDock MCP error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args.iter().any(|a| a == "--hardware-json") {
        let hw = modeldock_lib::hardware::detect_hardware();
        println!("{}", serde_json::to_string_pretty(&hw).unwrap_or_default());
        return;
    }

    modeldock_lib::run_gui();
}
