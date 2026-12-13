/* ==========================================================================
   Ambra (琥珀) v0.1.0 — Shared TypeScript DTOs & IPC Event Contracts
   Strictly aligned with SPEC.md §3.2 & §3.4 and ambra-core Rust structs
   ========================================================================== */

export type AmbraErrorCode =
  | "VaultIo"
  | "PathSecurityViolation"
  | "Database"
  | "AiProvider"
  | "BudgetExceeded"
  | "ScreenSenseConsentRequired"
  | "ScreenCaptureUnavailable"
  | "Validation"
  | "PackIo";

export interface AmbraError {
  code: AmbraErrorCode | string;
  message: string;
}

/* ---------- Settings & AI Configuration ---------- */

export type ThemeMode = "light" | "dark" | "system" | "custom";
export type LanguageCode = "zh-CN" | "en-US";
export type AiProviderKind = "openai" | "anthropic" | "ollama" | "disabled";
export type AiSlotName = "chat" | "background" | "vision" | "embedding";

export interface AiSlotConfig {
  provider: AiProviderKind;
  baseUrl: string;
  model: string;
  enabled: boolean;
}

export interface AiSlotsConfig {
  chat: AiSlotConfig;
  background: AiSlotConfig;
  vision: AiSlotConfig;
  embedding: AiSlotConfig;
}

export type CompanionRelationMode = "twin" | "companion" | "intimate";

export interface CompanionConfig {
  relationMode: CompanionRelationMode;
  inputDebounceMs: number;
  quietHoursStart: string;
  quietHoursEnd: string;
  proactiveCooldownMinutes: number;
  proactiveDailyLimit: number;
  proactiveNotificationsEnabled: boolean;
  nightRuminationHour: number;
}

export type ScreenStorageMode =
  | "burn-after-analysis"
  | "ring-buffer"
  | "metadata-only";

export interface ScreenSenseConfig {
  enabled: boolean;
  consentVersion: number | null;
  storageMode: ScreenStorageMode;
  ringMaxMb: number;
  retentionHours: number;
  pollIntervalSec: number;
  afkThresholdSec: number;
  batchIntervalMin: number;
  dailyVlmBudget: number;
  processBlacklist: string[];
  titleBlacklistRegex: string[];
}

export interface BudgetsConfig {
  dailyProactiveLimit: number;
  dailyRuminationLimit: number;
  dailyEmbeddingLimit: number;
}

export interface BrowserBridgeConfig {
  enabled: boolean;
  port: number;
}

export interface MemoryConfig {
  selfOverviewExportEnabled: boolean;
  selfOverviewPath: string;
}

export interface PrivacyRedactionConfig {
  enabled: boolean;
  redactSecrets: boolean;
  redactPersonal: boolean;
  imageOcrBlackout: boolean;
  shapePreserving: boolean;
  blockPrivateKeys: boolean;
  customWords: string[];
  allowlist: string[];
}

export type RedactAction = "mask" | "block";

export interface RedactionHitDto {
  kind: string;
  placeholder: string;
  action: RedactAction;
  hint: string;
  charLen: number;
}

export interface MaskTextResult {
  masked: string;
  hits: RedactionHitDto[];
  blocked: boolean;
  blockReason?: string | null;
}

export interface RedactionAuditEntry {
  timestamp: string;
  slot: string;
  provider: string;
  maskedCount: number;
  imageBlackoutBoxes: number;
  blocked: boolean;
  kinds: Record<string, number>;
  hints: string[];
}

export interface LifeInterviewPayload {
  nickname: string;
  lifeStage: string;
  selfIntro: string;
  importantPeople: string[];
  importantPeopleNote: string;
  goals: string[];
  goalDetail: string;
  stressors: string[];
  stressorDetail: string;
  coreValues: string[];
  personalPrinciple: string;
  interests: string[];
  dreamIdea: string;
  supportStyle: string;
  peakEnergy: string;
  boundaries: string[];
  boundaryNote: string;
}

export interface LifeInterviewReceipt {
  savedMemories: number;
  updatedCoreBlocks: number;
  openLoopCreated: boolean;
  savedIds: string[];
}

export interface AppConfig {
  vaultPath: string | null;
  recentVaults: string[];
  theme: ThemeMode;
  /** Installed custom theme pack id (used when `theme === "custom"`). */
  customThemeId?: string | null;
  /** Installed desktop-pet character pack id (`null` = built-in character). */
  petCharacterId?: string | null;
  language: LanguageCode;
  onboardingCompleted: boolean;
  lifeInterviewCompleted?: boolean;
  launchOnStartup: boolean;
  minimizeToTrayOnClose: boolean;
  globalCaptureShortcut: string;
  aiSlots: AiSlotsConfig;
  companion: CompanionConfig;
  screenSense: ScreenSenseConfig;
  budgets: BudgetsConfig;
  browserBridge: BrowserBridgeConfig;
  memory: MemoryConfig;
  privacy?: PrivacyRedactionConfig;
}

