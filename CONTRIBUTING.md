# Contributing to Nelson AI Assistant

Thank you for your interest in contributing! This guide outlines how to help develop Nelson AI Assistant.

## Code of Conduct

Be respectful, inclusive, and constructive in all interactions.

## Getting Started

### Prerequisites
- Node.js 18+
- Rust 1.70+
- Python 3.8+
- Git

### Setup Development Environment

```bash
# Clone the repository
git clone https://github.com/yourusername/nelson-ai-assistant.git
cd nelson-ai-assistant

# Install Node dependencies
npm install

# Install Rust (if needed)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Set environment variables
export NELSON_AI_PYTHON=/path/to/python3
export NELSON_AI_MODEL=/path/to/model.gguf
export NELSON_AI_ASSISTANT=/path/to/assistant.py

# Run dev server
npm run tauri dev
```

## Development Workflow

### 1. Create a Feature Branch

```bash
git checkout -b feature/your-feature-name
```

Naming convention:
- `feature/` - new features
- `fix/` - bug fixes
- `docs/` - documentation
- `refactor/` - code refactoring
- `test/` - tests

### 2. Code Style

#### Rust Backend

```bash
# Format code
cargo fmt

# Check with clippy linter
cargo clippy -- -D warnings
```

Follow these conventions:
- Use descriptive variable names
- Max line length: 100 characters
- Use `?` operator instead of `.unwrap()`
- Write doc comments for public functions
- Avoid `unsafe` unless absolutely necessary

Example:
```rust
/// Processes the RAG query and returns top-k results.
fn rag_query(query: &str, top_k: usize) -> Result<Vec<Result>, String> {
    let chunks = read_indexed_chunks()?;
    let scored = chunks
        .iter()
        .map(|chunk| (chunk, score_chunk(chunk, query)))
        .filter(|(_, score)| *score > 0)
        .collect::<Vec<_>>();
    
    Ok(scored[..(top_k.min(scored.len()))]
        .iter()
        .map(|(chunk, _)| chunk.clone())
        .collect())
}
```

#### React/TypeScript Frontend

```bash
# Format with Prettier
npx prettier --write src/

# Check types
tsc --noEmit
```

Follow these conventions:
- Use functional components with hooks
- Props interfaces named `ComponentNameProps`
- Event handlers: `handle<EventName>` or `on<EventName>`
- State variables: `const [state, setState] = useState(...)`
- Max line length: 100 characters
- Use absolute imports where available

Example:
```tsx
interface ChatMessageProps {
  role: "user" | "assistant";
  content: string;
  timestamp: string;
}

export function ChatMessage({ role, content, timestamp }: ChatMessageProps) {
  return (
    <div className={`message message-${role}`}>
      <span className="timestamp">{formatTime(timestamp)}</span>
      <p>{content}</p>
    </div>
  );
}
```

### 3. Making Changes

#### Frontend Changes (`src/`)
- React components in TypeScript
- CSS modules or inline styles
- Import Tauri commands from `@tauri-apps/api/core`

#### Backend Changes (`src-tauri/src/`)
- `main.rs`: Tauri entry point
- `lib.rs`: Core logic + commands
- Follow the existing architecture:
  - `WorkerBridge` for LLM process management
  - `AppState` for shared state
  - `#[tauri::command]` macros for exposed functions

### 4. Logging & Testing

Add logging for new features:

```rust
log_action(
    "feature_name",
    "Human-readable description",
    "Before state/hash",
    "After state/hash",
    "Rollback instructions"
)?;
```

Test new features manually:
```bash
# Start dev mode
npm run tauri dev

# Test in Tauri dev window
# File Changes > Test dry-run, approval, rollback
# Model Switching > Test provider switch + config persistence
# RAG Indexing > Test index + query
```

### 5. Write Tests

Add unit tests in Rust:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rag_scoring() {
        let chunk = RagChunk {
            path: "test.rs".to_string(),
            content: "let x = 42;".to_string(),
            chunk_index: 0,
        };
        
        let score = score_rag_chunk(&chunk, &["let", "x"]);
        assert!(score > 0);
    }
}
```

Run tests:
```bash
cargo test
```

### 6. Documentation

- Document public functions with `///` comments
- Add examples to complex functions
- Update README.md for user-facing changes
- Add section to CONTRIBUTING.md if needed

