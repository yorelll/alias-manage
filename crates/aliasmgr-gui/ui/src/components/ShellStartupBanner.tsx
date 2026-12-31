import { useEffect, useRef, useState } from "react";
import type { MouseEvent } from "react";
import type { LocalizedMessage, ShellSetupOutcome, ShellStartupState } from "../lib";
import {
  copyToClipboard,
  localized,
  normalizeShellSetupOutcome,
  resolveBusyTrigger,
  shellDismissDetectedArgs,
  shellCountLabel,
  shellLabel,
  shellSetShellEnabledArgs,
  shellSetupArgs,
  shellSetupOutcomeLines,
  setupErrorMessage,
  setupOutcomeFailed,
  setupOutcomeHasSyncResults,
  setupOutcomeLoaderErrorText,
  setupOutcomeShowsReload,
  syncFailureMessage,
  tauriInvoke,
} from "../lib";
import { useI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Icon } from "./Icon";
import { useToast } from "./Toast";

interface ShellStartupBannerProps {
  state: ShellStartupState;
  /** Shells whose warning was dismissed for this session only. */
  ignored: string[];
  onIgnore: (shell: string) => void;
  onChanged: () => void;
  onOpenSetup: () => void;
}

/**
 * Non-blocking startup notices. The full wizard is shown only for a brand-new
 * configuration; later launches report invalid enabled loaders and newly
 * detected shells here. Setup outcomes (including loader and sync failures)
 * stay visible until the user acknowledges them, then startup state refreshes.
 */
