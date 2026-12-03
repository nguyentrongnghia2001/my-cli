import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { normalizePath } from "../src/lib/pathUtils.ts";

/**
 * Pure simulation of the session persistence and restore engine in useWorkspace.ts
 */
class WorkspaceSessionManager {
  constructor(initialDiskState = null) {
    this.sessions = [];
    this.activeRoot = null;
    this.recentWorkspaces = [];
    this.memoryPanesStorage = {};
    this.localStorage = new Map();
    this.diskState = initialDiskState || {
      version: 1,
      lastActiveWorkspace: null,
      openWorkspaces: [],
      recentWorkspaces: [],
      workspacePanes: {},
    };
  }

  persistAllToDisk() {
    const openWorkspaces = this.sessions.map((s) => s.root);
    this.diskState = {
      version: 1,
      lastActiveWorkspace: this.activeRoot,
      openWorkspaces,
      recentWorkspaces: [...this.recentWorkspaces],
      workspacePanes: { ...this.memoryPanesStorage },
    };
    this.localStorage.set("wsedit:open_workspaces", JSON.stringify(openWorkspaces));
    if (this.activeRoot) {
      this.localStorage.set("wsedit:last_active_workspace", this.activeRoot);
    } else {
      this.localStorage.delete("wsedit:last_active_workspace");
    }
  }

  savePanesForWorkspace(wsPath, panes) {
    const key = normalizePath(wsPath);
    const toSave = panes.map((p) => ({
      title: p.title,
      launch: p.launch,
    }));
    this.memoryPanesStorage[key] = toSave;
    this.localStorage.set(`wsedit:panes:${key}`, JSON.stringify(toSave));
    this.persistAllToDisk();
  }

  getSavedPanesForWorkspace(wsPath) {
    const key = normalizePath(wsPath);
    if (this.memoryPanesStorage[key] && this.memoryPanesStorage[key].length > 0) {
      return this.memoryPanesStorage[key].slice(0, 4);
    }
    const raw = this.localStorage.get(`wsedit:panes:${key}`);
    if (raw) {
      try {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed) && parsed.length > 0) {
          return parsed.slice(0, 4);
        }
      } catch {}
    }
    return [{ title: "Terminal 1", launch: { kind: "shell", displayName: "Terminal" } }];
  }

  async openWorkspacePath(targetPath, validPaths = null) {
    if (validPaths && !validPaths.includes(normalizePath(targetPath))) {
      return false; // Simulated invalid/deleted directory
    }
    const normCanonical = normalizePath(targetPath);
    let session = this.sessions.find(
      (s) => normalizePath(s.root) === normCanonical
    );
    if (!session) {
      const name = targetPath.split(/[/\\]/).filter(Boolean).pop() || targetPath;
      session = {
        root: targetPath,
        name,
        panes: [],
        focusedPaneId: null,
      };
      this.sessions.push(session);
      this.activeRoot = targetPath;

      const saved = this.getSavedPanesForWorkspace(targetPath);
      for (const item of saved) {
        session.panes.push({
          id: `pane_${Date.now()}_${Math.random()}`,
          title: item.title,
          launch: item.launch,
          status: "running",
        });
      }
    } else {
      this.activeRoot = session.root;
    }

    this.persistAllToDisk();
    return true;
  }

  switchWorkspace(path) {
    const norm = normalizePath(path);
    const existing = this.sessions.find(
      (s) => normalizePath(s.root) === norm
    );
    if (existing) {
      this.activeRoot = existing.root;
      this.persistAllToDisk();
      return true;
    }
    return false;
  }

  closeWorkspace(targetRoot) {
    const sessionIndex = this.sessions.findIndex(
      (s) => normalizePath(s.root) === normalizePath(targetRoot)
    );
    if (sessionIndex === -1) return;

    this.sessions.splice(sessionIndex, 1);

    if (this.activeRoot && normalizePath(this.activeRoot) === normalizePath(targetRoot)) {
      this.activeRoot = this.sessions[0]?.root || null;
    }

    this.persistAllToDisk();
  }

  closeAllWorkspaces() {
    this.sessions = [];
    this.activeRoot = null;
    this.localStorage.delete("wsedit:last_active_workspace");
    this.localStorage.delete("wsedit:open_workspaces");
    this.persistAllToDisk();
  }

  async restoreSavedSessions(validPaths = null) {
    // 1. Sync from disk
    let openList = [];
    let targetActive = null;

    if (this.diskState) {
      if (this.diskState.workspacePanes) {
        for (const [k, v] of Object.entries(this.diskState.workspacePanes)) {
          this.memoryPanesStorage[normalizePath(k)] = v;
        }
      }
      if (Array.isArray(this.diskState.openWorkspaces) && this.diskState.openWorkspaces.length > 0) {
        openList = [...this.diskState.openWorkspaces];
      }
      if (this.diskState.lastActiveWorkspace) {
        targetActive = this.diskState.lastActiveWorkspace;
      }
    }

    // 2. Fallback to localStorage
    if (openList.length === 0) {
      const raw = this.localStorage.get("wsedit:open_workspaces");
      if (raw) {
        try {
          const parsed = JSON.parse(raw);
          if (Array.isArray(parsed)) {
            openList = parsed.filter((item) => typeof item === "string" && item.trim().length > 0);
          }
        } catch {}
      }
    }

    // 3. Fallback to lastActive
    if (openList.length === 0) {
      const lastActiveLocal = this.localStorage.get("wsedit:last_active_workspace");
      if (lastActiveLocal) {
        openList = [lastActiveLocal];
      } else if (targetActive) {
        openList = [targetActive];
      }
    }

    if (!targetActive) {
      targetActive = this.localStorage.get("wsedit:last_active_workspace") || openList[0] || null;
    }

    if (openList.length === 0) {
      return false;
    }

    // Deduplicate
    const seen = new Set();
    const uniqueWorkspaces = [];
    for (const p of openList) {
      const norm = normalizePath(p);
      if (!seen.has(norm)) {
        seen.add(norm);
        uniqueWorkspaces.push(p);
      }
    }

    let anyOpened = false;
    for (const wsPath of uniqueWorkspaces) {
      const success = await this.openWorkspacePath(wsPath, validPaths);
      if (success) {
        anyOpened = true;
      }
    }

    if (
      targetActive &&
      this.sessions.some((s) => normalizePath(s.root) === normalizePath(targetActive))
    ) {
      this.switchWorkspace(targetActive);
    }

    return anyOpened;
  }
}