/* ---------- Customization Packs (Themes & Desktop-Pet Characters) ---------- */

export type ThemeBase = "light" | "dark";
export type BackgroundFit = "cover" | "contain";

export interface ThemeBackground {
  image: string;
  opacity: number;
  blur: number;
  fit: BackgroundFit;
}

export interface ThemeManifest {
  schema: number;
  id: string;
  name: string;
  author: string;
  version: string;
  base: ThemeBase;
  tokens: Record<string, string>;
  background?: ThemeBackground | null;
  css?: string | null;
}

export interface ThemePackDto {
  manifest: ThemeManifest;
  dir: string;
  backgroundPath: string | null;
}

export type PetRenderer = "sprite" | "spritesheet" | "live2d";

export interface PetEffects {
  hologram: boolean;
  float: boolean;
}

export interface PetLines {
  greeting: string[];
  idle: string[];
  pat: string[];
  poke: string[];
}

export interface PetSpriteSheetRow {
  row: number;
  frames: number;
}

export interface PetSpriteSheetSpec {
  image: string;
  cols: number;
  rows: number;
  frameWidth: number;
  frameHeight: number;
  fps: number;
  states: Record<string, PetSpriteSheetRow>;
  sound?: string | null;
  pixelated?: boolean;
}

export interface PetManifest {
  schema: number;
  id: string;
  name: string;
  author: string;
  version: string;
  renderer: PetRenderer;
  sprite?: {
    states: Record<string, string>;
    width: number;
    height: number;
  } | null;
  spritesheet?: PetSpriteSheetSpec | null;
  live2d?: { model: string; scale: number } | null;
  effects?: PetEffects | null;
  lines?: Partial<PetLines> | null;
}

export interface PetPackDto {
  manifest: PetManifest;
  dir: string;
  statePaths: Record<string, string>;
  spritesheetPath?: string | null;
  soundPath?: string | null;
  modelPath: string | null;
}

export interface PetCreateRequest {
  name: string;
  author?: string;
  states: Record<string, string>;
  effects: PetEffects;
  lines?: Partial<PetLines>;
}

export interface CommunityPetItemDto {
  slug: string;
  name: string;
  zhName?: string | null;
  author: string;
  category: string;
  license: string;
  description: string;
  previewUrl: string;
  fallbackPreviewUrl: string;
}

export interface CommunityPetInstallRequest {
  slug: string;
  name: string;
  author?: string;
}

export type CustomizationDirKind = "themes" | "pets" | "templates";

export interface ThemeChangedEvent {
  theme: ThemeMode;
  customThemeId: string | null;
}

export interface PetCharacterChangedEvent {
  characterId: string | null;
}

export type DeepPartial<T> = {
  [K in keyof T]?: T[K] extends Array<infer U>
    ? Array<U>
    : T[K] extends object
      ? DeepPartial<T[K]>
      : T[K];
};

export interface OllamaModelInfo {
  name: string;
  sizeBytes: number;
  modifiedAt?: string | null;
}

export interface AiConnectionTestResult {
  ok: boolean;
  latencyMs: number;
  models?: string[];
  error?: string;
}

export interface OllamaDetectionResult {
  running: boolean;
  models: OllamaModelInfo[];
}

export interface BridgeConnectionInfo {
  running: boolean;
  endpoint: string;
  token: string;
}

export interface BridgeRegenerateTokenResult {
  endpoint: string;
  token: string;
}

/* ---------- Vault & Editor ---------- */

export interface VaultInfo {
  vaultId: string;
  rootPath: string;
  name: string;
  docCount: number;
}

export interface VaultNode {
  name: string;
  path: string;
  isDir: boolean;
  children?: VaultNode[];
  mtimeMs?: number;
}

export interface BacklinkHit {
  sourcePath: string;
  sourceTitle: string;
  targetRaw: string;
  alias?: string | null;
}

export interface OutlinkRef {
  targetRaw: string;
  targetPath: string | null;
  alias: string | null;
}

export interface DocumentDetail {
  path: string;
  title: string;
  content: string;
  frontmatter: Record<string, unknown>;
  tags: string[];
  aiExcluded: boolean;
  wordCount: number;
  mtimeMs: number;
  backlinks: BacklinkHit[];
  outlinks: OutlinkRef[];
}

export interface WriteReceipt {
  path: string;
  contentHash: string;
  wordCount: number;
  mtimeMs: number;
}

export interface RenameReceipt {
  oldPath: string;
  newPath: string;
  updatedFiles: string[];
  updatedLinkCount: number;
}

export interface SaveAttachmentReceipt {
  relPath: string;
  markdownLink: string;
}

