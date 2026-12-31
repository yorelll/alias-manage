import type { Language, TranslationKey } from "./i18n.ts";
import { DEFAULT_LANGUAGE, hasTranslation, isLanguage, normalizeLanguage, t } from "./i18n.ts";

export interface StartupStatus {
  version: string;
  detected_shell: string | null;
  detection_source: string;
  config_directory: string;
  /** Optional backend extension: every shell detected on this machine. */
  installed_shells?: string[] | null;
}

export type Page = "aliases" | "sync" | "doctor" | "settings";

export type MessageTranslator = (
  key: TranslationKey,
  params?: Record<string, string | number>,
) => string;

/**
 * Localized message stored in state and rendered with the current language:
 * a language switch re-translates errors/notices instead of dropping them.
 */
export interface LocalizedMessage {
  render: (language: Language, t: MessageTranslator) => string;
}

export function localized(render: LocalizedMessage["render"]): LocalizedMessage {
  return { render };
}

export const NAV_ITEMS = [
  { id: "aliases", labelKey: "nav.aliases" },
  { id: "sync", labelKey: "nav.sync" },
  { id: "doctor", labelKey: "nav.doctor" },
  { id: "settings", labelKey: "nav.settings" },
] as const satisfies ReadonlyArray<{ id: Page; labelKey: TranslationKey }>;

/** Sidebar label for a page in the selected language. */
export function navLabel(language: Language, id: Page): string {
  const item = NAV_ITEMS.find((entry) => entry.id === id);
  return t(language, item?.labelKey ?? "nav.aliases");
}

/** Pluralized shell count for English; Chinese uses a classifier-free label. */
export function shellCountLabel(count: number, language: Language = DEFAULT_LANGUAGE): string {
  if (language === "zh") return `${count} 个 Shell`;
  return `${count} ${count === 1 ? "shell" : "shells"}`;
}

/** Pluralized finding count for English notices. */
export function findingCountLabel(count: number, language: Language = DEFAULT_LANGUAGE): string {
  if (language === "zh") return `${count} 个问题`;
  return `${count} ${count === 1 ? "finding" : "findings"}`;
}

/** Pluralized preview result count for English notices. */
export function resultCountLabel(count: number, language: Language = DEFAULT_LANGUAGE): string {
  if (language === "zh") return `${count} 个结果`;
  return `${count} ${count === 1 ? "result" : "results"}`;
}

/** Pluralized import warning count (1 warning / N warnings). */
export function warningCountLabel(count: number, language: Language = DEFAULT_LANGUAGE): string {
  return t(language, count === 1 ? "count.warningOne" : "count.warningMany", { count });
}

/** True when an edit failed because another writer changed the same alias. */
export function isAliasConflictError(reason: unknown): boolean {
  const raw = typeof reason === "string" ? reason : String(reason);
  return raw.startsWith("alias conflict: ");
}

/** True when a save failure is a duplicate alias name (case-sensitive or PowerShell case-fold). */
export function isAliasNameConflictError(reason: unknown): boolean {
  const raw = typeof reason === "string" ? reason : String(reason);
  return raw.startsWith("exact alias name already exists: ")
    || raw.startsWith("PowerShell case-fold alias conflict: ");
}

/** Localized message for a backend alias save error (name conflicts, etc.). */
export function aliasSaveErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const raw = typeof reason === "string" ? reason : String(reason);
  const exact = "exact alias name already exists: ";
  if (raw.startsWith(exact)) return t(language, "aliasError.nameConflict", { name: raw.slice(exact.length).trim() });
  const caseFold = "PowerShell case-fold alias conflict: ";
  if (raw.startsWith(caseFold)) return t(language, "aliasError.caseFold", { name: raw.slice(caseFold.length).trim() });
  if (isAliasConflictError(raw)) return t(language, "aliasError.conflict");
  if (raw === "invalid alias name") return t(language, "aliasError.invalidName");
  if (raw === "name is reserved") return t(language, "aliasError.reservedName");
  if (raw.startsWith("working directory must be an absolute path")
    || raw.startsWith("invalid alias record: working directory")) {
    return t(language, "validation.workingDirectory");
  }
  if (raw.startsWith("alias not found")) return t(language, "aliasError.notFound");
  if (raw === "lock acquisition timed out") return t(language, "aliasError.locked");
  return storageErrorMessage(raw, language).message;
}

export interface StorageErrorInfo {
  /** Short localized message suitable for primary UI. */
  message: string;
  /** Raw backend text for an optional Technical details disclosure. */
  detail: string | null;
}

/**
 * Map raw database / filesystem errors (SQLite corruption, read-only targets,
 * locks, I/O failures) to short localized copy while keeping the raw text for
 * a collapsed technical-details block. Unrecognized messages pass through.
 */
export function storageErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): StorageErrorInfo {
  const raw = typeof reason === "string" ? reason : String(reason);
  const normalized = raw.toLowerCase();
  if (
    normalized.includes("not a database")
    || normalized.includes("malformed")
    || normalized.includes("database error")
    || normalized.includes("corrupt")
  ) {
    return { message: t(language, "storage.databaseCorrupt"), detail: raw };
  }
  if (
    normalized.includes("read-only")
    || normalized.includes("readonly")
    || normalized.includes("permission denied")
    || normalized.includes("access denied")
    || normalized.includes("permission")
  ) {
    return { message: t(language, "storage.readOnly"), detail: raw };
  }
  if (normalized.includes("lock")) {
    return { message: t(language, "storage.locked"), detail: raw };
  }
  if (normalized.includes("i/o error") || normalized.includes("io error") || normalized.includes("no such file")) {
    return { message: t(language, "storage.io"), detail: raw };
  }
  return { message: raw, detail: null };
}

/** Final path component for display in toasts; accepts POSIX and Windows separators. */
export function fileNameFromPath(path: string): string {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/**
 * Compact `~/...` form of a profile path for default UI rows. The full path
 * stays available in tooltips and Details; paths outside a standard home
 * layout are returned unchanged.
 */
export function displayHomePath(path: string, shell?: string): string {
  if (!path) return path;
  const unix = path.match(/^\/(?:home|Users)\/[^/]+(?:\/(.*))?$/i);
  if (unix) return unix[1] ? `~/${unix[1]}` : "~";
  const windows = path.match(/^[A-Za-z]:[\\/]Users[\\/][^\\/]+(?:[\\/](.*))?$/i);
  if (windows) {
    if (!windows[1]) return "~";
    const posixRest = windows[1].replace(/\\/g, "/");
    // POSIX shells (Git Bash, MSYS2, Cygwin) use forward slashes: `~/.bashrc`.
    if (shell === "bash" || shell === "zsh") return `~/${posixRest}`;
    // Dotfiles are POSIX profile names even when the shell is unknown.
    if (!shell && posixRest.startsWith(".") && !posixRest.includes("/")) return `~/${posixRest}`;
    return `~\\${windows[1].replace(/\//g, "\\")}`;
  }
  return path;
}

/** Localized message when opening the config folder fails; keeps the path. */
export function openConfigDirErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const raw = typeof reason === "string" ? reason : String(reason);
  const prefix = "open_config_dir_failed: ";
  if (raw.startsWith(prefix)) {
    const rest = raw.slice(prefix.length);
    const separator = rest.indexOf(": ");
    const path = separator >= 0 ? rest.slice(0, separator) : rest;
    if (path) return t(language, "aliases.openConfigDirFailed", { path });
  }
  return raw;
}

/** Pluralized alias count shown above the alias table. */
export function aliasCountLabel(count: number, language: Language = DEFAULT_LANGUAGE): string {
  return t(language, count === 1 ? "aliases.countOne" : "aliases.countMany", { count });
}

/** Platform-aware example path for the working-directory field. */
export function cwdPlaceholder(language: Language = DEFAULT_LANGUAGE, platform: PathPlatform = detectPathPlatform()): string {
  return t(language, platform === "windows" ? "wizard.cwdPlaceholderWindows" : "wizard.cwdPlaceholderPosix");
}

export type RestrictionMode = "whitelist" | "blacklist";

export interface PathRestriction {
  mode: RestrictionMode;
  paths: string[];
}

export interface AliasDto {
  id: string;
  name: string;
  description: string;
  executable: string;
  target_type: string;
  fixed_args: string[];
  pass_args: boolean;
  working_directory: string | null;
  environment: Record<string, string>;
  shells: string[];
  enabled: boolean;
  tags: string[];
  restriction?: PathRestriction | null;
  revision: number;
  path_mode?: string | null;
  path_origin?: string | null;
}

/** Placeholder id sent when creating an alias; the Rust layer assigns a real UUID. */
export const NEW_ALIAS_ID = "00000000-0000-0000-0000-000000000000";

export function normalizeTags(values: string[]): string[] { return [...new Set(values.map((value) => value.trim()).filter(Boolean))]; }
export function truncateDescription(full: string, max: number): { display: string; full: string; truncated: boolean } { return full.length <= max ? { display: full, full, truncated: false } : { display: full.slice(0, max), full, truncated: true }; }
export function statusSummaryText(status: StartupStatus | null, error: boolean, language: Language = DEFAULT_LANGUAGE): string {
  if (status) return `v${status.version} · ${status.detected_shell ? shellLabel(status.detected_shell, language) : t(language, "status.noShell")}`;
  if (error) return t(language, "status.unavailable");
  return t(language, "common.loading");
}

/** Shell list for the status drawer, preferring backend `installed_shells`. */
export function statusShellText(status: StartupStatus | null, language: Language = DEFAULT_LANGUAGE): string {
  if (!status) return "—";
  const installed = Array.isArray(status.installed_shells)
    ? [...new Set(status.installed_shells.filter((shell): shell is string => typeof shell === "string" && shell.length > 0))]
    : [];
  if (installed.length > 0) return installed.map((shell) => shellLabel(shell, language)).join(", ");
  if (status.detected_shell) return `${shellLabel(status.detected_shell, language)} (${detectionSourceLabel(status.detection_source, language)})`;
  return t(language, "status.noneDetected");
}

/** Localized labels for the controlled detection-source values. */
export function detectionSourceLabel(source: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (source) {
    case "explicit": return t(language, "detection.explicit");
    case "parent": return t(language, "detection.parent");
    case "shell_env": return t(language, "detection.shellEnv");
    case "login_shell": return t(language, "detection.loginShell");
    case "installed": return t(language, "detection.installed");
    default: return source;
  }
}

/** Invalidate data-consuming pages after an import or uninstall. */
export function nextDataVersion(current: number): number {
  return current + 1;
}

export interface AliasFilterState {
  query: string;
  fuzzy: boolean;
  tags: string[];
}

export function clearAliasFilters(): AliasFilterState {
  return { query: "", fuzzy: false, tags: [] };
}

export function aliasFiltersActive(query: string, fuzzy: boolean, tags: string[]): boolean {
  return query.trim().length > 0 || fuzzy || tags.length > 0;
}

export function toggleTag(selected: string[], tag: string): string[] {
  return selected.includes(tag) ? selected.filter((value) => value !== tag) : [...selected, tag];
}

/**
 * Row whose Delete button takes focus after `deletedId` is removed: the next
 * row in table order, otherwise the previous one, otherwise none.
 */
export function nextDeleteFocusTarget(orderedIds: string[], deletedId: string): string | null {
  const index = orderedIds.indexOf(deletedId);
  if (index < 0) return null;
  return orderedIds[index + 1] ?? orderedIds[index - 1] ?? null;
}

/** Per-row action tracked while its command is in flight. */
export type AliasRowAction = "toggle" | "delete";
/** Map of alias id to its in-flight row action. */
export type AliasBusyMap = Record<string, AliasRowAction>;

/** Claim a row action unless that alias already has one in flight. */
export function claimAliasBusy(busy: AliasBusyMap, id: string, action: AliasRowAction): AliasBusyMap | null {
  if (busy[id]) return null;
  return { ...busy, [id]: action };
}

export function releaseAliasBusy(busy: AliasBusyMap, id: string): AliasBusyMap {
  if (!(id in busy)) return busy;
  const next = { ...busy };
  delete next[id];
  return next;
}

/**
 * Whether focus lost while a row action ran should return to its trigger: only
 * when the action finished, the control is usable and focus was not moved.
 */
export function shouldRestoreRowFocus(options: {
  stillBusy: boolean;
  connected: boolean;
  disabled: boolean;
  activeIsBody: boolean;
}): boolean {
  return !options.stillBusy && options.connected && !options.disabled && options.activeIsBody;
}

/**
 * Whether focus dropped while a busy control was disabled should return to its
 * trigger: only once the action finished, the target is usable and focus was
 * actually lost (to <body>) rather than moved elsewhere by the user.
 */
export function shouldRestoreBusyFocus(options: {
  stillBusy: boolean;
  connected: boolean;
  disabled: boolean;
  activeIsLost: boolean;
}): boolean {
  return !options.stillBusy && options.connected && !options.disabled && options.activeIsLost;
}

/** True when focus fell back to <body> or its former node left the document. */
export function focusIsLost(
  active: { isConnected?: boolean } | null | undefined,
  body: { isConnected?: boolean } | null | undefined,
): boolean {
  return !active || active === body || active.isConnected === false;
}

/**
 * Scroll only the main content container so `element` sits `inset` px below
 * its top edge. Never scrollIntoView the document shell; fall back to it only
 * when the element is outside the main scroller.
 */
/** Clearance below the sticky Settings section nav, measured into CSS by App. */
export function stickySectionOffset(element: HTMLElement | null): number {
  if (!element) return 64;
  const nearest = scrollContainerFor(element);
  if (nearest && !nearest.classList.contains("main-scroll")) return 16;
  const scroller = element.closest<HTMLElement>(".main-scroll");
  if (!scroller) return 64;
  const nav = scroller.querySelector<HTMLElement>(".page-section-nav");
  if (nav && nav.getClientRects().length > 0) {
    const rect = nav.getBoundingClientRect();
    if (rect.height > 0) {
      const top = parseFloat(getComputedStyle(nav).top) || 0;
      return Math.round(rect.height + top + 14);
    }
  }
  const value = parseFloat(getComputedStyle(scroller).getPropertyValue("--section-nav-offset").trim());
  return Number.isFinite(value) && value > 0 ? value : 64;
}

/** Nearest vertically scrollable ancestor inside the main pane. */
export function scrollContainerFor(element: HTMLElement | null): HTMLElement | null {
  if (!element) return null;
  let current: HTMLElement | null = element.parentElement;
  let mainScroll: HTMLElement | null = null;
  while (current) {
    if (current.classList.contains("main-scroll")) {
      mainScroll = current;
      break;
    }
    const style = typeof getComputedStyle === "function" ? getComputedStyle(current) : null;
    const overflowY = style?.overflowY ?? "";
    if ((overflowY === "auto" || overflowY === "scroll") && current.scrollHeight > current.clientHeight) {
      return current;
    }
    current = current.parentElement;
  }
  return mainScroll ?? element.closest<HTMLElement>(".main-scroll");
}

