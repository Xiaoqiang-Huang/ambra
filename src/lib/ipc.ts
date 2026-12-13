import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AiConnectionTestResult,
  AiSlotName,
  AmbraError,
  AmbraEventMap,
  AppConfig,
  BridgeConnectionInfo,
  BridgeRegenerateTokenResult,
  CandidateEdits,
  ChatMessageDto,
  ChatSendMode,
  ChatSendReceipt,
  ChatSessionDto,
  CompanionRelationMode,
  CompanionStateDto,
  CommunityPetInstallRequest,
  CommunityPetItemDto,
  CustomizationDirKind,
  DailyDraftResult,
  DeepPartial,
  DocumentDetail,
  ExportOverviewReceipt,
  ImportLegacyReceipt,
  LifeInterviewPayload,
  LifeInterviewReceipt,
  MaskTextResult,
  MemoryCandidateDto,
  MemoryRole,
  MemoryStatus,
  MentalModelDto,
  OllamaDetectionResult,
  OpenLoopDto,
  PersonaDimension,
  PersonaMemoryDto,
  PetCreateRequest,
  PetPackDto,
  QuickCaptureReceipt,
  RedactionAuditEntry,
  RelationshipProfileDto,
  RenameReceipt,
  SaveAttachmentReceipt,
  ScreenActivityBlockDto,
  ScreenCacheStatsDto,
  ScreenSenseStatusDto,
  SearchHit,
  SearchMode,
  ThemeManifest,
  ThemeMode,
  ThemePackDto,
  VaultGraph,
  VaultInfo,
  VaultNode,
  WriteReceipt,
} from "./types";

/* ==========================================================================
   Typed Tauri 2 IPC Client (`invoke` & `listen` wrappers)
   ========================================================================== */

export function isAmbraError(value: unknown): value is AmbraError {
  return (
    typeof value === "object" &&
    value !== null &&
    "code" in value &&
    "message" in value &&
    typeof (value as AmbraError).code === "string" &&
    typeof (value as AmbraError).message === "string"
  );
}

export function formatAmbraError(err: unknown): AmbraError {
  if (isAmbraError(err)) {
    return err;
  }
  if (err instanceof Error) {
    return { code: "Unknown", message: err.message };
  }
  if (typeof err === "string") {
    return { code: "Unknown", message: err };
  }
  return { code: "Unknown", message: "Unexpected IPC error" };
}

/* ---------- 1. Vault Commands ---------- */

export function vaultOpenOrCreate(
  path: string,
  createIfMissing: boolean,
): Promise<VaultInfo> {
  return invoke<VaultInfo>("vault_open_or_create", { path, createIfMissing });
}

export function vaultGetTree(): Promise<VaultNode[]> {
  return invoke<VaultNode[]>("vault_get_tree");
}

export function vaultReadDoc(path: string): Promise<DocumentDetail> {
  return invoke<DocumentDetail>("vault_read_doc", { path });
}

export function editorSetActiveDoc(path: string | null): Promise<void> {
  return invoke<void>("editor_set_active_doc", { path });
}

export function vaultWriteDoc(
  path: string,
  content: string,
): Promise<WriteReceipt> {
  return invoke<WriteReceipt>("vault_write_doc", { path, content });
}

export function vaultCreateDoc(
  path: string,
  initialContent?: string,
): Promise<WriteReceipt> {
  return invoke<WriteReceipt>("vault_create_doc", {
    path,
    ...(initialContent !== undefined ? { initialContent } : {}),
  });
}

export function vaultDeleteDoc(path: string): Promise<void> {
  return invoke<void>("vault_delete_doc", { path });
}

export function vaultRenameDoc(
  oldPath: string,
  newPath: string,
  updateBacklinks = true,
): Promise<RenameReceipt> {
  return invoke<RenameReceipt>("vault_rename_doc", {
    oldPath,
    newPath,
    updateBacklinks,
  });
}

export function vaultCreateFolder(path: string): Promise<string> {
  return invoke<string>("vault_create_folder", { path });
}

export function vaultRenameFolder(
  oldPath: string,
  newPath: string,
  updateBacklinks = true,
): Promise<RenameReceipt> {
  return invoke<RenameReceipt>("vault_rename_folder", {
    oldPath,
    newPath,
    updateBacklinks,
  });
}

