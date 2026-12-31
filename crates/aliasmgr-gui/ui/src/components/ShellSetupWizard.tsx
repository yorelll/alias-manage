import { useEffect, useRef, useState } from "react";
import type {
  LocalizedMessage,
  ShellPathOverride,
  ShellSetupOutcome,
  ShellSetupPlan,
  ShellStatus,
  StatusAnnouncement,
} from "../lib";
import {
  copyToClipboard,
  defaultWizardSelection,
  displayHomePath,
  localized,
  nextStatusAnnouncement,
  normalizeShellSetupOutcome,
  normalizeShellSetupPlan,
  resolveBusyTrigger,
  shellLabel,
  shellLoaderLabel,
  shellOptionState,
  shellOptionStateLabel,
  shellCountLabel,
  shellSetupArgs,
  shellSetupOutcomeLines,
  shellSourceLabel,
  setupErrorMessage,
  setupOutcomeHasSyncResults,
  setupOutcomeLoaderErrorText,
  setupOutcomeShowsReload,
  syncFailureMessage,
  tauriInvoke,
  wizardReadiness,
} from "../lib";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Badge } from "./Badge";
import { Icon } from "./Icon";
import { Modal, ModalFooter } from "./Modal";
import { Switch } from "./Switch";
import { useToast } from "./Toast";

interface ShellSetupWizardProps {
  statuses: ShellStatus[];
  loading: boolean;
  error: string | null;
  firstRun?: boolean;
  onRescan: () => void;
  onClose: () => void;
  onApplied: () => void;
}

type WizardStep = "choose" | "preview" | "result";

