import { useCallback, useEffect, useRef, useState } from "react";
import type { DoctorFinding, LocalizedMessage, OverriddenDefinition, StatusAnnouncement } from "../lib";
import {
  definitionKindLabel,
  doctorActionFor,
  doctorActionLabel,
  doctorFindingText,
  findingCodeLabel,
  findingCountLabel,
  localized,
  formatCapturedAt,
  loaderErrorMessage,
  manualOnlyBoundary,
  nextStatusAnnouncement,
  normalizeDoctorFindings,
  normalizeOverriddenDefinitions,
  normalizeSyncRun,
  orderedSeverities,
  overrideMetadataText,
  overrideSummary,
  resolveBusyTrigger,
  severityCounts,
  severityLabel,
  shellCountLabel,
  shellInstallArgs,
  shellLabel,
  syncAliasesArgs,
  syncErrorMessage,
  syncFailureMessage,
  storageErrorMessage,
  tauriInvoke,
} from "../lib";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Alert } from "./Alert";
import { Badge } from "./Badge";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { InfoTip } from "./InfoTip";
import { PageHeader } from "./PageHeader";

function severityClass(severity: string): string {
  return `severity-badge severity-${severity}`;
}

const SEVERITY_ICONS: Record<string, IconName> = {
  error: "circle-x",
  warning: "alert-triangle",
  info: "info",
};

/**
 * Doctor findings and overridden definitions are read from the shared config
 * root. `refreshToken` bumps on page switches and window focus so external
 * CLI/TUI changes are visible without a manual Rescan, and `active` limits
 * those background probes to the visible Doctor page. User-triggered rescans
 * (`reloadToken`) still announce their result; background refreshes do not.
 * `onSharedDataChanged` lets App re-read shell startup/banner state after a
 * Doctor action (loader install or sync) changes shared state.
 */