export function revealInMainScroll(element: HTMLElement | null, inset = 0): void {
  if (!element) return;
  const scroller = scrollContainerFor(element);
  if (!scroller) {
    element.scrollIntoView?.({ block: "start" });
    return;
  }
  const delta = element.getBoundingClientRect().top - scroller.getBoundingClientRect().top - inset;
  scroller.scrollTop = Math.max(0, scroller.scrollTop + delta);
}

/**
 * The control a busy action should return focus to: prefer the clicked
 * trigger even when it was not focused before the click (pointer activation
 * from <body> or another field), and fall back to the focused control for
 * programmatic calls. Restoration still requires focus to have been lost.
 */
export function resolveBusyTrigger(trigger: Element | null | undefined): HTMLElement | null {
  if (typeof HTMLElement !== "undefined" && trigger instanceof HTMLElement) return trigger;
  return activeBusyTrigger();
}

/** The focused element when it is a real control (not <body> or null). */
export function activeBusyTrigger(): HTMLElement | null {
  if (typeof document === "undefined" || typeof HTMLElement === "undefined") return null;
  const active = document.activeElement;
  return active instanceof HTMLElement && active !== document.body ? active : null;
}

/**
 * Index a modal focus trap should move to for Tab/Shift+Tab, or null when the
 * browser's own next/previous movement already stays inside the trapped set.
 */
export function resolveFocusTrapIndex(options: { currentIndex: number; count: number; shiftKey: boolean }): number | null {
  const { currentIndex, count, shiftKey } = options;
  if (count <= 0) return null;
  if (currentIndex < 0) return shiftKey ? count - 1 : 0;
  if (shiftKey) return currentIndex === 0 ? count - 1 : null;
  return currentIndex === count - 1 ? 0 : null;
}

export interface ImeKeyLike {
  isComposing?: boolean;
  keyCode?: number;
  nativeEvent?: { isComposing?: boolean; keyCode?: number };
}

/**
 * True while an IME composition session owns the key. Safari reports
 * `keyCode === 229` without setting `isComposing`; React exposes the native
 * event under `nativeEvent`.
 */
export function isImeComposing(event: ImeKeyLike | null | undefined): boolean {
  if (!event) return false;
  return Boolean(
    event.isComposing
      || event.keyCode === 229
      || event.nativeEvent?.isComposing
      || event.nativeEvent?.keyCode === 229,
  );
}

/**
 * Alternating slot for visually-hidden status regions: repeated operations
 * with identical copy must still change the DOM so screen readers re-announce.
 */
export interface StatusAnnouncement {
  text: string;
  slot: 0 | 1;
}

export function nextStatusAnnouncement(slot: 0 | 1, text: string): { announcement: StatusAnnouncement; slot: 0 | 1 } {
  return { announcement: { text, slot }, slot: slot === 0 ? 1 : 0 };
}

/**
 * Escape only cancels a pending delete when it comes from inside that row's
 * confirmation cell and the row is visible; Escape in a search box or on a
 * hidden page must not cancel the confirmation or steal focus.
 */
export function shouldCancelDeleteConfirm(options: {
  key: string;
  inPendingActions: boolean;
  hidden: boolean;
  defaultPrevented?: boolean;
  isComposing?: boolean;
  keyCode?: number;
}): boolean {
  return options.key === "Escape"
    && options.inPendingActions
    && !options.hidden
    && !options.defaultPrevented
    && !isImeComposing(options);
}

/**
 * Enter commits the alias wizard only from plain single-line text inputs that
 * are not inside a row editor, tag input or preview block, and only when no
 * widget already handled the key (IME composition, Shift+Enter, preventDefault).
 */
export interface WizardEnterInput {
  key: string;
  keyCode?: number;
  shiftKey?: boolean;
  defaultPrevented?: boolean;
  isComposing?: boolean;
  target: { tagName?: string; type?: string; inEditor?: boolean } | null;
}

export function wizardEnterSubmits(input: WizardEnterInput): boolean {
  if (input.key !== "Enter" || input.keyCode === 229 || input.shiftKey || input.defaultPrevented || input.isComposing) return false;
  const target = input.target;
  if (!target || target.tagName !== "INPUT" || target.inEditor) return false;
  const type = target.type ?? "text";
  return ["text", "search", "url", "tel", "email", "password"].includes(type);
}

export function emptyAliasDraft(): AliasDto {
  return {
    id: NEW_ALIAS_ID,
    name: "",
    description: "",
    executable: "",
    target_type: "native_executable",
    fixed_args: [],
    pass_args: true,
    working_directory: null,
    environment: {},
    shells: ["bash"],
    enabled: true,
    tags: [],
    restriction: null,
    revision: 1,
    path_mode: "absolute",
    path_origin: "gui_file_picker",
  };
}

/**
 * Default shell selection for a new alias: only shells the user has enabled in
 * shell integration (in canonical order). Merely detected or disabled shells
 * must not start checked, otherwise the form looks consistent while the save
 * preflight rejects it (F2-07).
 */
export function defaultAliasShells(statuses: ShellStatus[]): string[] {
  return SHELLS.filter((shell) => statuses.some((status) => status.shell === shell && status.enabled && !status.wsl));
}

/**
 * Initial draft for a brand-new alias, used both as the form state and as the
 * unsaved-changes snapshot. Sharing one initializer keeps an untouched dialog
 * clean so Cancel/Esc/X closes it without a "Discard changes?" prompt (F2-07).
 */
export function defaultNewAliasDraft(statuses: ShellStatus[]): AliasDto {
  return {
    ...emptyAliasDraft(),
    shells: defaultAliasShells(normalizeShellStatuses(statuses)),
  };
}

/** Build the payload for `create_alias`; the Rust layer replaces the placeholder id. */
export function createAliasPayload(draft: AliasDto): AliasDto {
  return { ...finalizeAliasDraft(draft), id: NEW_ALIAS_ID };
}

/**
 * Merge a wizard edit back onto the original record.
 *
 * Identity and path provenance must come from the stored record: losing
 * `path_mode` would silently turn a relative-path alias into an absolute one,
 * and losing `revision` breaks optimistic concurrency.
 */
export function mergeEditedAlias(original: AliasDto, edited: AliasDto): AliasDto {
  return {
    ...edited,
    id: original.id,
    revision: original.revision,
    path_mode: original.path_mode ?? "absolute",
    path_origin: original.path_origin ?? "gui_file_picker",
    tags: normalizeTags(edited.tags),
    restriction: normalizeRestriction(edited.restriction),
  };
}

export function toggleAliasEnabled(alias: AliasDto): AliasDto {
  return { ...alias, enabled: !alias.enabled };
}

/** Argument envelope for the GUI's enable/disable-only command (no cwd revalidation). */
export function setAliasEnabledArgs(id: string, enabled: boolean): { id: string; enabled: boolean } {
  return { id, enabled };
}

export function usesFilteredSearch(query: string, tagFilter: string[]): boolean {
  return query.trim().length > 0 || tagFilter.length > 0;
}

export function searchAliasesArgs(query: string, fuzzy: boolean, limit: number, tagFilter: string[]) {
  return { request: { query: query.trim(), fuzzy, limit, tag_filter: tagFilter } };
}

export let tauriInvoke: (command: string, args?: Record<string, unknown>) => Promise<unknown> = (command, args) => {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: (name: string, args?: Record<string, unknown>) => Promise<unknown> } } }).__TAURI__;
  if (tauri?.core?.invoke) return tauri.core.invoke(command, args);
  return import("@tauri-apps/api/core").then((module) => module.invoke(command, args));
};

export function setTauriInvoke(invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>): void {
  tauriInvoke = invoke;
}

/**
 * True when running inside the Tauri webview. Tauri injects `window.isTauri`
 * (and `__TAURI_INTERNALS__`) before the app scripts run; a plain browser
 * fallback has neither and keeps the native <input type=file> picker path.
 */
export function isTauriRuntime(): boolean {
  const scope = globalThis as { isTauri?: unknown; __TAURI_INTERNALS__?: unknown };
  return Boolean(scope.isTauri) || Boolean(scope.__TAURI_INTERNALS__);
}

// ── GUI phase helpers ──────────────────────────────────────────────
// Pure, dependency-free helpers shared by the wizard and panels. They are
// covered by src/gui.test.ts and keep backend-shape handling defensive.

export const SHELLS = ["bash", "zsh", "powershell5", "powershell7"] as const;

export type ShellName = (typeof SHELLS)[number];

export interface TargetTypeOption {
  value: string;
  labelKey: TranslationKey;
}

/** Target types offered by the wizard. Raw shell commands are intentionally excluded. */
export const TARGET_TYPES: TargetTypeOption[] = [
  { value: "native_executable", labelKey: "target.nativeExecutable" },
  { value: "python_script", labelKey: "target.python" },
  { value: "powershell_script", labelKey: "target.powershell" },
  { value: "batch", labelKey: "target.batch" },
  { value: "shell_script", labelKey: "target.shellScript" },
  { value: "java_jar", labelKey: "target.javaJar" },
  { value: "cmdlet", labelKey: "target.cmdlet" },
  { value: "change_directory", labelKey: "target.changeDirectory" },
];

export function fixedArgsPlaceholderHint(language: Language = DEFAULT_LANGUAGE): string {
  return t(language, "wizard.fixedArgsHint");
}

/** Explanation shown next to the wizard's target-type selector. */
export function targetTypeExplanation(language: Language = DEFAULT_LANGUAGE): string {
  return t(language, "wizard.targetTypeHint");
}

/** True when the value contains a Windows or POSIX path separator. */
function looksLikePath(executable: string): boolean {
  return /[\\/]/.test(executable);
}

const EXECUTABLE_SUFFIX = /\.(exe|cmd|bat|ps1|py|sh|jar)$/i;

const KNOWN_INTERPRETERS: ReadonlySet<string> = new Set([
  "python",
  "python3",
  "py",
  "pwsh",
  "powershell",
  "bash",
  "sh",
  "zsh",
  "java",
  "node",
  "cmd",
]);

/**
 * Warn when a target contains whitespace that probably belongs in fixed
 * arguments. This is advisory only: the draft is never rewritten.
 *
 * A bare first token (no path separator) with any trailing tokens is a command
 * line: `python /srv/run.py`, `bash deploy.sh`, and `tool.exe C:\in.txt` all
 * warn even when the later tokens look like paths. A real path with spaces
 * (`C:\Program Files\Tool\tool.exe`) is accepted unless it also carries a
 * flag-like tail. Script-type paths with spaces are accepted; a single path is
 * not a command line. `change_directory` targets are paths, not command lines.
 */
export function targetExecutableWarning(draft: AliasDto, language: Language = DEFAULT_LANGUAGE): string | null {
  const executable = draft.executable.trim();
  if (!/\s/.test(executable)) return null;
  if (draft.target_type === "batch" || draft.target_type === "change_directory") return null;
  const parts = executable.split(/\s+/);
  const rest = parts.slice(1);
  const hasFlagTail = rest.some((token) => token.startsWith("-"));
  const restLooksLikePath = rest.some((token) => looksLikePath(token));
  const bareProgram = !looksLikePath(parts[0]);
  const firstBase = parts[0].split(/[\\/]/).pop()?.toLowerCase().replace(/\.exe$/, "") ?? "";
  const interpreterTail =
    rest.length > 0 && !restLooksLikePath && KNOWN_INTERPRETERS.has(firstBase);
  // The LAST extension-bearing token is the executable candidate. Earlier
  // extension-like directory segments (`Foo.exe Folder`, `python venv`) must
  // not be mistaken for an argument tail.
  let lastExecutableIndex = -1;
  for (let index = 0; index < parts.length; index += 1) {
    if (EXECUTABLE_SUFFIX.test(parts[index])) lastExecutableIndex = index;
  }
  const executableWithFollowing =
    lastExecutableIndex >= 0 && lastExecutableIndex < parts.length - 1;
  // A path whose only internal spaces are directory names and whose final
  // token is the executable is one path, not a command line.
  const singlePathWithSpaces =
    !bareProgram && !hasFlagTail && !interpreterTail && !executableWithFollowing;
  if (singlePathWithSpaces) return null;
  const suspicious =
    bareProgram || hasFlagTail || interpreterTail || executableWithFollowing || !restLooksLikePath;
  if (!suspicious) return null;
  if (draft.target_type === "native_executable") {
    return t(language, "wizard.targetWhitespaceNative", {
      program: parts[0],
      rest: rest.join(" "),
    });
  }
  return t(language, "wizard.targetWhitespaceScript");
}

/**
 * Literal preview using the same normalized draft and expansion rules as the
 * core executor: the executable is always one element, `{{args}}` expands user
 * arguments in place, `{{{{args}}}}` is a literal `{{args}}`, and user
 * arguments are appended when `pass_args` is true and no placeholder exists.
 *
 * `change_directory` never runs the executable; it changes directory, so the
 * preview is `cd` plus the effective directory. An empty target has no argv.
 */
export function aliasArgvPreview(
  draft: AliasDto,
  userArgsLabel = "<user args>",
): string[] {
  const normalized = finalizeAliasDraft(draft);
  if (!normalized.executable.trim()) return [];
  if (normalized.target_type === "change_directory") {
    return [
      "cd",
      (normalized.working_directory ?? normalized.executable).trim(),
    ];
  }
  const argv = [normalized.executable];
  for (const argument of normalized.fixed_args) {
    if (argument === "{{args}}") argv.push(userArgsLabel);
    else if (argument === "{{{{args}}}}") argv.push("{{args}}");
    else argv.push(argument);
  }
  if (normalized.pass_args && !normalized.fixed_args.includes("{{args}}")) {
    argv.push(userArgsLabel);
  }
  return argv;
}

export type DoctorAction = "sync" | "install_loader";

const DOCTOR_SYNC_CODES: ReadonlySet<string> = new Set([
  "generated_missing",
  "generated_unreadable",
  "generated_modified",
  "render_failed",
  "stale",
  "sync_failed",
]);

/** Which actionable button (if any) a Doctor finding offers. */
export function doctorActionFor(finding: DoctorFinding): DoctorAction | null {
  if (finding.code === "loader_missing") {
    return finding.shell ? "install_loader" : null;
  }
  if (DOCTOR_SYNC_CODES.has(finding.code)) return "sync";
  return null;
}

export function doctorActionLabel(action: DoctorAction, language: Language = DEFAULT_LANGUAGE): string {
  return action === "sync"
    ? t(language, "doctor.actionSync")
    : t(language, "doctor.actionInstallLoader");
}

/** Argument envelope for the no-argument `sync_aliases` command. */
export function syncAliasesArgs(): Record<string, never> {
  return {};
}

/** Argument envelope for `shell_install`. */
export function shellInstallArgs(shell: string): { shell: string } {
  return { shell };
}

export interface SyncShellResult {
  shell: string;
  status: string;
  error: string | null;
  error_code: string | null;
  generated_path: string;
  reload_command: string;
  loader_installed: boolean;
  loader_error_code: string | null;
}