Example:
```rust
/// Calculates semantic similarity between query and chunk.
///
/// # Arguments
/// * `chunk` - RAG chunk to score
/// * `query_terms` - Tokenized query words
///
/// # Returns
/// Relevance score (0+ means relevant)
///
/// # Example
/// ```
/// let chunk = RagChunk { ... };
/// let score = score_rag_chunk(&chunk, &["test", "function"]);
/// assert!(score > 0);
/// ```
fn score_rag_chunk(chunk: &RagChunk, query_terms: &[&str]) -> usize {
    // implementation
}
```

## Commit Message Convention

Use clear, descriptive commit messages:

```
feat: Add RAG query caching layer
fix: Resolve model switch race condition
docs: Update configuration guide
refactor: Extract diff logic into helper module
test: Add integration tests for file writes
```

Format:
```
<type>: <subject>

<body (optional)>

<footer (optional)>
```

Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `ci`

## Pull Requests

### Before Submitting

1. **Format code:**
   ```bash
   cargo fmt
   npx prettier --write src/
   ```

2. **Check linting:**
   ```bash
   cargo clippy -- -D warnings
   tsc --noEmit
   ```

3. **Test locally:**
   ```bash
   npm run tauri dev
   # Manually test feature
   ```

4. **Update docs:**
   - README.md (if user-facing)
   - Inline code comments (if complex logic)

### PR Checklist

- [ ] Branch created from `main`
- [ ] Code formatted (`cargo fmt`, prettier)
- [ ] Linting passes (`cargo clippy`, tsc)
- [ ] Tests added/pass (`cargo test`)
- [ ] Commit messages follow convention
- [ ] PR description explains changes
- [ ] Screenshots/GIFs for UI changes
- [ ] Related issues referenced

### PR Description Template

```markdown
## Description
Brief explanation of the change.

## Type of Change
- [ ] Bug fix
- [ ] New feature
- [ ] Breaking change
- [ ] Documentation update

## Related Issues
Fixes #123

## Testing Steps
1. Step to reproduce
2. Another step
3. Verify result

## Screenshots (if applicable)
[Attach images]

## Checklist
- [ ] Code follows style guidelines
- [ ] Self-review completed
- [ ] Tests added/pass
- [ ] Documentation updated
```

## Architecture Guidelines

### Frontend-Backend Communication

All Tauri commands defined in `src-tauri/src/lib.rs`:

```rust
#[tauri::command]
async fn my_command(param: String) -> Result<ResponseType, String> {
    // Implementation
}
```

Called from React:
```tsx
import { invoke } from "@tauri-apps/api/core";

const response = await invoke<ResponseType>("my_command", {
    param: "value"
});
```

### File Organization

```
src-tauri/src/
├── main.rs           # Entry point
├── lib.rs            # All logic + commands (1700+ lines)
└── python/
    └── worker.py     # Python bridge

src/
├── App.tsx           # Main component
├── main.tsx          # React entry
└── App.css           # Styles
```

### State Management

App state stored in `AppState`:
```rust
pub struct AppState {
    worker: Arc<Mutex<WorkerBridge>>,
    pending_writes: Arc<Mutex<HashMap<String, PendingWrite>>>,
    rag_cache: Arc<Mutex<HashMap<String, Vec<RagChunk>>>>,
}
```

Access in commands:
```rust
#[tauri::command]
fn my_command(state: State<'_, AppState>) -> Result<String, String> {
    let worker = Arc::clone(&state.worker);
    // Use worker...
}
```

## Reporting Issues

### Bug Report

```markdown
**Describe the bug**
Clear description of issue.

**Steps to reproduce**
1. Open workspace
2. Switch model to OpenAI
3. Run query

**Expected behavior**
Should use OpenAI model.

**Actual behavior**
Still using Ollama model.

**Environment**
- OS: Linux x86_64
- Rust version: 1.75
- Node version: 18.15
```

### Feature Request

```markdown
**Description**
New feature to support streaming responses.

**Use case**
Faster feedback for long-running queries.

**Implementation ideas**
Could use SSE or websocket...
```

## Release Process

1. Update version in `Cargo.toml` and `package.json`
2. Update CHANGELOG (if maintained)
3. Create release tag: `git tag v1.2.3`
4. Push tag: `git push origin v1.2.3`
5. CI/CD builds binaries
6. Create GitHub release with binaries

## Questions?

- **Issues:** Use GitHub Issues
- **Discussions:** Use GitHub Discussions
- **Private:** Contact project maintainer

---

**Thank you for contributing to making Nelson AI Assistant better!** 🙏
