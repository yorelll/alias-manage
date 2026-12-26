import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import "./styles.css";
import { AliasTable } from "./components/AliasTable";
import { SearchBar } from "./components/SearchBar";
import { TagFacet } from "./components/TagFacet";
import { AliasWizard } from "./components/AliasWizard";
import { DoctorPanel } from "./components/DoctorPanel";
import { GeneratedFilePanel } from "./components/GeneratedFilePanel";
import { ImportPanel } from "./components/ImportPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import { ShellSetupWizard } from "./components/ShellSetupWizard";
import { ShellStartupBanner } from "./components/ShellStartupBanner";
import { UninstallPanel } from "./components/UninstallPanel";
import { Icon } from "./components/Icon";
import type { AliasDto, AliasRowAction, AutoSync, AutoSyncOperation, LocalizedMessage, SaveAliasOutcome, Settings, ShellStartupState, ShellStatus } from "./lib";
import {
  type StartupStatus,
  type Page,
  NAV_ITEMS,
  aliasCountLabel,
  aliasSaveErrorMessage,
  autoSyncNotice,
  createAliasPayload,
  aliasFiltersActive,
  claimAliasBusy,
  clearAliasFilters,
  focusIsLost,
  isImeComposing,
  localized,
  releaseAliasBusy,
  decideExternalLanguage,
  mergeEditedAlias,
  nextDataVersion,
  normalizeDeleteAliasResult,
  normalizeSaveAliasResult,
  normalizeSettings,
  normalizeShellStartupState,
  openConfigDirErrorMessage,
  preflightMessage,
  retainAutoSyncNoticeOnExternalRefresh,
  searchAliasesArgs,
  setAliasEnabledArgs,
  revealInMainScroll,
  statusShellText,
  stickySectionOffset,
  statusSummaryText,
  tauriInvoke,
  usesFilteredSearch,
} from "./lib";
import { DEFAULT_LANGUAGE, type Language, htmlLang } from "./i18n";
import { I18nContext, useI18n } from "./language";
import type { I18nContextValue } from "./language";
import { t as translate } from "./i18n";

export type { StartupStatus, Page };
export { NAV_ITEMS, statusSummaryText };
export { tauriInvoke, setTauriInvoke } from "./lib";

const SEARCH_LIMIT = 200;
/** Coalesce focus/page-switch bursts before probing shell executables. */
const SHELL_STATE_REFRESH_DEBOUNCE_MS = 150;
/** In-page anchors for the long Settings page; order matches panel mount order. */
const SETTINGS_SECTIONS = [
  { id: "settings-title", labelKey: "settings.navGeneral" },
  { id: "shell-settings-title", labelKey: "settings.navShell" },
  { id: "uninstall-title", labelKey: "settings.navUninstall" },
] as const;
/** Stable empty identity so status-sharing effects do not refetch every render. */
const EMPTY_SHELL_STATUSES: ShellStatus[] = [];
/** Grace period before "Confirm delete" can fire, so a double-click cannot delete. */
const DELETE_ARM_DELAY_MS = 450;

interface StatusDrawerProps {
  status: StartupStatus | null;
  error: boolean;
}

export function StatusDrawer({ status, error }: StatusDrawerProps) {
  const { language, t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const summaryText = statusSummaryText(status, error, language);

  return (
    <div className="status-drawer" data-testid="status-drawer">
      <div
        className="status-drawer-header"
        role="button"
        aria-expanded={expanded}
        aria-controls="status-drawer-body"
        tabIndex={0}
        onClick={() => setExpanded((value) => !value)}
        onKeyDown={(event) => {
          if (isImeComposing(event)) return;
          if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            setExpanded((value) => !value);
          }
        }}
      >
        <span className="status-drawer-summary" data-testid="status-summary">
          {summaryText}
        </span>
        <span className="status-drawer-toggle" aria-hidden="true">
          <Icon name={expanded ? "chevron-up" : "chevron-down"} size={14} />
          <span>{expanded ? t("status.collapse") : t("status.expand")}</span>
        </span>
      </div>
      {expanded && (
        error ? (
          <div id="status-drawer-body" className="status-drawer-body" data-testid="status-drawer-body">
            <p className="status-unavailable" role="alert">{t("status.startupUnavailable")}</p>
          </div>
        ) : status ? (
          <dl id="status-drawer-body" className="status-drawer-body" data-testid="status-drawer-body">
            <dt className="status-label">{t("status.version")}</dt><dd className="status-value">{status.version}</dd>
            <dt className="status-label">{t("status.shell")}</dt><dd className="status-value">{statusShellText(status, language)}</dd>
            <dt className="status-label">{t("status.configDir")}</dt><dd className="status-value">{status.config_directory}</dd>
          </dl>
        ) : (
          <div id="status-drawer-body" className="status-drawer-body" data-testid="status-drawer-body">
            <p className="status-value">{t("common.loading")}</p>
          </div>
        )
      )}
    </div>
  );
}

