import { useCallback, useEffect, useRef, useState } from "react";
import type {
  LoaderAction,
  LoaderActionOutcome,
  LoaderActionPlan,
  LocalizedMessage,
  ShellPathOverride,
  ShellSetupOutcome,
  ShellSetupPlan,
  ShellStatus,
  StatusAnnouncement,
} from "../lib";
import {
  displayHomePath,
  focusIsLost,
  loaderActionErrorMessage,
  loaderActionOutcomeLines,
  localized,
  normalizeLoaderActionOutcome,
  normalizeLoaderActionPlan,
  normalizeShellSetupOutcome,
  normalizeShellSetupPlan,
  normalizeShellStatuses,
  revealInMainScroll,
  nextStatusAnnouncement,
  resolveBusyTrigger,
  shellLabel,
  shellLoaderActionArgs,
  shellLoaderLabel,
  shellOptionState,
  shellOptionStateLabel,
  shellSetShellEnabledArgs,
  shellSetupArgs,
  shellSetupOutcomeLines,
  shellSourceLabel,
  setupErrorMessage,
  setupOutcomeLoaderErrorText,
  stickySectionOffset,
  storageErrorMessage,
  tauriInvoke,
} from "../lib";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Badge } from "./Badge";
import type { BadgeTone } from "./Badge";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { Menu } from "./Menu";
import { ShellLoaderDialog } from "./ShellLoaderDialog";
import { Switch } from "./Switch";

interface ShellSettingsPanelProps {
  /** Bumped by "Open shell setup" so the panel scrolls into view and focuses. */
  focusToken?: number;
  /** Notify the app so startup banners refresh after enable/disable/setup. */
  onChanged?: () => void;
  /** Status rows already loaded by App; avoids a second startup probe. */
  initialStatuses?: ShellStatus[];
  /** Only fetch when the Settings page is visible. */
  active?: boolean;
}