describe("Case 1: Workspace Session Persistence across Restarts", () => {
  it("persists all open workspace roots and their configured panes to disk and localStorage", async () => {
    const manager = new WorkspaceSessionManager();

    // Open Project 1 and configure 2 panes (Shell, Codex CLI)
    await manager.openWorkspacePath("C:\\DTSMART\\project-alpha");
    manager.savePanesForWorkspace("C:\\DTSMART\\project-alpha", [
      { title: "Terminal 1", launch: { kind: "shell", displayName: "Terminal" } },
      { title: "Codex CLI", launch: { kind: "codex", displayName: "Codex CLI" } },
    ]);

    // Open Project 2 and configure 3 panes (Claude Code, Terminal 2, Gemini CLI)
    await manager.openWorkspacePath("C:\\DTSMART\\project-beta");
    manager.savePanesForWorkspace("C:\\DTSMART\\project-beta", [
      { title: "Claude Code", launch: { kind: "claude", displayName: "Claude Code" } },
      { title: "Terminal 2", launch: { kind: "shell", displayName: "Terminal" } },
      { title: "Gemini CLI", launch: { kind: "gemini", displayName: "Gemini CLI" } },
    ]);

    assert.equal(manager.sessions.length, 2);
    assert.equal(manager.activeRoot, "C:\\DTSMART\\project-beta");

    // Check diskState
    assert.deepEqual(manager.diskState.openWorkspaces, [
      "C:\\DTSMART\\project-alpha",
      "C:\\DTSMART\\project-beta",
    ]);
    assert.equal(manager.diskState.lastActiveWorkspace, "C:\\DTSMART\\project-beta");

    // Simulate closing the app and restarting with the persisted diskState
    const newSessionManager = new WorkspaceSessionManager(manager.diskState);
    const restored = await newSessionManager.restoreSavedSessions();

    assert.equal(restored, true);
    assert.equal(newSessionManager.sessions.length, 2);
    assert.equal(newSessionManager.activeRoot, "C:\\DTSMART\\project-beta");

    const alphaSession = newSessionManager.sessions.find(
      (s) => normalizePath(s.root) === normalizePath("C:\\DTSMART\\project-alpha")
    );
    assert.ok(alphaSession);
    assert.equal(alphaSession.panes.length, 2);
    assert.equal(alphaSession.panes[0].title, "Terminal 1");
    assert.equal(alphaSession.panes[1].title, "Codex CLI");
    assert.equal(alphaSession.panes[1].launch.kind, "codex");

    const betaSession = newSessionManager.sessions.find(
      (s) => normalizePath(s.root) === normalizePath("C:\\DTSMART\\project-beta")
    );
    assert.ok(betaSession);
    assert.equal(betaSession.panes.length, 3);
    assert.equal(betaSession.panes[0].title, "Claude Code");
    assert.equal(betaSession.panes[1].title, "Terminal 2");
    assert.equal(betaSession.panes[2].title, "Gemini CLI");
  });

  it("closing an individual workspace tab omits it from openWorkspaces on restart", async () => {
    const manager = new WorkspaceSessionManager();
    await manager.openWorkspacePath("C:\\DTSMART\\project-alpha");
    await manager.openWorkspacePath("C:\\DTSMART\\project-beta");

    assert.equal(manager.sessions.length, 2);

    // Close Project Alpha
    manager.closeWorkspace("C:\\DTSMART\\project-alpha");
    assert.equal(manager.sessions.length, 1);
    assert.equal(manager.activeRoot, "C:\\DTSMART\\project-beta");
    assert.deepEqual(manager.diskState.openWorkspaces, ["C:\\DTSMART\\project-beta"]);

    // Restart app
    const newManager = new WorkspaceSessionManager(manager.diskState);
    await newManager.restoreSavedSessions();

    assert.equal(newManager.sessions.length, 1);
    assert.equal(newManager.sessions[0].root, "C:\\DTSMART\\project-beta");
  });

  it("closing all workspaces results in EmptyState on restart", async () => {
    const manager = new WorkspaceSessionManager();
    await manager.openWorkspacePath("C:\\DTSMART\\project-alpha");
    await manager.openWorkspacePath("C:\\DTSMART\\project-beta");

    manager.closeAllWorkspaces();
    assert.equal(manager.sessions.length, 0);
    assert.equal(manager.activeRoot, null);
    assert.deepEqual(manager.diskState.openWorkspaces, []);

    // Restart app
    const newManager = new WorkspaceSessionManager(manager.diskState);
    const restored = await newManager.restoreSavedSessions();

    assert.equal(restored, false);
    assert.equal(newManager.sessions.length, 0);
    assert.equal(newManager.activeRoot, null);
  });
});

