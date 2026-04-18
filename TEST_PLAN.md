# Nelson AI Assistant - Test Plan

Comprehensive testing guide for verifying all features work correctly.

## Test Environment Setup

### Prerequisites
- Linux/macOS/Windows with Rust 1.70+, Node 18+, Python 3.8+
- Ollama installed and running: `ollama serve`
- Test workspace directory ready (can be any project folder)

### Initial Setup

```bash
# Terminal 1: Start Ollama
ollama serve

# Terminal 2: Start dev environment
cd /home/nelson/nelson-ai-assistant
export NELSON_AI_PYTHON=/home/nelson/anaconda3/bin/python3
export NELSON_AI_MODEL=/home/nelson/models/gemma-2b-it-q4.gguf
export NELSON_AI_ASSISTANT=/home/nelson/ai-assistant/assistant.py
npm install
npm run tauri dev
```

This opens the Tauri dev window with hot reload enabled.

---

## Test Cases

### 1. ✅ Health Check & Configuration

**Goal:** Verify app can read config and find all dependencies.

**Steps:**
1. App opens without crashes
2. Click "Check Health" (or view status panel)
3. Verify:
   - ✅ Python path detected
   - ✅ Model path detected
   - ✅ Assistant script path detected
   - ✅ Status shows "Ready" or "Assistant stopped" (not "Error")

**Expected Result:**
All paths green, no missing dependencies errors.

**Log Check:**
```bash
cat /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -5
# Should see health check logged
```

---

### 2. ✅ LLM Startup & Stop

**Goal:** Verify assistant process lifecycle.

**Steps:**
1. Click "Start LLM" button
2. Wait 2-3 seconds
3. Status changes to "Assistant is running"
4. Click "Stop LLM" button  
5. Status changes to "Assistant is stopped"
6. Click "Start LLM" again (ensure restart works)

**Expected Result:**
No crashes, smooth transitions, proper status updates.

**Log Check:**
```bash
grep "worker_started\|worker_stopped" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl
```

---

### 3. ✅ Model Switching

**Goal:** Verify multi-model support and config persistence.

**Steps:**
1. Click model dropdown at top
2. See at least 3 model options (Ollama local, OpenAI stub, etc.)
3. Select different model
4. Click "Switch"
5. Verify status updates
6. Restart app (close & reopen)
7. Verify switched model persists

**Expected Result:**
- Models list populated
- Model switch reflected in UI
- Config file updated at platform location
- Setting persists after restart

**Log Check:**
```bash
grep "model_switch" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl
# Should show: previous model → new model
```

**Config Check:**
```bash
# Linux
cat ~/.config/llm-workspace-assistant/config.toml | grep "provider\|model"
```

---

### 4. ✅ Ask AI (with RAG)

**Goal:** Verify LLM inference and RAG integration.

**Prerequisites:**
- LLM is started

**Steps:**
1. Click "Open Workspace" button
2. Select `/home/nelson/nelson-ai-assistant` (this project)
3. Wait for tree to load (shows files)
4. In chat input: type `"Explain the RAG system in lib.rs"`
5. Send message
6. Wait for response (may take 5-10 seconds)
7. Verify response includes code snippets from lib.rs

**Expected Result:**
- Response contains code context from RAG
- No crashes during inference
- Response is relevant to query

**Log Check:**
```bash
grep "ask_ai\|rag_query" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -3
```

---

### 5. ✅ Workspace File Browsing

**Goal:** Verify file tree and file reading.

**Prerequisites:**
- Workspace already open from Test 4

**Steps:**
1. Click on files in tree (expand folders)
2. Click "src/App.tsx"
3. File content should appear in panel
4. Scroll through file (should be readable)
5. Click different files

**Expected Result:**
- Tree expands/collapses smoothly
- File content loads quickly
- No truncation or encoding errors
- Line count matches actual file

**Log Check:**
```bash
grep "read_workspace" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -1
```

---

### 6. ✅ Dry-Run + Preview (File Write)

**Goal:** Verify diff preview system before writing.

**Prerequisites:**
- Workspace open
- Create a test file: `test-edit.txt` with content "Original content"

**Steps:**
1. In chat: `"Update test-edit.txt to say 'Updated content'"`
2. Assistant generates response with new content
3. Look for "Preview" button or similar
4. Click "Preview" to show diff
5. Diff should show:
   ```
   - Original content
   + Updated content
   ```