/** Settings panel for enable/disable, rescan, path overrides and re-setup. */
export function ShellSettingsPanel({
  focusToken = 0,
  onChanged,
  initialStatuses = [],
  active = true,
}: ShellSettingsPanelProps) {
  const { language, t } = useI18n();
  const latest = useLatestI18n();
  const [statuses, setStatuses] = useState<ShellStatus[]>(() => normalizeShellStatuses(initialStatuses));
  // A non-empty initial snapshot is adopted in place below, so no scan runs
  // for it; only an empty snapshot needs to show loading until shell_status.
  const [loading, setLoading] = useState(initialStatuses.length === 0);
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [notice, setNotice] = useState<LocalizedMessage | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [overrides, setOverrides] = useState<Record<string, ShellPathOverride>>({});
  const [plan, setPlan] = useState<ShellSetupPlan | null>(null);
  const [outcome, setOutcome] = useState<ShellSetupOutcome | null>(null);
  const [loaderPlan, setLoaderPlan] = useState<LoaderActionPlan | null>(null);
  const [loaderOutcome, setLoaderOutcome] = useState<LoaderActionOutcome | null>(null);
  const [loaderError, setLoaderError] = useState<LocalizedMessage | null>(null);
  const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);
  const [resultAnnouncement, setResultAnnouncement] = useState<StatusAnnouncement | null>(null);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const loaderOpenerRef = useRef<HTMLElement | null>(null);
  const previewSlot = useRef<0 | 1>(0);
  const resultSlot = useRef<0 | 1>(0);
  const panelRef = useRef<HTMLElement | null>(null);
  const rescanButtonRef = useRef<HTMLButtonElement | null>(null);
  const firstEditorInputRef = useRef<HTMLInputElement | null>(null);
  const actionFocusRef = useRef<BusyFocusRequest | null>(null);
  const rescanFocusRef = useRef<BusyFocusRequest | null>(null);
  const editorTriggerRef = useRef<HTMLElement | null>(null);
  const returnEditorFocusRef = useRef<HTMLElement | null>(null);
  const editorFocusRef = useRef<string | null>(null);
  const [editorFocusToken, setEditorFocusToken] = useState(0);
  const [editorError, setEditorError] = useState<LocalizedMessage | null>(null);
  const [editorErrorToken, setEditorErrorToken] = useState(0);
  const editorErrorRef = useRef<HTMLParagraphElement | null>(null);
  // The last App snapshot this panel adopted. Comparing references (rather
  // than only the editing/busy flags) keeps a local Rescan/Disable result from
  // being reverted by the unchanged prop when busy clears.
  const lastAdoptedStatuses = useRef<ShellStatus[] | null>(
    initialStatuses.length > 0 ? initialStatuses : null,
  );

  // Resolved hidden announcements are dropped on a language switch so they
  // neither linger nor replay; notices/errors are stored as LocalizedMessage
  // and re-render in the new language instead of being silently discarded.
  useEffect(() => {
    setPreviewAnnouncement(null);
    setResultAnnouncement(null);
  }, [language]);

  // Row actions disable their own trigger; once the action settles, return
  // focus to that trigger (or the row/rescan fallback) when it was lost.
  useBusyFocus(busy !== null, actionFocusRef);
  useBusyFocus(loading, rescanFocusRef);

  // Opening the path editor is an explicit user action, so its first field
  // takes focus even when another control held it before the click.
  useEffect(() => {
    const shell = editorFocusRef.current;
    if (!shell) return;
    editorFocusRef.current = null;
    firstEditorInputRef.current?.focus();
  }, [editorFocusToken]);

  // Editor validation errors render next to the path inputs and receive focus
  // with a scroll into view, instead of appearing at the top of the panel far
  // from the control that caused them.
  useEffect(() => {
    if (editorErrorToken === 0) return;
    const element = editorErrorRef.current;
    if (!element) return;
    element.focus({ preventScroll: true });
    revealInMainScroll(element, stickySectionOffset(element));
  }, [editorErrorToken]);

  const showEditorError = (message: LocalizedMessage) => {
    setEditorError(message);
    setEditorErrorToken((value) => value + 1);
  };

  // Closing the editor unmounts the focused Cancel button; return focus to
  // the row action that opened it unless the user moved on.
  useEffect(() => {
    if (editing !== null) return;
    const opener = returnEditorFocusRef.current;
    if (!opener) return;
    returnEditorFocusRef.current = null;
    if (!focusIsLost(document.activeElement, document.body)) return;
    if (opener.isConnected && !(opener as HTMLButtonElement).disabled) opener.focus();
  }, [editing]);

  const rowActionButton = (shell: string): HTMLButtonElement | null => {
    const rows = panelRef.current?.querySelectorAll<HTMLElement>(".shell-row") ?? [];
    for (const row of Array.from(rows)) {
      if (row.dataset.shell === shell) {
        return row.querySelector<HTMLButtonElement>(".shell-row-switch .switch")
          ?? row.querySelector<HTMLButtonElement>(".menu-trigger")
          ?? row.querySelector<HTMLButtonElement>("button");
      }
    }
    return null;
  };

  const rememberActionFocus = (trigger: Element | null, shell?: string) => {
    actionFocusRef.current = {
      target: resolveBusyTrigger(trigger),
      fallback: () => (shell ? rowActionButton(shell) : null) ?? rescanButtonRef.current,
    };
  };

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    setLoaderOutcome(null);
    try {
      setStatuses(normalizeShellStatuses(await tauriInvoke("shell_status")));
    } catch (reason) {
      setError(localized((_lang, t) => t("shellSetup.rescanFailed", { error: storageErrorMessage(reason, _lang).message })));
    } finally {
      setLoading(false);
    }
  }, [latest]);

  // Adopt only genuinely new App snapshots (a changed array reference), so
  // wizard/banner actions appear without Rescan while local status updates
  // survive the busy flag clearing. Postpone while editing/running an action
  // and adopt the latest prop once that finishes.
  useEffect(() => {
    if (initialStatuses.length === 0) return;
    if (editing !== null || busy !== null) return;
    if (initialStatuses === lastAdoptedStatuses.current) return;
    lastAdoptedStatuses.current = initialStatuses;
    setStatuses(normalizeShellStatuses(initialStatuses));
    setLoading(false);
  }, [initialStatuses, editing, busy]);

  useEffect(() => {
    if (active && statuses.length === 0) {
      void load();
    }
  }, [active, statuses.length, load]);

  const loadRef = useRef(load);
  loadRef.current = load;
  const statusesRef = useRef(statuses);
  statusesRef.current = statuses;

  // A focus request runs only when the token changes: later language or
  // status updates must not steal focus from the control the user reached or
  // scroll Settings back to Shell integration.
  useEffect(() => {
    if (focusToken <= 0) return;
    revealInMainScroll(headingRef.current, stickySectionOffset(headingRef.current));
    headingRef.current?.focus?.();
    if (statusesRef.current.length === 0) void loadRef.current();
  }, [focusToken]);

  const replaceStatuses = (next: ShellStatus[]) => {
    setStatuses(normalizeShellStatuses(next));
    setEditing(null);
    setPlan(null);
    setOutcome(null);
    setPreviewAnnouncement(null);
    setResultAnnouncement(null);
    setLoaderPlan(null);
    setLoaderError(null);
    setLoaderOutcome(null);
  };

  const disable = async (shell: string, trigger?: Element | null) => {
    rememberActionFocus(trigger ?? null, shell);
    setBusy(`disable-${shell}`);
    setError(null);
    setNotice(null);
    try {
      // Per-shell toggle re-reads shared config, so shells enabled by another
      // entry point are preserved and `shells.seen` suppresses the prompt.
      const next = await tauriInvoke(
        "shell_set_shell_enabled",
        shellSetShellEnabledArgs(shell, false),
      );
      replaceStatuses(next as ShellStatus[]);
      setNotice(localized((_lang, t) => t("shellSetup.status.disabled")));
      onChanged?.();
    } catch (reason) {
      setError(localized((lang) => setupErrorMessage(reason, lang)));
    } finally {
      setBusy(null);
    }
  };

  const preview = async (shell: string, override: ShellPathOverride, trigger?: Element | null) => {
    rememberActionFocus(trigger ?? null, shell);
    setBusy(`preview-${shell}`);
    setError(null);
    setNotice(null);
    setEditorError(null);
    setPlan(null);
    setOutcome(null);
    setLoaderOutcome(null);
    setPreviewAnnouncement(null);
    setResultAnnouncement(null);
    try {
      setPlan(normalizeShellSetupPlan(
        await tauriInvoke("shell_setup_plan", shellSetupArgs(shell, override)),
      ));
      const announcement = nextStatusAnnouncement(
        previewSlot.current,
        latest.t("shellSetup.shellPreviewReady", { shell: shellLabel(shell, latest.language()) }),
      );
      previewSlot.current = announcement.slot;
      setPreviewAnnouncement(announcement.announcement);
    } catch (reason) {
      showEditorError(localized((lang, t) => t("shellSetup.previewFailed", { error: setupErrorMessage(reason, lang) })));
    } finally {
      setBusy(null);
    }
  };

  const startEditing = (status: ShellStatus, trigger: Element | null = null) => {
    // Empty fields mean "use the detected/default path"; only typed values are
    // persisted as overrides. Placeholders show the current resolution.
    const override: ShellPathOverride = { executable: "", profile: "" };
    editorTriggerRef.current = trigger instanceof HTMLElement ? trigger : rowActionButton(status.shell);
    editorFocusRef.current = status.shell;
    setEditorFocusToken((value) => value + 1);
    setEditorError(null);
    setEditing(status.shell);
    setOverrides((current) => ({ ...current, [status.shell]: override }));
    void preview(status.shell, override, trigger);
  };

  /** Explicitly remove a stored override and preview the platform default. */
  const clearOverride = (shell: string, field: "executable" | "profile", trigger?: Element | null) => {
    // Flags (not the sentinel string) drive the UI, so the visible field stays
    // blank and the default/profile hint reflects the effective config.
    const next: ShellPathOverride = field === "executable"
      ? { ...overrides[shell], executable: "", clearExecutable: true }
      : { ...overrides[shell], profile: "", clearProfile: true };
    setOverrides((current) => ({ ...current, [shell]: next }));
    setPlan(null);
    setEditorError(null);
    void preview(shell, next, trigger);
  };

  /** Explicitly clear both overrides and preview the platform defaults. */
  const clearAllOverrides = (shell: string, trigger?: Element | null) => {
    const next: ShellPathOverride = {
      executable: "",
      profile: "",
      clearExecutable: true,
      clearProfile: true,
    };
    setOverrides((current) => ({ ...current, [shell]: next }));
    setPlan(null);
    setEditorError(null);
    void preview(shell, next, trigger);
  };

  const apply = async (shell: string, trigger?: Element | null) => {
    rememberActionFocus(trigger ?? null, shell);
    setBusy(`apply-${shell}`);
    setError(null);
    setNotice(null);
    setEditorError(null);
    setLoaderOutcome(null);
    setResultAnnouncement(null);
    try {
      const result = normalizeShellSetupOutcome(
        await tauriInvoke("shell_setup_apply", shellSetupArgs(shell, overrides[shell])),
      );
      setOutcome(result);
      const announcement = nextStatusAnnouncement(
        resultSlot.current,
        latest.t("shellSetup.shellResultReady", { shell: shellLabel(shell, latest.language()) }),
      );
      resultSlot.current = announcement.slot;
      setResultAnnouncement(announcement.announcement);
      await load();
      setNotice(localized((lang, t) => t("shellSetup.resultConfigSaved", { shell: shellLabel(shell, lang) })));
      onChanged?.();
    } catch (reason) {
      showEditorError(localized((lang, t) => t("shellSetup.applyFailed", { error: setupErrorMessage(reason, lang) })));
    } finally {
      setBusy(null);
    }
  };

  /** Load the core impact preview for one shell; no profile is touched. */
  const openLoaderPlan = async (shell: string, action: LoaderAction, trigger?: Element | null) => {
    // The clicked loader button is disabled while the plan loads, so
    // remember it now: the dialog's cleanup and the apply fallback must both
    // return focus to the same action button even without prior focus.
    loaderOpenerRef.current = resolveBusyTrigger(trigger);
    rememberActionFocus(trigger ?? null, shell);
    setBusy(`loader-plan-${shell}`);
    setError(null);
    setNotice(null);
    setLoaderError(null);
    setLoaderOutcome(null);
    setLoaderPlan(null);
    try {
      const next = normalizeLoaderActionPlan(
        await tauriInvoke("shell_loader_plan", shellLoaderActionArgs(shell, action)),
      );
      setLoaderPlan(next);
    } catch (reason) {
      setError(localized((lang, t) => t("shellSetup.loaderAction.planFailed", {
        error: loaderActionErrorMessage(reason, lang),
      })));
    } finally {
      setBusy(null);
    }
  };

  /** Apply only after explicit confirmation in the impact dialog. */
  const confirmLoaderAction = async () => {
    if (!loaderPlan || busy !== null) return;
    const { shell, action } = loaderPlan;
    actionFocusRef.current = {
      target: loaderOpenerRef.current && loaderOpenerRef.current.isConnected ? loaderOpenerRef.current : null,
      fallback: () => rowActionButton(shell) ?? rescanButtonRef.current,
    };
    setBusy(`loader-apply-${shell}`);
    setLoaderError(null);
    setError(null);
    setLoaderOutcome(null);
    try {
      const result = normalizeLoaderActionOutcome(
        await tauriInvoke("shell_loader_apply", shellLoaderActionArgs(shell, action)),
      );
      // Refresh live loader status without discarding path editor drafts while
      // the dialog stays busy; load clears stale outcomes, so set the fresh
      // result afterwards and close only once busy can clear with it (focus
      // then returns to a re-enabled trigger).
      await load();
      setLoaderOutcome(result);
      setLoaderPlan(null);
      onChanged?.();
    } catch (reason) {
      setLoaderError(localized((lang, t) => t("shellSetup.loaderAction.applyFailed", {
        error: loaderActionErrorMessage(reason, lang),
      })));
      // The loader block may already have been written/removed before saving
      // shells.enabled failed; refresh statuses while keeping the dialog error.
      await load();
    } finally {
      setBusy(null);
    }
  };

  const cancelLoaderAction = () => {
    if (busy !== null) return;
    setLoaderPlan(null);
    setLoaderError(null);
  };

  return (
    <section className="panel shell-settings" aria-labelledby="shell-settings-title" data-testid="shell-settings-panel" ref={panelRef}>
      <div className="panel-header">
        <h2 id="shell-settings-title" ref={headingRef} tabIndex={-1}>{t("shellSetup.title")}</h2>
        <button
          type="button"
          className="btn-secondary"
          ref={rescanButtonRef}
          onClick={(event) => {
            rescanFocusRef.current = { target: resolveBusyTrigger(event.currentTarget) };
            void load();
          }}
          disabled={loading || busy !== null}
          aria-label={loading ? t("shellSetup.scanning") : t("shellSetup.rescanShellAria")}
          aria-busy={loading || undefined}
        >
          <Icon name="rotate" size={14} className={loading ? "spin" : undefined} />
          <span>{loading ? t("shellSetup.scanning") : t("shellSetup.rescan")}</span>
        </button>
      </div>
      <p className="hint">{t("shellSetup.settingsHint")}</p>

      {notice && <p role="status" className="hint sync-status-line"><Icon name="circle-check" size={14} /><span>{notice.render(language, t)}</span></p>}
      {error && <p className="form-error" role="alert">{error.render(language, t)}</p>}
      {loading && statuses.length === 0 && <p role="status">{t("shellSetup.scanning")}</p>}
      <p className="visually-hidden" role="status" data-testid="shell-preview-status">
        {plan && previewAnnouncement?.slot === 0 ? previewAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="shell-preview-status-alt">
        {plan && previewAnnouncement?.slot === 1 ? previewAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="shell-result-status">
        {outcome && resultAnnouncement?.slot === 0 ? resultAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="shell-result-status-alt">
        {outcome && resultAnnouncement?.slot === 1 ? resultAnnouncement.text : ""}
      </p>

      <ul className="shell-list">
        {statuses.map((status) => {
          const state = shellOptionState(status);
          const override = overrides[status.shell] ?? {};
          const isEditing = editing === status.shell;
          // Clearing the override OR typing a different profile path leaves
          // any existing marker block at the old location until uninstall
          // (F2-17); both cases show the old-profile note below.
          const typedProfile = override.profile?.trim() ?? "";
          const replacesProfile = Boolean(override.clearProfile)
            || (typedProfile.length > 0 && typedProfile !== (status.loader_target ?? ""));
          // A disabled loader action keeps its reason visible and referenced,
          // not only in a title tooltip.
          const loaderReasonId = `shell-loader-reason-${status.shell}`;
          const loaderReason = status.wsl
            ? t("shellSetup.wslHint")
            : !status.loader_target
              ? t("shellSetup.noLoaderTarget")
              : null;
          const badge: { tone: BadgeTone; icon: IconName; label: string } = state === "enabled"
            ? status.loader_status === "installed"
              ? { tone: "success", icon: "circle-check", label: t("shellSetup.loaderOk") }
              : status.loader_status === "error"
                ? { tone: "danger", icon: "circle-x", label: t("shellSetup.loaderInvalidBadge") }
                : { tone: "warning", icon: "alert-triangle", label: t("shellSetup.loaderMissingBadge") }
            : state === "loader-invalid"
              ? { tone: "warning", icon: "alert-triangle", label: t("shellSetup.loaderInvalidBadge") }
              : state === "not-installed"
                ? {
                    tone: "neutral",
                    icon: "circle",
                    // M-22: shells without a profile target on this OS (e.g.
                    // PowerShell 5.1 on Linux) say so instead of "Not detected".
                    label: status.loader_status === "unavailable"
                      ? t("shellSetup.notAvailableOnOs")
                      : t("shellSetup.notDetectedBadge"),
                  }
                : { tone: "neutral", icon: "power", label: shellOptionStateLabel(state, language) };
          const toggleBusy = busy === `disable-${status.shell}` || busy === `preview-${status.shell}`;
          return (
            <li className={`shell-row shell-state-${state}${status.enabled ? " is-enabled" : ""}`} key={status.shell} data-shell={status.shell}>
              <div className="shell-row-header">
                <span className="shell-row-title">
                  <Icon name="terminal" size={16} />
                  <strong>{shellLabel(status.shell, language)}</strong>
                  <Badge tone={badge.tone} icon={badge.icon}>{badge.label}</Badge>
                </span>
                <div className="shell-row-controls">
                  <span className="shell-row-switch">
                    <Switch
                      checked={status.enabled}
                      label={t("shellSetup.toggleAria", { shell: shellLabel(status.shell, language) })}
                      name={`shell-${status.shell}-enabled`}
                      size="md"
                      busy={toggleBusy}
                      disabled={busy !== null}
                      aria-describedby={loaderReason ? loaderReasonId : undefined}
                      onChange={(checked) => {
                        if (checked) startEditing(status, null);
                        else void disable(status.shell, null);
                      }}
                    />
                  </span>
                  <Menu
                    label={t("shellSetup.moreActionsAria", { shell: shellLabel(status.shell, language) })}
                    disabled={busy !== null || loaderPlan !== null}
                    describedBy={loaderReason ? loaderReasonId : undefined}
                    title={loaderReason ?? undefined}
                    items={[
                      {
                        id: "update",
                        label: t("shellSetup.update"),
                        icon: "settings",
                        disabled: status.wsl || !status.loader_target,
                        title: loaderReason ?? undefined,
                        onSelect: () => startEditing(status, null),
                      },
                      {
                        id: "loader",
                        label: status.loader_status === "installed"
                          ? t("shellSetup.repairLoader")
                          : t("shellSetup.installLoader"),
                        icon: "shield",
                        disabled: status.wsl || !status.loader_target,
                        title: loaderReason ?? undefined,
                        onSelect: () => void openLoaderPlan(status.shell, "install_repair", null),
                      },
                      {
                        id: "remove",
                        label: t("shellSetup.removeLoader"),
                        icon: "trash",
                        danger: true,
                        disabled: status.wsl || !status.loader_target,
                        title: loaderReason ?? undefined,
                        onSelect: () => void openLoaderPlan(status.shell, "uninstall", null),
                      },
                    ]}
                  />
                </div>
              </div>
              <div className="shell-row-sub">
                {status.loader_target && !status.wsl && (
                  <p className="hint shell-row-target" title={status.loader_target}>
                    {t("shellSetup.loaderTarget", { path: displayHomePath(status.loader_target, status.shell) })}
                  </p>
                )}
                {!status.loader_target && (
                  <p
                    id={status.wsl ? undefined : loaderReasonId}
                    className="hint"
                    data-testid={status.wsl ? undefined : `shell-loader-reason-${status.shell}`}
                  >
                    {t("shellSetup.noLoaderTarget")}
                  </p>
                )}
                {status.wsl && (
                  <p
                    id={loaderReasonId}
                    className="hint warning"
                    data-testid={`shell-loader-reason-${status.shell}`}
                  >
                    {t("shellSetup.wslHint")}
                  </p>
                )}
                <details className="shell-row-details">
                  <summary>{t("shellSetup.detailsToggle")}</summary>
                  <div className="shell-row-details-body">
                    <p className="hint shell-row-meta">
                      {status.detected
                        ? `${status.executable ?? ""} · ${shellSourceLabel(status.source, language)}${
                            status.version ? ` · ${t("shellSetup.version")} ${status.version}` : ""
                          }`
                        : t("shellSetup.notDetected")}
                    </p>
                    <p className="hint">
                      {shellLoaderLabel(status.loader_status, language)}
                      {status.loader_target ? ` — ${status.loader_target}` : ""}
                    </p>
                  </div>
                </details>
              </div>

              {loaderOutcome && loaderOutcome.shell === status.shell && (
                <div
                  className="shell-result"
                  role="status"
                  data-testid={`shell-loader-result-${status.shell}`}
                >
                  <ul>
                    {loaderActionOutcomeLines(loaderOutcome, language).map((line) => (
                      <li key={line}>{line}</li>
                    ))}
                  </ul>
                </div>
              )}

              {isEditing && (
                <div className="shell-path-editor" data-testid={`shell-editor-${status.shell}`}>
                  <div className="field-grid">
                    <label className="field">
                      <span>{t("shellSetup.executable")}</span>
                      <input
                        ref={isEditing ? firstEditorInputRef : undefined}
                        name={`shell-${status.shell}-executable`}
                        value={override.executable ?? ""}
                        placeholder={status.executable ?? ""}
                        title={override.executable || status.executable || ""}
                        aria-invalid={editorError ? true : undefined}
                        aria-describedby={editorError ? `shell-editor-error-${status.shell}` : undefined}
                        onChange={(event) => {
                          setEditorError(null);
                          setOverrides((current) => ({
                            ...current,
                            [status.shell]: {
                              ...current[status.shell],
                              executable: event.target.value,
                              clearExecutable: false,
                            },
                          }));
                        }}
                        onBlur={() => { setPlan(null); setPreviewAnnouncement(null); }}
                        autoComplete="off"
                        spellCheck={false}
                      />
                    </label>
                    <label className="field">
                      <span>{t("shellSetup.profile")}</span>
                      <input
                        name={`shell-${status.shell}-profile`}
                        value={override.profile ?? ""}
                        placeholder={status.loader_target ?? plan?.defaultProfile ?? ""}
                        title={override.profile || status.loader_target || plan?.defaultProfile || ""}
                        aria-invalid={editorError ? true : undefined}
                        aria-describedby={editorError ? `shell-editor-error-${status.shell}` : undefined}
                        onChange={(event) => {
                          setEditorError(null);
                          setOverrides((current) => ({
                            ...current,
                            [status.shell]: {
                              ...current[status.shell],
                              profile: event.target.value,
                              clearProfile: false,
                            },
                          }));
                        }}
                        onBlur={() => { setPlan(null); setPreviewAnnouncement(null); }}
                        autoComplete="off"
                        spellCheck={false}
                      />
                    </label>
                    {editorError && (
                      <p
                        ref={editorErrorRef}
                        id={`shell-editor-error-${status.shell}`}
                        className="form-error field-full"
                        role="alert"
                        tabIndex={-1}
                        data-testid={`shell-editor-error-${status.shell}`}
                      >
                        {editorError.render(language, t)}
                      </p>
                    )}
                    <p className="hint field-full">
                      {t("shellSetup.useDefault")}
                      {plan?.defaultProfile ? ` ${t("shellSetup.defaultProfile", { path: plan.defaultProfile })}` : ""}
                    </p>
                    <div className="form-actions field-full">
                      <button
                        type="button"
                        className="btn-secondary btn-sm"
                        onClick={(event) => clearAllOverrides(status.shell, event.currentTarget)}
                        disabled={busy !== null}
                      >
                        {t("shellSetup.useDefaults")}
                      </button>
                      <button
                        type="button"
                        className="btn-ghost btn-sm"
                        onClick={(event) => clearOverride(status.shell, "executable", event.currentTarget)}
                        disabled={busy !== null}
                        aria-label={t("shellSetup.clearExecutableAria", { shell: shellLabel(status.shell, language) })}
                      >
                        {t("shellSetup.clearExecutable")}
                      </button>
                      <button
                        type="button"
                        className="btn-ghost btn-sm"
                        onClick={(event) => clearOverride(status.shell, "profile", event.currentTarget)}
                        disabled={busy !== null}
                        aria-label={t("shellSetup.clearProfileAria", { shell: shellLabel(status.shell, language) })}
                      >
                        {t("shellSetup.clearProfile")}
                      </button>
                    </div>
                    {(override.clearExecutable || override.clearProfile) && (
                      <p className="hint field-full" role="status">
                        {t("shellSetup.overrideCleared")}
                        {plan?.defaultProfile ? ` ${t("shellSetup.defaultProfile", { path: plan.defaultProfile })}` : ""}
                      </p>
                    )}
                    {replacesProfile && (
                      <p className="hint field-full" data-testid="shell-override-old-profile-note">
                        {t("shellSetup.overrideOldProfileKept")}
                      </p>
                    )}
                  </div>

                  {plan && plan.shell === status.shell && (
                    <div className="shell-preview">
                      <p>
                        <strong>{t("shellSetup.target")}:</strong>{" "}
                        <code>{plan.previewTarget ?? t("shellSetup.noLoaderTarget")}</code>
                      </p>
                      {plan.loaderBlock
                        ? <pre className="code-block">{plan.loaderBlock}</pre>
                        : <p className="hint">{t("shellSetup.noPreview")}</p>}
                    </div>
                  )}

                  {outcome && outcome.shell === status.shell && (
                    <div className="shell-result">
                      <ul>
                        {shellSetupOutcomeLines(outcome, language).map((line) => (
                          <li key={line}>{line}</li>
                        ))}
                      </ul>
                      {outcome.loaderError && (
                        <p className="form-error" role="alert">
                          {t("shellSetup.loaderNotInstalled")} {setupOutcomeLoaderErrorText(outcome, language)}
                        </p>
                      )}
                    </div>
                  )}

                  <div className="form-actions">
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={() => {
                        returnEditorFocusRef.current = editorTriggerRef.current;
                        setEditing(null);
                      }}
                      disabled={busy !== null}
                      aria-label={t("shellSetup.cancelEditorAria", { shell: shellLabel(status.shell, language) })}
                    >
                      {t("common.cancel")}
                    </button>
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={(event) => void preview(status.shell, overrides[status.shell] ?? {}, event.currentTarget)}
                      disabled={busy !== null}
                      aria-label={t(
                        busy === `preview-${status.shell}` ? "shellSetup.previewEditorBusyAria" : "shellSetup.previewEditorAria",
                        { shell: shellLabel(status.shell, language) },
                      )}
                    >
                      {busy === `preview-${status.shell}` ? t("shellSetup.previewing") : t("shellSetup.preview")}
                    </button>
                    <button
                      type="button"
                      className="btn-primary"
                      onClick={(event) => void apply(status.shell, event.currentTarget)}
                      disabled={busy !== null || !plan || plan.shell !== status.shell}
                      aria-label={t(
                        busy === `apply-${status.shell}` ? "shellSetup.applyEditorBusyAria" : "shellSetup.applyEditorAria",
                        { shell: shellLabel(status.shell, language) },
                      )}
                    >
                      {busy === `apply-${status.shell}` ? t("shellSetup.applying") : t("shellSetup.apply")}
                    </button>
                  </div>
                </div>
              )}
            </li>
          );
        })}
      </ul>

      {loaderPlan && (
        <ShellLoaderDialog
          plan={loaderPlan}
          busy={busy !== null}
          error={loaderError ? loaderError.render(language, t) : null}
          onConfirm={() => void confirmLoaderAction()}
          onCancel={cancelLoaderAction}
          opener={loaderOpenerRef.current}
        />
      )}
    </section>
  );
}

export default ShellSettingsPanel;