export type SearchMode = "hybrid" | "fts" | "vector";

export interface SearchHit {
  docPath: string;
  title: string;
  heading: string;
  snippet: string;
  score: number;
  matchSource: SearchMode | string;
}

export interface GraphNode {
  id: string;
  label: string;
  degree: number;
}

export interface GraphEdge {
  source: string;
  target: string;
  resolved: boolean;
}

export interface VaultGraph {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface ImportLegacyReceipt {
  importedDocs: number;
  extractedCandidates: number;
  skippedCount: number;
}

/* ---------- 5D Persona Memory & Evolution ---------- */

export type PersonaDimension =
  | "01-profile-relations"
  | "02-life-episodes"
  | "03-principles-lessons"
  | "04-ideas-questions"
  | "05-psychology-patterns";

export type MemoryRole = "self" | "shared-bond" | "promise" | "boundary";
export type MemoryHorizon = "session" | "phase" | "long-term";
export type MemoryStatus = "active" | "superseded" | "expired" | "forgotten";

export interface PersonaMemoryDto {
  id: string;
  dimension: PersonaDimension;
  memoryRole: MemoryRole;
  title: string;
  content: string;
  horizon: MemoryHorizon;
  status: MemoryStatus;
  confidence: number;
  weight: number;
  salience: number;
  recallCount: number;
  lastRecalledAt?: string | null;
  validAt: string;
  invalidAt?: string | null;
  createdAt: string;
  expiredAt?: string | null;
  evolutionPrevId?: string | null;
  evolutionReason?: string | null;
  sceneId?: string | null;
  sourceRefs: string[];
  tags: string[];
  updatedAt: string;
}

export type MemoryCandidateStatus = "pending" | "promoted" | "rejected";

export interface MemoryCandidateDto {
  id: string;
  dimension: PersonaDimension;
  memoryRole: MemoryRole;
  title: string;
  content: string;
  horizon: MemoryHorizon;
  confidence: number;
  salience: number;
  sourceRefs: string[];
  status: MemoryCandidateStatus;
  promotedMemoryId?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface CandidateEdits {
  dimension?: PersonaDimension;
  memoryRole?: MemoryRole;
  title?: string;
  content?: string;
  horizon?: MemoryHorizon;
}

export type CoreMemorySlot =
  | "persona_identity"
  | "user_profile"
  | "active_boundaries"
  | "mental_model_digest";

export interface CoreMemoryBlockDto {
  slot: CoreMemorySlot;
  content: string;
  maxChars: number;
  updatedAt: string;
}

export interface MentalModelDto {
  blocks: CoreMemoryBlockDto[];
  markdown: string;
  updatedAt: string;
}

export interface ExportOverviewReceipt {
  exportedPath: string;
}

/* ---------- Companion, Inner Council & Open Loops ---------- */

export interface RelationshipProfileDto {
  userNickname: string;
  companionName: string;
  sharedInsideJokes: string;
  anniversaries: string;
  intimateBoundaryAck: boolean;
}

export interface CompanionStateDto {
  relationMode: CompanionRelationMode;
  moodValence: number;
  moodArousal: number;
  moodLabel: string;
  moodReason: string;
  lastUserInteractionAt?: string | null;
  lastProactiveAt?: string | null;
  todayProactiveCount: number;
  familiarityScore?: number;
  trustScore?: number;
  petAffinity?: number;
  relationshipStage?: string;
  updatedAt: string;
}

export type OpenLoopStatus = "open" | "followed_up" | "resolved" | "expired";

export interface OpenLoopDto {
  id: string;
  topic: string;
  detail: string;
  emotionalWeight: number;
  dueAfter: string;
  expiresAt: string;
  sourceRef: string | null;
  status: OpenLoopStatus;
  createdAt: string;
  updatedAt: string;
}

export type ChatSessionMode = "companion" | "roundtable" | "proactive";
export type ChatSendMode = "auto" | "roundtable";
export type ChatMessageRole = "user" | "assistant" | "system";
export type ChatMessageOrigin = "dialogue" | "roundtable" | "proactive";

export interface ChatSessionDto {
  id: string;
  title: string;
  mode: ChatSessionMode;
  rollingSummary?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface ChatMessageDto {
  id: string;
  sessionId: string;
  role: ChatMessageRole;
  bubbles: string[];
  innerThought: string | null;
  citations: string[];
  origin: ChatMessageOrigin;
  createdAt: string;
}

export interface ChatSendReceipt {
  turnId: string;
}

export type InnerMindRoleId =
  | "experience-memory"
  | "psychological-reflection"
  | "project-knowledge"
  | "blind-spot-scrutiny";

export interface AssistantTurnPayload {
  turnId: string;
  sessionId: string;
  innerThought?: string | null;
  bubbles: string[];
  moodLabel: string;
  moodValence: number;
  moodArousal: number;
  citations: string[];
  newOpenLoops: OpenLoopDto[];
  usedFastPath: boolean;
}

export interface QuickCaptureReceipt {
  path: string;
  savedAt: string;
}

/* ---------- Screen Sense & Cost Governance ---------- */

export type ScreenSenseState =
  | "off"
  | "active"
  | "paused"
  | "afk"
  | "privacy_blocked";

export type BudgetBucket =
  | "screen_vlm"
  | "proactive"
  | "rumination"
  | "embedding";

export interface ScreenCacheStatsDto {
  bytesUsed: number;
  fileCount: number;
  maxBytes: number;
}

export interface BudgetStatusDto {
  date: string;
  bucket: BudgetBucket | string;
  callsUsed: number;
  limit: number;
  tokensIn: number;
  tokensOut: number;
}

export interface ScreenSenseStatusDto {
  enabled: boolean;
  pausedUntil?: string | null;
  state: ScreenSenseState;
  activeApp?: string | null;
  cacheStats: ScreenCacheStatsDto;
  budget: BudgetStatusDto;
  storageMode: ScreenStorageMode;
}

export interface ScreenActivityBlockDto {
  id: string;
  date: string;
  startAt: string;
  endAt: string;
  durationSec: number;
  category: string;
  topic: string;
  summary: string;
  matchedDocPath?: string | null;
  focusScore: number;
  stuckSignal: boolean;
  stuckHint?: string | null;
  apps: string[];
  keywords: string[];
  analysisMode: "vlm-grid" | "l0-text-fallback" | string;
  mergedBatches: number;
}

export interface DailyDraftResult {
  markdown: string;
  suggestedPath: string;
}

/* ---------- Tauri Events Payloads ---------- */

export interface VaultIndexUpdatedEvent {
  changedPaths: string[];
  removedPaths: string[];
}

export interface ChatTurnDeltaEvent {
  turnId: string;
  delta: string;
  phase: "thinking" | "roundtable" | "reply";
  role?: InnerMindRoleId;
  round?: 1 | 2;
}

export interface ChatTurnErrorEvent {
  turnId: string;
  sessionId: string;
  error: AmbraError;
}

export interface ChatTurnCancelledEvent {
  turnId: string;
  sessionId: string;
}

export interface CompanionProactiveMessageEvent {
  sessionId: string;
  message: ChatMessageDto;
  reason: string;
}

export interface MemoryCandidatesUpdatedEvent {
  pendingCount: number;
}

export interface MemoryEmbeddingRebuildEvent {
  newDim: number;
  model: string;
}

export type QuickCaptureOpenEvent = Record<string, never>;

export type PiAgentEvent =
  | { type: "agent_start"; turnId: string }
  | { type: "turn_start"; turnId: string; turnIndex: number }
  | { type: "message_delta"; turnId: string; delta: string }
  | {
      type: "tool_execution_start";
      turnId: string;
      toolCallId: string;
      toolName: string;
      toolLabel: string;
      args: Record<string, unknown>;
    }
  | {
      type: "tool_execution_update";
      turnId: string;
      toolCallId: string;
      toolName: string;
      partialResult: string;
    }
  | {
      type: "tool_execution_end";
      turnId: string;
      toolCallId: string;
      toolName: string;
      toolLabel: string;
      preview: string;
      details: Record<string, unknown>;
      isError: boolean;
    }
  | { type: "steering_applied"; turnId: string; text: string }
  | { type: "turn_end"; turnId: string; turnIndex: number; toolCount: number }
  | { type: "agent_end"; turnId: string; totalTurns: number };

export interface PetExpressEvent {
  turnId: string;
  emotion: string;
  bubble: string;
  action: string;
}

export interface AmbraEventMap {
  "theme:changed": ThemeChangedEvent;
  "pet:character-changed": PetCharacterChangedEvent;
  "vault:index-updated": VaultIndexUpdatedEvent;
  "chat:turn-delta": ChatTurnDeltaEvent;
  "chat:turn-complete": AssistantTurnPayload;
  "chat:turn-error": ChatTurnErrorEvent;
  "chat:turn-cancelled": ChatTurnCancelledEvent;
  "companion:proactive-message": CompanionProactiveMessageEvent;
  "companion:state-updated": CompanionStateDto;
  "screen:status-changed": ScreenSenseStatusDto;
  "screen:block-recorded": ScreenActivityBlockDto;
  "memory:candidates-updated": MemoryCandidatesUpdatedEvent;
  "memory:embedding-rebuild": MemoryEmbeddingRebuildEvent;
  "quick-capture:open": QuickCaptureOpenEvent;
  "pi:agent-event": PiAgentEvent;
  "pet:express": PetExpressEvent;
}