export interface SyncRun {
  revision: number;
  failed: boolean;
  results: SyncShellResult[];
}

/** Defensive adapter for the `sync_aliases` response. */
export function normalizeSyncRun(value: unknown): SyncRun {
  const source = isRecord(value) ? value : {};
  const results = Array.isArray(source.results)
    ? source.results.filter(isRecord).map((entry) => ({
        shell: normalizeShellValue(entry.shell),
        status: typeof entry.status === "string" ? entry.status : "unknown",
        error: textOrNull(entry.error),
        error_code: textOrNull(entry.error_code),
        generated_path: typeof entry.generated_path === "string" ? entry.generated_path : "",
        reload_command: typeof entry.reload_command === "string" ? entry.reload_command : "",
        loader_installed: entry.loader_installed === true,
        loader_error_code: textOrNull(entry.loader_error_code),
      }))
    : [];
  return {
    revision: typeof source.revision === "number" && Number.isFinite(source.revision) ? source.revision : 0,
    failed: source.failed === true || results.some((result) => result.status === "failed"),
    results,
  };
}

// ── Shell integration (R2.0 first-run, settings, preflight, auto-sync) ──

export interface ShellStatus {
  shell: string;
  detected: boolean;
  executable: string | null;
  /** manual | path | known_path | wsl | not_found */
  source: string;
  version: string | null;
  wsl: boolean;
  enabled: boolean;
  /** installed | missing | unavailable | error */
  loader_status: string;
  loader_target: string | null;
  loader_error: string | null;
  loader_error_code: string | null;
  /** enable | install_loader | needs_path | wsl_manual */
  action: string;
}

export function normalizeShellStatus(value: unknown): ShellStatus | null {
  if (!isRecord(value) || typeof value.shell !== "string" || !value.shell) return null;
  return {
    shell: normalizeShellValue(value.shell),
    detected: value.detected === true,
    executable: textOrNull(value.executable),
    source: typeof value.source === "string" ? value.source : "not_found",
    version: textOrNull(value.version),
    wsl: value.wsl === true,
    enabled: value.enabled === true,
    loader_status: typeof value.loader_status === "string" ? value.loader_status : "missing",
    loader_target: textOrNull(value.loader_target),
    loader_error: textOrNull(value.loader_error),
    loader_error_code: textOrNull(value.loader_error_code),
    action: typeof value.action === "string" ? value.action : "needs_path",
  };
}

/** Normalize a shell list into the canonical four-shell order. */
export function normalizeShellStatuses(value: unknown): ShellStatus[] {
  if (!Array.isArray(value)) return [];
  const statuses = value
    .map(normalizeShellStatus)
    .filter((status): status is ShellStatus => status !== null);
  return [...SHELLS]
    .map((shell) => statuses.find((status) => status.shell === shell))
    .filter((status): status is ShellStatus => status !== undefined);
}

export interface ShellStartupState {
  firstRun: boolean;
  autoSync: boolean;
  shells: ShellStatus[];
  invalidEnabled: string[];
  newlyDetected: string[];
}

/** Derive the startup state defensively; missing flags fall back to the shell rows. */
export function normalizeShellStartupState(value: unknown): ShellStartupState {
  const source = isRecord(value) ? value : {};
  const shells = normalizeShellStatuses(source.shells);
  const listed = (input: unknown): string[] => toStringList(input).map(normalizeShellValue).filter(Boolean);
  const invalidEnabled = Array.isArray(source.invalid_enabled)
    ? listed(source.invalid_enabled)
    : shells
        .filter((status) => status.enabled && (!status.detected || status.loader_status !== "installed"))
        .map((status) => status.shell);
  const newlyDetected = Array.isArray(source.newly_detected)
    ? listed(source.newly_detected)
    : shells.filter((status) => status.detected && !status.enabled && !status.wsl).map((status) => status.shell);
  return {
    firstRun: source.first_run === true,
    autoSync: source.auto_sync !== false,
    shells,
    invalidEnabled,
    newlyDetected,
  };
}

/** Footer status derived from the same shared startup probe as the banners. */
export type FooterShellHealth =
  | { state: "ready" }
  | { state: "not-configured" }
  | { state: "issues"; count: number };

export function footerShellHealth(shellState: ShellStartupState | null): FooterShellHealth | null {
  if (!shellState) return null;
  if (shellState.firstRun) return { state: "not-configured" };
  if (shellState.invalidEnabled.length > 0) return { state: "issues", count: shellState.invalidEnabled.length };
  if (shellState.shells.length > 0 && shellState.shells.every((status) => !status.enabled)) {
    return { state: "not-configured" };
  }
  return { state: "ready" };
}

export function footerShellHealthLabel(health: FooterShellHealth, language: Language = DEFAULT_LANGUAGE): string {
  if (health.state === "ready") return t(language, "status.footerReady");
  if (health.state === "not-configured") return t(language, "status.footerNotConfigured");
  return t(language, health.count === 1 ? "status.footerIssueOne" : "status.footerIssueMany", { count: health.count });
}

export type ShellOptionState = "enabled" | "loader-invalid" | "disabled" | "not-installed" | "wsl";

/** User-facing state of one shell option in the wizard/settings list. */
export function shellOptionState(status: ShellStatus): ShellOptionState {
  if (status.wsl) return "wsl";
  if (!status.detected) return "not-installed";
  if (status.enabled) {
    return status.loader_status === "installed" ? "enabled" : "loader-invalid";
  }
  return "disabled";
}

export interface ShellPathOverride {
  executable?: string;
  profile?: string;
  /** Explicitly remove the stored executable override (use detection). */
  clearExecutable?: boolean;
  /** Explicitly remove the stored profile override (use platform default). */
  clearProfile?: boolean;
}

/**
 * Default wizard selection: shells the user already enabled or that already
 * have a valid loader. Merely detecting a shell never checks or enables it.
 */
export function defaultWizardSelection(shells: ShellStatus[]): string[] {
  return shells
    .filter((status) => !status.wsl && (status.enabled || status.loader_status === "installed"))
    .map((status) => status.shell);
}

export interface WizardReadiness {
  ready: boolean;
  /** Selected WSL rows cannot be set up from Windows. */
  blocked: string[];
  /** Selected rows that still need a manual executable/profile path. */
  needsPath: string[];
}

/**
 * A first-run preview/apply is only allowed when every selected shell either
 * has a detected executable and a resolvable profile, or the user supplied a
 * path override. WSL rows block the action instead of writing a Windows
 * profile for a Linux home.
 */
export function wizardReadiness(
  shells: ShellStatus[],
  selected: string[],
  overrides: Record<string, ShellPathOverride> = {},
): WizardReadiness {
  const blocked: string[] = [];
  const needsPath: string[] = [];
  for (const shell of selected) {
    const status = shells.find((entry) => entry.shell === shell);
    if (!status) continue;
    const override = overrides[shell] ?? {};
    const executable = Boolean(override.executable?.trim()) || status.detected;
    const profile = Boolean(override.profile?.trim()) || Boolean(status.loader_target);
    // A WSL row is only usable when the user supplies a native executable; a
    // bare WSL launcher must be integrated inside the distribution instead.
    if (status.wsl && !override.executable?.trim()) {
      blocked.push(shell);
      continue;
    }
    if (!executable || !profile) needsPath.push(shell);
  }
  return {
    ready: selected.length > 0 && blocked.length === 0 && needsPath.length === 0,
    blocked,
    needsPath,
  };
}

export interface ShellSetupPlan {
  shell: string;
  detected: boolean;
  executable: string | null;
  source: string;
  version: string | null;
  wsl: boolean;
  enabled: boolean;
  action: string;
  loaderStatus: string;
  loaderTarget: string | null;
  loaderError: string | null;
  previewTarget: string | null;
  loaderBlock: string | null;
  defaultProfile: string | null;
}

export function normalizeShellSetupPlan(value: unknown): ShellSetupPlan {
  const source = isRecord(value) ? value : {};
  return {
    shell: normalizeShellValue(source.shell),
    detected: source.detected === true,
    executable: textOrNull(source.executable),
    source: typeof source.source === "string" ? source.source : "not_found",
    version: textOrNull(source.version),
    wsl: source.wsl === true,
    enabled: source.enabled === true,
    action: typeof source.action === "string" ? source.action : "needs_path",
    loaderStatus: typeof source.loader_status === "string" ? source.loader_status : "missing",
    loaderTarget: textOrNull(source.loader_target),
    loaderError: textOrNull(source.loader_error),
    previewTarget: textOrNull(source.preview_target),
    loaderBlock: textOrNull(source.loader_block),
    defaultProfile: textOrNull(source.default_profile),
  };
}

export interface ShellSetupOutcome {
  shell: string;
  enabled: boolean;
  executable: string | null;
  loaderTarget: string | null;
  loaderChanged: boolean;
  loaderInstalled: boolean;
  loaderError: string | null;
  loaderErrorCode: string | null;
  sync: SyncRun | null;
  syncError: string | null;
  warnings: string[];
  reloadCommand: string | null;
}

export function normalizeShellSetupOutcome(value: unknown): ShellSetupOutcome {
  const source = isRecord(value) ? value : {};
  return {
    shell: normalizeShellValue(source.shell),
    enabled: source.enabled === true,
    executable: textOrNull(source.executable),
    loaderTarget: textOrNull(source.loader_target),
    loaderChanged: source.loader_changed === true,
    loaderInstalled: source.loader_installed === true,
    loaderError: textOrNull(source.loader_error),
    loaderErrorCode: textOrNull(source.loader_error_code),
    sync: source.sync ? normalizeSyncRun(source.sync) : null,
    syncError: textOrNull(source.sync_error),
    warnings: toStringList(source.warnings),
    reloadCommand: textOrNull(source.reload_command),
  };
}

export function setupOutcomeFailed(outcome: ShellSetupOutcome): boolean {
  return Boolean(outcome.loaderError || outcome.syncError || outcome.sync?.failed);
}

/** Argument envelope for `shell_setup_plan`/`shell_setup_apply`. */
export function shellSetupArgs(
  shell: string,
  override: ShellPathOverride = {},
): { shell: string; executable?: string; profile?: string } {
  const args: { shell: string; executable?: string; profile?: string } = { shell };
  // Clear actions are carried only over the IPC boundary; the visible field
  // never shows the sentinel.
  const executable = override.clearExecutable ? CLEAR_OVERRIDE : override.executable?.trim();
  const profile = override.clearProfile ? CLEAR_OVERRIDE : override.profile?.trim();
  if (executable) args.executable = executable;
  if (profile) args.profile = profile;
  return args;
}

export function shellEnableArgs(shells: string[]): { shells: string[] } {
  return { shells: normalizeShells(shells) };
}

/** Argument envelope for the per-shell toggle command (re-reads shared config). */
export function shellSetShellEnabledArgs(shell: string, enabled: boolean): { shell: string; enabled: boolean } {
  return { shell, enabled };
}

/** Persist that the user dismissed the enable prompt for these shells. */
export function shellDismissDetectedArgs(shells: string[]): { shells: string[] } {
  return { shells: normalizeShells(shells) };
}

/**
 * Sentinel understood by core `shell_setup`: remove the stored executable or
 * profile override and fall back to detection/platform defaults.
 */
export const CLEAR_OVERRIDE = "__aliasmgr_default__";

/** Stable prefix parsing for setup rejections (`code: message`). */
export function setupErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const text = typeof reason === "string" ? reason : String(reason);
  const separator = text.indexOf(":");
  const code = separator >= 0 ? text.slice(0, separator) : text;
  const detail = separator >= 0 ? text.slice(separator + 1).trim() : "";
  switch (code) {
    case "setup_not_ready": return t(language, "shellSetup.errorNotReady");
    case "setup_unsupported": return t(language, "shellSetup.errorUnsupported");
    case "setup_config": return t(language, "shellSetup.errorConfig");
    case "setup_unsafe": return loaderErrorMessage("loader_unsafe", language);
    case "setup_permission": return t(language, "shellSetup.errorPermission");
    case "setup_missing": return t(language, "shellSetup.errorMissing");
    case "setup_executable_missing": return t(language, "shellSetup.errorExecutableMissing", { path: detail });
    case "setup_profile_missing": return t(language, "shellSetup.errorProfileMissing", { path: detail });
    case "setup_io": return t(language, "shellSetup.errorIo");
    default: return text || t(language, "shellSetup.errorFailed");
  }
}

export interface AliasShellProblem {
  shell: string;
  /** shell_disabled | loader_missing | loader_* */
  code: string;
  message: string;
  loaderTarget: string | null;
}

export interface AliasPreflight {
  ok: boolean;
  problems: AliasShellProblem[];
}

export function normalizeAliasPreflight(value: unknown): AliasPreflight {
  const source = isRecord(value) ? value : {};
  const problems = Array.isArray(source.problems)
    ? source.problems.filter(isRecord).map((entry) => ({
        shell: normalizeShellValue(entry.shell),
        code: typeof entry.code === "string" ? entry.code : "unknown",
        message: typeof entry.message === "string" ? entry.message : "",
        loaderTarget: textOrNull(entry.loader_target),
      }))
    : [];
  return {
    ok: source.ok === true && problems.length === 0,
    problems,
  };
}

/** Localized explanation for one preflight problem; unknown codes stay raw. */
export function preflightProblemText(problem: AliasShellProblem, language: Language = DEFAULT_LANGUAGE): string {
  const label = shellLabel(problem.shell, language);
  switch (problem.code) {
    case "shell_disabled": return t(language, "preflight.shellDisabled", { shell: label });
    case "loader_missing": return t(language, "preflight.loaderMissing", { shell: label });
    default:
      if (problem.code.startsWith("loader_")) {
        return t(language, "preflight.loaderInvalid", {
          shell: label,
          reason: loaderErrorMessage(problem.code, language),
        });
      }
      return problem.message || t(language, "preflight.unknown", { shell: label });
  }
}

/** Shells selected by the draft that are not enabled in shell integration. */
export function preflightDisabledShells(preflight: AliasPreflight): string[] {
  if (preflight.ok) return [];
  const shells = preflight.problems
    .filter((problem) => problem.code === "shell_disabled")
    .map((problem) => problem.shell);
  return Array.from(new Set(shells));
}

export function preflightMessage(preflight: AliasPreflight, language: Language = DEFAULT_LANGUAGE): string {
  if (preflight.ok) return "";
  // Always name the specific shells that block the save (including the common
  // "all selected shells are disabled" case) so the user knows what to enable.
  return `${t(language, "preflight.blocked")} ${preflight.problems.map((problem) => preflightProblemText(problem, language)).join(" ")}`;
}

export interface AutoSync {
  attempted: boolean;
  skippedReason: string | null;
  run: SyncRun | null;
  error: string | null;
  errorCode: string | null;
}

