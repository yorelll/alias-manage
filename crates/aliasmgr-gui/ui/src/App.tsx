import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import "./styles.css";
import { AliasTable } from "./components/AliasTable";
import { SearchBar } from "./components/SearchBar";
import { TagFacet } from "./components/TagFacet";
import { AliasWizard } from "./components/AliasWizard";
import { DoctorPanel } from "./components/DoctorPanel";
import { GeneratedFilePanel } from "./components/GeneratedFilePanel";
import { ImportPanel } from "./components/ImportPanel";
import { ExportDialog } from "./components/ExportDialog";
import { SettingsPanel } from "./components/SettingsPanel";
import { ShellSetupWizard } from "./components/ShellSetupWizard";
import { ShellStartupBanner } from "./components/ShellStartupBanner";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { EmptyState } from "./components/EmptyState";
import { PageHeader } from "./components/PageHeader";
import { StatusDot } from "./components/Badge";
import { ToastProvider, useToast } from "./components/Toast";
import { Icon } from "./components/Icon";
import type { IconName } from "./components/Icon";
import type { AliasDto, AliasRowAction, AutoSync, AutoSyncOperation, FooterShellHealth, LocalizedMessage, SaveAliasOutcome, Settings, ShellStartupState, ShellStatus } from "./lib";
import {
  type StartupStatus,
  type Page,
  NAV_ITEMS,
  aliasCountLabel,
  aliasSaveErrorMessage,
  autoSyncNotice,
  autoSyncToastText,
  copyToClipboard,
  createAliasPayload,
  aliasFiltersActive,
  isImeComposing,
  claimAliasBusy,
  clearAliasFilters,
  focusIsLost,
  localized,
  releaseAliasBusy,
  decideExternalLanguage,
  footerShellHealth,
  footerShellHealthLabel,
  mergeEditedAlias,
  nextDataVersion,
  normalizeDeleteAliasResult,
  normalizeDoctorFindings,
  normalizeSaveAliasResult,
  normalizeSettings,
  normalizeShellStartupState,
  openConfigDirErrorMessage,
  preflightMessage,
  retainAutoSyncNoticeOnExternalRefresh,
  searchAliasesArgs,
  setAliasEnabledArgs,
  revealInMainScroll,
  severityCounts,
  statusShellText,
  statusSummaryText,
  storageErrorMessage,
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
/** Stable empty identity so status-sharing effects do not refetch every render. */
const EMPTY_SHELL_STATUSES: ShellStatus[] = [];
const NAV_ICONS: Record<Page, IconName> = {
  aliases: "list",
  sync: "refresh",
  doctor: "stethoscope",
  settings: "settings",
};
const NAV_GROUPS: ReadonlyArray<{ id: string; labelKey: "nav.groupWorkspace" | "nav.groupSystem"; items: readonly Page[] }> = [
  { id: "workspace", labelKey: "nav.groupWorkspace", items: ["aliases", "sync", "doctor"] },
  { id: "system", labelKey: "nav.groupSystem", items: ["settings"] },
];

type WizardState = { mode: "create" } | { mode: "edit"; alias: AliasDto };
type StatusFilter = "all" | "enabled" | "disabled";

/**
 * Sidebar footer status: compact dot + label that opens a popover with the
 * version, detected shells and the config folder (copy path / open folder).
 */
function SidebarStatus({ status, error, shellHealth = null }: { status: StartupStatus | null; error: boolean; shellHealth?: FooterShellHealth | null }) {
  const { language, t } = useI18n();
  const toast = useToast();
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      // A modal's Escape/IME handling wins; never close the status popover (or
      // steal Escape from a dialog that is already handling it).
      if (event.defaultPrevented || isImeComposing(event)) return;
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const copyPath = async () => {
    if (!status) return;
    try {
      await copyToClipboard(status.config_directory, language);
      toast.push({ tone: "success", message: localized((_lang, translateFn) => translateFn("status.configCopied")) });
    } catch (reason) {
      toast.push({ tone: "danger", message: localized((_lang, translateFn) => translateFn("status.copyFailed", { error: String(reason) })) });
    }
  };

  const openFolder = async () => {
    try {
      await tauriInvoke("open_config_dir");
    } catch (reason) {
      toast.push({ tone: "danger", message: localized((lang, translateFn) => openConfigDirErrorMessage(reason, lang)) });
    }
  };

  // The footer mirrors the startup banner health instead of always claiming
  // "Shells ready": issues show a count, an unconfigured install says so.
  const tone: "success" | "warning" | "danger" | "neutral" = shellHealth
    ? shellHealth.state === "ready"
      ? "success"
      : shellHealth.state === "issues"
        ? "warning"
        : "neutral"
    : status
      ? "success"
      : error
        ? "danger"
        : "neutral";
  const label = shellHealth
    ? footerShellHealthLabel(shellHealth, language)
    : status
      ? t("status.footerReady")
      : error
        ? t("status.footerUnavailable")
        : t("common.loading");

  return (
    <div className="sidebar-footer" ref={rootRef}>
      <button
        type="button"
        className="sidebar-status-button"
        data-testid="sidebar-status"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls="sidebar-status-popover"
        title={statusSummaryText(status, error, language)}
        onClick={() => setOpen((value) => !value)}
      >
        <StatusDot tone={tone} />
        <span className="sidebar-status-label">{label}</span>
        <Icon name={open ? "chevron-down" : "chevron-up"} size={12} />
      </button>
      {status && <span className="sidebar-version">v{status.version}</span>}
      {open && (
        <div
          id="sidebar-status-popover"
          className="status-popover"
          role="dialog"
          aria-label={t("status.openDetails")}
          data-testid="status-popover"
        >
          {error ? (
            <p className="status-unavailable" role="alert">{t("status.startupUnavailable")}</p>
          ) : status ? (
            <>
              <dl className="status-popover-grid">
                <dt className="status-label">{t("status.version")}</dt><dd className="status-value">{status.version}</dd>
                <dt className="status-label">{t("status.shell")}</dt><dd className="status-value">{statusShellText(status, language)}</dd>
                <dt className="status-label">{t("status.configDir")}</dt><dd className="status-value mono">{status.config_directory}</dd>
              </dl>
              <div className="status-popover-actions">
                <button type="button" className="btn-secondary btn-sm" onClick={() => void copyPath()}>
                  <Icon name="copy" size={14} />
                  <span>{t("status.copyConfigPath")}</span>
                </button>
                <button type="button" className="btn-secondary btn-sm" onClick={() => void openFolder()}>
                  <Icon name="folder" size={14} />
                  <span>{t("status.openConfigFolder")}</span>
                </button>
              </div>
            </>
          ) : (
            <p className="hint">{t("status.configNotReady")}</p>
          )}
        </div>
      )}
    </div>
  );
}

function Sidebar({
  page,
  onNavigate,
  doctorAlerts,
  status,
  statusError,
  shellHealth = null,
}: {
  page: Page;
  onNavigate: (page: Page) => void;
  doctorAlerts: number;
  status: StartupStatus | null;
  statusError: boolean;
  shellHealth?: FooterShellHealth | null;
}) {
  const { t } = useI18n();
  return (
    <nav className="sidebar" aria-label={t("nav.aria")}>
      <div className="sidebar-brand">
        <span className="sidebar-logo" aria-hidden="true"><Icon name="terminal" size={18} /></span>
        <span className="sidebar-brand-text">{t("app.title")}</span>
      </div>
      <div className="sidebar-groups">
        {NAV_GROUPS.map((group) => (
          <div className="sidebar-group" key={group.id}>
            <span className="sidebar-group-label">{t(group.labelKey)}</span>
            <ul className="sidebar-nav">
              {NAV_ITEMS.filter((item) => group.items.includes(item.id)).map(({ id, labelKey }) => (
                <li key={id}>
                  <button
                    type="button"
                    className={`sidebar-nav-item${page === id ? " active" : ""}`}
                    onClick={() => onNavigate(id)}
                    aria-current={page === id ? "page" : undefined}
                  >
                    <Icon name={NAV_ICONS[id]} size={16} />
                    <span className="sidebar-nav-label">{t(labelKey)}</span>
                    {id === "doctor" && doctorAlerts > 0 && (
                      <span className="nav-badge" aria-label={t("nav.doctorAlertAria", { count: doctorAlerts })}>
                        {doctorAlerts}
                      </span>
                    )}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
      <div className="sidebar-spacer" />
      <SidebarStatus status={status} error={statusError} shellHealth={shellHealth} />
    </nav>
  );
}

export function AliasesPage({ refreshToken = 0, externalRefreshToken = 0, onOpenImport, onOpenShellSetup, onOpenDoctor, shellStatuses = [], allowRelativePaths = false }: { refreshToken?: number; externalRefreshToken?: number; onOpenImport?: () => void; onOpenShellSetup?: () => void; onOpenDoctor?: () => void; shellStatuses?: ShellStatus[]; allowRelativePaths?: boolean }) {
  const { language, t } = useI18n();
  const toast = useToast();
  const [aliases, setAliases] = useState<AliasDto[]>([]);
  const [tagCounts, setTagCounts] = useState<Record<string, number>>({});
  const [query, setQuery] = useState("");
  const [fuzzy, setFuzzy] = useState(false);
  const [selectedTags, setSelectedTags] = useState<string[]>([]);
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("all");
  const [wizard, setWizard] = useState<WizardState | null>(null);
  const [pendingDelete, setPendingDelete] = useState<AliasDto | null>(null);
  const [deleteError, setDeleteError] = useState<LocalizedMessage | null>(null);
  const [deletedAliasId, setDeletedAliasId] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadSucceeded, setLoadSucceeded] = useState(false);
  const [loadErrorDetail, setLoadErrorDetail] = useState<string | null>(null);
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
  const hasLoaded = useRef(false);
  const busyAliasesRef = useRef<Record<string, AliasRowAction>>({});
  const titleRef = useRef<HTMLHeadingElement | null>(null);
  const errorRef = useRef<HTMLParagraphElement | null>(null);
  const focusAliasesTitle = useCallback(() => { titleRef.current?.focus(); }, []);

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
          setLoadErrorDetail(null);
          setError(null);
        }
      } catch (reason) {
        if (!cancelled) {
          setLoadSucceeded(false);
          setLoadErrorDetail(String(reason));
          // Map raw database/I/O errors to short localized copy; the raw text
          // stays available inside the recovery card's technical details.
          setError(localized((lang) => storageErrorMessage(reason, lang).message));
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
        if (!cancelled) {
          setLoadErrorDetail(String(reason));
          setError(localized((_lang, t) => t("aliases.loadError", { error: storageErrorMessage(reason, _lang).message })));
        }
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
    setPendingDelete(null);
    setDeleteError(null);
  };

  const showAutoSync = (autoSync: AutoSync, operation: AutoSyncOperation = "save") => {
    const notice = autoSyncNotice(autoSync, language, operation);
    if (notice.tone === "ok") {
      // Successful auto-sync feedback is a toast; the inline notice area is
      // reserved for warnings that need attention.
      toast.push({
        tone: "success",
        message: localized((lang) => autoSyncToastText(autoSync, operation, lang)),
      });
      setSyncAutoSync(null);
      return;
    }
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
      // Keep the AlertDialog open and show the failure inside it: the page
      // alert is inert/aria-hidden while the modal is open.
      setDeleteError(localized((lang) => aliasSaveErrorMessage(reason, lang)));
      showRowError(localized((lang) => aliasSaveErrorMessage(reason, lang)));
    } finally {
      releaseRowBusy(alias.id);
    }
  };

  const requestDelete = (alias: AliasDto) => {
    if (busyAliasesRef.current[alias.id]) return;
    setDeleteError(null);
    setPendingDelete(alias);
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
      if (autoSyncNotice(result.autoSync, language, "save").tone === "none") {
        // Auto-sync was not attempted (for example no shell needs a file yet):
        // still confirm the save with a toast that includes the alias name.
        const editing = wizard?.mode === "edit";
        const savedName = draft.name;
        toast.push({
          tone: "success",
          message: localized((_lang, translateFn) => translateFn(
            editing ? "wizard.editSaveToast" : "wizard.savingToast",
            { name: savedName },
          )),
        });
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

  const clearFilters = () => {
    const cleared = clearAliasFilters();
    setQuery(cleared.query);
    setFuzzy(cleared.fuzzy);
    setSelectedTags(cleared.tags);
    setStatusFilter("all");
  };

  const filtersOn = aliasFiltersActive(query, fuzzy, selectedTags) || statusFilter !== "all";
  const filtered = usesFilteredSearch(query, selectedTags) || statusFilter !== "all";
  const displayAliases = statusFilter === "all"
    ? aliases
    : aliases.filter((alias) => (statusFilter === "enabled" ? alias.enabled : !alias.enabled));
  const loadFailed = Boolean(error) && !loadSucceeded && !loading;
  const syncNotice = syncAutoSync ? autoSyncNotice(syncAutoSync, language, syncOperation) : null;

  return (
    <div data-testid="aliases-page" tabIndex={-1}>
      <PageHeader
        title={t("aliases.title")}
        subtitle={t("aliases.subtitle")}
        titleRef={titleRef}
        actions={(
          <>
            {onOpenImport && (
              <>
                <button
                  type="button"
                  className="btn-secondary"
                  onClick={onOpenImport}
                  title={t("aliases.importHint")}
                  aria-describedby="aliases-import-hint"
                >
                  <Icon name="upload" size={14} />
                  <span>{t("aliases.importAliases")}</span>
                </button>
                <span id="aliases-import-hint" className="visually-hidden">{t("aliases.importHint")}</span>
              </>
            )}
            <button type="button" className="btn-primary btn-add-alias" onClick={() => { cancelDelete(); setError(null); setSyncAutoSync(null); setWizard({ mode: "create" }); }}><Icon name="plus" size={16} />{t("aliases.add")}</button>
          </>
        )}
      />
      {error && !loadFailed && (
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
        <div className="alias-toolbar-filters">
          <SearchBar
            query={query}
            fuzzy={fuzzy}
            limit={SEARCH_LIMIT}
            disabled={loadFailed}
            onChange={(value) => { setQuery(value.query); setFuzzy(value.fuzzy); }}
          />
          <TagFacet counts={tagCounts} selected={selectedTags} disabled={loadFailed} onChange={setSelectedTags} />
          <label className="filter-select-wrap">
            <Icon name="sliders" size={14} />
            <select
              className="filter-select"
              name="alias-status-filter"
              aria-label={t("aliases.statusFilter")}
              value={statusFilter}
              disabled={loadFailed}
              onChange={(event) => setStatusFilter(event.target.value as StatusFilter)}
            >
              <option value="all">{t("aliases.statusAll")}</option>
              <option value="enabled">{t("aliases.statusEnabled")}</option>
              <option value="disabled">{t("aliases.statusDisabled")}</option>
            </select>
          </label>
          {filtersOn && (
            <button
              type="button"
              className="btn-ghost btn-sm alias-reset-filters"
              disabled={loadFailed}
              onClick={clearFilters}
            >
              {t("aliases.clearFilters")}
            </button>
          )}
        </div>
        {!loading && loadSucceeded && aliases.length > 0 && (
          <p className="alias-count" data-testid="alias-count" role="status">{aliasCountLabel(displayAliases.length, language)}</p>
        )}
      </div>
      <p className="visually-hidden" role="status" data-testid="alias-search-status">
        {searching ? t(loadingReason === "search" ? "aliases.searching" : "aliases.refreshing") : ""}
      </p>
      {loadFailed && (
        <div className="load-error-state" role="group" aria-labelledby="aliases-load-error-title" data-testid="aliases-load-error-state">
          <p id="aliases-load-error-title" role="alert" className="load-error-title"><strong>{t("aliases.loadErrorTitle")}</strong></p>
          {error && <p className="load-error-message">{error.render(language, t)}</p>}
          <p className="hint">{t("aliases.loadRecoveryHint")}</p>
          <div className="form-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={() => { setError(null); setLoadErrorDetail(null); setConfigDirError(null); refresh(); }}
            >{t("aliases.retryLoad")}</button>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => void openConfigDir()}
            >{t("aliases.openConfigDir")}</button>
            {onOpenDoctor && (
              <button type="button" className="btn-secondary" onClick={onOpenDoctor}>{t("aliases.goToDoctor")}</button>
            )}
          </div>
          {configDirError && (
            <p className="form-error" role="alert" data-testid="open-config-dir-error">
              {configDirError.render(language, t)}
            </p>
          )}
          {loadErrorDetail && (
            <details className="error-details">
              <summary>{t("common.technicalDetails")}</summary>
              <pre className="code-block">{loadErrorDetail}</pre>
            </details>
          )}
        </div>
      )}
      {wizard && (
        <AliasWizard
          key={wizard.mode === "edit" ? wizard.alias.id : "create"}
          initial={wizard.mode === "edit" ? wizard.alias : undefined}
          tags={Object.keys(tagCounts)}
          onCancel={() => setWizard(null)}
          onSave={saveAlias}
          onReloaded={(reloaded) => setWizard((current) => (
            current && current.mode === "edit" ? { mode: "edit", alias: reloaded } : current
          ))}
          // Close the modal before leaving for Settings: its Modal makes every
          // sibling (including the page we are about to show) inert, so it
          // must unmount before navigation.
          onOpenShellSetup={onOpenShellSetup ? () => { setWizard(null); onOpenShellSetup(); } : undefined}
          shellStatuses={shellStatuses}
          allowRelativePaths={allowRelativePaths}
        />
      )}
      {pendingDelete && (
        <ConfirmDialog
          title={t("table.deleteTitle", { name: pendingDelete.name })}
          description={t("table.deleteBody")}
          confirmLabel={t("table.deleteConfirm")}
          busyLabel={t("table.deleting")}
          cancelLabel={t("common.cancel")}
          busy={busyAliases[pendingDelete.id] === "delete"}
          error={deleteError ? deleteError.render(language, t) : null}
          onConfirm={() => void executeDelete(pendingDelete)}
          onCancel={cancelDelete}
          testId="delete-alias-dialog"
        />
      )}
      {loading ? (
        <div className="alias-skeleton" role="status" aria-label={t("aliases.skeletonAria")}>
          <p className="visually-hidden">{t("aliases.loading")}</p>
          {[0, 1, 2, 3, 4].map((row) => (
            <div className="skeleton-row" key={row} aria-hidden="true">
              <span className="skeleton-bar skeleton-wide" />
              <span className="skeleton-bar" />
              <span className="skeleton-bar skeleton-short" />
            </div>
          ))}
        </div>
      ) : displayAliases.length === 0 ? (
        error || !loadSucceeded ? null : filtered ? (
          <EmptyState
            icon="search"
            title={t("aliases.noMatches")}
            action={<button type="button" className="btn-secondary" onClick={clearFilters}>{t("aliases.clearFilters")}</button>}
          />
        ) : (
          <EmptyState
            icon="terminal"
            title={t("aliases.emptyTitle")}
            description={t("aliases.emptyDescription")}
            action={(
              <div className="empty-state-actions">
                <button type="button" className="btn-primary btn-add-alias" onClick={() => { cancelDelete(); setError(null); setSyncAutoSync(null); setWizard({ mode: "create" }); }}>
                  <Icon name="plus" size={16} />
                  <span>{t("aliases.add")}</span>
                </button>
                {onOpenImport && (
                  <button type="button" className="btn-secondary" onClick={onOpenImport}>
                    <Icon name="upload" size={14} />
                    <span>{t("aliases.importAliases")}</span>
                  </button>
                )}
              </div>
            )}
          />
        )
      ) : (
        <>
          {filtered && aliases.length === SEARCH_LIMIT && (
            <p className="result-limit-notice" role="status" data-testid="result-limit-notice">
              {t("aliases.resultLimit", { limit: SEARCH_LIMIT })}
            </p>
          )}
          <AliasTable
            aliases={displayAliases}
            busyAliases={busyAliases}
            searching={searching}
            onEdit={(alias) => { cancelDelete(); setError(null); setSyncAutoSync(null); setWizard({ mode: "edit", alias }); }}
            onToggle={toggleEnabled}
            onDelete={requestDelete}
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
  const focusPageHeading = useRef(false);
  const focusAfterWizardClose = useRef(false);
  const shellStateRequestRef = useRef(0);
  const shellRefreshTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const initialFirstRunPendingRef = useRef(true);
  const [doctorAlerts, setDoctorAlerts] = useState(0);
  const [importOpen, setImportOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);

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

  // The sidebar Doctor badge is advisory: errors + warnings from the shared
  // doctor_status probe, refreshed with shared data and page switches.
  const refreshDoctorAlerts = useCallback(async () => {
    try {
      const findings = normalizeDoctorFindings(await tauriInvoke("doctor_status"));
      const counts = severityCounts(findings);
      setDoctorAlerts((counts.error ?? 0) + (counts.warning ?? 0));
    } catch {
      // Doctor shows load errors; the sidebar count simply stays stale.
    }
  }, []);

  useEffect(() => {
    void refreshDoctorAlerts();
  }, [refreshDoctorAlerts, dataVersion, page]);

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

  const openImportDialog = () => setImportOpen(true);

  const navigate = (id: Page) => {
    focusPageHeading.current = id !== page;
    if (id !== page) { refreshSharedData(); scheduleShellStateRefresh(); }
    setPage(id);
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

  useEffect(() => {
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

  const refreshShellState = () => {
    void loadShellState();
    void refreshDoctorAlerts();
  };
  const hasStartupNotices = Boolean(pendingExternalLanguage || showShellWizard || shellState || shellStateError);

  return (
    <I18nContext.Provider value={i18n}>
      <ToastProvider>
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
          <Sidebar
            page={page}
            onNavigate={navigate}
            doctorAlerts={doctorAlerts}
            status={status}
            statusError={statusError}
            shellHealth={footerShellHealth(shellState)}
          />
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
                <div className="shell-banner shell-banner-info" role="status">
                  <div className="shell-banner-body">
                    <p>{i18n.t("settings.externalLanguagePending")}</p>
                  </div>
                </div>
              </div>
            )}
            {showShellWizard && (
              <div data-testid="shell-setup-banner">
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
            {!showShellWizard && shellStateError && page !== "doctor" && (
              <div className="shell-startup-banners" data-testid="shell-startup-error">
                <div className="shell-banner shell-banner-warning" role="alert">
                  <div className="shell-banner-body">
                    <strong className="shell-banner-title"><Icon name="alert-triangle" size={16} /><span>{i18n.t("shellSetup.startupErrorTitle")}</span></strong>
                    <p className="hint">{i18n.t("shellSetup.wizardFailed", { error: storageErrorMessage(shellStateError, language).message })}</p>
                  </div>
                  <button
                    type="button"
                    ref={startupRetryButtonRef}
                    className="btn-secondary btn-sm"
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
              <div hidden={page !== "aliases"} data-page="aliases"><AliasesPage refreshToken={dataVersion} externalRefreshToken={dataVersion} onOpenImport={openImportDialog} onOpenShellSetup={openShellSetup} onOpenDoctor={() => setPage("doctor")} shellStatuses={shellState?.shells ?? EMPTY_SHELL_STATUSES} allowRelativePaths={externalSettings?.allow_relative_paths ?? false} /></div>
              <div hidden={page !== "sync"} data-page="sync" ref={syncPageRef} tabIndex={-1}>
                <PageHeader title={i18n.t("sync.title")} subtitle={i18n.t("sync.subtitle")} />
                <GeneratedFilePanel />
              </div>
              <div hidden={page !== "doctor"} data-page="doctor"><DoctorPanel active={page === "doctor"} refreshToken={dataVersion} onSharedDataChanged={refreshShellState} /></div>
              <div hidden={page !== "settings"} data-page="settings">
                <PageHeader title={i18n.t("settings.title")} titleId="settings-title" />
                <SettingsPanel
                  focusShellsToken={shellPanelToken}
                  onShellsChanged={refreshShellState}
                  shellStatuses={shellState?.shells ?? EMPTY_SHELL_STATUSES}
                  active={page === "settings"}
                  externalRefreshToken={externalRefreshToken}
                  externalSettings={externalSettings}
                  externalLanguagePending={pendingExternalLanguage !== null}
                  onDirtyChange={handleSettingsDirtyChange}
                  onBaselineLanguageChange={handleBaselineLanguageChange}
                  onSettingsSaved={handleSettingsSaved}
                  onOpenImport={openImportDialog}
                  onOpenExport={() => setExportOpen(true)}
                  onUninstalled={invalidateAliasData}
                />
              </div>
            </main>
            </div>
          </div>
        </div>
        {importOpen && <ImportPanel onClose={() => setImportOpen(false)} onImported={invalidateAliasData} />}
        {exportOpen && <ExportDialog onClose={() => setExportOpen(false)} />}
      </ToastProvider>
    </I18nContext.Provider>
  );
}