export function vaultSaveAttachment(
  docPath: string,
  fileName: string,
  bytesBase64: string,
): Promise<SaveAttachmentReceipt> {
  return invoke<SaveAttachmentReceipt>("vault_save_attachment", {
    docPath,
    fileName,
    bytesBase64,
  });
}

export function vaultSearchHybrid(
  query: string,
  limit?: number,
  mode?: SearchMode,
): Promise<SearchHit[]> {
  return invoke<SearchHit[]>("vault_search_hybrid", {
    query,
    ...(limit !== undefined ? { limit } : {}),
    ...(mode !== undefined ? { mode } : {}),
  });
}

export function vaultGetGraph(
  centerPath?: string,
  depth?: number,
): Promise<VaultGraph> {
  return invoke<VaultGraph>("vault_get_graph", {
    ...(centerPath !== undefined ? { centerPath } : {}),
    ...(depth !== undefined ? { depth } : {}),
  });
}

export function vaultImportLegacy(
  sourcePath: string,
): Promise<ImportLegacyReceipt> {
  return invoke<ImportLegacyReceipt>("vault_import_legacy", { sourcePath });
}

/* ---------- 2. Memory Commands ---------- */

export interface MemoryListParams {
  dimension?: PersonaDimension;
  status?: MemoryStatus;
  role?: MemoryRole;
  query?: string;
}

export function memoryList(
  params: MemoryListParams = {},
): Promise<PersonaMemoryDto[]> {
  return invoke<PersonaMemoryDto[]>("memory_list", { ...params });
}

export function memoryListCandidates(
  status?: "pending" | "all",
): Promise<MemoryCandidateDto[]> {
  return invoke<MemoryCandidateDto[]>("memory_list_candidates", {
    ...(status !== undefined ? { status } : {}),
  });
}

export function memoryPromoteCandidate(
  id: string,
  edits?: CandidateEdits,
): Promise<PersonaMemoryDto> {
  return invoke<PersonaMemoryDto>("memory_promote_candidate", {
    id,
    ...(edits !== undefined ? { edits } : {}),
  });
}

export function memoryRejectCandidate(id: string): Promise<void> {
  return invoke<void>("memory_reject_candidate", { id });
}

export function memoryForget(id: string): Promise<void> {
  return invoke<void>("memory_forget", { id });
}

export function memoryGetEvolutionChain(
  id: string,
): Promise<PersonaMemoryDto[]> {
  return invoke<PersonaMemoryDto[]>("memory_get_evolution_chain", { id });
}

export function memoryGetMentalModel(): Promise<MentalModelDto> {
  return invoke<MentalModelDto>("memory_get_mental_model");
}

export function memoryExportOverviewMd(): Promise<ExportOverviewReceipt> {
  return invoke<ExportOverviewReceipt>("memory_export_overview_md");
}

export function onboardingSaveLifeInterview(
  payload: LifeInterviewPayload,
): Promise<LifeInterviewReceipt> {
  return invoke<LifeInterviewReceipt>("onboarding_save_life_interview", {
    payload,
  });
}

/* ---------- 3. Companion & Roundtable Commands ---------- */

export function chatListSessions(): Promise<ChatSessionDto[]> {
  return invoke<ChatSessionDto[]>("chat_list_sessions");
}

export function chatCreateSession(
  title?: string,
  mode?: "companion" | "roundtable",
): Promise<ChatSessionDto> {
  return invoke<ChatSessionDto>("chat_create_session", {
    ...(title !== undefined ? { title } : {}),
    ...(mode !== undefined ? { mode } : {}),
  });
}

export function chatGetMessages(sessionId: string): Promise<ChatMessageDto[]> {
  return invoke<ChatMessageDto[]>("chat_get_messages", { sessionId });
}

export interface ChatSendMessageParams {
  sessionId: string;
  text: string;
  mode: ChatSendMode;
  contextDocPath?: string;
  interruptedUnreadBubbles?: string[];
}

export function chatSendMessage(
  params: ChatSendMessageParams,
): Promise<ChatSendReceipt> {
  return invoke<ChatSendReceipt>("chat_send_message", { ...params });
}