/** Scroll a Settings section into view and move focus to its heading. */
function revealSettingsSection(id: string) {
  // While Settings is still loading (or failed to load), the Shell section is
  // not mounted yet; land on the Settings heading instead of ignoring the link.
  const heading = document.getElementById(id) ?? document.getElementById("settings-title");
  if (!heading) return;
  revealInMainScroll(heading, stickySectionOffset(heading));
  heading.focus({ preventScroll: true });
}

type WizardState = { mode: "create" } | { mode: "edit"; alias: AliasDto };

export function AliasesPage({ refreshToken = 0, externalRefreshToken = 0, onOpenImport, onOpenShellSetup, onOpenDoctor, shellStatuses = [], allowRelativePaths = false }: { refreshToken?: number; externalRefreshToken?: number; onOpenImport?: () => void; onOpenShellSetup?: () => void; onOpenDoctor?: () => void; shellStatuses?: ShellStatus[]; allowRelativePaths?: boolean }) {
  const { language, t } = useI18n();
  const [aliases, setAliases] = useState<AliasDto[]>([]);
  const [tagCounts, setTagCounts] = useState<Record<string, number>>({});
  const [query, setQuery] = useState("");
  const [fuzzy, setFuzzy] = useState(false);
  const [selectedTags, setSelectedTags] = useState<string[]>([]);
  const [wizard, setWizard] = useState<WizardState | null>(null);
  const [pendingDeleteId, setPendingDeleteId] = useState<string | null>(null);
  const [deleteArmed, setDeleteArmed] = useState(false);
  const [deletedAliasId, setDeletedAliasId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadSucceeded, setLoadSucceeded] = useState(false);
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [configDirError, setConfigDirError] = useState<LocalizedMessage | null>(null);
  const [syncAutoSync, setSyncAutoSync] = useState<AutoSync | null>(null);
  const [syncOperation, setSyncOperation] = useState<AutoSyncOperation>("save");
  const [reloadToken, setReloadToken] = useState(0);
  const [busyAliases, setBusyAliases] = useState<Record<string, AliasRowAction>>({});
  const [searching, setSearching] = useState(false);
  const [loadingReason, setLoadingReason] = useState<"search" | "refresh" | null>(null);
  const lastFilters = useRef({ query, fuzzy, selectedTags });
  const [errorFocusToken, setErrorFocusToken] = useState(0);
  const deleteTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const hasLoaded = useRef(false);
  const busyAliasesRef = useRef<Record<string, AliasRowAction>>({});
  const titleRef = useRef<HTMLHeadingElement | null>(null);
  const errorRef = useRef<HTMLParagraphElement | null>(null);
  const focusAliasesTitle = useCallback(() => { titleRef.current?.focus(); }, []);

  useEffect(() => () => {
    if (deleteTimer.current) clearTimeout(deleteTimer.current);
  }, []);

  // Row-action failures scroll the shared alert into view and take focus so
  // the message is not left above the fold on a long alias list.
  useEffect(() => {
    if (errorFocusToken === 0) return;
    const alert = errorRef.current;
    if (!alert) return;
    alert.focus({ preventScroll: true });
    alert.scrollIntoView?.({ block: "nearest" });
  }, [errorFocusToken]);

  // Deleting the last visible row unmounts the table; fall back to the title.
  useEffect(() => {
    if (!deletedAliasId || aliases.length > 0) return;
    const active = document.activeElement;
    const focusWasLost = !active || active === document.body || !active.isConnected;
    setDeletedAliasId(null);
    if (focusWasLost) titleRef.current?.focus();
  }, [aliases, deletedAliasId]);

  useEffect(() => {
    let cancelled = false;
    const filtersChanged = lastFilters.current.query !== query
      || lastFilters.current.fuzzy !== fuzzy
      || lastFilters.current.selectedTags !== selectedTags;
    lastFilters.current = { query, fuzzy, selectedTags };
    if (!hasLoaded.current) setLoading(true);
    else {
      setSearching(true);
      setLoadingReason(filtersChanged ? "search" : "refresh");
    }
    const load = async () => {
      try {
        const result = usesFilteredSearch(query, selectedTags)
          ? await tauriInvoke("search_aliases", searchAliasesArgs(query, fuzzy, SEARCH_LIMIT, selectedTags))
          : await tauriInvoke("list_aliases");
        if (!cancelled) {
          setAliases(result as AliasDto[]);
          setLoadSucceeded(true);
          setError(null);
        }
      } catch (reason) {
        if (!cancelled) {
          setLoadSucceeded(false);
          setError(localized((_lang, t) => t("aliases.loadError", { error: String(reason) })));
        }
      } finally {
        if (!cancelled) {
          hasLoaded.current = true;
          setLoading(false);
          setSearching(false);
          setLoadingReason(null);
        }
      }
    };
    void load();
    return () => { cancelled = true; };
  }, [query, fuzzy, selectedTags, reloadToken, refreshToken]);

  // A page switch or window focus re-reads when another entry point (CLI,
  // TUI, external process) may have changed the shared database. The local
  // save/sync banner describes the last GUI action and would then be stale,
  // so clear it on these external refreshes; local refreshes keep it.
  const lastExternalRefresh = useRef(externalRefreshToken);
  useEffect(() => {
    if (lastExternalRefresh.current === externalRefreshToken) return;
    lastExternalRefresh.current = externalRefreshToken;
    setSyncAutoSync((previous) => retainAutoSyncNoticeOnExternalRefresh(previous, language));
  }, [externalRefreshToken, language]);

  useEffect(() => {
    let cancelled = false;
    tauriInvoke("tag_counts")
      .then((value) => { if (!cancelled) setTagCounts(value as Record<string, number>); })
      .catch((reason) => {
        if (!cancelled) setError(localized((_lang, t) => t("aliases.loadError", { error: String(reason) })));
      });
    return () => { cancelled = true; };
  }, [reloadToken, refreshToken]);

  const refresh = () => setReloadToken((value) => value + 1);

  const claimRowBusy = (id: string, action: AliasRowAction): boolean => {
    const next = claimAliasBusy(busyAliasesRef.current, id, action);
    if (!next) return false;
    busyAliasesRef.current = next;
    setBusyAliases(next);
    return true;
  };

  const releaseRowBusy = (id: string) => {
    const next = releaseAliasBusy(busyAliasesRef.current, id);
    if (next === busyAliasesRef.current) return;
    busyAliasesRef.current = next;
    setBusyAliases(next);
  };

  const showRowError = (message: LocalizedMessage) => {
    // A failed action supersedes any previous success notice so success and
    // failure signals never appear together.
    setSyncAutoSync(null);
    setError(message);
    setErrorFocusToken((value) => value + 1);
  };

  const cancelDelete = () => {
    if (deleteTimer.current) {
      clearTimeout(deleteTimer.current);
      deleteTimer.current = null;
    }
    setPendingDeleteId(null);
    setDeleteArmed(false);
  };

  const showAutoSync = (autoSync: AutoSync, operation: AutoSyncOperation = "save") => {
    setSyncAutoSync(autoSync);
    setSyncOperation(operation);
  };

  const executeDelete = async (alias: AliasDto) => {
    if (!claimRowBusy(alias.id, "delete")) return;
    try {
      const result = normalizeDeleteAliasResult(
        await tauriInvoke("delete_alias", { id: alias.id }),
      );
      showAutoSync(result.autoSync, "delete");
      setDeletedAliasId(alias.id);
      cancelDelete();
      setError(null);
      refresh();
    } catch (reason) {
      showRowError(localized((lang) => aliasSaveErrorMessage(reason, lang)));
    } finally {
      releaseRowBusy(alias.id);
    }
  };

  const requestDelete = (alias: AliasDto) => {
    if (busyAliasesRef.current[alias.id]) return;
    if (pendingDeleteId !== alias.id) {
      if (deleteTimer.current) clearTimeout(deleteTimer.current);
      setPendingDeleteId(alias.id);
      setDeleteArmed(false);
      deleteTimer.current = setTimeout(() => {
        setDeleteArmed(true);
        deleteTimer.current = null;
      }, DELETE_ARM_DELAY_MS);
      return;
    }
    if (!deleteArmed) return;
    void executeDelete(alias);
  };

  const saveAlias = async (draft: AliasDto): Promise<SaveAliasOutcome> => {
    try {
      const result = normalizeSaveAliasResult(
        wizard?.mode === "edit"
          ? await tauriInvoke("update_alias", { alias: mergeEditedAlias(wizard.alias, draft) })
          : await tauriInvoke("create_alias", { alias: createAliasPayload(draft) }),
      );
      if (!result.saved) {
        // Keep the wizard (and its draft) open; the preflight block offers the
        // shared setup flow. Nothing was written to the database.
        setError(null);
        return { error: null, preflight: result.preflight };
      }
      showAutoSync(result.autoSync, "save");
      cancelDelete();
      setWizard(null);
      setError(null);
      refresh();
      return { error: null, preflight: null };
    } catch (reason) {
      const message = String(reason);
      // Clear the previous success banner: this save did not succeed. The
      // wizard owns the error display while it is open; no page-level alert.
      setSyncAutoSync(null);
      return { error: message, preflight: null };
    }
  };

  const toggleEnabled = async (alias: AliasDto) => {
    if (!claimRowBusy(alias.id, "toggle")) return;
    try {
      // Enable/disable only flips the flag, matching the CLI enable/disable and
      // TUI toggle: a legacy record with a relative working directory stays
      // manageable under the default policy (no cwd revalidation).
      const result = normalizeSaveAliasResult(
        await tauriInvoke("set_alias_enabled", setAliasEnabledArgs(alias.id, !alias.enabled)),
      );
      if (!result.saved) {
        showRowError(localized((lang) => preflightMessage(result.preflight, lang)));
        return;
      }
      showAutoSync(result.autoSync, "toggle");
      cancelDelete();
      setError(null);
      refresh();
    } catch (reason) {
      showRowError(localized((lang) => aliasSaveErrorMessage(reason, lang)));
    } finally {
      releaseRowBusy(alias.id);
    }
  };

  const openConfigDir = async () => {
    setConfigDirError(null);
    try {
      await tauriInvoke("open_config_dir");
    } catch (reason) {
      setConfigDirError(localized((lang) => openConfigDirErrorMessage(reason, lang)));
    }
  };

  const filtered = usesFilteredSearch(query, selectedTags);
  const loadFailed = Boolean(error) && !loadSucceeded && !loading;
  const syncNotice = syncAutoSync ? autoSyncNotice(syncAutoSync, language, syncOperation) : null;

  return (
    <div data-testid="aliases-page" tabIndex={-1}>
      <div className="page-header">
        <h1 className="page-title" ref={titleRef} tabIndex={-1}>{t("aliases.title")}</h1>
        <div className="page-actions">
          {onOpenImport && (
            <>
              <button
                type="button"
                className="btn-secondary"
                onClick={onOpenImport}
                title={t("aliases.importHint")}
                aria-describedby="aliases-import-hint"
              >{t("aliases.import")}</button>
              <span id="aliases-import-hint" className="visually-hidden">{t("aliases.importHint")}</span>
            </>
          )}
          <button type="button" className="btn-add-alias" onClick={() => { cancelDelete(); setError(null); setSyncAutoSync(null); setWizard({ mode: "create" }); }}><Icon name="plus" size={16} />{t("aliases.add")}</button>
        </div>
      </div>
      {error && (
        <p
          ref={errorRef}
          className="form-error"
          role="alert"
          tabIndex={-1}
          data-testid="aliases-error"
        >
          {error.render(language, t)}
        </p>
      )}
      {!error && syncNotice && syncNotice.tone !== "none" && (
        <div
          className={`auto-sync-notice auto-sync-${syncNotice.tone}`}
          role={syncNotice.tone === "warning" ? "alert" : "status"}
          data-testid="auto-sync-notice"
        >
          <p>{syncNotice.text}</p>
          {syncNotice.reloadCommands.length > 0 && (
            <details>
              <summary>{t("autoSync.reloadTitle")}</summary>
              <ul>
                {syncNotice.reloadCommands.map((command) => (
                  <li key={command}><code>{command}</code></li>
                ))}
              </ul>
            </details>
          )}
        </div>
      )}
      <div className="alias-toolbar">
        <SearchBar
          query={query}
          fuzzy={fuzzy}
          limit={SEARCH_LIMIT}
          disabled={loadFailed}
          onChange={(value) => { setQuery(value.query); setFuzzy(value.fuzzy); }}
        />
        <TagFacet counts={tagCounts} selected={selectedTags} disabled={loadFailed} onChange={setSelectedTags} />
        <button
          type="button"
          className="btn-secondary"
          disabled={loadFailed || !aliasFiltersActive(query, fuzzy, selectedTags)}
          onClick={() => {
            const cleared = clearAliasFilters();
            setQuery(cleared.query);
            setFuzzy(cleared.fuzzy);
            setSelectedTags(cleared.tags);
          }}
        >
          {t("aliases.clearFilters")}
        </button>
      </div>
      <p className="visually-hidden" role="status" data-testid="alias-search-status">
        {searching ? t(loadingReason === "search" ? "aliases.searching" : "aliases.refreshing") : ""}
      </p>
      {loadFailed && (
        <div className="load-error-state" role="group" aria-labelledby="aliases-load-error-title" data-testid="aliases-load-error-state">
          <p id="aliases-load-error-title"><strong>{t("aliases.loadErrorTitle")}</strong></p>
          <p className="hint">{t("aliases.loadRecoveryHint")}</p>
          <div className="form-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={() => { setError(null); setConfigDirError(null); refresh(); }}
            >{t("aliases.retryLoad")}</button>
            <button
              type="button"
              onClick={() => void openConfigDir()}
            >{t("aliases.openConfigDir")}</button>
            {onOpenDoctor && (
              <button type="button" onClick={onOpenDoctor}>{t("aliases.goToDoctor")}</button>
            )}
          </div>
          {configDirError && (
            <p className="form-error" role="alert" data-testid="open-config-dir-error">
              {configDirError.render(language, t)}
            </p>
          )}
        </div>
      )}
      {!loading && loadSucceeded && aliases.length > 0 && (
        <p className="alias-count" data-testid="alias-count">{aliasCountLabel(aliases.length, language)}</p>
      )}
      {wizard && (
        <AliasWizard
          key={wizard.mode === "edit" ? wizard.alias.id : "create"}
          initial={wizard.mode === "edit" ? wizard.alias : undefined}
          tags={Object.keys(tagCounts)}
          onCancel={() => setWizard(null)}
          onSave={saveAlias}
          onOpenShellSetup={onOpenShellSetup}
          shellStatuses={shellStatuses}
          allowRelativePaths={allowRelativePaths}
        />
      )}
      {loading ? (
        <p className="alias-loading" role="status">{t("aliases.loading")}</p>
      ) : aliases.length === 0 ? (
        error || !loadSucceeded ? null : filtered ? (
          <ul className="alias-list" aria-busy={searching || undefined}><li className="alias-list-empty"><span>{t("aliases.noMatches")}</span></li></ul>
        ) : (
          <ul className="alias-list" aria-busy={searching || undefined}><li className="alias-list-empty"><Icon name="terminal" size={24} /><span>{t("aliases.empty")}</span></li></ul>
        )
      ) : (
        <>
          {filtered && aliases.length === SEARCH_LIMIT && (
            <p className="result-limit-notice" role="status" data-testid="result-limit-notice">
              {t("aliases.resultLimit", { limit: SEARCH_LIMIT })}
            </p>
          )}
          <AliasTable
            aliases={aliases}
            busyAliases={busyAliases}
            searching={searching}
            onEdit={(alias) => { cancelDelete(); setError(null); setSyncAutoSync(null); setWizard({ mode: "edit", alias }); }}
            onToggle={toggleEnabled}
            onDelete={requestDelete}
            onCancelDelete={cancelDelete}
            pendingDeleteId={pendingDeleteId}
            confirmDeleteDisabled={!deleteArmed}
            deletedAliasId={deletedAliasId}
            onDeleteFocusFallback={focusAliasesTitle}
          />
        </>
      )}
    </div>
  );
}