export function ShellStartupBanner({
  state,
  ignored,
  onIgnore,
  onChanged,
  onOpenSetup,
}: ShellStartupBannerProps) {
  const { language, t } = useI18n();
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [outcomes, setOutcomes] = useState<ShellSetupOutcome[]>([]);
  const [dismissedNotConfigured, setDismissedNotConfigured] = useState(false);
  const focusRef = useRef<BusyFocusRequest | null>(null);
  const lastTriggerRef = useRef<HTMLElement | null>(null);

  const visiblePageHeading = (): HTMLElement | null =>
    document.querySelector<HTMLElement>(".page-area > div:not([hidden]) h1");

  // Buttons disabled while a banner action runs must hand focus back once the
  // action settles; a stale banner is replaced by the current page heading.
  useBusyFocus(busy !== null, focusRef);

  // After a successful action the refreshed startup state can unmount the
  // whole banner row; move focus to the page heading if that dropped it.
  useEffect(() => {
    const trigger = lastTriggerRef.current;
    if (!trigger || trigger.isConnected) return;
    lastTriggerRef.current = null;
    const active = document.activeElement;
    if (!active || active === document.body || !active.isConnected) visiblePageHeading()?.focus();
  }, [state, ignored, outcomes]);

  const invalid = state.invalidEnabled.filter((shell) => !ignored.includes(shell));
  const detected = state.newlyDetected.filter((shell) => !ignored.includes(shell));
  const detectedShellText = detected.map((shell) => shellLabel(shell, language)).join(", ");
  const notConfigured = state.shells.length > 0 && state.shells.every((status) => !status.enabled);

  if (state.firstRun) return null;
  if (invalid.length === 0 && detected.length === 0 && !notConfigured && outcomes.length === 0) {
    return null;
  }

  /** `refresh` is false while setup results are waiting for acknowledgement. */
  const run = async (key: string, action: () => Promise<boolean>, trigger?: Element | null) => {
    const target = resolveBusyTrigger(trigger);
    lastTriggerRef.current = target;
    focusRef.current = { target, fallback: visiblePageHeading };
    setBusy(key);
    setError(null);
    try {
      if (await action()) onChanged();
    } catch (reason) {
      setError(localized((lang, translate) => translate("shellSetup.bannerError", { error: setupErrorMessage(reason, lang) })));
    } finally {
      setBusy(null);
    }
  };

  const recordOutcomes = (next: ShellSetupOutcome[]) => {
    setOutcomes((current) => {
      const merged = [...current];
      for (const outcome of next) {
        const index = merged.findIndex((entry) => entry.shell === outcome.shell);
        if (index >= 0) merged[index] = outcome;
        else merged.push(outcome);
      }
      return merged;
    });
    return false;
  };

  const acknowledge = (event: MouseEvent<HTMLButtonElement>) => {
    lastTriggerRef.current = resolveBusyTrigger(event.currentTarget);
    setOutcomes([]);
    setError(null);
    onChanged();
  };

  const reenableInvalid = (trigger?: Element | null) => run("reenable-invalid", async () => {
    const next: ShellSetupOutcome[] = [];
    let firstError: unknown = null;
    for (const shell of invalid) {
      try {
        next.push(normalizeShellSetupOutcome(
          await tauriInvoke("shell_setup_apply", shellSetupArgs(shell)),
        ));
      } catch (reason) {
        if (firstError === null) firstError = reason;
      }
    }
    recordOutcomes(next);
    if (firstError !== null) throw firstError;
    // Refresh the startup state so handled shells drop out of the attention banner.
    return true;
  }, trigger);

  const ignoreInvalid = (trigger?: Element | null) => run("invalid-ignore", async () => {
    invalid.forEach((shell) => onIgnore(shell));
    return false;
  }, trigger);

  // Persistent alternative to the session-only "Ignore for now": turn shell
  // integration off for every affected shell (which also records the
  // executable in shells.seen, so neither the attention nor the new-shell
  // prompt returns until the shell changes).
  const disableInvalid = (trigger?: Element | null) => run("invalid-disable", async () => {
    const next: ShellSetupOutcome[] = [];
    let firstError: unknown = null;
    for (const shell of invalid) {
      try {
        await tauriInvoke("shell_set_shell_enabled", shellSetShellEnabledArgs(shell, false));
      } catch (reason) {
        if (firstError === null) firstError = reason;
      }
    }
    recordOutcomes(next);
    if (firstError !== null) throw firstError;
    return true;
  }, trigger);

  const enableDetected = (trigger?: Element | null) => run("detected", async () => {
    const next: ShellSetupOutcome[] = [];
    let firstError: unknown = null;
    for (const shell of detected) {
      try {
        next.push(normalizeShellSetupOutcome(
          await tauriInvoke("shell_setup_apply", shellSetupArgs(shell)),
        ));
      } catch (reason) {
        // Continue with the remaining shells so completed setup outcomes are
        // not lost; report the first rejection after recording them.
        if (firstError === null) firstError = reason;
      }
    }
    recordOutcomes(next);
    if (firstError !== null) throw firstError;
    // Pull the refreshed startup state so enabled shells drop out of the
    // "new shell detected" prompt as soon as setup succeeds.
    return true;
  }, trigger);

  const ignoreDetected = (trigger?: Element | null) => run("detected-ignore", async () => {
    // Persist the dismissed executable so the prompt does not reappear on the
    // next launch; a reinstall at a different path prompts again.
    await tauriInvoke("shell_dismiss_detected", shellDismissDetectedArgs(detected));
    detected.forEach((shell) => onIgnore(shell));
    return true;
  }, trigger);

  const copyReload = async (command: string) => {
    try {
      await copyToClipboard(command, language);
      toast.push({ tone: "success", message: localized((_lang, tr) => tr("shellSetup.reloadCopied")) });
    } catch (reason) {
      toast.push({ tone: "danger", message: localized((_lang, tr) => tr("generated.copyFailed", { label: tr("shellSetup.copyReload"), error: String(reason) })) });
    }
  };

  const outcomeFailed = outcomes.some(setupOutcomeFailed);
  const invalidShellText = invalid.map((shell) => shellLabel(shell, language)).join(", ");
  // At most one shell banner is shown at a time: result > invalid > not configured > new shell.
  const showOutcomes = outcomes.length > 0;
  const showInvalid = !showOutcomes && invalid.length > 0;
  const showNotConfigured = !showOutcomes && !showInvalid && notConfigured && !dismissedNotConfigured;
  const showDetected = !showOutcomes && !showInvalid && !showNotConfigured && detected.length > 0;

  return (
    <div
      className="shell-startup-banners"
      data-testid="shell-startup-banner"
      role="region"
      aria-label={t("shellSetup.bannerRegion")}
    >
      {error && <p className="form-error" role="alert">{error.render(language, t)}</p>}

      {showOutcomes && (
        <div
          className={`shell-banner ${outcomeFailed ? "shell-banner-warning" : "shell-banner-info"}`}
          data-testid="shell-setup-outcomes"
        >
          <div className="shell-banner-body">
            {/* The live role wraps text only: reload buttons, collapsed details
                and nested alerts stay outside this region (C4 contract). */}
            <div className="shell-result-summary" role={outcomeFailed ? "alert" : "status"}>
              <strong className="shell-banner-title">
                <Icon name={outcomeFailed ? "alert-triangle" : "circle-check"} size={16} />
                <span>{t("shellSetup.resultTitle")}</span>
              </strong>
              {outcomes.map((outcome) => {
                const shellText = shellLabel(outcome.shell, language);
                const syncFailures = outcome.sync
                  ? outcome.sync.results.filter((result) => result.status === "failed")
                  : [];
                return (
                  <div className="shell-result-item" key={outcome.shell}>
                    <p className="shell-result-shell">{shellText}</p>
                    <p className="hint">{t("shellSetup.resultConfigSaved", { shell: shellText })}</p>
                    <p className="hint">
                      {outcome.loaderError
                        ? t("shellSetup.resultLoaderNotInstalled")
                        : outcome.loaderChanged
                          ? t("shellSetup.resultLoaderInstalledShort")
                          : t("shellSetup.resultLoaderUnchangedShort")}
                    </p>
                    {outcome.sync && (
                      <p className="hint">
                        {syncFailures.length > 0
                          ? t("shellSetup.resultSyncFailed", { error: syncFailures.map((result) => syncFailureMessage(result.error_code, language)).join("; ") })
                          : !setupOutcomeHasSyncResults(outcome)
                            ? t("shellSetup.resultSyncNone")
                            : t("shellSetup.resultSyncOk", { shells: shellCountLabel(outcome.sync.results.length, language) })}
                      </p>
                    )}
                  </div>
                );
              })}
            </div>
            {outcomes.map((outcome) => {
              const shellText = shellLabel(outcome.shell, language);
              const failed = setupOutcomeFailed(outcome);
              return (
                <div className="shell-result-actions" key={outcome.shell}>
                  {outcomes.length > 1 && <p className="shell-result-shell">{shellText}</p>}
                  {/* Loader failures keep their localized reason visible in
                      the default view, matching the Setup wizard result. */}
                  {outcome.loaderError && (
                    <p className="form-error" role="alert">{setupOutcomeLoaderErrorText(outcome, language)}</p>
                  )}
                  {outcome.syncError && (
                    <p className="form-error" role="alert">{t("shellSetup.resultSyncError", { error: outcome.syncError })}</p>
                  )}
                  {setupOutcomeShowsReload(outcome) && (
                    <div className="shell-result-reload">
                      <button
                        type="button"
                        className="btn-secondary btn-sm"
                        onClick={() => void copyReload(outcome.reloadCommand as string)}
                        aria-label={t("generated.copyReloadAria", { shell: shellText })}
                      >
                        <Icon name="copy" size={14} />
                        <span>{t("shellSetup.copyReload")}</span>
                      </button>
                    </div>
                  )}
                  <details className="shell-result-details">
                    <summary>{t("shellSetup.detailsToggle")}</summary>
                    <ul>
                      {shellSetupOutcomeLines(outcome, language).map((line) => (
                        <li key={line}>{line}</li>
                      ))}
                    </ul>
                    {setupOutcomeShowsReload(outcome) && (
                      <pre className="code-block">{outcome.reloadCommand}</pre>
                    )}
                  </details>
                </div>
              );
            })}
          </div>
          <button
            type="button"
            className="btn-secondary btn-sm"
            onClick={acknowledge}
            disabled={busy !== null}
            aria-label={t("shellSetup.closeResultAria", {
              shells: outcomes.map((outcome) => shellLabel(outcome.shell, language)).join(", "),
            })}
          >
            {t("common.close")}
          </button>
        </div>
      )}

      {showInvalid && (
        <div className="shell-banner shell-banner-warning" data-testid="shell-invalid-banner">
          <div className="shell-banner-body" role="alert">
            <strong className="shell-banner-title">
              <Icon name="alert-triangle" size={16} />
              <span>{t("shellSetup.invalidTitle")}</span>
            </strong>
            <p className="hint">
              {invalid.length === 1
                ? t("shellSetup.invalidBody", { shell: shellLabel(invalid[0], language) })
                : t("shellSetup.invalidBodyMany", { shells: invalidShellText })}
            </p>
            <p className="hint">{t("shellSetup.ignoreVsDisableHint")}</p>
          </div>
          <div className="form-actions">
            <button
              type="button"
              className="btn-primary btn-sm"
              onClick={(event) => void reenableInvalid(event.currentTarget)}
              disabled={busy !== null}
              aria-busy={busy === "reenable-invalid" || undefined}
              aria-label={t("shellSetup.reenableAria", { shell: invalidShellText })}
            >
              {busy === "reenable-invalid" ? t("shellSetup.reenabling") : t("shellSetup.reenable")}
            </button>
            <button
              type="button"
              className="btn-secondary btn-sm"
              onClick={(event) => void disableInvalid(event.currentTarget)}
              disabled={busy !== null}
              aria-busy={busy === "invalid-disable" || undefined}
              aria-label={t(
                busy === "invalid-disable" ? "shellSetup.disableShellBusyAria" : "shellSetup.disableShellAria",
                { shell: invalidShellText },
              )}
              title={t("shellSetup.ignoreVsDisableHint")}
            >
              {busy === "invalid-disable" ? t("shellSetup.disabling") : t("shellSetup.disableShell")}
            </button>
            <button
              type="button"
              className="btn-secondary btn-sm"
              onClick={(event) => void ignoreInvalid(event.currentTarget)}
              disabled={busy !== null}
              aria-label={t(
                busy === "invalid-ignore" ? "shellSetup.ignoreBusyAria" : "shellSetup.ignoreAria",
                { shell: invalidShellText },
              )}
              title={t("shellSetup.ignoreVsDisableHint")}
            >
              {t("shellSetup.ignore")}
            </button>
            <button
              type="button"
              className="btn-ghost btn-sm icon-button"
              onClick={(event) => void ignoreInvalid(event.currentTarget)}
              disabled={busy !== null}
              aria-label={t("common.dismiss")}
              title={t("common.dismiss")}
            >
              <Icon name="x" size={14} />
            </button>
          </div>
        </div>
      )}

      {showNotConfigured && (
        <div className="shell-banner shell-banner-info">
          <div className="shell-banner-body" role="status">
            <strong className="shell-banner-title">
              <Icon name="terminal" size={16} />
              <span>{t("shellSetup.notConfiguredTitle")}</span>
            </strong>
            <p className="hint">{t("shellSetup.notConfiguredBody")}</p>
          </div>
          <div className="form-actions">
            <button type="button" className="btn-primary btn-sm" onClick={onOpenSetup}>{t("shellSetup.openSetup")}</button>
            <button
              type="button"
              className="btn-ghost btn-sm"
              onClick={() => setDismissedNotConfigured(true)}
              aria-label={t("shellSetup.notConfiguredTitle")}
            >
              <Icon name="x" size={14} />
            </button>
          </div>
        </div>
      )}

      {showDetected && (
        <div className="shell-banner shell-banner-info">
          <div className="shell-banner-body" role="status">
            <strong className="shell-banner-title">
              <Icon name="info" size={16} />
              <span>{t("shellSetup.newDetectedTitle")}</span>
            </strong>
            <p className="hint">
              {t("shellSetup.newDetectedBody", { shells: detectedShellText })}
            </p>
            <p className="hint">{t("shellSetup.ignoreDetectedHint")}</p>
          </div>
          <div className="form-actions">
            <button
              type="button"
              className="btn-primary btn-sm"
              onClick={(event) => void enableDetected(event.currentTarget)}
              disabled={busy !== null}
              aria-busy={busy === "detected" || undefined}
              aria-label={t(
                busy === "detected" ? "shellSetup.enableDetectedBusyAria" : "shellSetup.enableDetectedAria",
                { shells: detectedShellText },
              )}
            >
              {busy === "detected" ? t("shellSetup.enablingDetected") : t("shellSetup.enableDetected")}
            </button>
            <button
              type="button"
              className="btn-secondary btn-sm"
              onClick={(event) => void ignoreDetected(event.currentTarget)}
              disabled={busy !== null}
              aria-busy={busy === "detected-ignore" || undefined}
              aria-label={t(
                busy === "detected-ignore" ? "shellSetup.ignoreDetectedBusyAria" : "shellSetup.ignoreDetectedAria",
                { shells: detectedShellText },
              )}
              title={t("shellSetup.ignoreDetectedHint")}
            >
              {busy === "detected-ignore" ? t("shellSetup.ignoringDetected") : t("shellSetup.ignoreDetected")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

export default ShellStartupBanner;
