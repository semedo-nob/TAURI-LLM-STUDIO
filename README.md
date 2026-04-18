# Nelson AI Assistant

A native desktop AI workspace assistant built with **Tauri**, **React**, **TypeScript**, and **Rust**. Bring your own local LLM or use remote providers like OpenAI. Includes RAG-powered code search, dry-run file editing with full rollback support, and cross-platform configuration.

> [!NOTE]
> This project is hosted at [semedo-nob/TAURI-LLM-STUDIO](https://github.com/semedo-nob/TAURI-LLM-STUDIO) but is primarily identified as **Nelson AI Assistant**.

![Platform Support](https://img.shields.io/badge/platform-linux%20%7C%20macos%20%7C%20windows-blue)
![License](https://img.shields.io/badge/license-MIT-green)
![Tauri](https://img.shields.io/badge/tauri-2.1.1-purple)

## ✨ Features

### 🤖 Multi-Model LLM Support
- **Ollama** (default) - Run local LLMs via Ollama
- **OpenAI** - Use GPT-4, GPT-3.5-turbo with API key
- **Local GGUF** - Direct support for quantized models (Gemma, Llama, Mistral)
- **Switch at runtime** - Change models without restarting
- All settings stored in platform-specific config files

### 📁 Intelligent Code Search via RAG
- Index entire workspace (excludes `.git`, `node_modules`, `target`)
- Semantic search using embeddings
- Auto-augment prompts with relevant code context
- Top-k retrieval with relevance scoring

### ✏️ Safe File Editing
- **Dry-run previews** - Always see diffs before writing
- **Confirmation gates** - Approve/reject changes
- **Automatic backups** - Every write creates timestamped backup
- **Full rollback** - Undo any change via task log
- Supports creating new files/folders in workspace

### 📋 Complete Action Logging
- Every action recorded to `.tauri_agent_logs/actions.jsonl`
- Includes: file writes, model switches, indexing operations, rollback info
- Export full audit trail
- Deterministic rollback instructions

### 🛡️ Cross-Platform Configuration
- Linux: `~/.config/llm-workspace-assistant/config.toml`
- macOS: `~/Library/Application Support/llm-workspace-assistant/config.toml`
- Windows: `%APPDATA%\llm-workspace-assistant\config.toml`
- Environment variable overrides for CI/CD

## 🚀 Quick Start

### 1. Download Binary
Pre-built binaries for Linux, macOS, and Windows available on Releases page.

### 2. Configure Your LLM

Default config created at first run. Edit your platform config:

**Linux:**
```bash
nano ~/.config/llm-workspace-assistant/config.toml
```

**macOS:**
```bash
nano ~/Library/Application\ Support/llm-workspace-assistant/config.toml
```

**Windows:**
```powershell
notepad $env:APPDATA\llm-workspace-assistant\config.toml
```

### 3. Example Configurations

#### Ollama (Local)
```toml
[llm]
provider = "ollama"
api_endpoint = "http://localhost:11434"
model = "llama3.2:3b"
api_key = ""
max_tokens = 2048
temperature = 0.7

[app]
auto_approve = false
log_level = "info"
```

**Setup:**
```bash
# Install Ollama from ollama.ai
ollama pull llama3.2:3b
ollama serve

# In another terminal, launch the assistant
```

#### OpenAI
```toml
[llm]
provider = "openai"
api_endpoint = "https://api.openai.com/v1"
model = "gpt-4"
api_key = "sk-..."
max_tokens = 4096
temperature = 0.7

[app]
auto_approve = false
log_level = "info"
```

#### Local GGUF (via Python)
```toml
[llm]
provider = "local_cpp"
api_endpoint = "http://localhost:8000"
model = "/path/to/model.gguf"
api_key = ""
max_tokens = 2048
temperature = 0.7

[app]
auto_approve = false
log_level = "info"
```

### 4. Launch
```bash
./nelson-ai-assistant  # or npm run tauri dev for development
```

## 🏗️ Build from Source

### Prerequisites
- Node.js 18+
- Rust 1.70+
- Python 3.8+
- Tauri CLI

### Installation

```bash
# Clone repository
git clone https://github.com/semedo-nob/TAURI-LLM-STUDIO.git
cd TAURI-LLM-STUDIO

# Install dependencies
npm install
cargo build --release

# Build Tauri app
npm run tauri build

# Binary at: src-tauri/target/release/nelson-ai-assistant
```

### Development

```bash
# Terminal 1: Watch frontend
npm run dev

# Terminal 2: Start Tauri dev server
npm run tauri dev
```

## 📖 Usage Guide

### 1. Attach a Workspace
- Click "Open Workspace" button
- Select any project directory
- Recent workspaces auto-saved for quick access

### 2. Ask Questions
- Type queries in chat
- Assistant auto-includes relevant code via RAG
- All responses logged for audit trail

### 3. Edit Files Safely
1. Ask assistant to edit a file: "Update button color to blue in App.tsx"
2. Review the **diff preview** in the confirmation dialog
3. Click ✅ to approve or ❌ to reject
4. Change is applied (or discarded)

### 4. Rollback Changes
- Open "Task Log" panel
- Find the action you want to undo
- Click "Rollback"
- Original file restored from backup

### 5. Switch Models
- Click model dropdown at top
- Select new provider/model
- Click "Switch"
- Next query uses new model
- Full history preserved

## 🔧 Configuration Reference

### Full config.toml Schema

```toml
[llm]
# Provider: "ollama", "openai", "local_cpp"
provider = "ollama"
api_endpoint = "http://localhost:11434"
model = "llama3.2:3b"
api_key = ""  # Required for OpenAI
max_tokens = 2048
temperature = 0.7

[app]
# Auto-approve all file writes (dangerous!)
auto_approve = false
# Log level: "debug", "info", "warn", "error"
log_level = "info"

[runtime]
# Optional: Override env vars NELSON_AI_PYTHON, NELSON_AI_MODEL, NELSON_AI_ASSISTANT
python_path = "/usr/bin/python3"
model_path = "/opt/models/gemma.gguf"
assistant_script = "/opt/assistant.py"
```

## 🧪 Testing

Run full test suite:
```bash
npm run build
npm run tauri build

# Manual testing (see TEST_PLAN.md)
```

## 📚 Architecture

```
TAURI-LLM-STUDIO/
├── src/                    # React + TypeScript frontend
│   ├── App.tsx            # Main UI component
│   ├── main.tsx           # Entry point
│   └── App.css            # Styles
├── src-tauri/             # Rust backend
│   ├── src/
│   │   ├── main.rs        # Tauri entry point
│   │   ├── lib.rs         # Core Rust logic (1700+ lines)
│   │   └── python/
│   │       └── worker.py  # Python bridge for LLM
│   ├── Cargo.toml         # Rust dependencies
│   └── tauri.conf.json    # Tauri config
├── .tauri_agent_logs/     # Task logs & backups (ignored in git)
└── public/                # Static assets
```

### Key Components

**Frontend (React)**
- Chat interface with message history
- Workspace file tree browser
- File editor with diff viewer
- Model switcher dropdown
- Task log panel with rollback

**Backend (Rust)**
- WorkerBridge: Manages Python assistant process lifecycle
- Config system: Platform-aware settings
- RAG system: File indexing & semantic search
- Write pipeline: Dry-run → preview → confirm → backup → execute
- Logging: JSONL-based audit trail

**Python Worker**
- Bridge protocol for LLM communication
- Supports Ollama, OpenAI, local GGUF
- Streaming response handling

## 🔐 Security & Safety

✅ **All file writes require explicit approval**  
✅ **Every change backed up before applying**  
✅ **Full audit trail in `.tauri_agent_logs/`**  
✅ **Command blocklist prevents dangerous operations**  
✅ **No network access without explicit LLM provider**

## 🐛 Troubleshooting

### "Python runtime not found"
- Check NELSON_AI_PYTHON env var
- Or set `python_path` in config.toml
- Verify Python installation: `python3 --version`

### "Model file not found"
- Check NELSON_AI_MODEL env var  
- Or set `model_path` in config.toml
- Ensure you've downloaded the model

### "Assistant script not found"
- Check NELSON_AI_ASSISTANT env var
- Or set `assistant_script` in config.toml

### Ollama connection refused
- Ensure Ollama is running: `ollama serve`
- Check endpoint in config: `http://localhost:11434`

### "Lock poisoned" errors
- Rare issue where internal mutex is corrupted
- Restart the application

## 📝 Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development guidelines, code style, and PR process.

## 📄 License

MIT License - see [LICENSE](LICENSE) file for details.

## 🤝 Support

- 📖 [Full Documentation](https://github.com/semedo-nob/TAURI-LLM-STUDIO/wiki)
- 🐛 [Issue Tracker](https://github.com/semedo-nob/TAURI-LLM-STUDIO/issues)
- 💬 [Discussions](https://github.com/semedo-nob/TAURI-LLM-STUDIO/discussions)

## 🎬 Demo

[Video demo coming soon - placeholder]

---

**Built with ❤️ using Rust, React, and Tauri**
**Inspired by token limits in paid agents**
