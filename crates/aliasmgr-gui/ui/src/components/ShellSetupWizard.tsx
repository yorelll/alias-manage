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
  defaultWizardSelection,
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
  setupOutcomeLoaderErrorText,
  tauriInvoke,
  wizardReadiness,
} from "../lib";
import { useI18n, useLatestI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";

interface ShellSetupWizardProps {
  statuses: ShellStatus[];
  loading: boolean;
  error: string | null;
  firstRun?: boolean;
  onRescan: () => void;
  onClose: () => void;
  onApplied: () => void;
}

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
  const [selected, setSelected] = useState<string[]>([]);
  const [overrides, setOverrides] = useState<Record<string, ShellPathOverride>>({});
  const [plans, setPlans] = useState<ShellSetupPlan[]>([]);
  const [outcomes, setOutcomes] = useState<ShellSetupOutcome[]>([]);
  const [actionError, setActionError] = useState<LocalizedMessage | null>(null);
  const [busy, setBusy] = useState<"preview" | "apply" | "skip" | null>(null);
  const [applied, setApplied] = useState(false);
  const [previewAnnouncement, setPreviewAnnouncement] = useState<StatusAnnouncement | null>(null);
  const [resultAnnouncement, setResultAnnouncement] = useState<StatusAnnouncement | null>(null);
  const initialized = useRef(false);
  const previewSlot = useRef<0 | 1>(0);
  const resultSlot = useRef<0 | 1>(0);
  const titleRef = useRef<HTMLDivElement | null>(null);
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

  return (
    <section
      className="panel shell-setup-wizard"
      aria-labelledby="shell-setup-title"
      data-testid="shell-setup-wizard"
    >
      <div className="panel-header">
        <div id="shell-setup-title" className="page-title" ref={titleRef} tabIndex={-1}>
          {firstRun ? t("shellSetup.firstRunTitle") : t("shellSetup.title")}
        </div>
        <button
          type="button"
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
          {loading ? t("shellSetup.scanning") : t("shellSetup.rescan")}
        </button>
      </div>
      <p className="hint">{firstRun ? t("shellSetup.firstRunIntro") : t("shellSetup.settingsHint")}</p>
      <p className="hint">{t("shellSetup.selectHint")}</p>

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

      <ul className="shell-list">
        {statuses.map((status) => {
          const state = shellOptionState(status);
          const checked = selected.includes(status.shell);
          const override = overrides[status.shell] ?? {};
          const editable = checked && (status.action === "needs_path" || !status.detected || status.wsl);
          return (
            <li className="shell-row" key={status.shell} data-shell={status.shell}>
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={checked}
                  disabled={busy !== null}
                  onChange={() => toggle(status.shell)}
                  aria-label={`${shellLabel(status.shell, language)} — ${shellOptionStateLabel(state, language)}`}
                />
                <strong>{shellLabel(status.shell, language)}</strong>
                <span className={`badge badge-${state}`}>{shellOptionStateLabel(state, language)}</span>
              </label>

              <p className="hint">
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

              {status.wsl && <p className="hint warning">{t("shellSetup.wslHint")}</p>}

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

      {plans.length > 0 && (
        <section className="shell-preview" aria-labelledby="shell-preview-title">
          <p id="shell-preview-title" className="section-title">{t("shellSetup.previewTitle")}</p>
          {plans.map((plan) => (
            <div className="shell-preview-item" key={plan.shell}>
              <p className="shell-result-shell">{shellLabel(plan.shell, language)}</p>
              {plan.previewTarget ? (
                <>
                  <p>
                    <strong>{t("shellSetup.target")}:</strong> <code>{plan.previewTarget}</code>
                  </p>
                  <pre className="code-block">{plan.loaderBlock ?? ""}</pre>
                </>
              ) : (
                <p className="hint">{t("shellSetup.noPreview")}</p>
              )}
            </div>
          ))}
        </section>
      )}

      {outcomes.length > 0 && (
        <section className="shell-result" aria-labelledby="shell-result-title">
          <p id="shell-result-title" className="section-title">{t("shellSetup.resultTitle")}</p>
          {outcomes.map((outcome) => (
            <div className="shell-result-item" key={outcome.shell}>
              <p className="shell-result-shell">{shellLabel(outcome.shell, language)}</p>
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
          ))}
        </section>
      )}

      <div className="form-actions">
        {!applied && (
          <button
            type="button"
            onClick={(event) => {
              busyFocusRef.current = { target: resolveBusyTrigger(event.currentTarget), fallback: () => titleRef.current };
              void skip();
            }}
            disabled={busy !== null}
          >
            {busy === "skip" ? t("shellSetup.applying") : t("shellSetup.skip")}
          </button>
        )}
        <button
          type="button"
          onClick={(event) => {
            busyFocusRef.current = { target: resolveBusyTrigger(event.currentTarget), fallback: () => titleRef.current };
            void preview();
          }}
          disabled={busy !== null || !readiness.ready}
        >
          {busy === "preview" ? t("shellSetup.previewing") : t("shellSetup.preview")}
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
        {applied && (
          <button type="button" onClick={onClose}>
            {t("common.close")}
          </button>
        )}
      </div>
    </section>
  );
}

export default ShellSetupWizard;