export function DoctorPanel({
  active = true,
  refreshToken = 0,
  onSharedDataChanged,
}: {
  active?: boolean;
  refreshToken?: number;
  onSharedDataChanged?: () => void;
}) {
  const { language, t } = useI18n();
  const latest = useLatestI18n();
  const [findings, setFindings] = useState<DoctorFinding[]>([]);
  const [overrides, setOverrides] = useState<OverriddenDefinition[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [overrideError, setOverrideError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [overridesLoading, setOverridesLoading] = useState(false);
  const [copyNotice, setCopyNotice] = useState<LocalizedMessage | null>(null);
  const [copyError, setCopyError] = useState<LocalizedMessage | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [actionBusy, setActionBusy] = useState<string | null>(null);
  const [actionNotice, setActionNotice] = useState<LocalizedMessage | null>(null);
  const [actionError, setActionError] = useState<LocalizedMessage | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [severityFilter, setSeverityFilter] = useState<string | null>(null);
  const announceNextScan = useRef(false);
  const [rescanAnnouncement, setRescanAnnouncement] = useState<StatusAnnouncement | null>(null);
  const [rescanNotice, setRescanNotice] = useState<LocalizedMessage | null>(null);
  const rescanSlot = useRef<0 | 1>(0);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const rescanButtonRef = useRef<HTMLButtonElement | null>(null);
  const actionNoticeRef = useRef<HTMLParagraphElement | null>(null);
  const actionErrorRef = useRef<HTMLParagraphElement | null>(null);
  const rescanFocusRef = useRef<BusyFocusRequest | null>(null);
  const overridesFocusRef = useRef<BusyFocusRequest | null>(null);
  const actionFocusRef = useRef<BusyFocusRequest | null>(null);

  // Busy controls disable themselves; once the request settles, return focus
  // to the trigger or a result/error target unless the user moved on.
  useBusyFocus(loading, rescanFocusRef);
  useBusyFocus(overridesLoading, overridesFocusRef);
  useBusyFocus(actionBusy !== null, actionFocusRef);

  const headingElement = (): HTMLElement | null => panelRef.current?.querySelector<HTMLElement>("h1") ?? null;

  // Hidden rescan announcements are dropped on a language switch; notices and
  // errors render from LocalizedMessage with the current language instead.
  useEffect(() => {
    setRescanAnnouncement(null);
  }, [language]);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    setLoading(true);
    setError(null);
    setOverrideError(null);
    setRescanAnnouncement(null);
    setRescanNotice(null);
    // A rescan replaces the findings, so any old copy feedback is stale.
    setCopyNotice(null);
    setCopyError(null);
    setCopiedKey(null);

    Promise.allSettled([
      tauriInvoke("doctor_status"),
      tauriInvoke("scan_overrides"),
    ]).then(([doctorResult, overrideResult]) => {
      if (cancelled) return;
      // Consume the rescan announcement only when this scan actually
      // completes. A cancelled scan (focus/page refresh) leaves the intent for
      // the replacement scan so screen readers still hear "Rescan complete".
      const announce = announceNextScan.current;
      announceNextScan.current = false;
      let findingCount: number | null = null;
      if (doctorResult.status === "fulfilled") {
        const next = normalizeDoctorFindings(doctorResult.value);
        setFindings(next);
        findingCount = next.length;
      } else {
        setError(String(doctorResult.reason));
      }
      if (overrideResult.status === "fulfilled") {
        setOverrides(normalizeOverriddenDefinitions(overrideResult.value));
      } else {
        setOverrideError(String(overrideResult.reason));
      }
      // Only user-triggered rescans announce completion; the initial load and
      // background refreshes announce nothing.
      if (announce && findingCount !== null) {
        const announcement = nextStatusAnnouncement(
          rescanSlot.current,
          latest.t("doctor.rescanComplete", { count: findingCountLabel(findingCount, latest.language()) }),
        );
        rescanSlot.current = announcement.slot;
        setRescanAnnouncement(announcement.announcement);
        // Visible feedback: the hidden live region alone left Rescan looking
        // like a no-op for sighted users.
        setRescanNotice(localized((lang, translate) => translate("doctor.rescanComplete", {
          count: findingCountLabel(findingCount, lang),
        })));
      }
      setLoading(false);
    });

    return () => { cancelled = true; };
  }, [reloadToken, refreshToken, active]);

  const copy = useCallback(async (text: string, label: () => string, key: string) => {
    setCopyError(null);
    setCopyNotice(null);
    setCopiedKey(key);
    try {
      await navigator.clipboard.writeText(text);
      // Re-arm the feedback key after a language switch cleared it mid-copy.
      setCopiedKey(key);
      setCopyNotice(localized((_lang, translate) => translate("doctor.copied", { label: label() })));
    } catch (reason) {
      setCopiedKey(key);
      setCopyNotice(null);
      setCopyError(localized((_lang, translate) => translate("doctor.copyFailed", { label: label(), error: String(reason) })));
    }
  }, [latest]);

  const scanOverrides = useCallback(async () => {
    setOverridesLoading(true);
    setOverrideError(null);
    setCopyNotice(null);
    try {
      const value = await tauriInvoke("scan_overrides");
      setOverrides(normalizeOverriddenDefinitions(value));
    } catch (reason) {
      setOverrideError(String(reason));
    } finally {
      setOverridesLoading(false);
    }
  }, []);

  /**
   * Run the one action a finding offers (sync or loader install), then rescan
   * Doctor automatically. The action set is decided by `doctorActionFor`, so
   * read-only findings never grow a button by accident.
   */
  const runAction = useCallback(async (finding: DoctorFinding, index: number) => {
    const action = doctorActionFor(finding);
    if (!action || actionBusy !== null) return;
    const key = `${finding.code}-${finding.shell ?? "global"}-${index}`;
    // The action rescan disables the trigger again immediately, so land on the
    // result notice (or error) instead of trying to restore the button.
    actionFocusRef.current = {
      target: null,
      fallback: () => actionErrorRef.current ?? actionNoticeRef.current ?? headingElement(),
    };
    setActionBusy(key);
    setActionError(null);
    setActionNotice(null);
    setCopyNotice(null);
    setCopyError(null);
    try {
      if (action === "sync") {
        const run = normalizeSyncRun(await tauriInvoke("sync_aliases", syncAliasesArgs()));
        if (run.failed) {
          const failed = run.results.filter((result) => result.status === "failed");
          setActionError(localized((lang, translate) => translate("doctor.syncFailedResult", {
            error: failed
              .map((result) => `${shellLabel(result.shell, lang)}: ${syncFailureMessage(result.error_code, lang, result.error)}`)
              .join("; "),
          })));
        } else {
          const count = run.results.length;
          const revision = run.revision;
          setActionNotice(localized((lang, translate) => (
            `${translate("doctor.syncResult", { shells: shellCountLabel(count, lang), revision })} ${translate("doctor.reloadAfterSync")}`
          )));
        }
      } else {
        const shell = finding.shell ?? "";
        const outcome = await tauriInvoke("shell_install", shellInstallArgs(shell)) as {
          target?: unknown;
          changed?: unknown;
          installed?: unknown;
        };
        const path = typeof outcome?.target === "string" ? outcome.target : "";
        if (outcome?.installed !== true) {
          setActionError(localized((lang, translate) => translate("doctor.installIncomplete", {
            shell: shellLabel(shell, lang),
            path,
          })));
        } else if (outcome?.changed === false) {
          setActionNotice(localized((lang, translate) => translate("doctor.installAlreadyPresent", {
            shell: shellLabel(shell, lang),
            path,
          })));
        } else {
          setActionNotice(localized((lang, translate) => (
            `${translate("doctor.installResult", { shell: shellLabel(shell, lang), path })} ${translate("doctor.reloadAfterInstall")}`
          )));
        }
      }
      // Doctor actions change the same loader/sync state the startup banner
      // reads; refresh App's shell state so stale warnings clear immediately.
      onSharedDataChanged?.();
      // Re-scan so the finding reflects the new state without a manual click.
      announceNextScan.current = true;
      setReloadToken((value) => value + 1);
    } catch (reason) {
      setActionError(localized((lang, translate) => translate("doctor.actionFailed", {
        error: action === "sync"
          ? syncErrorMessage(reason, lang)
          : loaderErrorMessage(reason, lang),
      })));
    } finally {
      setActionBusy(null);
    }
  }, [actionBusy, latest, onSharedDataChanged]);

  const counts = severityCounts(findings);
  const severities = orderedSeverities(counts);
  const visibleFindings = severityFilter ? findings.filter((finding) => finding.severity === severityFilter) : findings;
  // Copy feedback renders next to the button that produced it.
  const copyFeedback = (key: string) => (
    <>
      {copiedKey === key && copyError && <span className="form-error" role="alert">{copyError.render(language, t)}</span>}
      {copiedKey === key && copyNotice && <span className="hint" role="status">{copyNotice.render(language, t)}</span>}
    </>
  );

  return (
    <div className="doctor-page" ref={panelRef}>
      <PageHeader
        title={t("doctor.title")}
        subtitle={t("doctor.subtitle")}
        actions={(
          <>
            <InfoTip label={t("doctor.howActionsWork")} testId="doctor-how-actions-work">
              <span data-testid="doctor-purpose" title={t("doctor.purposeHover")}>{t("doctor.purposeShort")}</span>
              <span>{t("doctor.purpose")}</span>
              <span className="boundary-note" data-testid="manual-boundary" title={t("doctor.purposeHover")}>{manualOnlyBoundary(language)}</span>
              <span data-testid="doctor-manual-hint">{t("doctor.manualHint")}</span>
              <span>{t("doctor.actionsExplain")}</span>
            </InfoTip>
            <button
              type="button"
              ref={rescanButtonRef}
              className="btn-primary"
              onClick={(event) => {
                rescanFocusRef.current = {
                  target: resolveBusyTrigger(event.currentTarget),
                  fallback: headingElement,
                };
                announceNextScan.current = true;
                setReloadToken((value) => value + 1);
              }}
              disabled={loading}
              aria-busy={loading || undefined}
            >
              <Icon name={loading ? "refresh" : "rotate"} size={14} className={loading ? "spin" : undefined} />
              <span>{loading ? t("doctor.scanning") : t("doctor.rescan")}</span>
            </button>
          </>
        )}
      />
      <section className="panel doctor-panel">

      {rescanNotice && (
        <p className="hint rescan-notice" role="status" data-testid="doctor-rescan-notice">
          <Icon name="circle-check" size={14} />
          <span>{rescanNotice.render(language, t)}</span>
        </p>
      )}

      <p className="visually-hidden" role="status" data-testid="doctor-rescan-status">
        {rescanAnnouncement?.slot === 0 ? rescanAnnouncement.text : ""}
      </p>
      <p className="visually-hidden" role="status" data-testid="doctor-rescan-status-alt">
        {rescanAnnouncement?.slot === 1 ? rescanAnnouncement.text : ""}
      </p>

      {actionNotice && <p ref={actionNoticeRef} className="sync-status-line" role="status" tabIndex={-1}>{actionNotice.render(language, t)}</p>}
      {actionError && <p ref={actionErrorRef} className="form-error" role="alert" tabIndex={-1}>{actionError.render(language, t)}</p>}
      {error && (
        <>
          <Alert tone="danger" testId="doctor-load-error">
            {t("doctor.loadError", { error: storageErrorMessage(error, language).message })}
          </Alert>
          {storageErrorMessage(error, language).detail && (
            <details className="error-details">
              <summary>{t("common.technicalDetails")}</summary>
              <pre className="code-block">{storageErrorMessage(error, language).detail}</pre>
            </details>
          )}
        </>
      )}

      {severities.length > 0 && (
        <div className="severity-summary" role="group" aria-label={t("doctor.severityCounts")}>
          <button
            type="button"
            className={`severity-chip${severityFilter === null ? " is-active" : ""}`}
            aria-pressed={severityFilter === null}
            onClick={() => setSeverityFilter(null)}
          >
            <span>{t("doctor.filterAll")}</span>
            <span className="severity-count">{findings.length}</span>
          </button>
          {severities.map((severity) => (
            <button
              type="button"
              key={severity}
              className={`${severityClass(severity)} severity-chip${severityFilter === severity ? " is-active" : ""}`}
              aria-pressed={severityFilter === severity}
              onClick={() => setSeverityFilter(severityFilter === severity ? null : severity)}
            >
              <Icon name={SEVERITY_ICONS[severity] ?? "info"} size={14} />
              <span>{t(severity === "error" ? "doctor.chipError" : severity === "warning" ? "doctor.chipWarning" : "doctor.chipInfo")}</span>
              <span className="severity-count">{counts[severity]}</span>
            </button>
          ))}
        </div>
      )}

      {loading && findings.length === 0 && <p role="status">{t("doctor.scanningConfig")}</p>}
      {!loading && findings.length === 0 && !error && (
        <EmptyState
          tone="success"
          icon="circle-check"
          title={t("doctor.healthyTitle")}
          description={t("doctor.healthyDescription")}
          testId="doctor-healthy"
        />
      )}

      <div className="finding-list">
        {visibleFindings.map((finding, index) => {
          const text = doctorFindingText(finding, language);
          const codeLabel = findingCodeLabel(finding.code, language);
          const action = doctorActionFor(finding);
          const actionKey = `${finding.code}-${finding.shell ?? "global"}-${index}`;
          const actionContext = `${finding.shell ? shellLabel(finding.shell, language) : t("doctor.global")} — ${text.title}`;
          return (
            <article
              className={`finding finding-${finding.severity}`}
              key={`${finding.shell ?? "global"}-${finding.code}-${index}`}
            >
              <div className="finding-row">
                <Icon name={SEVERITY_ICONS[finding.severity] ?? "info"} size={18} className={`severity-icon severity-${finding.severity}`} />
                <div className="finding-main">
                  <p className="finding-title">
                    <span className="visually-hidden">{severityLabel(finding.severity, language)}: </span>
                    <span className="finding-scope">{finding.shell ? shellLabel(finding.shell, language) : t("doctor.global")}</span>
                    {" · "}
                    <span>{text.title}</span>
                  </p>
                  <p className="finding-message">{text.message}</p>
                </div>
                {action && (
                  <div className="finding-action">
                    <button
                      type="button"
                      className="btn-primary btn-sm"
                      onClick={() => void runAction(finding, index)}
                      disabled={actionBusy !== null || loading}
                      aria-busy={actionBusy === actionKey}
                      aria-label={t("doctor.actionAria", {
                        action: actionBusy === actionKey ? t("doctor.actionRunning") : doctorActionLabel(action, language),
                        context: actionContext,
                      })}
                    >
                      {actionBusy === actionKey ? t("doctor.actionRunning") : doctorActionLabel(action, language)}
                    </button>
                  </div>
                )}
              </div>
              <details className="finding-more">
                <summary>{t("doctor.showDetails")}</summary>
                <div className="finding-body">
                  {text.action && (
                    <div className="finding-action">
                      <p><strong>{t("doctor.suggestedAction")}</strong> {text.action}</p>
                      <span className="copy-feedback">
                        <button
                          type="button"
                          className="btn-secondary btn-sm"
                          onClick={() => void copy(text.action ?? "", () => latest.t("doctor.labelSuggestion"), `suggestion-${index}`)}
                          aria-label={t("doctor.copySuggestionAria", { index: index + 1, title: text.title })}
                        >
                          <Icon name="copy" size={14} />
                          <span>{t("doctor.copySuggestion")}</span>
                        </button>
                        {copyFeedback(`suggestion-${index}`)}
                      </span>
                    </div>
                  )}
                  {finding.detail && <pre className="code-block">{finding.detail}</pre>}
                  {finding.code && (
                    <p className="hint finding-code-detail">
                      {t("doctor.findingCode")}: <code title={finding.code}>{finding.code}</code>
                      {codeLabel !== text.title && (
                        <span className="finding-code" title={finding.code}> · {codeLabel}</span>
                      )}
                    </p>
                  )}
                </div>
              </details>
            </article>
          );
        })}
      </div>

      <section className="overridden-section" aria-labelledby="overridden-title">
        <div className="panel-header">
          <div className="section-heading-row">
            <h2 id="overridden-title">{t("doctor.overriddenTitle")}</h2>
            <Badge tone="neutral">{t("doctor.overriddenCount", { count: overrides.length })}</Badge>
            <InfoTip label={t("doctor.overriddenTitle")} text={t("doctor.overriddenHint")} />
          </div>
          <button
            type="button"
            className="btn-secondary btn-sm"
            onClick={(event) => {
              overridesFocusRef.current = {
                target: resolveBusyTrigger(event.currentTarget),
                fallback: headingElement,
              };
              void scanOverrides();
            }}
            disabled={overridesLoading || loading}
          >
            <Icon name="rotate" size={14} />
            <span>{overridesLoading ? t("doctor.scanningOverrides") : t("doctor.scanOverrides")}</span>
          </button>
        </div>
        {overrideError && <p className="form-error" role="alert">{t("doctor.overrideScanError", { error: overrideError })}</p>}
        {!overrideError && !loading && overrides.length === 0 && <p className="hint">{t("doctor.noOverrides")}</p>}
        {overrides.length > 0 && (
          <ul className="override-list">
            {overrides.map((entry, index) => {
              const metadata = overrideMetadataText(entry, language);
              return (
                <li className="override-item" key={`${entry.name}-${entry.shell}-${index}`}>
                  <div className="override-header">
                    <strong>{overrideSummary(entry, language)}</strong>
                    <span className={entry.recoverable ? "badge badge-ok" : "badge badge-warn"}>
                      {t(entry.recoverable ? "doctor.recoverable" : "doctor.notRecoverable")}
                    </span>
                  </div>
                  <p className="hint">
                    {t("doctor.captured", {
                      kind: definitionKindLabel(entry.definition_kind, language),
                      time: entry.captured_at
                        ? formatCapturedAt(entry.captured_at, language)
                        : t("doctor.unknownTime"),
                    })}
                  </p>
                  <pre className="code-block">{metadata}</pre>
                  <div className="copy-feedback">
                    <button
                      type="button"
                      className="btn-secondary btn-sm"
                      onClick={() => void copy(metadata, () => latest.t("doctor.labelOverrideMetadata"), `override-${index}`)}
                      aria-label={t("doctor.copyMetadataAria", { summary: overrideSummary(entry, language) })}
                    >
                      <Icon name="copy" size={14} />
                      <span>{t("doctor.copyMetadata")}</span>
                    </button>
                    {copyFeedback(`override-${index}`)}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>
      </section>
    </div>
  );
}

export default DoctorPanel;