export function chatInterjectRoundtable(
  turnId: string,
  text: string,
): Promise<void> {
  return invoke<void>("chat_interject_roundtable", { turnId, text });
}

export function chatSteerTurn(turnId: string, text: string): Promise<void> {
  return invoke<void>("chat_steer_turn", { turnId, text });
}

export function chatFollowupTurn(turnId: string, text: string): Promise<void> {
  return invoke<void>("chat_followup_turn", { turnId, text });
}

export function chatCancelTurn(turnId: string): Promise<void> {
  return invoke<void>("chat_cancel_turn", { turnId });
}

export function companionGetState(): Promise<CompanionStateDto> {
  return invoke<CompanionStateDto>("companion_get_state");
}

export function companionSetMode(
  relationMode: CompanionRelationMode,
): Promise<CompanionStateDto> {
  return invoke<CompanionStateDto>("companion_set_mode", { relationMode });
}

export function companionListOpenLoops(
  status?: string,
): Promise<OpenLoopDto[]> {
  return invoke<OpenLoopDto[]>("companion_list_open_loops", {
    ...(status !== undefined ? { status } : {}),
  });
}

export function companionResolveLoop(
  loopId: string,
  status: "resolved" | "expired",
): Promise<void> {
  return invoke<void>("companion_resolve_loop", { loopId, status });
}

export function companionRecordPetInteraction(
  kind: "pat" | "poke" | "pass" | "pomodoro",
): Promise<CompanionStateDto> {
  return invoke<CompanionStateDto>("companion_record_pet_interaction", {
    kind,
  });
}

export function companionGetRelationshipProfile(): Promise<RelationshipProfileDto> {
  return invoke<RelationshipProfileDto>("companion_get_relationship_profile");
}

export function companionSaveRelationshipProfile(
  profile: RelationshipProfileDto,
): Promise<RelationshipProfileDto> {
  return invoke<RelationshipProfileDto>("companion_save_relationship_profile", {
    profile,
  });
}

export function quickCaptureSave(
  text: string,
  tags?: string[],
): Promise<QuickCaptureReceipt> {
  return invoke<QuickCaptureReceipt>("quick_capture_save", {
    text,
    ...(tags !== undefined ? { tags } : {}),
  });
}

export function petSetDesktopWindow(open: boolean): Promise<boolean> {
  return invoke<boolean>("pet_set_desktop_window", { open });
}

export function petIsDesktopWindowOpen(): Promise<boolean> {
  return invoke<boolean>("pet_is_desktop_window_open");
}

/* ---------- 4. Screen Sense Commands ---------- */

export function screenGetStatus(): Promise<ScreenSenseStatusDto> {
  return invoke<ScreenSenseStatusDto>("screen_get_status");
}

export function screenEnableWithConsent(
  consentVersion: number,
): Promise<ScreenSenseStatusDto> {
  return invoke<ScreenSenseStatusDto>("screen_enable_with_consent", {
    consentVersion,
  });
}

export function screenDisable(): Promise<ScreenSenseStatusDto> {
  return invoke<ScreenSenseStatusDto>("screen_disable");
}

export function screenPause(minutes?: number): Promise<ScreenSenseStatusDto> {
  return invoke<ScreenSenseStatusDto>("screen_pause", {
    ...(minutes !== undefined ? { minutes } : {}),
  });
}

export function screenResume(): Promise<ScreenSenseStatusDto> {
  return invoke<ScreenSenseStatusDto>("screen_resume");
}

export function screenGetTimeline(
  date: string,
): Promise<ScreenActivityBlockDto[]> {
  return invoke<ScreenActivityBlockDto[]>("screen_get_timeline", { date });
}

export function screenDeleteBlock(id: string): Promise<ScreenCacheStatsDto> {
  return invoke<ScreenCacheStatsDto>("screen_delete_block", { id });
}

export function screenPurgeToday(): Promise<ScreenCacheStatsDto> {
  return invoke<ScreenCacheStatsDto>("screen_purge_today");
}

export function screenGenerateDailyDraft(
  date: string,
): Promise<DailyDraftResult> {
  return invoke<DailyDraftResult>("screen_generate_daily_draft", { date });
}

export function screenAddBlacklistApp(appName: string): Promise<AppConfig> {
  return invoke<AppConfig>("screen_add_blacklist_app", { appName });
}