export function normalizeAutoSync(value: unknown): AutoSync {
  const source = isRecord(value) ? value : {};
  return {
    attempted: source.attempted === true,
    skippedReason: textOrNull(source.skipped_reason),
    run: source.run ? normalizeSyncRun(source.run) : null,
    error: textOrNull(source.error),
    errorCode: textOrNull(source.error_code),
  };
}

export interface AutoSyncNotice {
  tone: "ok" | "warning" | "none";
  text: string;
  /** Reload commands for the current session; new terminals use the loader. */
  reloadCommands: string[];
}

export type AutoSyncOperation = "save" | "delete" | "toggle" | "import";

function autoSyncKey(operation: AutoSyncOperation, base: "success" | "partial" | "error"): TranslationKey {
  if (operation === "save") return `autoSync.${base}` as TranslationKey;
  return `autoSync.${base}.${operation}` as TranslationKey;
}

/** Render an auto-sync result; failures are never hidden behind a success. */
export function autoSyncNotice(
  autoSync: AutoSync,
  language: Language = DEFAULT_LANGUAGE,
  operation: AutoSyncOperation = "save",
): AutoSyncNotice {
  if (!autoSync.attempted) {
    return { tone: "none", text: "", reloadCommands: [] };
  }
  const run = autoSync.run;
  // Only shells whose generated file was written and whose loader is actually
  // installed get a reload command; a shell with no loadable profile would
  // only produce a command that cannot work.
  const reloadCommands = run
    ? run.results
        .filter((result) => result.status !== "failed" && result.loader_installed && result.reload_command)
        .map((result) => `${shellLabel(result.shell, language)}: ${result.reload_command}`)
    : [];
  if (autoSync.error) {
    return {
      tone: "warning",
      text: t(language, autoSyncKey(operation, "error"), { error: autoSync.error }),
      reloadCommands,
    };
  }
  if (!run) return { tone: "none", text: "", reloadCommands: [] };
  // A generated file without a loader block will not load in a new terminal.
  // This applies to delete/import results too, so it is never hidden behind
  // an otherwise successful sync.
  const loaderWarnings = run.results
    .filter((result) => result.status !== "failed" && !result.loader_installed)
    .map((result) => (
      `${shellLabel(result.shell, language)}: ${loaderErrorMessage(result.loader_error_code ?? "loader_missing", language)}`
    ));
  if (run.failed) {
    const failures = run.results
      .filter((result) => result.status === "failed")
      .map((result) => `${shellLabel(result.shell, language)}: ${syncFailureMessage(result.error_code, language, result.error)}`);
    const text = t(language, autoSyncKey(operation, "partial"), { failures: failures.join("; ") });
    return {
      tone: "warning",
      text: loaderWarnings.length > 0
        ? `${text} ${t(language, "autoSync.loaderMissing", { shells: loaderWarnings.join("; ") })}`
        : text,
      reloadCommands,
    };
  }
  if (run.results.length === 0) return { tone: "none", text: "", reloadCommands: [] };
  if (loaderWarnings.length > 0) {
    return {
      tone: "warning",
      text: t(language, "autoSync.notLoaded", {
        synced: shellCountLabel(run.results.length, language),
        revision: run.revision,
        shells: loaderWarnings.join("; "),
      }),
      reloadCommands,
    };
  }
  return {
    tone: "ok",
    text: t(language, autoSyncKey(operation, "success"), {
      shells: shellCountLabel(run.results.length, language),
      revision: run.revision,
    }),
    reloadCommands,
  };
}

/**
 * Whether an auto-sync notice should survive a background re-read (page
 * switch, focus, import/uninstall invalidation). Success notices describe the
 * last GUI action and go stale; warnings (partial sync, missing loader, sync
 * error) still need user attention, so they stay until acknowledged or
 * replaced by a new action.
 */
export function retainAutoSyncNoticeOnExternalRefresh(
  previous: AutoSync | null,
  language: Language = DEFAULT_LANGUAGE,
): AutoSync | null {
  return previous && autoSyncNotice(previous, language).tone === "warning" ? previous : null;
}

/**
 * Short toast wording for a successful auto-sync: no revision number and no
 * technical detail; falls back to a plain Saved/Deleted/Updated/Imported.
 */
export function autoSyncToastText(
  autoSync: AutoSync,
  operation: AutoSyncOperation,
  language: Language = DEFAULT_LANGUAGE,
): string {
  const count = autoSync.attempted && autoSync.run ? autoSync.run.results.length : 0;
  if (count > 0) return t(language, `toast.sync.${operation}` as TranslationKey, { shells: shellCountLabel(count, language) });
  const fallback: Record<AutoSyncOperation, TranslationKey> = {
    save: "toast.saved",
    delete: "toast.deleted",
    toggle: "toast.updated",
    import: "toast.imported",
  };
  return t(language, fallback[operation]);
}

export function shellOptionStateLabel(state: ShellOptionState, language: Language = DEFAULT_LANGUAGE): string {
  switch (state) {
    case "enabled": return t(language, "shellSetup.status.enabled");
    case "loader-invalid": return t(language, "shellSetup.status.loaderInvalid");
    case "disabled": return t(language, "shellSetup.status.disabled");
    case "not-installed": return t(language, "shellSetup.status.notInstalled");
    case "wsl": return t(language, "shellSetup.status.wsl");
    default: return state;
  }
}

/** Localized loader-state text; unknown values stay raw. */
export function shellLoaderLabel(status: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (status) {
    case "installed": return t(language, "shellSetup.loader.installed");
    case "missing": return t(language, "shellSetup.loader.missing");
    case "unavailable": return t(language, "shellSetup.loader.unavailable");
    case "error": return t(language, "shellSetup.loader.error");
    default: return status;
  }
}

/** Localized detection-source text; unknown values stay raw. */
export function shellSourceLabel(source: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (source) {
    case "manual": return t(language, "shellSetup.source.manual");
    case "path": return t(language, "shellSetup.source.path");
    case "known_path": return t(language, "shellSetup.source.knownPath");
    case "wsl": return t(language, "shellSetup.source.wsl");
    case "not_found": return t(language, "shellSetup.source.notFound");
    default: return source;
  }
}

/** True when a setup outcome synced at least one shell (or sync was skipped). */
export function setupOutcomeHasSyncResults(outcome: ShellSetupOutcome): boolean {
  return outcome.sync ? outcome.sync.results.length > 0 : true;
}

/**
 * Reload command is only meaningful after a generated file was actually
 * synced. A first-run setup with no aliases syncs 0 shells and no generated
 * file exists yet (F2-06).
 */
export function setupOutcomeShowsReload(outcome: ShellSetupOutcome): boolean {
  return Boolean(outcome.reloadCommand) && !setupOutcomeFailed(outcome) && setupOutcomeHasSyncResults(outcome);
}

/** Per-step lines for a confirmed setup outcome (used by both setup UIs). */
export function shellSetupOutcomeLines(
  outcome: ShellSetupOutcome,
  language: Language = DEFAULT_LANGUAGE,
): string[] {
  const label = shellLabel(outcome.shell, language);
  const lines = [
    `${t(language, "shellSetup.resultConfig")}: ${t(language, "shellSetup.resultConfigSaved", { shell: label })}`,
  ];
  if (outcome.loaderError) {
    lines.push(
      `${t(language, "shellSetup.resultLoader")}: ${t(language, "shellSetup.loaderNotInstalled")} ${loaderErrorMessage(outcome.loaderErrorCode, language)}`,
    );
  } else if (outcome.loaderChanged) {
    lines.push(
      `${t(language, "shellSetup.resultLoader")}: ${t(language, "shellSetup.resultLoaderInstalled", { target: outcome.loaderTarget ?? "" })}`,
    );
  } else {
    lines.push(
      `${t(language, "shellSetup.resultLoader")}: ${t(language, "shellSetup.resultLoaderUnchanged", { target: outcome.loaderTarget ?? "" })}`,
    );
  }
  if (outcome.syncError) {
    lines.push(
      `${t(language, "shellSetup.resultSync")}: ${t(language, "shellSetup.resultSyncError", { error: outcome.syncError })}`,
    );
  } else if (outcome.sync) {
    const failures = outcome.sync.results
      .filter((result) => result.status === "failed")
      .map((result) => syncFailureMessage(result.error_code, language));
    lines.push(
      `${t(language, "shellSetup.resultSync")}: ${
        failures.length > 0
          ? t(language, "shellSetup.resultSyncFailed", { error: failures.join("; ") })
          : outcome.sync.results.length === 0
            ? t(language, "shellSetup.resultSyncNone")
            : t(language, "shellSetup.resultSyncOk", { shells: shellCountLabel(outcome.sync.results.length, language) })
      }`,
    );
  }
  if (setupOutcomeShowsReload(outcome)) {
    lines.push(
      `${t(language, "shellSetup.resultReload")}: ${t(language, "shellSetup.reloadHint", { command: outcome.reloadCommand ?? "" })}`,
    );
  }
  return lines;
}

// ── Per-shell loader actions (R2.2 install/repair/remove with impact preview) ──

export type LoaderAction = "install_repair" | "uninstall";

export interface LoaderActionBlocker {
  /** wsl_manual | loader_unavailable | loader_unsafe | loader_unreadable | loader_permission | loader_io | loader_config */
  code: string;
  detail: string;
}

export interface LoaderActionPlan {
  shell: string;
  action: LoaderAction;
  target: string | null;
  /** missing | valid | stale | other_config_root | unreadable | unsafe | unavailable | error */
  current: string;
  sharedWith: string[];
  enabled: boolean;
  detected: boolean;
  wsl: boolean;
  block: string | null;
  currentBlock: string | null;
  /** none | write | replace | remove */
  blockChange: string;
  /** true enables, false disables, null leaves intent unchanged */
  enabledChange: boolean | null;
  backupDir: string | null;
  backupKeep: number;
  backupWillCreate: boolean;
  blocked: LoaderActionBlocker | null;
}

export function normalizeLoaderActionPlan(value: unknown): LoaderActionPlan {
  const source = isRecord(value) ? value : {};
  const rawBlocked = isRecord(source.blocked) ? source.blocked : null;
  return {
    shell: normalizeShellValue(source.shell),
    action: source.action === "uninstall" ? "uninstall" : "install_repair",
    target: textOrNull(source.target),
    current: typeof source.current === "string" && source.current ? source.current : "missing",
    sharedWith: toStringList(source.shared_with).map(normalizeShellValue).filter(Boolean),
    enabled: source.enabled === true,
    detected: source.detected === true,
    wsl: source.wsl === true,
    block: textOrNull(source.block),
    currentBlock: textOrNull(source.current_block),
    blockChange: typeof source.block_change === "string" ? source.block_change : "none",
    enabledChange: typeof source.enabled_change === "boolean" ? source.enabled_change : null,
    backupDir: textOrNull(source.backup_dir),
    backupKeep: typeof source.backup_keep === "number" && Number.isFinite(source.backup_keep) && source.backup_keep >= 0
      ? Math.floor(source.backup_keep)
      : 0,
    backupWillCreate: source.backup_will_create === true,
    blocked: rawBlocked
      ? {
          code: typeof rawBlocked.code === "string" && rawBlocked.code ? rawBlocked.code : "loader_failed",
          detail: typeof rawBlocked.detail === "string" ? rawBlocked.detail : "",
        }
      : null,
  };
}

export interface LoaderActionOutcome {
  shell: string;
  action: LoaderAction;
  target: string;
  loaderChanged: boolean;
  /** none | write | replace | remove */
  blockChange: string;
  loaderInstalled: boolean;
  enabled: boolean;
  enabledChanged: boolean;
  backupCreated: boolean;
  backupDir: string | null;
}

export function normalizeLoaderActionOutcome(value: unknown): LoaderActionOutcome {
  const source = isRecord(value) ? value : {};
  return {
    shell: normalizeShellValue(source.shell),
    action: source.action === "uninstall" ? "uninstall" : "install_repair",
    target: typeof source.target === "string" ? source.target : "",
    loaderChanged: source.loader_changed === true,
    blockChange: typeof source.block_change === "string" ? source.block_change : "none",
    loaderInstalled: source.loader_installed === true,
    enabled: source.enabled === true,
    enabledChanged: source.enabled_changed === true,
    backupCreated: source.backup_created === true,
    backupDir: textOrNull(source.backup_dir),
  };
}

/** Argument envelope for `shell_loader_plan`/`shell_loader_apply`. */
export function shellLoaderActionArgs(
  shell: string,
  action: LoaderAction,
): { shell: string; action: LoaderAction } {
  return { shell: normalizeShellValue(shell), action: action === "uninstall" ? "uninstall" : "install_repair" };
}

export function loaderActionLabel(action: string, language: Language = DEFAULT_LANGUAGE): string {
  return action === "uninstall"
    ? t(language, "shellSetup.loaderAction.titleRemove")
    : t(language, "shellSetup.loaderAction.titleInstall");
}

/** Localized current-loader state for the impact dialog. */
export function loaderBlockStateLabel(state: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (state) {
    case "missing": return t(language, "shellSetup.loaderAction.state.missing");
    case "valid": return t(language, "shellSetup.loaderAction.state.valid");
    case "stale": return t(language, "shellSetup.loaderAction.state.stale");
    case "other_config_root": return t(language, "shellSetup.loaderAction.state.otherConfigRoot");
    case "unreadable": return t(language, "shellSetup.loaderAction.state.unreadable");
    case "unsafe": return t(language, "shellSetup.loaderAction.state.unsafe");
    case "unavailable": return t(language, "shellSetup.loaderAction.state.unavailable");
    case "error": return t(language, "shellSetup.loaderAction.state.error");
    default: return state;
  }
}

/** Localized description of what changes in the profile. */
export function loaderBlockChangeLabel(change: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (change) {
    case "write": return t(language, "shellSetup.loaderAction.change.write");
    case "replace": return t(language, "shellSetup.loaderAction.change.replace");
    case "remove": return t(language, "shellSetup.loaderAction.change.remove");
    case "none": return t(language, "shellSetup.loaderAction.change.none");
    default: return change;
  }
}

/** Localized enabled-intent change line. */
export function loaderEnabledIntentLabel(
  plan: Pick<LoaderActionPlan, "shell" | "enabledChange">,
  language: Language = DEFAULT_LANGUAGE,
): string {
  if (plan.enabledChange === true) {
    return t(language, "shellSetup.loaderAction.willEnable", { shell: shellLabel(plan.shell, language) });
  }
  if (plan.enabledChange === false) {
    return t(language, "shellSetup.loaderAction.willDisable", { shell: shellLabel(plan.shell, language) });
  }
  return t(language, "shellSetup.loaderAction.enabledUnchanged");
}

export function loaderSharedCaveat(plan: LoaderActionPlan, language: Language = DEFAULT_LANGUAGE): string | null {
  if (plan.sharedWith.length === 0) return null;
  return t(language, "shellSetup.loaderAction.shared", {
    shells: plan.sharedWith.map((shell) => shellLabel(shell, language)).join(", "),
  });
}

