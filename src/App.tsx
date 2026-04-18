import {
  startTransition,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Bot,
  ChevronDown,
  ChevronRight,
  FileCode2,
  FilePlus2,
  FolderClosed,
  FolderOpen,
  FolderPlus,
  LoaderCircle,
  MessageSquareText,
  PanelLeftOpen,
  Play,
  RefreshCw,
  Save,
  Search,
  Square,
  Undo,
  UserRound,
  WandSparkles,
} from "lucide-react";

type Role = "user" | "assistant";

type Message = {
  id: string;
  role: Role;
  content: string;
  createdAt: string;
};

type ChatThread = {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  messages: Message[];
};

type HealthStatus = {
  ready: boolean;
  worker_running: boolean;
  python_path: string;
  model_path: string;
  assistant_script: string;
  detail: string;
};

type AskResponse = {
  content: string;
};

type WorkerActionResponse = {
  success: boolean;
  detail: string;
};

type WorkspaceFileEntry = {
  path: string;
  kind: string;
};

type WorkspaceFileContent = {
  path: string;
  content: string;
};

type WorkspaceDirectorySelection = {
  path: string | null;
};

type WorkspaceMutationResponse = {
  path: string;
  detail: string;
};

type RecentProjectsResponse = {
  projects: string[];
};

type TaskLogEntry = {
  id: string;
  timestamp: string;
  action_type: string;
  description: string;
  before_state: string;
  after_state: string;
  rollback_instructions: string;
};

type AppConfig = {
  auto_approve: boolean;
  recent_projects: string[];
  llm: {
    provider: string;
    api_endpoint: string;
    model: string;
    api_key: string;
    max_tokens: number;
    temperature: number;
  };
  runtime: {
    python_path: string;
    model_path: string;
    assistant_script: string;
  };
};

type ModelOption = {
  id: string;
  provider: string;
  label: string;
  description: string;
  active: boolean;
};

type ModelListResponse = {
  current_provider: string;
  current_model: string;
  options: ModelOption[];
};

type WritePreviewResponse = {
  pending_id: string;
  path: string;
  diff_preview: string;
  has_changes: boolean;
};

type WriteConfirmResponse = {
  approved: boolean;
  path: string;
  detail: string;
};

type RollbackResponse = {
  success: boolean;
  detail: string;
};

type RagIndexResponse = {
  workspace: string;
  file_count: number;
  chunk_count: number;
};

type RagQueryResult = {
  path: string;
  chunk_index: number;
  score: number;
  content: string;
};

type RagQueryResponse = {
  query: string;
  results: RagQueryResult[];
};

type TreeNode = {
  name: string;
  path: string;
  kind: "dir" | "file";
  children: TreeNode[];
};

const STORAGE_KEY = "nelson-ai-assistant.threads";
const WORKSPACE_KEY = "nelson-ai-assistant.workspace";
const isDesktopRuntime =
  typeof window !== "undefined" &&
  typeof (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ !== "undefined";

async function invokeTauri<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isDesktopRuntime) {
    throw new Error(
      "Tauri desktop APIs are not available in a normal browser tab. Launch the Tauri desktop window with `npm run tauri dev`.",
    );
  }
  return invoke<T>(command, args);
}

function createWelcomeThread(): ChatThread {
  const now = new Date().toISOString();
  return {
    id: crypto.randomUUID(),
    title: "New chat",
    createdAt: now,
    updatedAt: now,
    messages: [
      {
        id: crypto.randomUUID(),
        role: "assistant",
        content:
          "The desktop assistant is ready. You can attach a project workspace, browse a collapsible tree, create files or folders, and apply assistant-generated diffs into the selected file.",
        createdAt: now,
      },
    ],
  };
}

function loadThreads(): ChatThread[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) {
      return [createWelcomeThread()];
    }
    const parsed = JSON.parse(raw) as ChatThread[];
    return parsed.length > 0 ? parsed : [createWelcomeThread()];
  } catch {
    return [createWelcomeThread()];
  }
}

function deriveTitle(messages: Message[]): string {
  const firstUser = messages.find((message) => message.role === "user");
  if (!firstUser) {
    return "New chat";
  }
  return firstUser.content.trim().slice(0, 48) || "New chat";
}

function buildPrompt(
  prompt: string,
  workspacePath: string,
  selectedFilePath: string,
  fileContent: string,
) {
  if (!workspacePath) {
    return prompt;
  }

  const contextParts = [
    `Workspace root: ${workspacePath}`,
    selectedFilePath ? `Selected file: ${selectedFilePath}` : "",
    fileContent ? `Selected file content:\n${fileContent}` : "",
    `User request:\n${prompt}`,
  ].filter(Boolean);

  return contextParts.join("\n\n");
}

