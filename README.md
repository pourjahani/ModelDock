# ModelDock

A single-file portable Windows x64 GUI for finding, installing, verifying, and wiring AI models from Hugging Face, Civitai, GitHub, Ollama, and direct HTTPS URLs into local tools (**ComfyUI**, **Ollama**, **Diffusers**, **LM Studio**, and **MCP agents**).

## Key Features
- **Single portable executable** (`dist-portable\ModelDock.exe`, Tauri v2 + Rust + embedded React/TypeScript) with zero runtime dependency on Python, Node.js, or Git.
- **Unified name, type & tag search** across Hugging Face and Civitai with compact 2-column horizontal cards, lazy 1-image thumbnail conveyor, and multi-version size ranges.
- **Companion & extra requirement suggestions** (VAEs, text encoders, LoRAs, workflows, custom nodes) with live reuse detection against existing ComfyUI assets.
- **First-class LoRA, GGUF & Text Encoder support** with trigger-word storage, Ollama `Modelfile` import, and LM Studio linking.
- **Resumable downloads & security hygiene** with HTTP `Range` resume, cross-origin `Authorization` stripping, SHA-256 verification, token redaction in logs, DPAPI/portable secret storage, and Zip-Slip-safe extraction.
- **App & runtime management** including Git-backed ComfyUI install/update, ComfyUI-Manager installer (+ opt-in `allow_pip_install` toggle), automatic `cu130`/`cu128` PyTorch backend selection, process-stop permission prompts for locked files, Ollama portable, isolated Diffusers venvs, and basic requirements installer (`uv`, Python 3.12, Portable MinGit, VC++ Redistributable).
- **Live Installed Library** showing models as soon as downloads start with live status (`Downloading`, `Pending`, `Partial`, `Failed`, `SHA-256 Verified`) and subfolder/content chips.
- **Built-in MCP server** (`ModelDock.exe --mcp`).

## Build (Windows x64)
Requirements: Node.js, Rust (`x86_64-pc-windows-msvc`), and Visual Studio Build Tools.

```powershell
npm.cmd install
cargo test --manifest-path src-tauri/Cargo.toml --offline
powershell -ExecutionPolicy Bypass -File scripts/build-portable.ps1
```

The standalone binary is written to `dist-portable\ModelDock.exe`.

## Data & Privacy
ModelDock stores its local SQLite catalog, caches, logs, and downloaded models in a `ModelDock-data\` sidecar folder beside the executable (or `%LOCALAPPDATA%\ModelDock\` if the directory is read-only). No tokens or user data are committed to this repository.