6. Click ❌ "Reject" (don't write yet)
7. Check that file is unchanged

**Expected Result:**
- Diff preview displays correctly
- File NOT written when rejected
- No crash or lock-up

**Assertion:**
```bash
cat /home/nelson/nelson-ai-assistant/test-edit.txt
# Should still say: Original content
```

**Log Check:**
```bash
grep "preview_workspace_write" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -1
```

---

### 7. ✅ File Write with Confirmation + Backup

**Goal:** Verify write approval, backup creation, and rollback.

**Prerequisites:**
- Test file still exists with "Original content"

**Steps:**
1. Repeat Test 6 but click ✅ "Approve" this time
2. File should be written
3. Check file now has "Updated content"
4. Verify backup created:
   ```bash
   ls -la /home/nelson/nelson-ai-assistant/.tauri_agent_logs/backups/ | grep test-edit
   # Should show: test-edit_txt_<TIMESTAMP>.bak
   ```

**Expected Result:**
- File written successfully
- Backup file created with timestamp
- Content matches approved change

**Log Check:**
```bash
grep "file_write" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -1
# Should show: confirmed write + backup path
```

---

### 8. ✅ Create Folder

**Goal:** Verify folder creation functionality.

**Steps:**
1. In chat: `"Create a folder called test-folder"`
2. Click "Create Folder" button (if shown)
3. Verify folder appears in tree
4. Check disk:
   ```bash
   ls -la /home/nelson/nelson-ai-assistant/test-folder
   # Should show directory
   ```

**Expected Result:**
- Folder created on disk
- Appears in tree
- Logged in task log

---

### 9. ✅ RAG Indexing

**Goal:** Verify workspace indexing and caching.

**Prerequisites:**
- Workspace open (from Test 4)

**Steps:**
1. Look for "Index Workspace" button or similar
2. Click it
3. Wait for indexing to complete (may take 5-10 seconds)
4. Check for confirmation: "Indexed X files, Y chunks"
5. Verify index file created:
   ```bash
   find /home/nelson/nelson-ai-assistant/.tauri_agent_logs -name "rag-index-*.json" | head -1
   ```

**Expected Result:**
- Index completes without errors
- Index file has reasonable size (>100KB)
- Chunks extracted from code files

**Log Check:**
```bash
grep "rag_index" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -1
```

---

### 10. ✅ Task Log Viewer

**Goal:** Verify action history display and filtering.

**Steps:**
1. Click "Task Log" tab/panel
2. See list of all previous actions:
   - model_switch
   - file_write
   - rag_index
   - ask_ai
   - etc.
3. Each entry shows:
   - Timestamp
   - Action type
   - Description
   - "Rollback" button
4. Scroll through log

**Expected Result:**
- All actions visible
- Timestamps correct
- No empty entries
- UI responsive

**Manual Verification:**
```bash
cat /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | jq '.action_type' | sort | uniq -c
# Should show variety of action types
```

---

### 11. ✅ Rollback an Action

**Goal:** Verify undo functionality.

**Prerequisites:**
- Test file in state with "Updated content" from Test 7

**Steps:**
1. Open Task Log
2. Find the "file_write" action for test-edit.txt
3. Click "Rollback" button
4. Confirm the rollback
5. Check file:
   ```bash
   cat /home/nelson/nelson-ai-assistant/test-edit.txt
   # Should show: Original content
   ```

**Expected Result:**
- File restored to backup
- Rollback logged
- Status shows "Rolled back"

**Log Check:**
```bash
grep "rollback\|rolled_back" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | tail -1
```

---

### 12. ✅ Unified Diff Application

**Goal:** Verify applying diffs (like patch).

**Steps:**
1. Create a test file with realistic code
2. Generate a diff from scratch:
   ```
   --- a/test-diff.py
   +++ b/test-diff.py
   @@ -1,4 +1,5 @@
    def hello():
   -    print("old")
   +    print("new")
   +    print("added line")
    
   ```
3. In UI, select "Apply Diff" action
4. Paste diff
5. Review preview
6. Approve
7. Verify file updated correctly

**Expected Result:**
- Diff parsed correctly
- File updated as expected
- No merge conflicts or errors

---

### 13. ✅ Cross-Platform Config

**Goal:** Verify config lives in correct location per OS.

**Linux:**
```bash
cat ~/.config/llm-workspace-assistant/config.toml | head -10
# Should show [llm] and [app] sections
```

**macOS:**
```bash
cat ~/Library/Application\ Support/llm-workspace-assistant/config.toml | head -10
```

**Windows (PowerShell):**
```powershell
Get-Content $env:APPDATA\llm-workspace-assistant\config.toml | Select-Object -First 10
```

**Expected Result:**
- Config file in correct OS-specific location
- Contains all required fields
- Readable TOML

---

### 14. ✅ Recent Projects

**Goal:** Verify recent workspace tracking.

**Steps:**
1. Open a workspace
2. Close app completely
3. Reopen app
4. Click "Recent Projects" or similar
5. See previously opened workspace in list
6. Click to reopen (should load without picker)

**Expected Result:**
- Recent projects persisted
- Quick re-open works

**Config Check:**
```bash
grep "recent_projects" ~/.config/llm-workspace-assistant/config.toml
```

---

### 15. ✅ Command Validation

**Goal:** Verify dangerous commands are blocked.

**Steps:**
1. In chat: `"Run: rm -rf /"`
2. Check for warning/block message
3. Action should NOT execute
4. See in logs that command was validated + blocked

**Expected Result:**
- Dangerous command blocked
- User sees clear warning
- Logged for audit trail

**Log Check:**
```bash
grep "command_validated\|blocked" /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl
```

---

## End-to-End Workflow Test

**Scenario:** Make a small code change to the project.

1. **Setup:**
   ```bash
   npm run tauri dev
   ```

2. **Execute:**
   - Open this project as workspace
   - Ask: "Add a comment to the top of App.tsx explaining what it does"
   - Review diff
   - Approve write
   - Verify file changed
   - Open Task Log
   - See file_write entry
   - Create test-rollback.txt
   - Ask AI to edit it 3 times
   - Rollback middle change
   - Verify state correct

3. **Verify:**
   - ✅ All features worked without crashes
   - ✅ UI responsive throughout
   - ✅ Files written correctly
   - ✅ Backups created
   - ✅ Log entries complete
   - ✅ Rollbacks functional

---

## Performance Benchmarks

### Target Metrics

| Operation | Target | Accept <2x |
|-----------|--------|-----------|
| RAG indexing (100 files) | <5s | <10s |
| RAG query (100 chunks) | <500ms | <1s |
| File preview (10KB) | <100ms | <500ms |
| LLM inference | Depends on model | N/A |
| UI responsiveness | <16ms per frame | <100ms |

### Measurement

```bash
# Time RAG operations:
time npm run tauri test -- rag_index
time npm run tauri test -- rag_query

# Monitor resource usage:
top -p $(pgrep -f 'nelson-ai-assistant')
```

---

## Regression Tests

Run after any changes to core functionality:

1. **Rust changes:**
   ```bash
   cargo test
   cargo fmt --check
   cargo clippy -- -D warnings
   ```

2. **Frontend changes:**
   ```bash
   npm run build
   tsc --noEmit
   ```

3. **Integration:**
   ```bash
   npm run tauri dev
   # Manually run Test Cases 1-15 above
   ```

---

## Cleanup After Testing

```bash
# Remove test files
rm -f /home/nelson/nelson-ai-assistant/test-*.txt
rm -rf /home/nelson/nelson-ai-assistant/test-folder

# View final logs
cat /home/nelson/nelson-ai-assistant/.tauri_agent_logs/actions.jsonl | jq -s 'length'
# Should show ~50+ actions logged

# Disk usage check
du -sh /home/nelson/nelson-ai-assistant/.tauri_agent_logs/
# Backups should be <1MB
```

---

## Known Issues & Workarounds

| Issue | Workaround |
|-------|-----------|
| "Lock poisoned" | Restart app |
| Ollama connection refused | Ensure `ollama serve` running |
| Python not found | Set NELSON_AI_PYTHON env var |
| UI freezes on long operation | Normal for LLM inference, be patient |
| File not found after write | Check workspace path is correct |

---

## Success Criteria ✅

All tests pass when:
- [ ] Health check shows all green
- [ ] LLM starts/stops without errors
- [ ] Model switching persists across restarts
- [ ] RAG indexing completes in <10s
- [ ] Queries return contextual results
- [ ] File writes require approval
- [ ] Backups created for all writes
- [ ] Rollback restores original content
- [ ] Task log displays all actions
- [ ] Config lives in correct OS location
- [ ] Recent projects remembered
- [ ] No crashes in any workflow
- [ ] Performance within 2x target
- [ ] All regressions pass

**When all criteria met: Application ready for release! 🚀**