function extractDiffBlock(response: string): string | null {
  const fenced = response.match(/```diff\n([\s\S]*?)```/);
  if (fenced) {
    return fenced[1].trim();
  }
  if (response.includes("@@ -")) {
    return response.trim();
  }
  return null;
}

function compareNodes(left: TreeNode, right: TreeNode): number {
  if (left.kind !== right.kind) {
    return left.kind === "dir" ? -1 : 1;
  }
  return left.name.localeCompare(right.name);
}

function sortTree(nodes: TreeNode[]): TreeNode[] {
  return nodes
    .map((node) => ({
      ...node,
      children: sortTree(node.children),
    }))
    .sort(compareNodes);
}

function buildWorkspaceTree(entries: WorkspaceFileEntry[]): TreeNode[] {
  const rootNodes: TreeNode[] = [];
  const nodeMap = new Map<string, TreeNode>();

  for (const entry of entries) {
    const parts = entry.path.split("/").filter(Boolean);
    let parentPath = "";

    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      const currentPath = parentPath ? `${parentPath}/${part}` : part;
      const isLast = i === parts.length - 1;

      let node = nodeMap.get(currentPath);
      if (!node) {
        node = {
          name: part,
          path: currentPath,
          kind: isLast ? (entry.kind as "dir" | "file") : "dir",
          children: [],
        };
        nodeMap.set(currentPath, node);

        if (parentPath) {
          const parent = nodeMap.get(parentPath);
          if (parent) {
            parent.children.push(node);
          }
        } else {
          rootNodes.push(node);
        }
      }
      parentPath = currentPath;
    }
  }

  return sortTree(rootNodes);
}

function filterTree(nodes: TreeNode[], query: string): TreeNode[] {
  if (!query.trim()) {
    return nodes;
  }

  const normalized = query.trim().toLowerCase();
  const next: TreeNode[] = [];

  for (const node of nodes) {
    if (node.kind === "file") {
      if (node.path.toLowerCase().includes(normalized)) {
        next.push(node);
      }
      continue;
    }

    const children = filterTree(node.children, normalized);
    if (node.path.toLowerCase().includes(normalized) || children.length > 0) {
      next.push({ ...node, children });
    }
  }

  return next;
}