describe("Case 2: Session Restoration Resilience and Edge Cases", () => {
  it("skips deleted or inaccessible workspaces gracefully without crashing", async () => {
    const diskState = {
      version: 1,
      lastActiveWorkspace: "C:\\DTSMART\\project-alpha",
      openWorkspaces: [
        "C:\\DTSMART\\project-deleted",
        "C:\\DTSMART\\project-alpha",
      ],
      recentWorkspaces: [],
      workspacePanes: {},
    };

    const manager = new WorkspaceSessionManager(diskState);
    // Only project-alpha exists on disk
    const validPaths = [normalizePath("C:\\DTSMART\\project-alpha")];

    const restored = await manager.restoreSavedSessions(validPaths);
    assert.equal(restored, true);
    assert.equal(manager.sessions.length, 1);
    assert.equal(manager.sessions[0].root, "C:\\DTSMART\\project-alpha");
    assert.equal(manager.activeRoot, "C:\\DTSMART\\project-alpha");
  });

  it("handles path format differences and deduplicates same directory with different casing or slashes", async () => {
    const diskState = {
      version: 1,
      lastActiveWorkspace: "c:/dtsmart/project-alpha",
      openWorkspaces: [
        "C:\\DTSMART\\PROJECT-ALPHA",
        "c:/dtsmart/project-alpha/",
        "C:\\dtsmart\\project-alpha",
      ],
      recentWorkspaces: [],
      workspacePanes: {},
    };

    const manager = new WorkspaceSessionManager(diskState);
    const restored = await manager.restoreSavedSessions();

    assert.equal(restored, true);
    // Deduplication should ensure only 1 workspace tab is opened
    assert.equal(manager.sessions.length, 1);
  });

  it("backward compatibility: falls back to lastActiveWorkspace when openWorkspaces is not present", async () => {
    const legacyDiskState = {
      version: 1,
      lastActiveWorkspace: "C:\\DTSMART\\project-legacy",
      recentWorkspaces: [],
      workspacePanes: {
        "c:/dtsmart/project-legacy": [
          { title: "Shell 1", launch: { kind: "shell", displayName: "Terminal" } },
        ],
      },
    };

    const manager = new WorkspaceSessionManager(legacyDiskState);
    const restored = await manager.restoreSavedSessions();

    assert.equal(restored, true);
    assert.equal(manager.sessions.length, 1);
    assert.equal(manager.sessions[0].root, "C:\\DTSMART\\project-legacy");
    assert.equal(manager.sessions[0].panes[0].title, "Shell 1");
  });
});