/* ---------- 5. Settings, AI & Bridge Commands ---------- */

export function settingsGet(): Promise<AppConfig> {
  return invoke<AppConfig>("settings_get");
}

export function settingsUpdate(
  patch: DeepPartial<AppConfig>,
): Promise<AppConfig> {
  return invoke<AppConfig>("settings_update", { patch });
}

export function aiSetSecret(slot: AiSlotName, apiKey: string): Promise<void> {
  return invoke<void>("ai_set_secret", { slot, apiKey });
}

export function aiHasSecret(slot: AiSlotName): Promise<boolean> {
  return invoke<boolean>("ai_has_secret", { slot });
}

export function aiTestConnection(
  slot: AiSlotName,
): Promise<AiConnectionTestResult> {
  return invoke<AiConnectionTestResult>("ai_test_connection", { slot });
}

export function aiDetectLocalOllama(
  baseUrl?: string,
): Promise<OllamaDetectionResult> {
  return invoke<OllamaDetectionResult>("ai_detect_local_ollama", {
    ...(baseUrl !== undefined ? { baseUrl } : {}),
  });
}

export function bridgeGetConnectionInfo(): Promise<BridgeConnectionInfo> {
  return invoke<BridgeConnectionInfo>("bridge_get_connection_info");
}

export function bridgeRegenerateToken(): Promise<BridgeRegenerateTokenResult> {
  return invoke<BridgeRegenerateTokenResult>("bridge_regenerate_token");
}

export function privacyTestRedaction(text: string): Promise<MaskTextResult> {
  return invoke<MaskTextResult>("privacy_test_redaction", { text });
}

export function privacyGetAuditLog(): Promise<RedactionAuditEntry[]> {
  return invoke<RedactionAuditEntry[]>("privacy_get_audit_log");
}

export function privacyClearAuditLog(): Promise<void> {
  return invoke<void>("privacy_clear_audit_log");
}

/* ---------- 6. Customization Packs (Themes & Pet Characters) ---------- */

export function themeList(): Promise<ThemePackDto[]> {
  return invoke<ThemePackDto[]>("theme_list");
}

export function themeInstallFromDir(srcPath: string): Promise<ThemePackDto> {
  return invoke<ThemePackDto>("theme_install_from_dir", { srcPath });
}

export function themeSave(
  manifest: ThemeManifest,
  css?: string,
  backgroundSrcPath?: string,
): Promise<ThemePackDto> {
  return invoke<ThemePackDto>("theme_save", {
    manifest,
    css: css ?? null,
    backgroundSrcPath: backgroundSrcPath ?? null,
  });
}

export function themeDelete(id: string): Promise<AppConfig> {
  return invoke<AppConfig>("theme_delete", { id });
}

export function themeReadCss(id: string): Promise<string> {
  return invoke<string>("theme_read_css", { id });
}

export function themeApply(
  theme: ThemeMode,
  customThemeId?: string | null,
): Promise<AppConfig> {
  return invoke<AppConfig>("theme_apply", {
    theme,
    customThemeId: customThemeId ?? null,
  });
}

export function themeWriteTemplate(): Promise<string> {
  return invoke<string>("theme_write_template");
}

export function petList(): Promise<PetPackDto[]> {
  return invoke<PetPackDto[]>("pet_list");
}

export function petInstallFromDir(srcPath: string): Promise<PetPackDto> {
  return invoke<PetPackDto>("pet_install_from_dir", { srcPath });
}

export function petInstallFromZip(srcPath: string): Promise<PetPackDto> {
  return invoke<PetPackDto>("pet_install_from_zip", { srcPath });
}

export function petFetchCommunityCatalog(): Promise<CommunityPetItemDto[]> {
  return invoke<CommunityPetItemDto[]>("pet_fetch_community_catalog");
}

export function petInstallCommunityPet(
  request: CommunityPetInstallRequest,
): Promise<PetPackDto> {
  return invoke<PetPackDto>("pet_install_community_pet", { request });
}

export function petInstallFromUrl(url: string): Promise<PetPackDto> {
  return invoke<PetPackDto>("pet_install_from_url", { url });
}