function App() {
  const [threads, setThreads] = useState<ChatThread[]>(() => loadThreads());
  const [activeThreadId, setActiveThreadId] = useState<string>(() => {
    const initialThreads = loadThreads();
    return initialThreads[0].id;
  });
  const [draft, setDraft] = useState("");
  const [chatSearch, setChatSearch] = useState("");
  const [fileSearch, setFileSearch] = useState("");
  const [loading, setLoading] = useState(false);
  const [health, setHealth] = useState<HealthStatus | null>(null);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [models, setModels] = useState<ModelListResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [recentProjects, setRecentProjects] = useState<string[]>([]);
  const [taskLogs, setTaskLogs] = useState<TaskLogEntry[]>([]);
  const [workspacePathInput, setWorkspacePathInput] = useState<string>(
    () => localStorage.getItem(WORKSPACE_KEY) ?? "",
  );
  const [workspacePath, setWorkspacePath] = useState<string>(
    () => localStorage.getItem(WORKSPACE_KEY) ?? "",
  );
  const [workspaceFiles, setWorkspaceFiles] = useState<WorkspaceFileEntry[]>([]);
  const [workspaceStatus, setWorkspaceStatus] = useState("No workspace loaded");
  const [selectedFilePath, setSelectedFilePath] = useState("");
  const [selectedFileContent, setSelectedFileContent] = useState("");
  const [filePathInput, setFilePathInput] = useState("");
  const [folderPathInput, setFolderPathInput] = useState("");
  const [pendingDiff, setPendingDiff] = useState("");
  const [pendingWritePreview, setPendingWritePreview] = useState<WritePreviewResponse | null>(null);
  const [ragQueryText, setRagQueryText] = useState("");
  const [ragResults, setRagResults] = useState<RagQueryResult[]>([]);
  const [ragSummary, setRagSummary] = useState("");
  const [collapsedFolders, setCollapsedFolders] = useState<Record<string, boolean>>({});
  const [workspaceBusy, setWorkspaceBusy] = useState(false);
  const [sidebarTab, setSidebarTab] = useState<"chats" | "workspace">("chats");
  const [workspacePanelTab, setWorkspacePanelTab] = useState<"files" | "diff" | "rag" | "log">("files");
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const endRef = useRef<HTMLDivElement>(null);
  const deferredChatSearch = useDeferredValue(chatSearch);
  const deferredFileSearch = useDeferredValue(fileSearch);

  const activeThread = useMemo(
    () => threads.find((thread) => thread.id === activeThreadId) ?? threads[0],
    [activeThreadId, threads],
  );
  const messageCount = activeThread?.messages.length ?? 0;
  const fileCount = workspaceFiles.filter((entry) => entry.kind === "file").length;
  const workspaceTree = useMemo(
    () => filterTree(buildWorkspaceTree(workspaceFiles), deferredFileSearch),
    [deferredFileSearch, workspaceFiles],
  );

  const filteredThreads = useMemo(() => {
    const query = deferredChatSearch.trim().toLowerCase();
    if (!query) {
      return threads;
    }
    return threads.filter((thread) => {
      const haystack = [thread.title, ...thread.messages.map((message) => message.content)]
        .join("\n")
        .toLowerCase();
      return haystack.includes(query);
    });
  }, [deferredChatSearch, threads]);

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(threads));
  }, [threads]);

  useEffect(() => {
    if (!threads.some((thread) => thread.id === activeThreadId) && threads[0]) {
      setActiveThreadId(threads[0].id);
    }
  }, [activeThreadId, threads]);

  useEffect(() => {
    localStorage.setItem(WORKSPACE_KEY, workspacePath);
  }, [workspacePath]);

  useEffect(() => {
    void refreshHealth();
    void refreshConfig();
    void refreshModels();
    void refreshRecentProjects();
    void refreshTaskLogs();
  }, []);

  useEffect(() => {
    if (workspacePath) {
      void refreshWorkspaceFiles(workspacePath);
    }
  }, []);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
  }, [activeThread?.messages, loading]);

  async function refreshHealth() {
    if (!isDesktopRuntime) {
      setHealth({
        ready: false,
        worker_running: false,
        python_path: "/home/nelson/anaconda3/bin/python3",
        model_path: "/home/nelson/models/gemma-2b-it-q4.gguf",
        assistant_script: "/home/nelson/ai-assistant/assistant.py",
        detail: "Browser preview mode only. The local LLM runs only in the Tauri desktop window.",
      });
      setError(null);
      return;
    }

    try {
      const result = await invokeTauri<HealthStatus>("check_health");
      setHealth(result);
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }

  async function refreshConfig() {
    if (!isDesktopRuntime) {
      return;
    }
    try {
      const result = await invokeTauri<AppConfig>("get_app_config");
      setConfig(result);
    } catch (err) {
      setError(String(err));
    }
  }

  async function refreshModels() {
    if (!isDesktopRuntime) {
      return;
    }
    try {
      const result = await invokeTauri<ModelListResponse>("list_models");
      setModels(result);
    } catch (err) {
      setError(String(err));
    }
  }

  async function refreshRecentProjects() {
    if (!isDesktopRuntime) {
      return;
    }
    try {
      const result = await invokeTauri<RecentProjectsResponse>("list_recent_projects");
      setRecentProjects(result.projects);
    } catch (err) {
      setError(String(err));
    }
  }

  async function refreshTaskLogs() {
    if (!isDesktopRuntime) {
      return;
    }
    try {
      const result = await invokeTauri<TaskLogEntry[]>("list_task_logs");
      setTaskLogs(result);
    } catch (err) {
      setError(String(err));
    }
  }

  async function rollbackTaskAction(actionId: string) {
    if (!isDesktopRuntime) {
      return;
    }
    try {
      setWorkspaceBusy(true);
      const response = await invokeTauri<RollbackResponse>("rollback_action", {
        id: actionId,
      });
      if (response.success) {
        setWorkspaceStatus(`✅ Rollback successful: ${response.detail}`);
        await refreshTaskLogs();
      } else {
        setError(`Rollback failed: ${response.detail}`);
      }
    } catch (err) {
      setError(`Rollback error: ${String(err)}`);
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function runWorkerAction(command: "start_llm" | "stop_llm" | "restart_llm") {
    try {
      setError(null);
      const response = await invokeTauri<WorkerActionResponse>(command);
      setWorkspaceStatus(response.detail);
      await refreshHealth();
    } catch (err) {
      setError(String(err));
    }
  }

  async function switchModel(provider: string, model: string) {
    try {
      setWorkspaceBusy(true);
      const result = await invokeTauri<ModelListResponse>("switch_model", {
        request: {
          provider,
          model,
        },
      });
      setModels(result);
      await refreshConfig();
      await refreshTaskLogs();
      setWorkspaceStatus(`Switched model to ${provider}:${model}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  function updateActiveThread(updater: (thread: ChatThread) => ChatThread) {
    startTransition(() => {
      setThreads((currentThreads) =>
        currentThreads.map((thread) =>
          thread.id === activeThreadId ? updater(thread) : thread,
        ),
      );
    });
  }

  function createNewChat() {
    const next = createWelcomeThread();
    startTransition(() => {
      setThreads((current) => [next, ...current]);
      setActiveThreadId(next.id);
    });
  }

  async function refreshWorkspaceFiles(nextWorkspacePath = workspacePath) {
    const path = nextWorkspacePath.trim();
    if (!path) {
      return;
    }

    const files = await invokeTauri<WorkspaceFileEntry[]>("list_workspace_files", {
      workspace: path,
    });
    setWorkspaceFiles(files);
  }

  async function sendMessage() {
    const prompt = draft.trim();
    if (!prompt || loading || !activeThread) {
      return;
    }

    const now = new Date().toISOString();
    const userMessage: Message = {
      id: crypto.randomUUID(),
      role: "user",
      content: prompt,
      createdAt: now,
    };

    updateActiveThread((thread) => {
      const messages = [...thread.messages, userMessage];
      return {
        ...thread,
        title: deriveTitle(messages),
        messages,
        updatedAt: now,
      };
    });

    setDraft("");
    setLoading(true);
    setError(null);

    try {
      const response = await invokeTauri<AskResponse>("ask_ai", {
        prompt: buildPrompt(prompt, workspacePath, selectedFilePath, selectedFileContent),
      });

      const assistantMessage: Message = {
        id: crypto.randomUUID(),
        role: "assistant",
        content: response.content.trim() || "No response returned.",
        createdAt: new Date().toISOString(),
      };

      updateActiveThread((thread) => ({
        ...thread,
        messages: [...thread.messages, assistantMessage],
        updatedAt: assistantMessage.createdAt,
      }));
      await refreshHealth();
    } catch (err) {
      const detail = String(err);
      setError(detail);
      updateActiveThread((thread) => ({
        ...thread,
        messages: [
          ...thread.messages,
          {
            id: crypto.randomUUID(),
            role: "assistant",
            content: `The assistant request failed.\n\n${detail}`,
            createdAt: new Date().toISOString(),
          },
        ],
        updatedAt: new Date().toISOString(),
      }));
    } finally {
      setLoading(false);
      composerRef.current?.focus();
    }
  }

  async function loadWorkspace(nextWorkspacePath?: string) {
    const path = (nextWorkspacePath ?? workspacePathInput).trim();
    if (!path) {
      return;
    }

    try {
      setWorkspaceBusy(true);
      await refreshWorkspaceFiles(path);
      const recent = await invokeTauri<RecentProjectsResponse>("add_recent_project", {
        workspace: path,
      });
      setRecentProjects(recent.projects);
      setWorkspacePath(path);
      setWorkspacePathInput(path);
      setWorkspaceStatus(`Loaded workspace: ${path}`);
      setSelectedFilePath("");
      setSelectedFileContent("");
      setFilePathInput("");
      setFolderPathInput("");
      setPendingDiff("");
      setPendingWritePreview(null);
      setRagResults([]);
      setRagSummary("");
      setRagQueryText("");
      setCollapsedFolders({});
      await refreshTaskLogs();
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function browseWorkspace() {
    try {
      setWorkspaceBusy(true);
      const selection = await invokeTauri<WorkspaceDirectorySelection>("pick_workspace_directory");
      if (selection.path) {
        await loadWorkspace(selection.path);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function indexWorkspaceRag() {
    if (!workspacePath) {
      setError("Load a workspace before indexing it.");
      return;
    }

    try {
      setWorkspaceBusy(true);
      const response = await invokeTauri<RagIndexResponse>("index_workspace_rag", {
        workspace: workspacePath,
      });
      setRagSummary(
        `Indexed ${response.file_count} files into ${response.chunk_count} chunks for retrieval.`,
      );
      await refreshTaskLogs();
      setWorkspaceStatus(`RAG index ready for ${response.workspace}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function runRagQuery() {
    if (!workspacePath) {
      setError("Load a workspace before running a retrieval query.");
      return;
    }
    if (!ragQueryText.trim()) {
      setError("Enter a retrieval query first.");
      return;
    }

    try {
      setWorkspaceBusy(true);
      const response = await invokeTauri<RagQueryResponse>("rag_query", {
        workspace: workspacePath,
        query: ragQueryText.trim(),
        topK: 5,
      });
      setRagResults(response.results);
      setRagSummary(
        response.results.length > 0
          ? `Found ${response.results.length} matching code context blocks.`
          : "No matching code context found yet. Index the workspace or try a narrower query.",
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function openWorkspaceFile(path: string) {
    if (!workspacePath) {
      return;
    }

    try {
      setWorkspaceBusy(true);
      const file = await invokeTauri<WorkspaceFileContent>("read_workspace_file", {
        workspace: workspacePath,
        path,
      });
      setSelectedFilePath(file.path);
      setFilePathInput(file.path);
      setSelectedFileContent(file.content);
      setPendingDiff("");
      setPendingWritePreview(null);
      setWorkspaceStatus(file.content ? `Opened ${file.path}` : `Ready to create ${file.path}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function openOrCreateWorkspaceFile() {
    const path = filePathInput.trim();
    if (!workspacePath) {
      setError("Choose a project workspace first.");
      return;
    }
    if (!path) {
      setError("Enter a file path inside the chosen project.");
      return;
    }
    await openWorkspaceFile(path);
  }

  async function createNewFile() {
    const path = filePathInput.trim();
    if (!workspacePath) {
      setError("Choose a project workspace first.");
      return;
    }
    if (!path) {
      setError("Enter a file path for the new file.");
      return;
    }

    try {
      setWorkspaceBusy(true);
      const preview = await invokeTauri<WritePreviewResponse>("preview_workspace_write", {
        workspace: workspacePath,
        path,
        content: "",
      });
      setPendingWritePreview(preview);
      setSelectedFilePath(path);
      setFilePathInput(path);
      setSelectedFileContent("");
      setWorkspaceStatus(`Preview ready for ${path}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function createNewFolder() {
    const path = folderPathInput.trim();
    if (!workspacePath) {
      setError("Choose a project workspace first.");
      return;
    }
    if (!path) {
      setError("Enter a folder path for the new folder.");
      return;
    }

    try {
      setWorkspaceBusy(true);
      const response = await invokeTauri<WorkspaceMutationResponse>("create_workspace_folder", {
        workspace: workspacePath,
        path,
      });
      await refreshWorkspaceFiles();
      setWorkspaceStatus(response.detail + `: ${response.path}`);
      setFolderPathInput("");
      await refreshTaskLogs();
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function saveWorkspaceFile(contentOverride?: string) {
    if (!workspacePath || !selectedFilePath) {
      setError("Select a file before saving.");
      return;
    }

    try {
      setWorkspaceBusy(true);
      const content = contentOverride ?? selectedFileContent;
      const preview = await invokeTauri<WritePreviewResponse>("preview_workspace_write", {
        workspace: workspacePath,
        path: selectedFilePath,
        content,
      });
      if (contentOverride !== undefined) {
        setSelectedFileContent(content);
      }
      setPendingWritePreview(preview);
      setWorkspaceStatus(`Preview ready for ${selectedFilePath}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function draftDiffForCurrentFile() {
    const instruction = draft.trim();
    if (!workspacePath || !selectedFilePath) {
      setError("Load a workspace and open a file before drafting a diff.");
      return;
    }
    if (!instruction) {
      setError("Write an instruction before asking for a diff.");
      return;
    }

    setLoading(true);
    setError(null);

    const prompt = [
      "You are editing exactly one file in a real codebase.",
      `Workspace root: ${workspacePath}`,
      `Target file: ${selectedFilePath}`,
      "Return only a unified diff for the target file.",
      "Do not add commentary before or after the diff.",
      "Do not wrap the response in Markdown unless you use a single ```diff fenced block.",
      `Instruction:\n${instruction}`,
      `Current file content:\n${selectedFileContent}`,
    ].join("\n\n");

    try {
      const response = await invokeTauri<AskResponse>("ask_ai", { prompt });
      const content = response.content.trim();
      const extracted = extractDiffBlock(content);
      if (!extracted) {
        throw new Error("The assistant did not return a unified diff.");
      }

      setPendingDiff(extracted);
      updateActiveThread((thread) => ({
        ...thread,
        messages: [
          ...thread.messages,
          {
            id: crypto.randomUUID(),
            role: "user",
            content: `Draft a diff for ${selectedFilePath}: ${instruction}`,
            createdAt: new Date().toISOString(),
          },
          {
            id: crypto.randomUUID(),
            role: "assistant",
            content,
            createdAt: new Date().toISOString(),
          },
        ],
        updatedAt: new Date().toISOString(),
      }));
      setDraft("");
      setWorkspaceStatus(`Diff drafted for ${selectedFilePath}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }

  async function applyPendingDiff() {
    if (!workspacePath || !selectedFilePath || !pendingDiff.trim()) {
      setError("Draft a diff before applying it.");
      return;
    }

    try {
      setWorkspaceBusy(true);
      const preview = await invokeTauri<WritePreviewResponse>("preview_workspace_diff_apply", {
        workspace: workspacePath,
        path: selectedFilePath,
        diff: pendingDiff,
      });
      setPendingWritePreview(preview);
      setWorkspaceStatus(`Preview ready for ${selectedFilePath}`);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  async function confirmPendingWrite(approved: boolean) {
    if (!pendingWritePreview) {
      return;
    }

    try {
      setWorkspaceBusy(true);
      const response = approved
        ? await invokeTauri<WriteConfirmResponse>("confirm_workspace_write", {
            pendingId: pendingWritePreview.pending_id,
            approved: true,
          })
        : await invokeTauri<WriteConfirmResponse>("cancel_pending_write", {
            pendingId: pendingWritePreview.pending_id,
          });

      if (approved) {
        await refreshWorkspaceFiles();
        if (selectedFilePath) {
          const file = await invokeTauri<WorkspaceFileContent>("read_workspace_file", {
            workspace: workspacePath,
            path: selectedFilePath,
          });
          setSelectedFileContent(file.content);
        }
        setPendingDiff("");
        await refreshTaskLogs();
      }

      setPendingWritePreview(null);
      setWorkspaceStatus(response.detail);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorkspaceBusy(false);
    }
  }

  function toggleFolder(path: string) {
    setCollapsedFolders((current) => ({
      ...current,
      [path]: !current[path],
    }));
  }

  function renderTree(nodes: TreeNode[], depth = 0): React.ReactNode {
    return nodes.map((node) => {
      if (node.kind === "dir") {
        const collapsed = collapsedFolders[node.path] ?? false;
        return (
          <div key={node.path} className="tree-node">
            <button
              type="button"
              className={`tree-item tree-dir ${collapsed ? "collapsed" : "expanded"}`}
              style={{ paddingLeft: `${12 + depth * 16}px` }}
              onClick={() => toggleFolder(node.path)}
            >
              {collapsed ? <ChevronRight size={15} /> : <ChevronDown size={15} />}
              {collapsed ? <FolderClosed size={16} /> : <FolderOpen size={16} />}
              <span>{node.name}</span>
            </button>
            {!collapsed && node.children.length > 0 && renderTree(node.children, depth + 1)}
          </div>
        );
      }

      return (
        <button
          key={node.path}
          type="button"
          className={`tree-item tree-file ${node.path === selectedFilePath ? "active" : ""}`}
          style={{ paddingLeft: `${39 + depth * 16}px` }}
          onClick={() => void openWorkspaceFile(node.path)}
        >
          <FileCode2 size={15} />
          <span>{node.name}</span>
        </button>
      );
    });
  }

  function onComposerKeyDown(event: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void sendMessage();
    }
  }

  const ready = health?.ready ?? false;

  return (
    <div className="shell">
      <div className="hero-orb hero-orb-a" />
      <div className="hero-orb hero-orb-b" />
      <header className="topbar">
        <div className="title-block">
          <h1>Nelson AI Workspace</h1>
          <p className="status-meta">
            {health?.detail ?? "Checking runtime"} · {config?.llm.model ?? "..."}
          </p>
        </div>

        <div className="runtime-controls">
          <button
            className="secondary-btn mini-btn"
            type="button"
            onClick={() => void runWorkerAction("start_llm")}
            title="Start LLM"
          >
            <Play size={14} />
            Start
          </button>
          <button
            className="secondary-btn mini-btn"
            type="button"
            onClick={() => void runWorkerAction("restart_llm")}
            title="Restart LLM"
          >
            <RefreshCw size={14} />
            Restart
          </button>
          <button
            className="secondary-btn mini-btn"
            type="button"
            onClick={() => void runWorkerAction("stop_llm")}
            title="Stop LLM"
          >
            <Square size={14} />
            Stop
          </button>
        </div>

        <div className={`status-pill ${health?.worker_running ? "ready" : "offline"}`}>
          <span className="status-dot" />
          <span>{health?.worker_running ? "System Live" : "System Idle"}</span>
        </div>
      </header>

      <main className={`app-grid ${selectedFilePath ? "with-editor" : ""}`}>
        <aside className="panel unified-sidebar">
          <div className="sidebar-primary-tabs">
            <button
              className={`sidebar-primary-tab ${sidebarTab === "chats" ? "active" : ""}`}
              type="button"
              onClick={() => setSidebarTab("chats")}
            >
              <MessageSquareText size={18} />
              Chats
            </button>
            <button
              className={`sidebar-primary-tab ${sidebarTab === "workspace" ? "active" : ""}`}
              type="button"
              onClick={() => setSidebarTab("workspace")}
            >
              <FolderOpen size={18} />
              Workspace
            </button>
          </div>

          {sidebarTab === "chats" ? (
            <div className="sidebar-content chat-sidebar-view">
              <div className="panel-header">
                <h2>History</h2>
                <button className="secondary-btn mini-btn" type="button" onClick={createNewChat}>
                  <PanelLeftOpen size={14} />
                  New
                </button>
              </div>

              <label className="search-box">
                <Search size={16} />
                <input
                  value={chatSearch}
                  onChange={(event) => setChatSearch(event.target.value)}
                  placeholder="Search chats"
                />
              </label>

              <div className="thread-list">
                {filteredThreads.length > 0 ? (
                  filteredThreads.map((thread) => (
                    <button
                      key={thread.id}
                      type="button"
                      className={`thread-card ${thread.id === activeThread?.id ? "active" : ""}`}
                      onClick={() => setActiveThreadId(thread.id)}
                    >
                      <strong>{thread.title}</strong>
                      <span>{new Date(thread.updatedAt).toLocaleString()}</span>
                    </button>
                  ))
                ) : (
                  <div className="empty-card">No chats found.</div>
                )}
              </div>
            </div>
          ) : (
            <div className="sidebar-content workspace-sidebar-view">
              <div className="workspace-tabs sidebar-subtabs">
                <button
                  className={`workspace-tab ${workspacePanelTab === "files" ? "active" : ""}`}
                  type="button"
                  onClick={() => setWorkspacePanelTab("files")}
                >
                  Files
                </button>
                <button
                  className={`workspace-tab ${workspacePanelTab === "diff" ? "active" : ""}`}
                  type="button"
                  onClick={() => setWorkspacePanelTab("diff")}
                >
                  Diff
                </button>
                <button
                  className={`workspace-tab ${workspacePanelTab === "rag" ? "active" : ""}`}
                  type="button"
                  onClick={() => setWorkspacePanelTab("rag")}
                >
                  RAG
                </button>
                <button
                  className={`workspace-tab ${workspacePanelTab === "log" ? "active" : ""}`}
                  type="button"
                  onClick={() => setWorkspacePanelTab("log")}
                >
                  Log
                </button>
              </div>

              <div className="workspace-tab-inner-content">
                {workspacePanelTab === "files" && (
                  <div className="files-tab-view">
                    <div className="workspace-loader sidebar-loader">
                      <input
                        value={workspacePathInput}
                        onChange={(event) => setWorkspacePathInput(event.target.value)}
                        placeholder="Project path"
                      />
                      <button
                        className="secondary-btn mini-btn"
                        type="button"
                        disabled={workspaceBusy || !isDesktopRuntime}
                        onClick={() => void browseWorkspace()}
                      >
                        <FolderOpen size={14} />
                      </button>
                      <button
                        className="primary-btn mini-btn"
                        type="button"
                        disabled={workspaceBusy || !workspacePathInput.trim() || !isDesktopRuntime}
                        onClick={() => void loadWorkspace()}
                      >
                        Load
                      </button>
                    </div>

                    <label className="search-box">
                      <Search size={16} />
                      <input
                        value={fileSearch}
                        onChange={(event) => setFileSearch(event.target.value)}
                        placeholder="Search files"
                      />
                    </label>

                    <div className="tree-panel sidebar-tree">
                      {workspaceTree.length > 0 ? (
                        renderTree(workspaceTree)
                      ) : (
                        <div className="empty-card">No files loaded.</div>
                      )}
                    </div>
                  </div>
                )}

                {workspacePanelTab === "diff" && (
                  <div className="diff-tab-view">
                    <div className="diff-actions">
                      <button
                        className="secondary-btn mini-btn"
                        type="button"
                        disabled={!pendingDiff || workspaceBusy || !isDesktopRuntime}
                        onClick={() => setPendingDiff("")}
                      >
                        Clear
                      </button>
                      <button
                        className="primary-btn mini-btn"
                        type="button"
                        disabled={!pendingDiff || workspaceBusy || !selectedFilePath || !isDesktopRuntime}
                        onClick={() => void applyPendingDiff()}
                      >
                        Apply
                      </button>
                    </div>
                    <textarea
                      className="mini-editor"
                      value={pendingDiff}
                      onChange={(event) => setPendingDiff(event.target.value)}
                      placeholder="Diff preview..."
                    />
                  </div>
                )}

                {workspacePanelTab === "rag" && (
                  <div className="rag-tab-view">
                    <div className="rag-controls">
                      <button
                        className="secondary-btn mini-btn"
                        type="button"
                        disabled={workspaceBusy || !workspacePath || !isDesktopRuntime}
                        onClick={() => void indexWorkspaceRag()}
                      >
                        Index
                      </button>
                      <button
                        className="primary-btn mini-btn"
                        type="button"
                        disabled={workspaceBusy || !workspacePath || !ragQueryText.trim() || !isDesktopRuntime}
                        onClick={() => void runRagQuery()}
                      >
                        Query
                      </button>
                    </div>
                    <input
                      className="mini-input"
                      value={ragQueryText}
                      onChange={(event) => setRagQueryText(event.target.value)}
                      placeholder="Retrieve code..."
                    />
                    <div className="rag-list mini-list">
                      {ragResults.map((result) => (
                        <div key={`${result.path}-${result.chunk_index}`} className="mini-card">
                          <strong>{result.path}</strong>
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                {workspacePanelTab === "log" && (
                  <div className="log-tab-view">
                    <div className="log-list mini-list">
                      {taskLogs.map((entry) => (
                        <div key={entry.id} className="mini-card">
                          <strong>{entry.action_type}</strong>
                          <p>{entry.description}</p>
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            </div>
          )}
        </aside>

        <section className="panel chat-main">
          <div className="panel-header">
            <div>
              <p className="panel-label">Conversation</p>
              <h2>{activeThread?.title ?? "New chat"}</h2>
            </div>
          </div>

          <div className="messages">
            {activeThread?.messages.map((message) => (
              <article key={message.id} className={`message-row ${message.role}`}>
                <div className="avatar">
                  {message.role === "user" ? <UserRound size={18} /> : <Bot size={18} />}
                </div>
                <div className="message-card">
                  <div className="message-meta">
                    <strong>{message.role === "user" ? "You" : "Nelson AI"}</strong>
                    <span>{new Date(message.createdAt).toLocaleTimeString()}</span>
                  </div>
                  <div className="message-text">{message.content}</div>
                </div>
              </article>
            ))}
            {loading && (
              <article className="message-row assistant">
                <div className="avatar">
                  <Bot size={18} />
                </div>
                <div className="message-card loading-card">
                  <LoaderCircle size={18} className="spin" />
                  <span>Thinking...</span>
                </div>
              </article>
            )}
            <div ref={endRef} />
          </div>

          <div className="composer">
            {error && <div className="error-banner">{error}</div>}
            {pendingWritePreview && (
              <div className="write-preview-box">
                <div className="preview-header">
                  <strong>Apply these changes?</strong>
                  <div className="toolbar">
                    <button className="secondary-btn mini-btn" onClick={() => void confirmPendingWrite(false)}>Cancel</button>
                    <button className="primary-btn mini-btn" onClick={() => void confirmPendingWrite(true)}>Approve</button>
                  </div>
                </div>
                <pre className="mini-diff">{pendingWritePreview.diff_preview}</pre>
              </div>
            )}
            <textarea
              ref={composerRef}
              value={draft}
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={onComposerKeyDown}
              rows={3}
              className="composer-input"
              placeholder="Ask anything or request a code change..."
            />
            <div className="composer-actions">
              <button
                className="secondary-btn"
                type="button"
                disabled={loading || workspaceBusy || !selectedFilePath || !isDesktopRuntime}
                onClick={() => void draftDiffForCurrentFile()}
              >
                <WandSparkles size={16} />
                Propose Diff
              </button>
              <button
                className="primary-btn"
                type="button"
                disabled={loading || !draft.trim() || !ready || !isDesktopRuntime}
                onClick={() => void sendMessage()}
              >
                {loading ? <LoaderCircle size={16} className="spin" /> : <Play size={16} />}
                Send
              </button>
            </div>
          </div>
        </section>

        {selectedFilePath && (
          <aside className="panel side-editor-panel">
            <div className="panel-header">
              <div>
                <p className="panel-label">Editor</p>
                <strong>{selectedFilePath}</strong>
              </div>
              <div className="toolbar">
                <button
                  className="secondary-btn mini-btn"
                  type="button"
                  disabled={workspaceBusy || !isDesktopRuntime}
                  onClick={() => void saveWorkspaceFile()}
                >
                  <Save size={14} />
                  Save
                </button>
                <button className="secondary-btn mini-btn" onClick={() => setSelectedFilePath("")}>
                  Close
                </button>
              </div>
            </div>
            <textarea
              className="file-editor"
              value={selectedFileContent}
              onChange={(event) => setSelectedFileContent(event.target.value)}
            />
          </aside>
        )}
      </main>
    </div>
  );
}

export default App;
