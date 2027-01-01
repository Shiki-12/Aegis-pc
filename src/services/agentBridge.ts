/**
 * Dedicated Frontend AI Agent Bridge (`src/services/agentBridge.ts`).
 * Separates Autonomous AI Orchestrator IPC, Provider Config, and real-time event listeners
 * cleanly from `aegisBridge.ts`.
 */

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentSessionSnapshot,
  AgentState,
  AiConnectionTestResult,
  AiProviderConfigView,
  FetchModelsResult,
  ChatAttachmentInput,
  ChatEventPayload,
  ChatMessage,
  ChatSession,
  SessionRunStatus,
  ExtractedDocumentDto,
  HardwareProfile,
  TraceEvent,
} from "../types/agent";

export const EVENT_AGENT_STATE = "aegis://agent-state";
export const EVENT_AGENT_TRACE = "aegis://agent-trace";
export const EVENT_CHAT_EVENT = "aegis://chat-event";

const isTauri = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export const agentBridge = {
  isDesktop(): boolean {
    return isTauri();
  },

  async getAiProviderConfig(): Promise<AiProviderConfigView> {
    if (!isTauri()) {
      return {
        mode: "managed",
        baseUrl: "https://api.openai.com/v1/chat/completions",
        model: "aegis-auto",
        hasApiKey: true,
        apiKeyMasked: "Aegis Auto",
        source: "aegis_cloud",
        cloudUrl: null,
        timeoutSecs: 45,
        maxToolIterations: 6,
      };
    }
    return await invoke<AiProviderConfigView>("get_ai_provider_config");
  },

  async saveAiProviderConfig(
    mode: "managed" | "custom",
    baseUrl: string,
    apiKeyOpt: string | null,
    model: string,
  ): Promise<AiProviderConfigView> {
    if (!isTauri()) {
      return {
        mode,
        baseUrl: baseUrl.trim(),
        model: model.trim(),
        hasApiKey: mode === "managed" || Boolean(apiKeyOpt && apiKeyOpt.trim()),
        apiKeyMasked:
          mode === "managed"
            ? "Aegis Auto"
            : apiKeyOpt && apiKeyOpt.trim().length > 6
              ? "sk-****demo"
              : "",
        source: mode === "custom" ? "user_config" : "aegis_cloud",
        cloudUrl: null,
        timeoutSecs: 45,
        maxToolIterations: 6,
      };
    }
    return await invoke<AiProviderConfigView>("save_ai_provider_config", {
      mode,
      baseUrl,
      apiKeyOpt,
      model,
    });
  },

  async testAiConnection(): Promise<AiConnectionTestResult> {
    if (!isTauri()) {
      return {
        ok: true,
        latencyMs: 120,
        modelUsed: "aegis-auto",
        message: "Preview Mode: Mock connection check succeeded.",
      };
    }
    return await invoke<AiConnectionTestResult>("test_ai_connection");
  },

  async fetchCustomAiModels(
    baseUrl?: string,
    apiKeyOpt?: string | null,
  ): Promise<FetchModelsResult> {
    if (!isTauri()) {
      return {
        ok: true,
        models: ["gpt-4o-mini"],
        message: "Preview Mode: Mock model list.",
      };
    }
    return await invoke<FetchModelsResult>("fetch_custom_ai_models", {
      baseUrl: baseUrl ?? null,
      apiKeyOpt: apiKeyOpt ?? null,
    });
  },

  async getAgentSessionState(): Promise<AgentSessionSnapshot> {
    if (!isTauri()) {
      return {
        state: "MONITORING",
        isSimulation: false,
        activePlan: null,
        traceEvents: [],
        lastError: null,
      };
    }
    return await invoke<AgentSessionSnapshot>("get_agent_session_state");
  },

  async startAgentAudit(
    trigger: string,
    symptomHint: string | null,
    useSimulation: boolean,
  ): Promise<AgentSessionSnapshot> {
    return await invoke<AgentSessionSnapshot>("start_agent_audit", {
      trigger,
      symptomHint,
      useSimulation,
    });
  },

  async approveAndExecutePlan(
    planId: string,
    selectedItemIds: string[],
  ): Promise<AgentSessionSnapshot> {
    return await invoke<AgentSessionSnapshot>("approve_and_execute_plan", {
      planId,
      selectedItemIds,
    });
  },

  async rejectActionPlan(planId: string): Promise<AgentSessionSnapshot> {
    return await invoke<AgentSessionSnapshot>("reject_action_plan", { planId });
  },

  async listenAgentState(handler: (state: AgentState) => void): Promise<UnlistenFn | null> {
    if (!isTauri()) return null;
    return await listen<AgentState>(EVENT_AGENT_STATE, (ev) => {
      if (ev.payload) handler(ev.payload);
    });
  },

  async listenAgentTrace(handler: (ev: TraceEvent) => void): Promise<UnlistenFn | null> {
    if (!isTauri()) return null;
    return await listen<TraceEvent>(EVENT_AGENT_TRACE, (ev) => {
      if (ev.payload) handler(ev.payload);
    });
  },

  async getHardwareProfile(): Promise<HardwareProfile> {
    if (!isTauri()) {
      return {
        computerName: "PREVIEW-PC",
        osName: "Windows 11 Pro",
        osBuild: "22631",
        osArchitecture: "64-bit",
        systemType: "Laptop",
        manufacturer: "Preview",
        model: "Notebook PC",
        cpuModel: "AMD Ryzen 5 3500U",
        cpuPhysicalCores: 4,
        cpuLogicalCores: 8,
        cpuBaseMhz: 2100,
        cpuMaxMhz: 3700,
        cpuL2CacheKb: 2048,
        cpuL3CacheKb: 4096,
        virtualizationEnabled: true,
        ramTotalGb: 13.9,
        ramInstalledGb: 16.0,
        ramType: "DDR4",
        ramSpeedMhz: 2400,
        ramSummary: "13.9 GB DDR4 2400 MHz",
        ramSlotsUsed: 2,
        ramSlotsTotal: 2,
        ramModules: [
          { bankLabel: "DIMM 0", capacityGb: 8, speedMhz: 2400, manufacturer: "Samsung", formFactor: "SODIMM" },
          { bankLabel: "DIMM 1", capacityGb: 8, speedMhz: 2400, manufacturer: "Samsung", formFactor: "SODIMM" },
        ],
        gpuName: "AMD Radeon Vega 8 Graphics",
        gpuVramGb: 2.0,
        gpus: [
          { name: "AMD Radeon Vega 8 Graphics", vramGb: 2.0, driverVersion: "31.0.21912.14", driverDate: "2024-02-15", videoProcessor: "Radeon Vega 8" },
        ],
        displays: [{ name: "Internal Display", widthPx: 1920, heightPx: 1080, refreshRateHz: 60 }],
        storageDrives: [
          { mount: "C:", model: "NVMe SSD 512GB", kind: "NVMe", totalGb: 476.0, freeGb: 92.5, interfaceType: "NVMe", healthStatus: "Healthy", freePercent: 19 },
        ],
        battery: { status: "Charging", chargePercent: 86, designCapacityMwh: 41000, fullChargeCapacityMwh: 35260, healthPercent: 86, cycleCount: 214 },
        localIpv4: "192.168.1.24",
        primaryAdapterName: "Wi-Fi",
        linkSpeedMbps: 866,
        motherboard: "Preview System Board",
        motherboardManufacturer: "Preview",
        motherboardProduct: "System Board",
        biosVendor: "INSYDE",
        biosVersion: "F.34",
        biosReleaseDate: "2023-08-12",
        uptimeSeconds: 18420,
        isAdmin: false,
      };
    }
    return await invoke<HardwareProfile>("get_hardware_profile");
  },

  async refreshHardwareProfile(): Promise<HardwareProfile> {
    if (!isTauri()) return await this.getHardwareProfile();
    return await invoke<HardwareProfile>("refresh_hardware_profile");
  },

  async listChatSessions(): Promise<ChatSession[]> {
    if (!isTauri()) return [];
    return await invoke<ChatSession[]>("list_chat_sessions");
  },

  async createChatSession(title?: string): Promise<ChatSession> {
    if (!isTauri()) {
      const now = new Date().toISOString();
      return {
        id: `preview-${Date.now()}`,
        title: title || "New Chat",
        createdAt: now,
        updatedAt: now,
        messageCount: 0,
        lastPreview: "",
      };
    }
    return await invoke<ChatSession>("create_chat_session", { title: title ?? null });
  },

  async getChatMessages(sessionId: string): Promise<ChatMessage[]> {
    if (!isTauri()) return [];
    return await invoke<ChatMessage[]>("get_chat_messages", { sessionId });
  },

  async renameChatSession(sessionId: string, title: string): Promise<boolean> {
    if (!isTauri()) return true;
    return await invoke<boolean>("rename_chat_session", { sessionId, title });
  },

  async deleteChatSession(sessionId: string): Promise<boolean> {
    if (!isTauri()) return true;
    return await invoke<boolean>("delete_chat_session", { sessionId });
  },

  async extractChatDocument(
    fileName: string,
    bytesBase64: string,
  ): Promise<ExtractedDocumentDto> {
    if (!isTauri()) {
      const ext = fileName.split(".").pop()?.toLowerCase() || "txt";
      return {
        fileName,
        extension: ext,
        sizeBytes: Math.round((bytesBase64.length * 3) / 4),
        text: "Preview Mode: Document extraction runs locally inside the desktop app.",
        preview: "Preview Mode: Document extraction runs locally inside the desktop app.",
        truncated: false,
        charCount: 69,
        warning: null,
        detail: ext.toUpperCase(),
      };
    }
    return await invoke<ExtractedDocumentDto>("extract_chat_document", {
      fileName,
      bytesBase64,
    });
  },

  async sendChatMessage(
    sessionId: string,
    message: string,
    attachContext?: string,
    attachments?: ChatAttachmentInput[],
    retryLast = false,
  ): Promise<ChatMessage> {
    if (!isTauri()) {
      return {
        id: `msg-${Date.now()}`,
        sessionId,
        role: "assistant",
        content: "Preview Mode: Live multi-turn AI chat runs inside the Windows desktop app.",
        toolCalls: [],
        attachments: [],
        actionPlanId: null,
        actionPlan: null,
        createdAt: new Date().toISOString(),
      };
    }
    return await invoke<ChatMessage>("send_chat_message", {
      sessionId,
      message,
      attachContext: attachContext ?? null,
      attachments: attachments && attachments.length > 0 ? attachments : null,
      retryLast,
    });
  },

  async cancelChatGeneration(sessionId: string): Promise<void> {
    if (!isTauri()) return;
    await invoke("cancel_chat_generation", { sessionId });
  },

  async getActiveAgentRuns(): Promise<SessionRunStatus[]> {
    if (!isTauri()) return [];
    return await invoke<SessionRunStatus[]>("get_active_agent_runs");
  },

  async getSessionRunStatus(sessionId: string): Promise<SessionRunStatus | null> {
    if (!isTauri()) return null;
    return await invoke<SessionRunStatus | null>("get_session_run_status", { sessionId });
  },

  async approveChatActionPlan(
    sessionId: string,
    messageId: string,
    planId: string,
    selectedItemIds: string[],
  ): Promise<ChatMessage> {
    return await invoke<ChatMessage>("approve_chat_action_plan", {
      sessionId,
      messageId,
      planId,
      selectedItemIds,
    });
  },

  async rejectChatActionPlan(
    sessionId: string,
    messageId: string,
    planId: string,
  ): Promise<ChatMessage> {
    return await invoke<ChatMessage>("reject_chat_action_plan", {
      sessionId,
      messageId,
      planId,
    });
  },

  async listenChatEvent(handler: (ev: ChatEventPayload) => void): Promise<UnlistenFn | null> {
    if (!isTauri()) return null;
    return await listen<ChatEventPayload>(EVENT_CHAT_EVENT, (ev) => {
      if (ev.payload) handler(ev.payload);
    });
  },
};
