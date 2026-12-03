import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ValidateWorkspaceResult, LaunchRequest, ProfileDetection } from "../types/desktop";

/**
 * Open the OS native directory picker and return the selected path,
 * or null if the user cancelled.
 */
export async function pickWorkspaceDirectory(): Promise<string | null> {
  const selected = await open({ directory: true, multiple: false });
  if (!selected) return null;
  return typeof selected === "string" ? selected : selected[0] ?? null;
}

/**
 * Ask the Rust backend to validate and canonicalize a workspace directory path.
 */
export async function validateWorkspace(path: string): Promise<ValidateWorkspaceResult> {
  return await invoke<ValidateWorkspaceResult>("validate_workspace", { path });
}

export async function detectProfiles(): Promise<ProfileDetection[]> {
  return await invoke<ProfileDetection[]>("detect_profiles");
}

export interface PaneBackendEvent {
  type: string;
  paneId: string;
  generation: number;
  data?: string;
  exitCode?: number;
  errorCode?: string;
  message?: string;
}

type PaneEventCallback = (event: PaneBackendEvent) => void;

const MAX_BUFFERED_EVENTS_PER_KEY = 256;
const subscribers = new Map<string, Set<PaneEventCallback>>();
const earlyEventBuffer = new Map<string, PaneBackendEvent[]>();
let dispatcherReady: Promise<void> | null = null;

function paneEventKey(paneId: string, generation: number): string {
  return `${paneId}:${generation}`;
}

function dispatchPaneEvent(payload: PaneBackendEvent): void {
  const key = paneEventKey(payload.paneId, payload.generation);
  const subs = subscribers.get(key);
  if (subs && subs.size > 0) {
    for (const cb of subs) {
      cb(payload);
    }
    return;
  }

  let queue = earlyEventBuffer.get(key);
  if (!queue) {
    queue = [];
    earlyEventBuffer.set(key, queue);
  }
  if (queue.length >= MAX_BUFFERED_EVENTS_PER_KEY) {
    queue.shift();
  }
  queue.push(payload);
}

/**
 * Ensure the global Tauri `"pane-event"` listener is active once for the app lifetime.
 */
export function ensurePaneEventDispatcher(): Promise<void> {
  if (!dispatcherReady) {
    dispatcherReady = listen<PaneBackendEvent>("pane-event", (event) => {
      dispatchPaneEvent(event.payload);
    })
      .then(() => undefined)
      .catch((err) => {
        dispatcherReady = null;
        throw err;
      });
  }
  return dispatcherReady;
}

/**
 * Synchronously subscribe to events for a specific `(paneId, generation)` pair,
 * flushing any early events that arrived before component mount.
 */
export function subscribePaneEvents(
  paneId: string,
  generation: number,
  callback: PaneEventCallback
): () => void {
  void ensurePaneEventDispatcher();

  const key = paneEventKey(paneId, generation);
  let subs = subscribers.get(key);
  if (!subs) {
    subs = new Set();
    subscribers.set(key, subs);
  }
  subs.add(callback);

  const buffered = earlyEventBuffer.get(key);
  if (buffered && buffered.length > 0) {
    earlyEventBuffer.delete(key);
    for (const event of buffered) {
      callback(event);
    }
  }

  return () => {
    const currentSubs = subscribers.get(key);
    if (!currentSubs) return;
    currentSubs.delete(callback);
    if (currentSubs.size === 0) {
      subscribers.delete(key);
    }
  };
}

export function clearBufferedPaneEvents(paneId: string, generation: number): void {
  earlyEventBuffer.delete(paneEventKey(paneId, generation));
}

export async function createPane(
  paneId: string,
  generation: number,
  workspace: string,
  launch: LaunchRequest,
  cols: number,
  rows: number
): Promise<void> {
  await ensurePaneEventDispatcher();
  await invoke("create_pane", { paneId, generation, workspace, launch, cols, rows });
}

export async function writePane(paneId: string, generation: number, bytes: number[]): Promise<void> {
  await invoke("write_pane", { paneId, generation, bytes });
}

export async function resizePane(paneId: string, generation: number, cols: number, rows: number): Promise<void> {
  await invoke("resize_pane", { paneId, generation, cols, rows });
}

export async function closePane(paneId: string, generation: number): Promise<void> {
  try {
    await invoke("close_pane", { paneId, generation });
  } finally {
    clearBufferedPaneEvents(paneId, generation);
  }
}

export async function closeAllPanes(): Promise<void> {
  await invoke("close_all");
  earlyEventBuffer.clear();
}

export async function exitApplication(): Promise<void> {
  await invoke("exit_application");
}

export async function listenToAppCloseRequested(callback: () => void): Promise<UnlistenFn> {
  return await listen("app-close-requested", () => {
    callback();
  });
}

export interface RecentWorkspaceEntry {
  path: string;
  name: string;
  lastOpened: number;
}

export interface SavedPaneEntry {
  title: string;
  launch: LaunchRequest;
}

export interface AppStateDto {
  version: number;
  lastActiveWorkspace: string | null;
  openWorkspaces?: string[];
  recentWorkspaces: RecentWorkspaceEntry[];
  workspacePanes: Record<string, SavedPaneEntry[]>;
}

export async function loadAppState(): Promise<AppStateDto> {
  return await invoke<AppStateDto>("load_app_state");
}

export async function saveAppState(state: AppStateDto): Promise<void> {
  await invoke("save_app_state", { state });
}