export function petCreateFromImages(
  request: PetCreateRequest,
): Promise<PetPackDto> {
  return invoke<PetPackDto>("pet_create_from_images", { request });
}

export function petDelete(id: string): Promise<AppConfig> {
  return invoke<AppConfig>("pet_delete", { id });
}

export function petApply(characterId: string | null): Promise<AppConfig> {
  return invoke<AppConfig>("pet_apply", { characterId });
}

export function petWriteTemplate(): Promise<string> {
  return invoke<string>("pet_write_template");
}

export function customizationOpenDir(
  kind: CustomizationDirKind,
): Promise<string> {
  return invoke<string>("customization_open_dir", { kind });
}

/* ---------- 7. Typed Event Listeners ---------- */

export function listenAmbraEvent<K extends keyof AmbraEventMap>(
  eventName: K,
  handler: (payload: AmbraEventMap[K]) => void,
): Promise<UnlistenFn> {
  return listen<AmbraEventMap[K]>(eventName, (event) => {
    handler(event.payload);
  });
}

export const ipc = {
  vault: {
    openOrCreate: vaultOpenOrCreate,
    getTree: vaultGetTree,
    readDoc: vaultReadDoc,
    setActiveDoc: editorSetActiveDoc,
    writeDoc: vaultWriteDoc,
    createDoc: vaultCreateDoc,
    deleteDoc: vaultDeleteDoc,
    renameDoc: vaultRenameDoc,
    createFolder: vaultCreateFolder,
    renameFolder: vaultRenameFolder,
    saveAttachment: vaultSaveAttachment,
    searchHybrid: vaultSearchHybrid,
    getGraph: vaultGetGraph,
    importLegacy: vaultImportLegacy,
  },
  memory: {
    list: memoryList,
    listCandidates: memoryListCandidates,
    promoteCandidate: memoryPromoteCandidate,
    rejectCandidate: memoryRejectCandidate,
    forget: memoryForget,
    getEvolutionChain: memoryGetEvolutionChain,
    getMentalModel: memoryGetMentalModel,
    exportOverviewMd: memoryExportOverviewMd,
    saveLifeInterview: onboardingSaveLifeInterview,
  },
  companion: {
    listSessions: chatListSessions,
    createSession: chatCreateSession,
    getMessages: chatGetMessages,
    sendMessage: chatSendMessage,
    interjectRoundtable: chatInterjectRoundtable,
    steerTurn: chatSteerTurn,
    followupTurn: chatFollowupTurn,
    cancelTurn: chatCancelTurn,
    getState: companionGetState,
    setMode: companionSetMode,
    listOpenLoops: companionListOpenLoops,
    resolveLoop: companionResolveLoop,
    quickCaptureSave,
  },
  screen: {
    getStatus: screenGetStatus,
    enableWithConsent: screenEnableWithConsent,
    disable: screenDisable,
    pause: screenPause,
    resume: screenResume,
    getTimeline: screenGetTimeline,
    deleteBlock: screenDeleteBlock,
    purgeToday: screenPurgeToday,
    generateDailyDraft: screenGenerateDailyDraft,
    addBlacklistApp: screenAddBlacklistApp,
  },
  settings: {
    get: settingsGet,
    update: settingsUpdate,
    setSecret: aiSetSecret,
    hasSecret: aiHasSecret,
    testConnection: aiTestConnection,
    detectLocalOllama: aiDetectLocalOllama,
    getBridgeInfo: bridgeGetConnectionInfo,
    regenerateBridgeToken: bridgeRegenerateToken,
    testPrivacyRedaction: privacyTestRedaction,
    getPrivacyAuditLog: privacyGetAuditLog,
    clearPrivacyAuditLog: privacyClearAuditLog,
  },
  events: {
    listen: listenAmbraEvent,
  },
  customization: {
    themeList,
    themeInstallFromDir,
    themeSave,
    themeDelete,
    themeReadCss,
    themeApply,
    themeWriteTemplate,
    petList,
    petInstallFromDir,
    petInstallFromZip,
    petFetchCommunityCatalog,
    petInstallCommunityPet,
    petInstallFromUrl,
    petCreateFromImages,
    petDelete,
    petApply,
    petWriteTemplate,
    openDir: customizationOpenDir,
  },
};