export function loaderBackupNotice(plan: LoaderActionPlan, language: Language = DEFAULT_LANGUAGE): string {
  if (!plan.backupWillCreate) return t(language, "shellSetup.loaderAction.backupNone");
  return t(language, "shellSetup.loaderAction.backupCreate", {
    dir: plan.backupDir ?? "",
    keep: plan.backupKeep,
  });
}

/** Localized refusal text for a blocked loader action plan (null when applicable). */
export function loaderBlockedText(plan: LoaderActionPlan, language: Language = DEFAULT_LANGUAGE): string | null {
  if (!plan.blocked) return null;
  const reason = plan.blocked.detail.trim();
  switch (plan.blocked.code) {
    case "wsl_manual": return t(language, "shellSetup.loaderAction.blockedWsl");
    case "loader_unavailable": return t(language, "shellSetup.loaderAction.blockedUnavailable");
    case "loader_unsafe": return t(language, "shellSetup.loaderAction.blockedUnsafe");
    case "loader_unreadable":
    case "loader_permission":
    case "loader_io":
      return t(language, "shellSetup.loaderAction.blockedUnreadable", {
        reason: reason || loaderErrorMessage(plan.blocked.code, language),
      });
    case "loader_config":
      return t(language, "shellSetup.loaderAction.blockedConfig", { reason });
    default:
      return t(language, "shellSetup.loaderAction.blockedGeneric", {
        reason: loaderErrorMessage(plan.blocked.code, language),
      });
  }
}

/** Localized result lines for a confirmed loader action. */
export function loaderActionOutcomeLines(
  outcome: LoaderActionOutcome,
  language: Language = DEFAULT_LANGUAGE,
): string[] {
  const label = shellLabel(outcome.shell, language);
  const lines: string[] = [];
  switch (outcome.blockChange) {
    case "write":
      lines.push(t(language, "shellSetup.loaderAction.result.loaderWritten", { target: outcome.target }));
      break;
    case "replace":
      lines.push(t(language, "shellSetup.loaderAction.result.loaderReplaced", { target: outcome.target }));
      break;
    case "remove":
      lines.push(t(language, "shellSetup.loaderAction.result.loaderRemoved", { target: outcome.target }));
      break;
    default:
      lines.push(t(language, "shellSetup.loaderAction.result.loaderUnchanged", { target: outcome.target }));
      break;
  }
  if (outcome.enabledChanged) {
    lines.push(outcome.enabled
      ? t(language, "shellSetup.loaderAction.result.enabled", { shell: label })
      : t(language, "shellSetup.loaderAction.result.disabled", { shell: label }));
  } else {
    lines.push(t(language, "shellSetup.loaderAction.result.intentUnchanged"));
  }
  if (outcome.backupCreated && outcome.backupDir) {
    lines.push(t(language, "shellSetup.loaderAction.result.backup", { dir: outcome.backupDir }));
  }
  return lines;
}

/** Localized error text for a loader action rejection (`loader_*` code). */
export function loaderActionErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const text = typeof reason === "string" ? reason : String(reason);
  if (text.startsWith("loader_")) return loaderErrorMessage(text, language);
  return text;
}

export interface SaveAliasOutcome {
  error: string | null;
  preflight: AliasPreflight | null;
}

export interface SaveAliasResult {
  saved: boolean;
  alias: AliasDto | null;
  preflight: AliasPreflight;
  autoSync: AutoSync;
}

export function normalizeSaveAliasResult(value: unknown): SaveAliasResult {
  const source = isRecord(value) ? value : {};
  return {
    saved: source.saved === true,
    alias: isRecord(source.alias) ? (source.alias as unknown as AliasDto) : null,
    preflight: normalizeAliasPreflight(source.preflight),
    autoSync: normalizeAutoSync(source.auto_sync),
  };
}

export interface DeleteAliasResult {
  deleted: boolean;
  autoSync: AutoSync;
}

export function normalizeDeleteAliasResult(value: unknown): DeleteAliasResult {
  const source = isRecord(value) ? value : {};
  return {
    deleted: source.deleted === true,
    autoSync: normalizeAutoSync(source.auto_sync),
  };
}

function isPowerShell(shell: string): boolean {
  const normalized = normalizeShellValue(shell).toLowerCase();
  return normalized === "powershell5" || normalized === "powershell7" || normalized === "power_shell5" || normalized === "power_shell7";
}

/** Heading for the reload command; makes dot-sourcing explicit for PowerShell. */
export function reloadCommandLabel(shell: string, language: Language = DEFAULT_LANGUAGE): string {
  return isPowerShell(shell)
    ? t(language, "generated.reloadTitlePowerShell")
    : t(language, "generated.reloadTitlePosix");
}

/** Full reload explanation including the shell-specific operator meaning. */
export function reloadCommandExplanation(shell: string, language: Language = DEFAULT_LANGUAGE): string {
  const base = t(language, "generated.reloadExplanation");
  const specific = isPowerShell(shell)
    ? t(language, "generated.reloadExplanationPowerShell")
    : t(language, "generated.reloadExplanationPosix");
  return `${base} ${specific}`;
}

/** Short hover text for reload affordances. */
export function reloadHover(language: Language = DEFAULT_LANGUAGE): string {
  return t(language, "generated.reloadHover");
}

/**
 * Map a backend generated-preview error code (`code:shell`) to localized,
 * actionable copy. Raw OS text ("os error 3") is never the primary message.
 */
export function generatedPreviewErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const text = typeof reason === "string" ? reason : String(reason);
  const separator = text.indexOf(":");
  const code = separator >= 0 ? text.slice(0, separator) : text;
  const shell = separator >= 0 ? text.slice(separator + 1) : "";
  const label = shell ? shellLabel(shell, language) : "";
  switch (code) {
    case "generated_missing":
      return t(language, "generated.missingFile", { shell: label });
    case "generated_unreadable":
      return t(language, "generated.unreadableFile", { shell: label });
    case "generated_permission":
      return t(language, "generated.permissionFile", { shell: label });
    case "generated_unsupported_shell":
      return t(language, "generated.unsupportedShell");
    case "generated_read_error":
      return t(language, "generated.readError", { shell: label });
    default:
      return text;
  }
}

/**
 * Localized message for a failure from the native `import_pick_file` command.
 * The backend prefixes are internal codes; only the localized copy is shown
 * (the file name is never echoed from these codes, so no path leaks).
 */
export function pickedImportErrorMessage(
  reason: unknown,
  language: Language = DEFAULT_LANGUAGE,
): string {
  const text = typeof reason === "string" ? reason : String(reason);
  const separator = text.indexOf(":");
  const code = separator >= 0 ? text.slice(0, separator) : text;
  const rest = separator >= 0 ? text.slice(separator + 1) : "";
  // Backend codes are `code:file_name` or `code:file_name: detail`. The name is
  // a basename only (never a path) and lets the error banner identify which
  // file could not be read, matching the parse-error state that keeps it.
  // Split the name from an optional ": detail" suffix. A Windows drive path
  // (C:\file.json) keeps its leading `X:` inside the name.
  let nameSeparator = rest.indexOf(":");
  if (nameSeparator === 1 && /^[A-Za-z]:[\\/]/.test(rest)) {
    const next = rest.indexOf(":", 2);
    nameSeparator = next;
  }
  const rawName = (nameSeparator >= 0 ? rest.slice(0, nameSeparator) : rest).trim();
  // Defense in depth: only the basename is ever echoed, even if a caller
  // passes a full path in the synthetic error string.
  const name = rawName.split(/[\\/]/).pop()?.trim() ?? "";
  switch (code) {
    case "import_invalid_file":
      return name ? t(language, "import.invalidFileNamed", { name }) : t(language, "import.invalidFile");
    case "import_too_large":
      return name ? t(language, "import.tooLargeNamed", { name }) : t(language, "import.tooLarge");
    case "import_unreadable":
      return name ? t(language, "import.unreadableNamed", { name }) : t(language, "import.unreadable");
    default:
      return text;
  }
}

/** Extract the missing target from a raw `target is missing: <path>` detail. */
export function syncMissingTarget(detail: string | null | undefined): string {
  const text = (detail ?? "").trim();
  const prefix = "target is missing:";
  return text.startsWith(prefix) ? text.slice(prefix.length).trim() : "";
}

/** Localized headline for a per-shell sync failure code. */
export function syncFailureMessage(
  code: string | null | undefined,
  language: Language = DEFAULT_LANGUAGE,
  detail?: string | null,
): string {
  switch (code) {
    case "sync_permission": return t(language, "sync.error.permission");
    case "sync_missing": return t(language, "sync.error.missing");
    case "sync_io": return t(language, "sync.error.io");
    case "sync_target_missing": {
      const target = syncMissingTarget(detail);
      return target
        ? t(language, "sync.error.targetMissingNamed", { target })
        : t(language, "sync.error.targetMissing");
    }
    case "sync_syntax": return t(language, "sync.error.syntax");
    case "sync_invalid_alias": return t(language, "sync.error.invalidAlias");
    case "sync_unsupported": return t(language, "sync.error.unsupported");
    case "sync_failed": return t(language, "sync.error.render");
    default: return t(language, "sync.error.failed");
  }
}

/** Whether a sync result card should offer its reload command and Copy button. */
export function showsSyncReloadCommand(result: SyncShellResult): boolean {
  return result.status !== "failed"
    && Boolean(result.reload_command)
    && result.loader_error_code !== "loader_unsupported";
}

/** Text for a setup outcome's loader error, localized when a code is known. */
export function setupOutcomeLoaderErrorText(
  outcome: ShellSetupOutcome,
  language: Language = DEFAULT_LANGUAGE,
): string | null {
  if (!outcome.loaderError) return null;
  if (outcome.loaderErrorCode) return loaderErrorMessage(outcome.loaderErrorCode, language);
  return localizeCoreErrorText(outcome.loaderError, language);
}

/** Map raw core error strings (older payloads without a code) to localized copy. */
export function localizeCoreErrorText(text: string, language: Language = DEFAULT_LANGUAGE): string {
  const normalized = text.trim().toLowerCase();
  if (normalized === "unsafe path" || normalized.includes("unpaired") || normalized.includes("marker")) {
    return loaderErrorMessage("loader_unsafe", language);
  }
  if (normalized === "shell is not installed" || normalized.includes("no loadable profile")) {
    return loaderErrorMessage("loader_unsupported", language);
  }
  if (normalized === "permission denied") return loaderErrorMessage("loader_permission", language);
  if (normalized === "configuration error") return loaderErrorMessage("loader_config", language);
  return text;
}

/** Localized message for a sync command rejection (`sync_*` code). */
export function syncErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const code = typeof reason === "string" ? reason : String(reason);
  switch (code) {
    case "sync_permission": return t(language, "sync.error.permission");
    case "sync_missing": return t(language, "sync.error.missing");
    case "sync_io": return t(language, "sync.error.io");
    case "sync_config": return t(language, "sync.error.config");
    case "sync_database": return t(language, "sync.error.database");
    case "sync_locked": return t(language, "sync.error.locked");
    case "sync_unsafe": return t(language, "sync.error.unsafe");
    case "sync_failed": return t(language, "sync.error.failed");
    default: return t(language, "sync.error.failed");
  }
}

/** Localized message for a loader install rejection (`loader_*` code). */
export function loaderErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const code = typeof reason === "string" ? reason : String(reason);
  switch (code) {
    case "loader_permission": return t(language, "loader.error.permission");
    case "loader_missing": return t(language, "loader.error.missing");
    case "loader_io": return t(language, "loader.error.io");
    case "loader_unreadable": return t(language, "loader.error.unreadable");
    case "loader_unsafe": return t(language, "loader.error.unsafe");
    case "loader_unsupported": return t(language, "loader.error.unsupported");
    case "loader_config": return t(language, "loader.error.config");
    case "loader_shared_path": return t(language, "loader.error.sharedPath");
    case "loader_unavailable": return t(language, "loader.error.unavailable");
    case "loader_not_ready": return t(language, "loader.error.notReady");
    default: return t(language, "loader.error.failed");
  }
}

/**
 * Uninstall failures may be loader-code failures or other backend errors.
 * Localize the loader codes, and keep a legacy formatted
 * `config_update_failed` rejection localized too; other messages stay visible.
 * Post-apply warnings normally arrive as structured issues (see
 * `normalizeUninstallConfirm`) and are rendered by `uninstallIssueText`.
 */
export function uninstallErrorMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): string {
  const text = typeof reason === "string" ? reason : String(reason);
  if (text.startsWith("loader_")) return loaderErrorMessage(text, language);
  const configFailure = "uninstall failed (config_update_failed):";
  if (text === "config_update_failed" || text.startsWith(configFailure)) {
    const detail = text.startsWith(configFailure) ? text.slice(configFailure.length).trim() : "";
    return t(language, "uninstall.issue.configUpdate", { detail });
  }
  return text;
}

/** Copy-paste command that points a new process at another config directory. */
export function configDirExampleCommand(platform: PathPlatform = detectPathPlatform()): string {
  return platform === "windows"
    ? 'setx ALIASMGR_CONFIG_DIR "D:\\alias-manager"'
    : 'export ALIASMGR_CONFIG_DIR="/home/user/.alias-manager"';
}

export function configDirPlatformLabel(platform: PathPlatform, language: Language = DEFAULT_LANGUAGE): string {
  return platform === "windows"
    ? t(language, "settings.configDirPlatformWindows")
    : t(language, "settings.configDirPlatformPosix");
}

/** Full config-directory explanation, also used as the field's hover text. */
export function configDirExplanation(language: Language = DEFAULT_LANGUAGE): string {
  return `${t(language, "settings.configDirHintBefore")} ALIASMGR_CONFIG_DIR=<path> ${t(language, "settings.configDirHintAfter")}`;
}

export function manualOnlyBoundary(language: Language = DEFAULT_LANGUAGE): string {
  return t(language, "doctor.manualBoundary");
}

const DEFAULT_BACKUP_KEEP = 10;
const DEFAULT_LOG_KEEP = 10;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function textOrNull(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

/** Strip JSON quoting from persisted shell values such as `"bash"`. */
export function normalizeShellValue(value: unknown): string {
  if (typeof value !== "string") return "";
  let trimmed = value.trim();
  if (trimmed.length >= 2 && trimmed.startsWith('"') && trimmed.endsWith('"')) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (typeof parsed === "string") return parsed.trim();
    } catch {
      // Fall through to a plain quote strip for malformed JSON strings.
    }
    trimmed = trimmed.slice(1, -1).trim();
  }
  return trimmed;
}

export function shellLabel(shell: string, language: Language = DEFAULT_LANGUAGE): string {
  const normalized = normalizeShellValue(shell);
  switch (normalized.toLowerCase()) {
    case "bash": return t(language, "shell.bash");
    case "zsh": return t(language, "shell.zsh");
    case "powershell5":
    case "power_shell5": return t(language, "shell.powershell5");
    case "powershell7":
    case "power_shell7": return t(language, "shell.powershell7");
    case "fish": return t(language, "shell.fish");
    case "posix_sh": return t(language, "shell.posixSh");
    default: return normalized || t(language, "shell.unknown");
  }
}