export function ShellSetupWizard({
  statuses,
  loading,
  error,
  firstRun = false,
  onRescan,
  onClose,
  onApplied,
}: ShellSetupWizardProps) {
  const { language, t } = useI18n();
  const latest = useLatestI18n();
  const toast = useToast();
  const [selected, setSelected] = useState<string[]>([]);
  const [overrides, setOverrides] = useState<Record<string, ShellPathOverride>>({});
  const [plans, setPlans] = useState<ShellSetupPlan[]>([]);
  const [outcomes, setOutcomes] = useState<ShellSetupOutcome[]>([]);
  const [actionError, setActionError] = useState<LocalizedMessage | null>(null);
  const [busy, setBusy] = useState<"preview" | "apply" | "skip" | null>(null);
  const [applied, setApplied] = useState(false);
  const [step, setStep] = useState<WizardStep>("choose");
  const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);
  const [resultAnnouncement, setResultAnnouncement] = useState<StatusAnnouncement | null>(null);
  const initialized = useRef(false);
  const previewSlot = useRef<0 | 1>(0);
  const resultSlot = useRef<0 | 1>(0);
  const titleRef = useRef<HTMLHeadingElement | null>(null);
  const busyFocusRef = useRef<BusyFocusRequest | null>(null);
  const rescanFocusRef = useRef<BusyFocusRequest | null>(null);

  // Preview/apply/skip disable their triggers while running; return focus
  // once the action settles unless the user moved it or the wizard closed.
  useBusyFocus(busy !== null, busyFocusRef);
  useBusyFocus(loading, rescanFocusRef);

  // First-run setup takes the initial focus so keyboard users start on the
  // wizard heading; never steal focus from a control the user already reached.
  useEffect(() => {
    if (!firstRun) return;
    const active = document.activeElement;
    if (!active || active === document.body) titleRef.current?.focus();
  }, [firstRun]);

  // Resolved hidden announcements are dropped on a language switch so they
  // neither linger nor replay; action errors are stored as LocalizedMessage
  // and re-render in the new language instead of disappearing.
  useEffect(() => {
    setPreviewAnnouncement(null);
    setResultAnnouncement(null);
  }, [language]);

  // Default checks come from persisted intent/valid loaders, never from mere
  // detection alone. A rescan keeps the user's selection for surviving rows.
  useEffect(() => {
    if (statuses.length === 0) return;
    if (!initialized.current) {
      initialized.current = true;
      setSelected(defaultWizardSelection(statuses));
      return;
    }
    setSelected((current) => current.filter((shell) => statuses.some((status) => status.shell === shell)));
  }, [statuses]);

  const readiness = wizardReadiness(statuses, selected, overrides);

  const invalidatePreview = () => {
    setPlans([]);
    setOutcomes([]);
    setApplied(false);
    setActionError(null);
    setPreviewAnnouncement(null);
    setResultAnnouncement(null);
    setStep("choose");
  };

  const toggle = (shell: string) => {
    setSelected((current) => (
      current.includes(shell) ? current.filter((value) => value !== shell) : [...current, shell]
    ));
    invalidatePreview();
  };

  const setOverride = (shell: string, patch: ShellPathOverride) => {
    setOverrides((current) => ({ ...current, [shell]: { ...current[shell], ...patch } }));
    invalidatePreview();
  };

  const readinessMessage = (): LocalizedMessage => localized((_lang, translate) => {
    if (selected.length === 0) return translate("shellSetup.noneSelected");
    if (readiness.blocked.length > 0) return translate("shellSetup.wslHint");
    return translate("shellSetup.notDetectedHint");
  });

  const preview = async () => {
    setActionError(null);
    if (!readiness.ready) {
      setActionError(readinessMessage());
      return;
    }
    setBusy("preview");
    setPlans([]);
    setOutcomes([]);
    setApplied(false);
    setPreviewAnnouncement(null);
    setResultAnnouncement(null);
    try {
      const next: ShellSetupPlan[] = [];
      for (const shell of selected) {
        const plan = normalizeShellSetupPlan(
          await tauriInvoke("shell_setup_plan", shellSetupArgs(shell, overrides[shell])),
        );
        next.push(plan);
      }
      setPlans(next);
      setStep("preview");
      const announcement = nextStatusAnnouncement(
        previewSlot.current,
        latest.t("shellSetup.wizardPreviewReady", { shells: shellCountLabel(next.length, latest.language()) }),
      );
      previewSlot.current = announcement.slot;
      setPreviewAnnouncement(announcement.announcement);
    } catch (reason) {
      setActionError(localized((lang, translate) => translate("shellSetup.applyFailed", { error: setupErrorMessage(reason, lang) })));
    } finally {
      setBusy(null);
    }
  };

  const apply = async () => {
    setActionError(null);
    if (!readiness.ready) {
      setActionError(readinessMessage());
      return;
    }
    if (plans.length !== selected.length) {
      setActionError(localized((_lang, translate) => translate("shellSetup.previewNeeded")));
      return;
    }
    setBusy("apply");
    setResultAnnouncement(null);
    const results: ShellSetupOutcome[] = [];
    try {
      for (const shell of selected) {
        try {
          const outcome = normalizeShellSetupOutcome(
            await tauriInvoke("shell_setup_apply", shellSetupArgs(shell, overrides[shell])),
          );
          results.push(outcome);
        } catch (reason) {
          setActionError(localized((lang, translate) => translate("shellSetup.applyFailed", { error: setupErrorMessage(reason, lang) })));
        }
      }
      setOutcomes(results);
      setApplied(results.length > 0);
      if (results.length > 0) {
        setStep("result");
        const announcement = nextStatusAnnouncement(
          resultSlot.current,
          latest.t("shellSetup.wizardResultReady", { shells: shellCountLabel(results.length, latest.language()) }),
        );
        resultSlot.current = announcement.slot;
        setResultAnnouncement(announcement.announcement);
        onApplied();
      }
    } finally {
      setBusy(null);
    }
  };

  const skip = async () => {
    setBusy("skip");
    setActionError(null);
    try {
      await tauriInvoke("shell_setup_skip");
      onClose();
    } catch (reason) {
      setActionError(localized((_lang, translate) => translate("shellSetup.applyFailed", { error: String(reason) })));
      setBusy(null);
    }
  };

  // X / Escape / overlay before the setup is applied persist the same skip as
  // "Skip for now", so a first-run user is not shown the onboarding again on
  // the next launch.
  const requestClose = () => {
    if (busy !== null) return;
    if (applied) {
      onClose();
      return;
    }
    void skip();
  };

  const copyReload = async (command: string) => {
    try {
      await copyToClipboard(command, language);
      toast.push({ tone: "success", message: localized((_lang, tr) => tr("shellSetup.reloadCopied")) });
    } catch (reason) {
      toast.push({ tone: "danger", message: localized((_lang, tr) => tr("generated.copyFailed", { label: tr("shellSetup.copyReload"), error: String(reason) })) });
    }
  };

  const stepIndex = step === "choose" ? 0 : step === "preview" ? 1 : 2;
  const stepLabels = [t("shellSetup.stepChoose"), t("shellSetup.stepPreview"), t("shellSetup.stepResult")];
  // First-run Done copy reflects whether any shell actually synced: a fresh
  // config with zero aliases has no generated file to reload yet (F2-06).
  const hasSyncedShells = outcomes.some((outcome) => setupOutcomeHasSyncResults(outcome));

  return (
    <Modal
      labelledBy="shell-setup-title"
      describedBy="shell-setup-desc"
      size="md"
      busy={busy !== null}
      initialFocusRef={firstRun ? titleRef : undefined}
      onRequestClose={requestClose}
      testId="shell-setup-wizard"
      className="shell-setup-wizard"
    >
      <header className="modal-header">
        <div className="modal-heading">
          <h2 id="shell-setup-title" className="modal-title" ref={titleRef} tabIndex={-1}>
            {firstRun
              ? (step === "result" ? t("shellSetup.firstRunDoneTitle") : t("shellSetup.firstRunTitle"))
              : t("shellSetup.title")}
          </h2>
          <p id="shell-setup-desc" className="modal-description">
            {firstRun
              ? (step === "result" ? t("shellSetup.firstRunDoneIntro") : t("shellSetup.firstRunIntro"))
              : t("shellSetup.settingsHint")}
          </p>
        </div>
        <button
          type="button"
          className="icon-button modal-close"
          aria-label={t("common.close")}
          onClick={requestClose}
          disabled={busy !== null}
        >
          <Icon name="x" size={16} />
        </button>
      </header>

      <div className="modal-body">
        <ol className="step-indicator" aria-label={t("shellSetup.stepIndicator", { current: stepIndex + 1, total: 3 })}>
          {stepLabels.map((label, index) => (
            <li
              key={label}
              className={`step${index === stepIndex ? " is-current" : ""}${index < stepIndex ? " is-done" : ""}`}
              aria-current={index === stepIndex ? "step" : undefined}
            >
              <span className="step-number" aria-hidden="true">{index < stepIndex ? <Icon name="check" size={12} /> : index + 1}</span>
              <span>{label}</span>
            </li>
          ))}
        </ol>

        <p className="visually-hidden" role="status" data-testid="shell-setup-preview-status">
          {plans.length > 0 && previewAnnouncement?.slot === 0 ? previewAnnouncement.text : ""}
        </p>
        <p className="visually-hidden" role="status" data-testid="shell-setup-preview-status-alt">
          {plans.length > 0 && previewAnnouncement?.slot === 1 ? previewAnnouncement.text : ""}
        </p>
        <p className="visually-hidden" role="status" data-testid="shell-setup-result-status">
          {outcomes.length > 0 && resultAnnouncement?.slot === 0 ? resultAnnouncement.text : ""}
        </p>
        <p className="visually-hidden" role="status" data-testid="shell-setup-result-status-alt">
          {outcomes.length > 0 && resultAnnouncement?.slot === 1 ? resultAnnouncement.text : ""}
        </p>

        {error && <p className="form-error" role="alert">{t("shellSetup.wizardFailed", { error })}</p>}
        {actionError && <p className="form-error" role="alert">{actionError.render(language, t)}</p>}
        {loading && statuses.length === 0 && <p role="status">{t("shellSetup.scanning")}</p>}

        {step === "choose" && (
          <>
            <p className="hint">{t("shellSetup.selectHint")}</p>
            <ul className="shell-list">
              {statuses.map((status) => {
                const state = shellOptionState(status);
                const checked = selected.includes(status.shell);
                const override = overrides[status.shell] ?? {};
                const editable = checked && (status.action === "needs_path" || !status.detected || status.wsl);
                const detected = status.detected;
                return (
                  <li className="shell-row" key={status.shell} data-shell={status.shell}>
                    <div className="shell-row-header">
                      <span className="shell-row-title">
                        <Icon name="terminal" size={16} />
                        <strong>{shellLabel(status.shell, language)}</strong>
                        <Badge tone={detected ? "success" : "neutral"} icon={detected ? "circle-check" : "circle"}>
                          {detected
                            ? t("shellSetup.detectedBadge")
                            : status.loader_status === "unavailable"
                              ? t("shellSetup.notAvailableOnOs")
                              : t("shellSetup.notDetectedBadge")}
                        </Badge>
                      </span>
                      <Switch
                        checked={checked}
                        label={`${shellLabel(status.shell, language)} — ${shellOptionStateLabel(state, language)}`}
                        name={`shell-setup-${status.shell}-selected`}
                        disabled={busy !== null}
                        onChange={() => toggle(status.shell)}
                      />
                    </div>
                    {/* The badge already carries the not-detected state; only a
                        detected shell shows its target file (home-relative,
                        full path in Details) and WSL rows show their state. */}
                    {(detected || status.wsl) && (
                      <p className="hint">
                        {detected
                          ? t("shellSetup.targetFile", { path: displayHomePath(status.loader_target ?? status.executable ?? "—", status.shell) })
                          : shellOptionStateLabel(state, language)}
                        {detected && status.wsl ? ` · ${shellOptionStateLabel(state, language)}` : ""}
                      </p>
                    )}
                    <details className="shell-row-details">
                      <summary>{t("shellSetup.detailsToggle")}</summary>
                      <p className="hint">
                        {detected
                          ? `${status.executable ?? ""} · ${shellSourceLabel(status.source, language)}${
                              status.version ? ` · ${t("shellSetup.version")} ${status.version}` : ""
                            }`
                          : t("shellSetup.notDetected")}
                      </p>
                      <p className="hint">
                        {shellLoaderLabel(status.loader_status, language)}
                        {status.loader_target ? ` — ${status.loader_target}` : ""}
                      </p>
                      {status.wsl && <p className="hint warning">{t("shellSetup.wslHint")}</p>}
                    </details>

                    {editable && (
                      <div className="field-grid shell-path-editor">
                        <label className="field">
                          <span>{t("shellSetup.executable")}</span>
                          <input
                            name={`shell-setup-${status.shell}-executable`}
                            value={override.executable ?? ""}
                            placeholder={status.executable ?? ""}
                            onChange={(event) => setOverride(status.shell, { executable: event.target.value })}
                            autoComplete="off"
                            spellCheck={false}
                          />
                        </label>
                        <label className="field">
                          <span>{t("shellSetup.profile")}</span>
                          <input
                            name={`shell-setup-${status.shell}-profile`}
                            value={override.profile ?? ""}
                            placeholder={status.loader_target ?? ""}
                            onChange={(event) => setOverride(status.shell, { profile: event.target.value })}
                            autoComplete="off"
                            spellCheck={false}
                          />
                        </label>
                        <p className="hint field-full">
                          {t("shellSetup.useDefault")} {t("shellSetup.notDetectedHint")}
                        </p>
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          </>
        )}

        {step === "preview" && (
          <section className="shell-preview" aria-labelledby="shell-preview-title">
            <h3 id="shell-preview-title" className="section-title">{t("shellSetup.previewTitle")}</h3>
            <p className="hint">{t("shellSetup.previewHintShort")}</p>
            {plans.map((plan) => (
              <div className="shell-preview-item" key={plan.shell}>
                <p className="shell-result-shell">{shellLabel(plan.shell, language)}</p>
                {plan.previewTarget ? (
                  <>
                    <p className="hint">{t("shellSetup.targetFile", { path: displayHomePath(plan.previewTarget, plan.shell) })}</p>
                    {plan.loaderBlock && (
                      <details className="shell-preview-code">
                        <summary>{t("shellSetup.showShellCode")}</summary>
                        <pre className="code-block">{plan.loaderBlock}</pre>
                      </details>
                    )}
                  </>
                ) : (
                  <p className="hint">{t("shellSetup.noPreview")}</p>
                )}
              </div>
            ))}
          </section>
        )}

        {step === "result" && outcomes.length > 0 && (
          <section className="shell-result" aria-labelledby="shell-result-title">
            <span className="empty-state-icon is-success" aria-hidden="true"><Icon name="circle-check" size={24} /></span>
            <h3 id="shell-result-title" className="section-title">
              {firstRun ? t("shellSetup.resultSummaryTitle") : t("shellSetup.resultDone")}
            </h3>
            <p className="hint">
              {hasSyncedShells ? t("shellSetup.resultDoneBody") : t("shellSetup.resultDoneBodyEmpty")}
            </p>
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
                  {outcome.syncError && <p className="form-error" role="alert">{t("shellSetup.resultSyncError", { error: outcome.syncError })}</p>}
                  {setupOutcomeShowsReload(outcome) && (
                    <div className="shell-result-reload">
                      <p className="reload-command-label">{t("generated.reloadTitle")}</p>
                      <pre className="code-block">{outcome.reloadCommand}</pre>
                      <button type="button" className="btn-secondary btn-sm" onClick={() => void copyReload(outcome.reloadCommand as string)}>
                        <Icon name="copy" size={14} />
                        <span>{t("shellSetup.copyReload")}</span>
                      </button>
                    </div>
                  )}
                  {outcome.loaderError && (
                    <p className="form-error" role="alert">
                      {t("shellSetup.loaderNotInstalled")} {setupOutcomeLoaderErrorText(outcome, language)}
                    </p>
                  )}
                  <details className="shell-result-details">
                    <summary>{t("shellSetup.detailsToggle")}</summary>
                    <ul>
                      {shellSetupOutcomeLines(outcome, language).map((line) => (
                        <li key={line}>{line}</li>
                      ))}
                    </ul>
                  </details>
                </div>
              );
            })}
          </section>
        )}
      </div>

      <ModalFooter>
        {step === "choose" && (
          <>
            <button
              type="button"
              className="btn-ghost"
              onClick={(event) => {
                busyFocusRef.current = { target: resolveBusyTrigger(event.currentTarget), fallback: () => titleRef.current };
                void skip();
              }}
              disabled={busy !== null}
            >
              {busy === "skip" ? t("shellSetup.applying") : t("shellSetup.skip")}
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={(event) => {
                rescanFocusRef.current = {
                  target: resolveBusyTrigger(event.currentTarget),
                  fallback: () => titleRef.current,
                };
                onRescan();
              }}
              disabled={loading || busy !== null}
              aria-label={loading ? t("shellSetup.scanning") : t("shellSetup.rescanWizardAria")}
            >
              <Icon name="rotate" size={14} />
              <span>{loading ? t("shellSetup.scanning") : t("shellSetup.rescan")}</span>
            </button>
            <button
              type="button"
              className="btn-primary"
              onClick={(event) => {
                busyFocusRef.current = { target: resolveBusyTrigger(event.currentTarget), fallback: () => titleRef.current };
                void preview();
              }}
              disabled={busy !== null || !readiness.ready}
            >
              {busy === "preview" ? t("shellSetup.previewing") : t("shellSetup.next")}
            </button>
          </>
        )}
        {step === "preview" && (
          <>
            <button type="button" className="btn-secondary" onClick={() => setStep("choose")} disabled={busy !== null}>
              {t("shellSetup.back")}
            </button>
            <button
              type="button"
              className="btn-primary"
              onClick={(event) => {
                busyFocusRef.current = { target: resolveBusyTrigger(event.currentTarget), fallback: () => titleRef.current };
                void apply();
              }}
              disabled={busy !== null || !readiness.ready || plans.length !== selected.length}
            >
              {busy === "apply" ? t("shellSetup.applying") : t("shellSetup.apply")}
            </button>
          </>
        )}
        {step === "result" && (
          <button type="button" className="btn-primary" onClick={onClose} disabled={busy !== null}>
            {t("shellSetup.finish")}
          </button>
        )}
      </ModalFooter>
    </Modal>
  );
}

export default ShellSetupWizard;