export function PlaceholderPage({ name }: { name: string }) {
  const { t } = useI18n();
  return <div className="placeholder-page">{t("placeholder.comingSoon", { name })}</div>;
}

export function App() {
  const [page, setPage] = useState<Page>("aliases");
  const [status, setStatus] = useState<StartupStatus | null>(null);
  const [statusError, setStatusError] = useState(false);
  const [dataVersion, setDataVersion] = useState(0);
  const [language, setLanguage] = useState<Language>(DEFAULT_LANGUAGE);
  const languageRef = useRef<Language>(DEFAULT_LANGUAGE);
  const baselineLanguageRef = useRef<Language>(DEFAULT_LANGUAGE);
  const settingsDirtyRef = useRef(false);
  const deferredExternalConfigRef = useRef(false);
  const [pendingExternalLanguage, setPendingExternalLanguage] = useState<Language | null>(null);
  const [externalSettings, setExternalSettings] = useState<Settings | null>(null);
  const [externalRefreshToken, setExternalRefreshToken] = useState(0);
  const [shellState, setShellState] = useState<ShellStartupState | null>(null);
  const [shellStateError, setShellStateError] = useState<string | null>(null);
  const [shellStateLoading, setShellStateLoading] = useState(true);
  const [showShellWizard, setShowShellWizard] = useState(false);
  const [ignoredShellWarnings, setIgnoredShellWarnings] = useState<string[]>([]);
  const [shellPanelToken, setShellPanelToken] = useState(0);
  const [shellRetrying, setShellRetrying] = useState(false);
  const shellRetryingRef = useRef(false);
  const startupRetryButtonRef = useRef<HTMLButtonElement | null>(null);
  const startupRetryFocusTargetRef = useRef<"page" | "retry" | "wizard" | null>(null);
  const [startupRetryFocusToken, setStartupRetryFocusToken] = useState(0);
  const syncPageRef = useRef<HTMLDivElement | null>(null);
  const pageAreaRef = useRef<HTMLElement | null>(null);
  const sectionNavRef = useRef<HTMLElement | null>(null);
  const focusSyncAfterNavigation = useRef(false);
  const focusPageHeading = useRef(false);
  const focusAfterWizardClose = useRef(false);
  const shellStateRequestRef = useRef(0);
  const shellRefreshTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const initialFirstRunPendingRef = useRef(true);

  const loadShellState = useCallback(async () => {
    // Only the newest startup probe may update state, error or loading; an
    // older response that resolves late is ignored (shell probing spawns
    // processes with per-shell timeouts, so overlap is possible).
    const request = ++shellStateRequestRef.current;
    setShellStateLoading(true);
    try {
      const state = normalizeShellStartupState(await tauriInvoke("shell_startup_state"));
      if (request !== shellStateRequestRef.current) return null;
      setShellState(state);
      setShellStateError(null);
      return state;
    } catch (reason) {
      if (request !== shellStateRequestRef.current) return null;
      setShellStateError(String(reason));
      return null;
    } finally {
      if (request === shellStateRequestRef.current) setShellStateLoading(false);
    }
  }, []);

  // Shared database readers (Aliases list/tag facets, Doctor) must re-read
  // after writes from other entry points. This token bump is cheap; shell
  // startup probing is scheduled separately below.
  const refreshSharedData = useCallback(() => {
    setDataVersion((value) => nextDataVersion(value));
  }, []);

  // Focus, visibility and page switches can fire back-to-back; one debounced
  // shell_startup_state probe serves them all instead of spawning the same
  // shell detection once per event.
  const scheduleShellStateRefresh = useCallback(() => {
    if (shellRefreshTimerRef.current !== null) return;
    shellRefreshTimerRef.current = setTimeout(() => {
      shellRefreshTimerRef.current = null;
      void loadShellState();
    }, SHELL_STATE_REFRESH_DEBOUNCE_MS);
  }, [loadShellState]);

  useEffect(() => () => {
    if (shellRefreshTimerRef.current !== null) {
      clearTimeout(shellRefreshTimerRef.current);
      shellRefreshTimerRef.current = null;
    }
  }, []);

  const invalidateAliasData = () => {
    refreshSharedData();
    scheduleShellStateRefresh();
  };

  const retryShellState = async () => {
    if (shellRetryingRef.current) return;
    shellRetryingRef.current = true;
    setShellRetrying(true);
    const state = await loadShellState();
    shellRetryingRef.current = false;
    setShellRetrying(false);
    if (state?.firstRun) {
      // Explicit Retry may reopen the first-run wizard and moves focus into
      // it; ordinary refreshes never reopen it once the first shell state was
      // observed (including after Skip/Close).
      setShowShellWizard(true);
      startupRetryFocusTargetRef.current = "wizard";
    } else {
      startupRetryFocusTargetRef.current = state ? "page" : "retry";
    }
    setStartupRetryFocusToken((value) => value + 1);
  };

  // The first non-null shell state opens the full wizard exactly once. This
  // includes a background refresh that recovers after the initial read failed
  // (the error banner offered Retry until then); after that first state is
  // observed, later refreshes never reopen the wizard following Skip/Close.
  useEffect(() => {
    if (!initialFirstRunPendingRef.current || !shellState) return;
    initialFirstRunPendingRef.current = false;
    if (shellState.firstRun) setShowShellWizard(true);
  }, [shellState]);

  const openShellSetup = () => {
    setShellPanelToken((value) => value + 1);
    setPage("settings");
  };

  const openImportPage = () => {
    focusSyncAfterNavigation.current = true;
    setPage("sync");
  };

  const i18n = useMemo<I18nContextValue>(() => ({
    language,
    setLanguage,
    t: (key, params) => translate(language, key, params),
  }), [language]);

  useEffect(() => {
    document.documentElement.lang = htmlLang(language);
  }, [language]);

  useEffect(() => {
    languageRef.current = language;
  }, [language]);

  useEffect(() => {
    let cancelled = false;
    // Default stays English when config cannot be read.
    tauriInvoke("config_get")
      .then((value) => {
        if (!cancelled) {
          const loaded = normalizeSettings(value as Settings);
          baselineLanguageRef.current = loaded.language;
          languageRef.current = loaded.language;
          setExternalSettings(loaded);
          setLanguage(normalizeSettings(value as Settings).language);
        }
      })
      .catch(() => undefined);
    return () => { cancelled = true; };
  }, []);

  // Window focus / returning to the tab re-reads the shared language mode so a
  // CLI/TUI change applies without a restart. While Settings is dirty, compare
  // the external snapshot against the persisted baseline (loaded Settings
  // language), never the live UI language which may hold an unsaved draft: an
  // unchanged external language is ignored, while a real external change is
  // deferred and re-read once the draft is saved or discarded.
  const refreshSharedConfig = useCallback(async () => {
    try {
      const value = normalizeSettings(await tauriInvoke("config_get"));
      const decision = decideExternalLanguage(
        settingsDirtyRef.current,
        value.language,
        baselineLanguageRef.current,
      );
      if (decision === "ignore") {
        if (deferredExternalConfigRef.current) {
          deferredExternalConfigRef.current = false;
          setPendingExternalLanguage(null);
        }
        return;
      }
      if (decision === "defer") {
        deferredExternalConfigRef.current = true;
        setPendingExternalLanguage(value.language);
        return;
      }
      baselineLanguageRef.current = value.language;
      deferredExternalConfigRef.current = false;
      languageRef.current = value.language;
      setPendingExternalLanguage(null);
      setLanguage(value.language);
      setExternalSettings(value);
      setExternalRefreshToken((token) => token + 1);
    } catch {
      // Keep the current language and state when config cannot be read.
    }
  }, []);

  useEffect(() => {
    const onFocus = () => {
      void refreshSharedConfig();
      refreshSharedData();
      scheduleShellStateRefresh();
    };
    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") {
        void refreshSharedConfig();
        refreshSharedData();
        scheduleShellStateRefresh();
      }
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [refreshSharedConfig, refreshSharedData, scheduleShellStateRefresh]);

  const handleSettingsDirtyChange = useCallback((dirty: boolean) => {
    settingsDirtyRef.current = dirty;
    if (!dirty && deferredExternalConfigRef.current) {
      // Always re-read the shared config on a clean transition when a deferred
      // external snapshot exists (even if it matched the live UI draft).
      void refreshSharedConfig();
    }
  }, [refreshSharedConfig]);

  const handleBaselineLanguageChange = useCallback((baseline: Language) => {
    baselineLanguageRef.current = baseline;
  }, []);

  // Keep the shared settings snapshot current after a Settings save so the
  // alias wizard immediately honours a changed allow_relative_paths value.
  const handleSettingsSaved = useCallback((saved: Settings) => {
    baselineLanguageRef.current = saved.language;
    languageRef.current = saved.language;
    setExternalSettings(saved);
  }, []);

  // Retry on the startup error banner keeps focus on the button while the
  // request runs; on success it lands on the current page heading, and on
  // failure back on the still-visible Retry button.
  useEffect(() => {
    if (startupRetryFocusToken === 0) return;
    const target = startupRetryFocusTargetRef.current;
    startupRetryFocusTargetRef.current = null;
    const active = document.activeElement;
    if (target === "wizard") {
      // The first-run wizard mounts and focuses its own title when focus was
      // lost; never pull focus away from a control the user moved to.
      if (focusIsLost(active, document.body)) document.getElementById("shell-setup-title")?.focus();
    } else if (target === "page") {
      // The banner unmounted; only move to the page heading when focus was
      // genuinely lost rather than moved elsewhere by the user mid-retry.
      if (focusIsLost(active, document.body)) {
        pageAreaRef.current?.querySelector<HTMLElement>(`[data-page="${page}"] h1`)?.focus();
      }
    } else if (target === "retry") {
      if (focusIsLost(active, document.body) || active === startupRetryButtonRef.current) {
        startupRetryButtonRef.current?.focus();
      }
    }
  }, [startupRetryFocusToken, page]);

  // Measure the sticky Settings section nav (it wraps at 320px/400% zoom);
  // CSS scroll-margin and revealInMainScroll share the same clearance.
  useEffect(() => {
    const nav = sectionNavRef.current;
    if (!nav) return;
    const measure = () => {
      const rect = nav.getBoundingClientRect();
      if (rect.height <= 0) return;
      const scroller = nav.closest<HTMLElement>(".main-scroll");
      if (!scroller) return;
      const top = parseFloat(getComputedStyle(nav).top) || 0;
      scroller.style.setProperty("--section-nav-offset", `${Math.round(rect.height + top + 14)}px`);
    };
    measure();
    let observer: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(measure);
      observer.observe(nav);
    }
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [page, language]);

  useEffect(() => {
    if (page === "sync" && focusSyncAfterNavigation.current) {
      focusSyncAfterNavigation.current = false;
      focusPageHeading.current = false;
      const fileButton = document.getElementById("import-file-choose") as HTMLButtonElement | null;
      const fileInput = document.getElementById("import-file-input") as HTMLInputElement | null;
      if (fileButton && !fileButton.disabled) fileButton.focus();
      else if (fileInput && !fileInput.disabled) fileInput.focus();
      else syncPageRef.current?.focus();
      return;
    }
    if (!focusPageHeading.current) return;
    focusPageHeading.current = false;
    // Sidebar navigation moves focus to the new page's heading.
    const heading = pageAreaRef.current?.querySelector<HTMLElement>(`[data-page="${page}"] h1`);
    heading?.focus();
  }, [page]);

  // Skipping or closing the first-run wizard unmounts the focused button, so
  // move focus to the current page heading once the wizard is gone.
  const closeShellWizard = () => {
    focusAfterWizardClose.current = true;
    setShowShellWizard(false);
    void loadShellState();
  };

  useEffect(() => {
    if (showShellWizard || !focusAfterWizardClose.current) return;
    focusAfterWizardClose.current = false;
    const heading = pageAreaRef.current?.querySelector<HTMLElement>(`[data-page="${page}"] h1`);
    heading?.focus();
  }, [showShellWizard, page]);

  useEffect(() => {
    tauriInvoke("startup_status").then((value) => setStatus(value as StartupStatus)).catch(() => setStatusError(true));
  }, []);

  useEffect(() => {
    void loadShellState();
  }, [loadShellState]);

  const ignoreShellWarning = (shell: string) => {
    setIgnoredShellWarnings((current) => (
      current.includes(shell) ? current : [...current, shell]
    ));
  };

  const refreshShellState = () => { void loadShellState(); };
  const hasStartupNotices = Boolean(pendingExternalLanguage || showShellWizard || shellState || shellStateError);

  return (
    <I18nContext.Provider value={i18n}>
      <div className="app-layout">
        <a
          className="skip-link"
          href="#main-content"
          onClick={(event) => {
            event.preventDefault();
            const main = pageAreaRef.current;
            if (!main) return;
            main.focus({ preventScroll: true });
            revealInMainScroll(main);
          }}
        >
          {i18n.t("nav.skipToMain")}
        </a>
        <nav className="sidebar" aria-label={i18n.t("nav.aria")}>
          <span className="sidebar-title">{i18n.t("app.title")}</span>
          <ul className="sidebar-nav">
            {NAV_ITEMS.map(({ id, labelKey }) => <li key={id}><button className={`sidebar-nav-item${page === id ? " active" : ""}`} onClick={() => { focusPageHeading.current = id !== page; if (id !== page) { refreshSharedData(); scheduleShellStateRefresh(); } setPage(id); }} aria-current={page === id ? "page" : undefined}>{i18n.t(labelKey)}</button></li>)}
          </ul>
        </nav>
        <div className="main-content">
          <div className="main-scroll">
          <main
            id="main-content"
            className={hasStartupNotices ? "page-area has-startup-notices" : "page-area"}
            ref={pageAreaRef}
            tabIndex={-1}
          >
          {pendingExternalLanguage && (
            <div className="shell-startup-banners" data-testid="language-deferred-notice">
              <div className="shell-banner shell-banner-warning" role="status">
                <p>{i18n.t("settings.externalLanguagePending")}</p>
              </div>
            </div>
          )}
          {showShellWizard && (
            <div className="shell-startup-banners" data-testid="shell-setup-banner">
              <ShellSetupWizard
                statuses={shellState?.shells ?? EMPTY_SHELL_STATUSES}
                loading={shellStateLoading}
                error={shellStateError}
                firstRun
                onRescan={() => void loadShellState()}
                onClose={closeShellWizard}
                onApplied={() => void loadShellState()}
              />
            </div>
          )}
          {!showShellWizard && shellState && (
            <ShellStartupBanner
              state={shellState}
              ignored={ignoredShellWarnings}
              onIgnore={ignoreShellWarning}
              onChanged={refreshShellState}
              onOpenSetup={openShellSetup}
            />
          )}
          {!showShellWizard && shellStateError && (
            <div className="shell-startup-banners" data-testid="shell-startup-error">
              <div className="shell-banner shell-banner-warning" role="alert">
                <div>
                  <strong>{i18n.t("shellSetup.startupErrorTitle")}</strong>
                  <p className="hint">{i18n.t("shellSetup.wizardFailed", { error: shellStateError })}</p>
                </div>
                <button
                  type="button"
                  ref={startupRetryButtonRef}
                  className="btn-secondary"
                  aria-label={i18n.t("shellSetup.retryAria")}
                  aria-busy={shellRetrying || undefined}
                  onClick={() => void retryShellState()}
                >
                  {i18n.t("shellSetup.retry")}
                </button>
                {shellRetrying && <p role="status" className="hint">{i18n.t("common.loading")}</p>}
              </div>
            </div>
          )}
            {/* Pages stay mounted so drafts survive navigation; inactive pages
                are hidden from layout, the accessibility tree, and tab order. */}
            <div hidden={page !== "aliases"} data-page="aliases"><AliasesPage refreshToken={dataVersion} externalRefreshToken={dataVersion} onOpenImport={openImportPage} onOpenShellSetup={openShellSetup} onOpenDoctor={() => setPage("doctor")} shellStatuses={shellState?.shells ?? EMPTY_SHELL_STATUSES} allowRelativePaths={externalSettings?.allow_relative_paths ?? false} /></div>
            <div hidden={page !== "sync"} data-page="sync" ref={syncPageRef} tabIndex={-1}>
              <div className="page-header">
                <h1 className="page-title" tabIndex={-1}>{i18n.t("sync.title")}</h1>
              </div>
              {/* Sync is the page's primary action; Import is secondary below it. */}
              <GeneratedFilePanel /><ImportPanel onImported={invalidateAliasData} />
            </div>
            <div hidden={page !== "doctor"} data-page="doctor"><DoctorPanel active={page === "doctor"} refreshToken={dataVersion} onSharedDataChanged={refreshShellState} /></div>
            <div hidden={page !== "settings"} data-page="settings">
              <div className="page-header">
                <h1 id="settings-title" className="page-title" tabIndex={-1}>{i18n.t("settings.title")}</h1>
              </div>
              <nav className="page-section-nav" aria-label={i18n.t("settings.navAria")} ref={sectionNavRef}>
                {SETTINGS_SECTIONS.map((section) => (
                  <a
                    key={section.id}
                    href={`#${section.id}`}
                    onClick={(event) => {
                      event.preventDefault();
                      revealSettingsSection(section.id);
                    }}
                  >
                    {i18n.t(section.labelKey)}
                  </a>
                ))}
              </nav>
              <SettingsPanel
                focusShellsToken={shellPanelToken}
                onShellsChanged={refreshShellState}
                shellStatuses={shellState?.shells ?? EMPTY_SHELL_STATUSES}
                active={page === "settings"}
                externalRefreshToken={externalRefreshToken}
                externalSettings={externalSettings}
                onDirtyChange={handleSettingsDirtyChange}
                onBaselineLanguageChange={handleBaselineLanguageChange}
                onSettingsSaved={handleSettingsSaved}
              />
              <UninstallPanel onUninstalled={invalidateAliasData} />
            </div>
          </main>
          </div>
          <StatusDrawer status={status} error={statusError} />
        </div>
      </div>
    </I18nContext.Provider>
  );
}