export function targetTypeLabel(value: string, language: Language = DEFAULT_LANGUAGE): string {
  if (value === "raw_shell_command") return t(language, "target.rawShellCommand");
  const option = TARGET_TYPES.find((entry) => entry.value === value);
  return option ? t(language, option.labelKey) : (value || t(language, "target.unknown"));
}

export function pathModeLabel(mode?: string | null, language: Language = DEFAULT_LANGUAGE): string {
  switch (mode) {
    case "absolute": return t(language, "path.absolute");
    case "relative_to_working_directory": return t(language, "path.relativeWorkingDirectory");
    case "relative_to_path": return t(language, "path.relativePath");
    case null:
    case undefined:
    case "": return t(language, "path.notRecorded");
    default: return mode;
  }
}

/** Localized labels for controlled path-origin values; unknown values stay raw. */
export function pathOriginLabel(origin?: string | null, language: Language = DEFAULT_LANGUAGE): string {
  switch (origin) {
    case "gui_file_picker": return t(language, "pathOrigin.guiFilePicker");
    case "cli_argument": return t(language, "pathOrigin.cliArgument");
    case "import": return t(language, "pathOrigin.import");
    case null:
    case undefined:
    case "": return t(language, "path.notRecorded");
    default: return origin;
  }
}

/** Localized labels for restriction modes; unknown values stay raw. */
export function restrictionModeLabel(mode?: string | null, language: Language = DEFAULT_LANGUAGE): string {
  switch (mode) {
    case "whitelist": return t(language, "restriction.mode.whitelist");
    case "blacklist": return t(language, "restriction.mode.blacklist");
    default: return mode || t(language, "common.none");
  }
}

/** Localized severity badge text; unknown severities fall back to the backend value. */
export function severityLabel(severity: string, language: Language = DEFAULT_LANGUAGE): string {
  const key = `severity.${severity}`;
  return hasTranslation(key) ? t(language, key) : severity;
}

/** Localized definition-kind text for override metadata; unknown kinds stay raw. */
export function definitionKindLabel(kind: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (kind) {
    case "function": return t(language, "override.kindFunction");
    case "alias": return t(language, "override.kindAlias");
    case "set_alias": return t(language, "override.kindSetAlias");
    default: return kind;
  }
}

/**
 * Render a backend `captured_at` UTC timestamp (`YYYY-MM-DD HH:MM:SS`) for
 * display in the user's local time zone and locale. Unparseable or empty
 * values fall back to the raw input so nothing is invented.
 */
export function formatCapturedAt(
  value: string | null | undefined,
  language: Language = DEFAULT_LANGUAGE,
  timeZone?: string,
): string {
  const raw = typeof value === "string" ? value.trim() : "";
  if (!raw) return raw;
  const match = /^(\d{4})-(\d{2})-(\d{2})[ T](\d{2}):(\d{2}):(\d{2})(?:\.\d+)?$/.exec(raw);
  if (!match) return raw;
  const [, year, month, day, hour, minute, second] = match;
  const timestamp = Date.UTC(
    Number(year), Number(month) - 1, Number(day),
    Number(hour), Number(minute), Number(second),
  );
  const date = new Date(timestamp);
  // Reject rolled-over calendar values (e.g. 2026-02-30, 25:00) instead of
  // silently formatting a different instant.
  if (
    !Number.isFinite(timestamp)
    || date.getUTCFullYear() !== Number(year)
    || date.getUTCMonth() + 1 !== Number(month)
    || date.getUTCDate() !== Number(day)
    || date.getUTCHours() !== Number(hour)
    || date.getUTCMinutes() !== Number(minute)
    || date.getUTCSeconds() !== Number(second)
  ) {
    return raw;
  }
  const options: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };
  if (timeZone) options.timeZone = timeZone;
  try {
    return new Intl.DateTimeFormat(language === "zh" ? "zh-CN" : "en", options).format(date);
  } catch {
    // An unknown time zone must not break the panel; keep the raw timestamp.
    return raw;
  }
}

export function toggleShell(shells: string[], shell: string): string[] {
  return shells.includes(shell) ? shells.filter((value) => value !== shell) : [...shells, shell];
}

export function normalizeShells(shells: string[]): string[] {
  return [...new Set(shells.map((value) => value.trim()).filter(Boolean))];
}

/** Trim only blank rows; keep each remaining row as one exact argument. */
export function normalizeFixedArgs(rows: string[]): string[] {
  return rows.filter((row) => row.trim().length > 0);
}

export interface EnvRow {
  key: string;
  value: string;
}

/**
 * Environment key fragments treated as secrets. Kept in sync with
 * `aliasmgr_core::transfer::is_sensitive_environment_key` (case-insensitive
 * substring match) so GUI details and previews never show what the CLI
 * masks or omits from exports.
 */
const SENSITIVE_ENVIRONMENT_PARTS = ["PASSWORD", "TOKEN", "SECRET", "API_KEY", "APIKEY"] as const;
export const SENSITIVE_ENVIRONMENT_MASK = "***";

export function isSensitiveEnvironmentKey(key: string): boolean {
  // Match the core's ASCII-only uppercase conversion exactly.
  const upper = key.replace(/[a-z]/g, (character) => character.toUpperCase());
  return SENSITIVE_ENVIRONMENT_PARTS.some((part) => upper.includes(part));
}

/** Value shown in read-only alias details; edit forms keep the real value. */
export function environmentDisplayValue(key: string, value: string): string {
  return isSensitiveEnvironmentKey(key) ? SENSITIVE_ENVIRONMENT_MASK : value;
}

export function environmentToRows(environment: Record<string, string>): EnvRow[] {
  return Object.entries(environment ?? {}).map(([key, value]) => ({ key, value: String(value) }));
}

export function rowsToEnvironment(rows: EnvRow[]): Record<string, string> {
  const result: Record<string, string> = {};
  for (const row of rows) {
    const key = row.key.trim();
    if (!key) continue;
    result[key] = row.value;
  }
  return result;
}

export function finalizeAliasDraft(draft: AliasDto): AliasDto {
  return {
    ...draft,
    tags: normalizeTags(draft.tags),
    shells: normalizeShells(draft.shells),
    fixed_args: normalizeFixedArgs(draft.fixed_args),
    restriction: normalizeRestriction(draft.restriction),
  };
}

/** Trim restriction paths and drop blanks; `null` means no restriction. */
export function normalizeRestriction(
  restriction: PathRestriction | null | undefined,
): PathRestriction | null {
  if (!restriction) return null;
  const paths = [...new Set(restriction.paths.map((path) => path.trim()).filter(Boolean))];
  return { mode: restriction.mode, paths };
}

/**
 * Fold a path typed into the wizard input but not yet confirmed with Enter or
 * the Add button into the draft, so saving or previewing never silently drops
 * it.
 */
export function foldRestrictionPath(draft: AliasDto, pending: string): AliasDto {
  const path = pending.trim();
  if (!path || !draft.restriction || draft.restriction.paths.includes(path)) {
    return draft;
  }
  return {
    ...draft,
    restriction: { ...draft.restriction, paths: [...draft.restriction.paths, path] },
  };
}

export type PathPlatform = "windows" | "posix";

/** Best-effort host platform detection for path-form validation. */
export function detectPathPlatform(): PathPlatform {
  const nav = (globalThis as {
    navigator?: { platform?: string; userAgent?: string };
  }).navigator;
  const value = `${nav?.platform ?? ""} ${nav?.userAgent ?? ""}`;
  return /win/i.test(value) ? "windows" : "posix";
}

/**
 * Absolute path check used by the wizard; existence is not required. The
 * platform argument mirrors Rust's `Path::is_absolute`, so a Windows host
 * rejects POSIX paths and vice versa.
 */
export function isAbsolutePath(
  value: string,
  platform: PathPlatform = detectPathPlatform(),
): boolean {
  if (platform === "windows") {
    return /^[A-Za-z]:[\\/]/.test(value) || value.startsWith("\\\\");
  }
  return value.startsWith("/");
}

export function validateAliasDraft(
  draft: AliasDto,
  language: Language = DEFAULT_LANGUAGE,
  options: { allowRelativePaths?: boolean; platform?: PathPlatform } = {},
): string[] {
  return aliasDraftIssues(draft, language, options).map((issue) => issue.message);
}

export type AliasSaveFocusTarget = "error" | "preflight";

/** Summary a failed save should focus: error copy wins, then a blocking preflight. */
export function aliasSaveFocusTarget(result: Pick<SaveAliasOutcome, "error" | "preflight">): AliasSaveFocusTarget | null {
  if (result.error) return "error";
  if (result.preflight && !result.preflight.ok) return "preflight";
  return null;
}

export type AliasDraftField = "name" | "executable" | "shells" | "target_type" | "restriction" | "working_directory";

/**
 * Frontend mirror of core's working-directory rule. The backend trims the
 * value and expands a leading `~` to an absolute path before saving, so both
 * are accepted here; a relative path is accepted only when
 * `allow_relative_paths` is enabled (checked by callers).
 */
export function isAbsoluteWorkingDirectory(value: string, platform: PathPlatform = detectPathPlatform()): boolean {
  const trimmed = value.trim();
  if (!trimmed) return false;
  if (trimmed === "~" || trimmed.startsWith("~/")) return true;
  if (platform === "windows" && trimmed.startsWith("~\\")) return true;
  return isAbsolutePath(trimmed, platform);
}

export interface AliasDraftIssue {
  field: AliasDraftField;
  message: string;
}

/**
 * Validation issues keyed by the field they belong to, so the wizard can mark
 * and describe each invalid control while still showing one summary alert.
 */
export function aliasDraftIssues(
  draft: AliasDto,
  language: Language = DEFAULT_LANGUAGE,
  options: { allowRelativePaths?: boolean; platform?: PathPlatform } = {},
): AliasDraftIssue[] {
  const issues: AliasDraftIssue[] = [];
  if (!/^[A-Za-z_][A-Za-z0-9_-]{0,63}$/.test(draft.name)) {
    issues.push({ field: "name", message: t(language, "validation.name") });
  }
  if (!draft.executable.trim()) {
    issues.push({ field: "executable", message: t(language, "validation.executable") });
  }
  if (normalizeShells(draft.shells).length === 0) {
    issues.push({ field: "shells", message: t(language, "validation.shells") });
  }
  if (!draft.target_type) {
    issues.push({ field: "target_type", message: t(language, "validation.targetType") });
  }
  if (draft.target_type === "raw_shell_command") {
    issues.push({ field: "target_type", message: t(language, "validation.rawShell") });
  }
  const workingDirectory = (draft.working_directory ?? "").trim();
  if (workingDirectory) {
    const platform = options.platform ?? detectPathPlatform();
    const absoluteOrHome = isAbsoluteWorkingDirectory(workingDirectory, platform);
    // `~user` is never expanded by core, even when relative paths are allowed.
    const unsupportedTilde = workingDirectory.startsWith("~") && !absoluteOrHome;
    if (unsupportedTilde || (!(options.allowRelativePaths ?? false) && !absoluteOrHome)) {
      issues.push({ field: "working_directory", message: t(language, "validation.workingDirectory") });
    }
  }
  const restriction = normalizeRestriction(draft.restriction);
  if (restriction) {
    if (restriction.paths.length === 0) {
      issues.push({ field: "restriction", message: t(language, "validation.restrictionPaths") });
    } else if (restriction.paths.some((path) => !isAbsolutePath(path))) {
      issues.push({ field: "restriction", message: t(language, "validation.restrictionAbsolute") });
    }
  }
  return issues;
}

export function previewAliasArgs(alias: AliasDto): { alias: AliasDto } {
  return { alias: finalizeAliasDraft(alias) };
}

export interface PreviewSnippet {
  shell: string;
  content: string;
  error: string | null;
}

export function normalizePreviewSnippets(value: unknown): PreviewSnippet[] {
  if (!Array.isArray(value)) return [];
  return value.filter(isRecord).map((entry) => ({
    shell: typeof entry.shell === "string" ? entry.shell : "",
    content: typeof entry.content === "string" ? entry.content : "",
    error: textOrNull(entry.error),
  }));
}

/** Render only the response that belongs to the newest preview request. */
export function latestPreviewResponse(currentToken: number, responseToken: number, snippets: PreviewSnippet[]): PreviewSnippet[] | null {
  return currentToken === responseToken ? snippets : null;
}

export interface ImportReport {
  imported: string[];
  skipped: string[];
  warnings: string[];
  unsupported: string[];
  /** Post-confirm sync outcome; preview leaves it unattempted. */
  auto_sync: AutoSync;
}

export function toStringList(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.filter((item): item is string => typeof item === "string" && item.length > 0);
}

export function normalizeImportReport(value: unknown): ImportReport {
  const source = isRecord(value) ? value : {};
  return {
    imported: toStringList(source.imported),
    skipped: toStringList(source.skipped),
    warnings: toStringList(source.warnings),
    unsupported: toStringList(source.unsupported),
    auto_sync: normalizeAutoSync(source.auto_sync),
  };
}

/** Item count used by the import summary and the All filter (warnings are listed separately). */
export function importItemTotal(counts: { imported: number; skipped: number; unsupported: number }): number {
  return counts.imported + counts.skipped + counts.unsupported;
}

export function importReportCounts(report: ImportReport): { imported: number; skipped: number; warnings: number; unsupported: number } {
  return {
    imported: report.imported.length,
    skipped: report.skipped.length,
    warnings: report.warnings.length,
    unsupported: report.unsupported.length,
  };
}

export interface ImportSkipEntry {
  name: string;
  reason: string | null;
}

/**
 * Pair skipped names with their reason. Backends sometimes fold the reason
 * into the skipped item ("name: reason") and sometimes emit it separately in
 * `warnings`; support both without inventing a reason when none exists.
 */
function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Match a backend warning that names the record it belongs to. Comparing the
 * whole prefix + name (instead of substring matching) prevents a short name
 * such as `gs` from consuming a warning that belongs to `gst`.
 */
function importWarningReasonForName(
  warning: string,
  matchName: string,
  language: Language,
  displayName: string = matchName,
): string | null {
  const conflict = "name conflict skipped: ";
  if (warning === `${conflict}${matchName}`) return t(language, "import.skipNameConflict");
  const invalid = "invalid alias rejected: ";
  if (warning === `${invalid}${matchName}`) return t(language, "import.skipInvalidAlias");
  if (warning.startsWith(`${invalid}${matchName} (`) && warning.endsWith(")")) {
    // The parenthesized detail is backend text; map the common validation
    // reasons to localized copy and keep anything else as the fallback.
    const detail = warning.slice(`${invalid}${matchName} (`.length, -1).trim();
    if (detail === "invalid alias name") {
      return t(language, "import.skipInvalidAliasName", { name: displayName });
    }
    const localizedDetail = detail === "invalid alias record";
    return localizedDetail || !detail ? t(language, "import.skipInvalidAlias") : detail;
  }
  const relative = "relative path requires a selected base directory: ";
  if (warning === `${relative}${matchName}`) return t(language, "import.skipRelativeBase");
  const relativeWorkingDirectory = "relative working directory requires allow_relative_paths: ";
  if (warning === `${relativeWorkingDirectory}${matchName}`) {
    return t(language, "import.skipRelativeWorkingDirectory");
  }
  const platform = "target path cannot run on this platform: ";
  if (warning.startsWith(`${platform}${matchName} (`) && warning.endsWith(")")) {
    return t(language, "import.skipPlatformTarget");
  }
  return null;
}

export function importSkipEntries(report: ImportReport, language: Language = DEFAULT_LANGUAGE): ImportSkipEntry[] {
  const warnings = report.warnings.map((warning) => warning.trim()).filter(Boolean);
  const used = new Set<number>();
  return report.skipped.map((value) => {
    const trimmed = value.trim();
    let name = trimmed;
    let inlineReason: string | null = null;
    const separator = trimmed.indexOf(": ");
    if (separator > 0) {
      name = trimmed.slice(0, separator).trim();
      inlineReason = trimmed.slice(separator + 2).trim() || null;
    }
    if (inlineReason) return { name, reason: inlineReason };
    // Backend warnings quote the sanitized record name, not the raw skipped
    // value (which may carry leading spaces or control characters).
    const matchName = normalizeImportWarningName(value);
    let index = warnings.findIndex((warning, position) => (
      !used.has(position) && importWarningReasonForName(warning, matchName, language, name) !== null
    ));
    if (index < 0) {
      const matcher = new RegExp(`(^|[^A-Za-z0-9_-])${escapeRegExp(matchName)}([^A-Za-z0-9_-]|$)`, "i");
      index = warnings.findIndex((warning, position) => !used.has(position) && matcher.test(warning));
    }
    if (index >= 0) {
      used.add(index);
      return {
        name,
        reason: importWarningReasonForName(warnings[index], matchName, language, name) ?? warnings[index],
      };
    }
    return { name, reason: null };
  });
}

/**
 * M-11: mirror the backend `sanitized_name` rule (strip Unicode control
 * characters, cap at 128 chars with an ellipsis, `<unnamed>` when empty) so
 * GUI matching against backend warnings uses exactly the same names.
 */
export function normalizeImportWarningName(value: string): string {
  let filtered = "";
  for (const character of value) {
    const code = character.codePointAt(0) ?? 0;
    if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) continue;
    filtered += character;
  }
  const chars = Array.from(filtered);
  if (chars.length === 0) return "<unnamed>";
  const capped = chars.slice(0, 128).join("");
  return chars.length > 128 ? `${capped}\u2026` : capped;
}

/** Extract the exact `(<reason code>)` suffix for a normalized unsupported name. */
function importUnsupportedReasonCode(warning: string, normalizedName: string): string | null {
  const prefix = "unsupported record skipped: ";
  if (!warning.startsWith(prefix)) return null;
  const rest = warning.slice(prefix.length);
  const head = `${normalizedName} (`;
  if (!rest.startsWith(head) || !rest.endsWith(")")) return null;
  return rest.slice(head.length, -1);
}

function importUnsupportedReasonText(code: string, language: Language): string | null {
  if (code === "advanced_shell_mode is not supported") return t(language, "import.skipUnsupportedAdvanced");
  if (code === "raw shell commands are not supported") return t(language, "import.skipUnsupportedRaw");
  return null;
}

/** True for a backend warning that only repeats a skipped/unsupported item's reason. */
function importSkippedWarning(warning: string, skippedNames: string[], unsupportedNames: string[] = []): boolean {
  const prefixes = [
    "name conflict skipped: ",
    "invalid alias rejected: ",
    "relative path requires a selected base directory: ",
    "relative working directory requires allow_relative_paths: ",
    "target path cannot run on this platform: ",
  ];
  if (unsupportedNames.some((name) => importUnsupportedReasonCode(warning, normalizeImportWarningName(name)) !== null)) {
    return true;
  }
  // Backend warnings use sanitized names while report.skipped keeps raw names.
  return skippedNames.map(normalizeImportWarningName).some((name) => {
    if (prefixes.some((prefix) => warning === `${prefix}${name}`)) return true;
    const invalid = "invalid alias rejected: ";
    if (warning.startsWith(`${invalid}${name} (`) && warning.endsWith(")")) return true;
    const platform = "target path cannot run on this platform: ";
    return warning.startsWith(`${platform}${name} (`) && warning.endsWith(")");
  });
}

/** Per-record reasons for records skipped as unsupported (advanced/raw). */
export function importUnsupportedEntries(report: ImportReport, language: Language = DEFAULT_LANGUAGE): ImportSkipEntry[] {
  const warnings = report.warnings.map((warning) => warning.trim());
  const used = new Set<number>();
  return report.unsupported.map((value) => {
    const name = value.trim();
    const normalized = normalizeImportWarningName(value);
    let reason: string | null = t(language, "import.skipUnsupported");
    for (let index = 0; index < warnings.length; index += 1) {
      if (used.has(index)) continue;
      const code = importUnsupportedReasonCode(warnings[index], normalized);
      if (code === null) continue;
      used.add(index);
      reason = importUnsupportedReasonText(code, language) ?? reason;
      break;
    }
    return { name, reason };
  });
}

/**
 * Localized independent warnings for the import report. Warnings that merely
 * repeat a Skipped entry's reason are omitted so genuinely independent
 * warnings (omitted secrets, renamed records, platform targets) stand out.
 */
export function importIndependentWarnings(report: ImportReport, language: Language = DEFAULT_LANGUAGE): string[] {
  const skippedNames = report.skipped;
  const unsupportedNames = report.unsupported;
  const platform = "target path cannot run on this platform: ";
  const sensitive = "sensitive environment variable omitted: ";
  const renamed = "renamed due to name conflict: ";
  return report.warnings
    .map((warning) => warning.trim())
    .filter((warning) => warning.length > 0 && !importSkippedWarning(warning, skippedNames, unsupportedNames))
    .map((warning) => {
      const topLevelUnknown = /^unknown top-level field ignored: (.+)$/.exec(warning);
      if (topLevelUnknown) {
        return t(language, "import.warnUnknownTopLevel", { field: topLevelUnknown[1] });
      }
      const unknown = /^unknown field ignored: (.+) on (record #\d+(?: \(.*\))?)$/.exec(warning);
      if (unknown) {
        return t(language, "import.warnUnknownField", { field: unknown[1], record: unknown[2] });
      }
      const sensitiveField = /^unsupported security-sensitive field ignored: (.+) on (record #\d+(?: \(.*\))?) \(raw shell commands are never imported\)$/.exec(warning);
      if (sensitiveField) {
        return t(language, "import.warnSensitiveField", { field: sensitiveField[1], record: sensitiveField[2] });
      }
      if (warning.startsWith(sensitive)) {
        return t(language, "import.warnSensitive", { key: warning.slice(sensitive.length) });
      }
      if (warning.startsWith(renamed)) {
        const detail = warning.slice(renamed.length);
        const arrow = detail.indexOf(" -> ");
        if (arrow >= 0) {
          return t(language, "import.warnRenamed", {
            from: detail.slice(0, arrow),
            to: detail.slice(arrow + 4),
          });
        }
      }
      if (warning.startsWith(platform)) {
        const detail = warning.slice(platform.length).trim();
        const open = detail.indexOf(" (");
        if (open >= 0 && detail.endsWith(")")) {
          return t(language, "import.warnPlatformTarget", {
            name: detail.slice(0, open),
            target: detail.slice(open + 2, -1),
          });
        }
        return t(language, "import.warnPlatformTarget", { name: detail, target: "" });
      }
      return warning;
    });
}

/** Derived report counts/list used by the UI: skipped reasons are not warnings. */
export function importReportView(report: ImportReport, language: Language = DEFAULT_LANGUAGE): {
  entries: ImportSkipEntry[];
  unsupportedEntries: ImportSkipEntry[];
  warnings: string[];
  counts: { imported: number; skipped: number; warnings: number; unsupported: number };
} {
  const entries = importSkipEntries(report, language);
  const unsupportedEntries = importUnsupportedEntries(report, language);
  const warnings = importIndependentWarnings(report, language);
  return {
    entries,
    unsupportedEntries,
    warnings,
    counts: {
      imported: report.imported.length,
      skipped: report.skipped.length,
      warnings: warnings.length,
      unsupported: report.unsupported.length,
    },
  };
}

/** Localized import preview/confirm failure; parse errors get actionable copy. */
export function importFailureMessage(reason: unknown, language: Language = DEFAULT_LANGUAGE): { text: string; detail: string | null } {
  const raw = typeof reason === "string" ? reason : String(reason);
  const looksLikeParseError = /serialization error|invalid type|invalid value|expected .* at line|TOML parse|expected a sequence|missing field|invalid TOML|invalid JSON|not a valid Alias Manager export|unsupported format_version|configuration error|record_checksum|duplicate field/i.test(raw);
  if (looksLikeParseError) {
    return { text: t(language, "import.parseError"), detail: raw };
  }
  return { text: raw, detail: null };
}

export function isImportableFilename(filename: string): boolean {
  return /\.(json|toml)$/i.test(filename.trim());
}

export function importContentArgs(content: string, filename: string): { content: string; filename: string } {
  return { content, filename };
}

export interface PickedImportFile {
  name: string;
  content: string;
}

/**
 * Defensive adapter for the native `import_pick_file` command response.
 * `null` means the user cancelled the dialog; malformed payloads are treated
 * as "nothing picked" and never reach preview/confirm.
 */
export function normalizePickedImportFile(value: unknown): PickedImportFile | null {
  if (!isRecord(value)) return null;
  if (typeof value.name !== "string" || typeof value.content !== "string") return null;
  return { name: value.name, content: value.content };
}

export interface ImportSelectionState {
  file: PickedImportFile | null;
  report: ImportReport | null;
  confirmed: boolean;
}

export const EMPTY_IMPORT_SELECTION: ImportSelectionState = {
  file: null,
  report: null,
  confirmed: false,
};

export type ImportSelectionAction =
  | { type: "reset" }
  | { type: "preview-start"; file: PickedImportFile }
  | { type: "preview-success"; report: ImportReport }
  | { type: "preview-failed" }
  | { type: "confirmed"; report: ImportReport };

/**
 * Selection/report state transitions shared by the native picker and the
 * browser file input. A new selection clears the previous preview and
 * confirmation together; a failed preview keeps only the newly chosen file
 * (Confirm stays disabled without a report); a fatal pick/read failure resets
 * file and report together so stale file stats never outlive a cleared report.
 * Cancelling the native dialog dispatches nothing, preserving the previous
 * file, report and confirmation unchanged.
 */
export function reduceImportSelection(
  state: ImportSelectionState,
  action: ImportSelectionAction,
): ImportSelectionState {
  switch (action.type) {
    case "reset":
      return EMPTY_IMPORT_SELECTION;
    case "preview-start":
      return { file: action.file, report: null, confirmed: false };
    case "preview-success":
      return { ...state, report: action.report };
    case "preview-failed":
      return { ...state, report: null };
    case "confirmed":
      return { ...state, report: action.report, confirmed: true };
  }
}

export interface DoctorFinding {
  shell: string | null;
  severity: string;
  code: string;
  message: string;
  action: string | null;
  detail: string | null;
}

export function normalizeDoctorFindings(value: unknown): DoctorFinding[] {
  if (!Array.isArray(value)) return [];
  const findings = value.filter(isRecord).map((entry) => ({
    shell: textOrNull(entry.shell),
    severity: typeof entry.severity === "string" && entry.severity ? entry.severity.toLowerCase() : "info",
    code: typeof entry.code === "string" ? entry.code : "",
    message: typeof entry.message === "string" ? entry.message : "",
    action: textOrNull(entry.action),
    detail: textOrNull(entry.detail),
  }));
  // Errors first, then warnings, then info; ties sort by shell and code so the
  // list is stable regardless of backend probe order.
  return findings.sort((left, right) => (
    severityRank(left.severity) - severityRank(right.severity)
    || (left.shell ?? "").localeCompare(right.shell ?? "")
    || left.code.localeCompare(right.code)
    || left.message.localeCompare(right.message)
  ));
}

export function severityCounts(findings: DoctorFinding[]): Record<string, number> {
  return findings.reduce<Record<string, number>>((counts, finding) => {
    counts[finding.severity] = (counts[finding.severity] ?? 0) + 1;
    return counts;
  }, {});
}

function severityRank(severity: string): number {
  switch (severity) {
    case "error": return 0;
    case "warning": return 1;
    case "info": return 2;
    default: return 3;
  }
}

export function orderedSeverities(counts: Record<string, number>): string[] {
  return Object.keys(counts).sort((left, right) => severityRank(left) - severityRank(right) || left.localeCompare(right));
}

export interface DoctorFindingText {
  title: string;
  message: string;
  action: string | null;
}

/**
 * Prefer local copy for known diagnostic codes in both languages; unknown
 * codes fall back to the backend text (which may already be localized).
 */
export function findingCodeLabel(code: string, language: Language = DEFAULT_LANGUAGE): string {
  const titleKey = `doctor.code.${code}.title`;
  if (hasTranslation(titleKey)) return t(language, titleKey);
  return code || t(language, "doctor.findingFallback");
}

export function doctorFindingText(finding: DoctorFinding, language: Language = DEFAULT_LANGUAGE): DoctorFindingText {
  const titleKey = `doctor.code.${finding.code}.title`;
  if (hasTranslation(titleKey)) {
    const messageKey = `doctor.code.${finding.code}.message`;
    const actionKey = `doctor.code.${finding.code}.action`;
    return {
      title: t(language, titleKey),
      message: hasTranslation(messageKey) ? t(language, messageKey) : finding.message,
      // A finding with no backend action (e.g. an enabled shell that is not
      // installed) must not grow an install button through localization.
      action: finding.action && hasTranslation(actionKey) ? t(language, actionKey) : finding.action,
    };
  }
  return {
    title: findingCodeLabel(finding.code, language),
    message: finding.message || t(language, "doctor.noMessage"),
    action: finding.action,
  };
}

export interface OverriddenDefinition {
  name: string;
  shell: string;
  definition_kind: string;
  recoverable: boolean;
  captured_at: string | null;
}

/**
 * Normalize override metadata into a privacy-safe shape. Captured definition
 * text (`original_definition` / `recovery_text` / `definition`) is discarded
 * and never reaches component state.
 */
export function normalizeOverriddenDefinitions(value: unknown): OverriddenDefinition[] {
  if (!Array.isArray(value)) return [];
  return value.filter(isRecord).map((entry) => ({
    name: typeof entry.name === "string" ? entry.name : "",
    shell: normalizeShellValue(entry.shell),
    definition_kind: typeof entry.definition_kind === "string" && entry.definition_kind ? entry.definition_kind : "function",
    recoverable: entry.recoverable === true || entry.recoverable === 1 || entry.recoverable === "true",
    captured_at: textOrNull(entry.captured_at),
  }));
}

/**
 * Desensitized clipboard metadata for an overridden definition.
 * Never include the captured definition/script body.
 */
export function overrideMetadataText(entry: OverriddenDefinition, language: Language = DEFAULT_LANGUAGE): string {
  return [
    t(language, "override.header"),
    `${t(language, "override.name")}: ${entry.name || t(language, "override.unnamed")}`,
    `${t(language, "override.shell")}: ${entry.shell || t(language, "override.unknown")}`,
    `${t(language, "override.kind")}: ${definitionKindLabel(entry.definition_kind, language)}`,
    `${t(language, "override.recoverable")}: ${entry.recoverable ? t(language, "override.true") : t(language, "override.false")}`,
    `${t(language, "override.capturedAt")}: ${entry.captured_at ?? t(language, "override.unknown")}`,
  ].join("\n");
}

export function overrideSummary(entry: OverriddenDefinition, language: Language = DEFAULT_LANGUAGE): string {
  return `${entry.name || t(language, "override.unnamed")} (${entry.shell ? shellLabel(entry.shell, language) : t(language, "override.unknownShell")})`;
}

export interface Settings {
  config_directory: string;
  default_shell: string;
  backup_keep: number;
  log_keep: number;
  allow_relative_paths: boolean;
  language: Language;
  auto_sync: boolean;
}

function countOr(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? Math.floor(value) : fallback;
}

export function normalizeSettings(value: unknown): Settings {
  const source = isRecord(value) ? value : {};
  return {
    config_directory: typeof source.config_directory === "string" ? source.config_directory : "",
    default_shell: typeof source.default_shell === "string" && source.default_shell ? source.default_shell : "bash",
    backup_keep: countOr(source.backup_keep, DEFAULT_BACKUP_KEEP),
    log_keep: countOr(source.log_keep, DEFAULT_LOG_KEEP),
    allow_relative_paths: source.allow_relative_paths === true,
    language: normalizeLanguage(source.language),
    auto_sync: source.auto_sync !== false,
  };
}

export function parseKeepCount(value: string, fallback = 0): number {
  const trimmed = value.trim();
  if (!trimmed) return fallback;
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) && parsed >= 0 ? Math.floor(parsed) : fallback;
}

/** Preserve the previous value when a keep-count field is blank or invalid. */
export function parseKeepCountInput(value: string, previous: number): number {
  const trimmed = value.trim();
  if (!trimmed) return previous;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed) || parsed < 0) return previous;
  return Math.floor(parsed);
}

export function settingsValidation(settings: Settings, language: Language = DEFAULT_LANGUAGE): string[] {
  const errors: string[] = [];
  if (!settings.config_directory.trim()) errors.push(t(language, "settings.configDirectoryRequired"));
  if (!Number.isInteger(settings.backup_keep) || settings.backup_keep < 0) errors.push(t(language, "settings.backupKeepInvalid"));
  if (!Number.isInteger(settings.log_keep) || settings.log_keep < 0) errors.push(t(language, "settings.logKeepInvalid"));
  if (!(SHELLS as readonly string[]).includes(settings.default_shell)) errors.push(t(language, "settings.defaultShellInvalid"));
  if (!isLanguage(settings.language)) errors.push(t(language, "settings.invalidLanguage"));
  return errors;
}

export function settingsDirty(loaded: Settings, draft: Settings): boolean {
  return loaded.config_directory !== draft.config_directory
    || loaded.default_shell !== draft.default_shell
    || loaded.backup_keep !== draft.backup_keep
    || loaded.log_keep !== draft.log_keep
    || loaded.allow_relative_paths !== draft.allow_relative_paths
    || loaded.language !== draft.language
    || loaded.auto_sync !== draft.auto_sync;
}

/**
 * Fields edited in the Settings draft. `config_directory` is read-only and
 * never part of a save request.
 */
export type SettingsPatch = Partial<Pick<
  Settings,
  "default_shell" | "backup_keep" | "log_keep" | "allow_relative_paths" | "language" | "auto_sync"
>>;

/**
 * Dirty-field patch for saving Settings. Only fields that differ from the
 * persisted baseline are sent, so saving a draft never rewrites unrelated
 * fields that another entry point (CLI, TUI or another window) changed while
 * this editor held a stale copy of `config.toml`.
 */
export function settingsPatch(loaded: Settings, draft: Settings): SettingsPatch {
  const patch: SettingsPatch = {};
  if (loaded.default_shell !== draft.default_shell) patch.default_shell = draft.default_shell;
  if (loaded.backup_keep !== draft.backup_keep) patch.backup_keep = draft.backup_keep;
  if (loaded.log_keep !== draft.log_keep) patch.log_keep = draft.log_keep;
  if (loaded.allow_relative_paths !== draft.allow_relative_paths) patch.allow_relative_paths = draft.allow_relative_paths;
  if (loaded.language !== draft.language) patch.language = draft.language;
  if (loaded.auto_sync !== draft.auto_sync) patch.auto_sync = draft.auto_sync;
  return patch;
}

/**
 * Rebase a draft onto the full settings returned by a language-only save.
 * The language save re-reads `config.toml`, so untouched fields in `stored`
 * may be newer than the old baseline; keeping the draft's dirty fields on top
 * prevents a later save patch from overwriting those external changes.
 */
export function rebaseDraftAfterLanguageSave(stored: Settings, dirty: SettingsPatch): Settings {
  const rest: SettingsPatch = { ...dirty };
  delete rest.language;
  return { ...stored, ...rest, language: stored.language };
}

/**
 * External config/language updates (window focus or visibilitychange) may only
 * be adopted when the Settings editor is not busy and has no unsaved draft.
 */
export function shouldAdoptExternalSettings(
  loaded: Settings | null,
  draft: Settings | null,
  busy: boolean,
): boolean {
  if (busy) return false;
  if (loaded && draft && settingsDirty(loaded, draft)) return false;
  return true;
}

export type ExternalLanguageDecision = "apply" | "defer" | "ignore";

/**
 * Decides how App handles an external `config_get` language snapshot. While
 * the Settings editor is clean the snapshot applies. While dirty (including a
 * busy action reported as dirty by SettingsPanel), compare against the
 * persisted baseline language from `loaded`, never the live UI language: the
 * live value may hold an unsaved draft, so an unchanged external language must
 * be ignored and a changed one deferred until the draft is saved/discarded and
 * the shared config is re-read.
 */
export function decideExternalLanguage(
  settingsDirty: boolean,
  externalLanguage: Language,
  baselineLanguage: Language,
): ExternalLanguageDecision {
  if (!settingsDirty) return "apply";
  return externalLanguage === baselineLanguage ? "ignore" : "defer";
}

export interface UninstallRiskSummary {
  kept: string[];
  removed: string[];
  protected: string[];
}

export interface UninstallLoaderTarget {
  shells: string[];
  target: string;
  /** missing | present | shared | unsafe | unreadable */
  state: string;
  willRemoveBlock: boolean;
  willBackup: boolean;
  backupDir: string | null;
}

export interface UninstallIssue {
  code: string;
  shell: string | null;
  path: string | null;
  detail: string;
}

/** Confirmed-uninstall result: post-apply warnings only, never a total failure. */
export interface UninstallConfirmResult {
  errors: UninstallIssue[];
}

/**
 * Defensive normalization of `uninstall_confirm`. Pre-apply blockers still
 * arrive as command errors; this payload carries post-apply warnings such as
 * `config_update_failed` after profiles were already cleaned (F2-04). Older
 * backends returned `Vec<String>`, treated as a clean result.
 */
export function normalizeUninstallConfirm(value: unknown): UninstallConfirmResult {
  if (Array.isArray(value)) return { errors: [] };
  const source = isRecord(value) ? value : {};
  return {
    errors: Array.isArray(source.errors) ? source.errors.map(normalizeUninstallIssue) : [],
  };
}

export interface UninstallPreview {
  mode: string;
  loaders: UninstallLoaderTarget[];
  generatedFiles: string[];
  database: string;
  databaseExists: boolean;
  journal: string;
  journalExists: boolean;
  purgeDeletions: string[];
  /** Core plan's retained data files (includes the database open lock file). */
  retainedDataFiles?: string[];
  retainedBackups: string[];
  configFile: string;
  configExists: boolean;
  configRetained: boolean;
  backupKeep: number;
  targetFilesNeverDeleted: boolean;
  warnings: UninstallIssue[];
  blockers: UninstallIssue[];
  canApply: boolean;
}

function stringList(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];
}

function normalizeUninstallIssue(value: unknown): UninstallIssue {
  const source = isRecord(value) ? value : {};
  return {
    code: typeof source.code === "string" ? source.code : "",
    shell: typeof source.shell === "string" ? source.shell : null,
    path: typeof source.path === "string" ? source.path : null,
    detail: typeof source.detail === "string" ? source.detail : "",
  };
}

/** Defensive normalization of the backend uninstall plan DTO. */
export function normalizeUninstallPreview(value: unknown): UninstallPreview {
  const source = isRecord(value) ? value : {};
  const loaders = Array.isArray(source.loaders)
    ? source.loaders.map((item) => {
        const loader = isRecord(item) ? item : {};
        return {
          shells: stringList(loader.shells),
          target: typeof loader.target === "string" ? loader.target : "",
          state: typeof loader.state === "string" ? loader.state : "missing",
          willRemoveBlock: Boolean(loader.willRemoveBlock),
          willBackup: Boolean(loader.willBackup),
          backupDir: typeof loader.backupDir === "string" ? loader.backupDir : null,
        };
      })
    : [];
  const retainedDataFiles = Array.isArray(source.retainedDataFiles)
    ? stringList(source.retainedDataFiles)
    : undefined;
  return {
    mode: typeof source.mode === "string" ? source.mode : "retain",
    loaders,
    generatedFiles: stringList(source.generatedFiles),
    database: typeof source.database === "string" ? source.database : "",
    databaseExists: Boolean(source.databaseExists),
    journal: typeof source.journal === "string" ? source.journal : "",
    journalExists: Boolean(source.journalExists),
    purgeDeletions: stringList(source.purgeDeletions),
    retainedDataFiles,
    retainedBackups: stringList(source.retainedBackups),
    configFile: typeof source.configFile === "string" ? source.configFile : "",
    configExists: Boolean(source.configExists),
    configRetained: source.configRetained !== false,
    backupKeep: typeof source.backupKeep === "number" ? source.backupKeep : 1,
    targetFilesNeverDeleted: source.targetFilesNeverDeleted !== false,
    warnings: Array.isArray(source.warnings) ? source.warnings.map(normalizeUninstallIssue) : [],
    blockers: Array.isArray(source.blockers) ? source.blockers.map(normalizeUninstallIssue) : [],
    canApply: source.canApply !== false,
  };
}

/** Localized shell names for one loader row; raw backend shell ids never show. */
/**
 * M-06: user-facing "Loader blocks" rows use a language summary without
 * paths, so two profiles for the same shell in the same state render as
 * identical duplicates. Collapse them; the Technical details list keeps every
 * path.
 */
export function dedupeUninstallLoaderSummaries(loaders: UninstallLoaderTarget[]): UninstallLoaderTarget[] {
  const seen = new Set<string>();
  return loaders.filter((loader) => {
    const key = `${loader.shells.join(",")}|${loader.state}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function uninstallLoaderShellsText(shells: string[], language: Language = DEFAULT_LANGUAGE): string {
  return shells.map((shell) => shellLabel(shell, language)).join(", ");
}

export function uninstallLoaderStateLabel(state: string, language: Language = DEFAULT_LANGUAGE): string {
  switch (state) {
    case "missing": return t(language, "uninstall.loader.state.missing");
    case "present": return t(language, "uninstall.loader.state.present");
    case "shared": return t(language, "uninstall.loader.state.shared");
    case "unsafe": return t(language, "uninstall.loader.state.unsafe");
    case "unreadable": return t(language, "uninstall.loader.state.unreadable");
    default: return state;
  }
}

export function uninstallIssueText(issue: UninstallIssue, language: Language = DEFAULT_LANGUAGE): string {
  const shells = issue.shell ?? "";
  const path = issue.path ?? "";
  switch (issue.code) {
    case "loader_shared_path":
      return t(language, "uninstall.issue.shared", { shells, path });
    case "loader_unsafe":
      return t(language, "uninstall.issue.unsafe", { shells, path });
    case "loader_unreadable":
    case "loader_permission":
    case "loader_io":
      return t(language, "uninstall.issue.unreadable", { path, detail: issue.detail });
    case "config_invalid":
      return t(language, "uninstall.issue.config", { detail: issue.detail });
    case "config_update_failed":
      return t(language, "uninstall.issue.configUpdate", { detail: issue.detail });
    default:
      return t(language, "uninstall.issue.generic", { code: issue.code, detail: issue.detail });
  }
}

export function uninstallRetainedDataFiles(plan: UninstallPreview): string[] {
  if (plan.retainedDataFiles) return [...plan.retainedDataFiles];
  // Legacy payloads predating `retainedDataFiles` fall back to deriving the
  // list from the individual fields (which omitted the database open lock).
  const files = [...plan.generatedFiles];
  if (plan.databaseExists) files.push(plan.database);
  if (plan.journalExists) files.push(plan.journal);
  return files;
}

export function uninstallRiskSummary(purge: boolean, language: Language = DEFAULT_LANGUAGE): UninstallRiskSummary {
  const protectedNotice = t(language, "uninstall.risk.protected");
  const database = t(language, "uninstall.risk.database");
  const generated = t(language, "uninstall.risk.generated");
  const loader = t(language, "uninstall.risk.loader");
  if (purge) {
    return {
      kept: [
        t(language, "uninstall.risk.settingsAndBackups"),
        t(language, "uninstall.risk.referencedTargets"),
        t(language, "uninstall.risk.unrelatedProfile"),
      ],
      removed: [
        database,
        generated,
        loader,
        t(language, "uninstall.risk.journal"),
      ],
      protected: [protectedNotice],
    };
  }
  return {
    kept: [
      database,
      generated,
      t(language, "uninstall.risk.targetsAndProfile"),
    ],
    removed: [loader],
    protected: [protectedNotice],
  };
}

/** Local outcome copy; backend result strings are not rendered. */
export function uninstallOutcomeText(purge: boolean, language: Language = DEFAULT_LANGUAGE): string {
  return t(language, purge ? "uninstall.outcomePurge" : "uninstall.outcomeRetain");
}

export async function copyToClipboard(text: string, language: Language = DEFAULT_LANGUAGE): Promise<void> {
  if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
    throw new Error(t(language, "error.clipboardUnavailable"));
  }
  await navigator.clipboard.writeText(text);
}
