import { useEffect, useRef, useState } from "react";
import type { LocalizedMessage } from "../lib";
import {
  localized,
  dedupeUninstallLoaderSummaries,
  normalizeUninstallConfirm,
  normalizeUninstallPreview,
  resolveBusyTrigger,
  tauriInvoke,
  uninstallErrorMessage,
  uninstallIssueText,
  uninstallLoaderShellsText,
  uninstallLoaderStateLabel,
  uninstallOutcomeText,
  uninstallRetainedDataFiles,
  uninstallRiskSummary,
  type UninstallIssue,
  type UninstallPreview,
} from "../lib";
import { useI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Icon } from "./Icon";
import { Modal, ModalFooter, ModalHeader } from "./Modal";

type Stage = "idle" | "reviewed" | "done";

/**
 * Settings → Danger zone: a single entry opens the uninstall Review Dialog.
 * Destruction is always two-step (preview impact, then confirm); purge needs
 * an explicit acknowledgement and implementation file names live only inside
 * the collapsed Technical details section.
 */
export function UninstallPanel({ onUninstalled }: { onUninstalled?: () => void }) {
  const { language, t } = useI18n();
  const [open, setOpen] = useState(false);
  const [purge, setPurge] = useState(false);
  const [stage, setStage] = useState<Stage>("idle");
  const [error, setError] = useState<LocalizedMessage | null>(null);
  /** Post-apply warnings (for example config_update_failed): the cleanup ran. */
  const [postErrors, setPostErrors] = useState<UninstallIssue[]>([]);
  const [busy, setBusy] = useState(false);
  const [impact, setImpact] = useState<UninstallPreview | null>(null);
  const [purgeAcknowledged, setPurgeAcknowledged] = useState(false);
  const requestToken = useRef(0);
  const reviewHeadingRef = useRef<HTMLHeadingElement | null>(null);
  const doneHeadingRef = useRef<HTMLHeadingElement | null>(null);
  const reviewButtonRef = useRef<HTMLButtonElement | null>(null);
  const confirmButtonRef = useRef<HTMLButtonElement | null>(null);
  const errorRef = useRef<HTMLParagraphElement | null>(null);
  const actionFocusRef = useRef<BusyFocusRequest | null>(null);
  const previousStage = useRef<Stage>("idle");
  const risk = uninstallRiskSummary(purge, language);
  const retainedData = impact ? uninstallRetainedDataFiles(impact) : [];

  // Step changes swap the focused button out of the tree: land focus on the
  // new step's heading, or back on Review when returning to the start.
  useEffect(() => {
    const previous = previousStage.current;
    previousStage.current = stage;
    if (previous === stage) return;
    if (stage === "reviewed") {
      reviewHeadingRef.current?.focus();
    } else if (stage === "done") {
      doneHeadingRef.current?.focus();
    } else if (previous !== "idle") {
      // Only return to Review when the reset unmounted the focused control
      // (Cancel/Start over); a mode radio keeps its own focus.
      const active = document.activeElement;
      if (!active || active === document.body || !active.isConnected) {
        reviewButtonRef.current?.focus();
      }
    }
  }, [stage]);

  // Busy disables Review/Confirm before the step changes (or the request
  // fails); restores only run after the step effect above, so a heading
  // focus handoff is never overwritten.
  useBusyFocus(busy, actionFocusRef);

  const reset = () => {
    requestToken.current += 1;
    setStage("idle");
    setError(null);
    setPostErrors([]);
    setBusy(false);
    setImpact(null);
    setPurgeAcknowledged(false);
  };

  const openDialog = () => {
    reset();
    setPurge(false);
    setOpen(true);
  };

  const closeDialog = () => {
    if (busy) return;
    reset();
    setOpen(false);
  };

  const selectMode = (value: boolean) => {
    reset();
    setPurge(value);
  };

  const review = async () => {
    if (stage !== "idle" || busy) return;
    actionFocusRef.current = {
      target: resolveBusyTrigger(reviewButtonRef.current),
      fallback: () => errorRef.current ?? reviewButtonRef.current,
    };
    const token = ++requestToken.current;
    setBusy(true);
    setError(null);
    try {
      const plan = normalizeUninstallPreview(await tauriInvoke("uninstall_preview", { purge }));
      if (requestToken.current !== token) return;
      setImpact(plan);
      setStage("reviewed");
    } catch (reason) {
      if (requestToken.current === token) setError(localized((lang) => uninstallErrorMessage(reason, lang)));
    } finally {
      if (requestToken.current === token) setBusy(false);
    }
  };

  const confirm = async () => {
    // Two-step guard: the destructive command is unreachable until review completed.
    if (stage !== "reviewed" || busy || !impact || !impact.canApply) return;
    if (purge && !purgeAcknowledged) return;
    actionFocusRef.current = {
      target: resolveBusyTrigger(confirmButtonRef.current),
      fallback: () => errorRef.current ?? confirmButtonRef.current,
    };
    const token = ++requestToken.current;
    setBusy(true);
    setError(null);
    try {
      // Profiles (and purge targets) are already removed when post-apply
      // warnings such as config_update_failed come back, so this is a
      // completed-with-errors result: finish the flow, notify the owner and
      // show localized warnings instead of failing back to the review step.
      const result = normalizeUninstallConfirm(await tauriInvoke("uninstall_confirm", { purge }));
      if (requestToken.current !== token) return;
      setPostErrors(result.errors);
      setStage("done");
      onUninstalled?.();
    } catch (reason) {
      if (requestToken.current === token) setError(localized((lang) => uninstallErrorMessage(reason, lang)));
    } finally {
      if (requestToken.current === token) setBusy(false);
    }
  };

  return (
    <section className="panel danger-zone" aria-labelledby="uninstall-title" data-testid="danger-zone">
      <div className="danger-zone-row">
        <span className="danger-zone-icon" aria-hidden="true"><Icon name="alert-triangle" size={20} /></span>
        <div className="danger-zone-copy">
          <h2 id="uninstall-title" tabIndex={-1}>{t("uninstall.dangerTitle")}</h2>
          <p className="hint">{t("uninstall.dangerHint")}</p>
        </div>
        <button type="button" className="btn-danger" onClick={openDialog}>
          {t("uninstall.open")}
        </button>
      </div>

      {open && (
        <Modal
          labelledBy="uninstall-dialog-title"
          describedBy="uninstall-dialog-desc"
          size="md"
          busy={busy}
          initialFocusRef={reviewButtonRef}
          onRequestClose={closeDialog}
          testId="uninstall-dialog"
          className="uninstall-dialog"
        >
          <ModalHeader
            id="uninstall-dialog-title"
            title={t("uninstall.dialogTitle")}
            description={t("uninstall.dialogIntro")}
            descriptionId="uninstall-dialog-desc"
            closeLabel={t("uninstall.closeDialogAria")}
            onClose={closeDialog}
            busy={busy}
          />
          <div className="modal-body">
            {stage === "idle" && (
              <>
                <fieldset className="field-group uninstall-mode">
                  <legend>{t("uninstall.mode")}</legend>
                  <label className={`choice-card${!purge ? " is-selected" : ""}`}>
                    <input type="radio" name="uninstall-mode" checked={!purge} onChange={() => selectMode(false)} />
                    <span className="choice-copy">
                      <strong>{t("uninstall.retainTitle")}</strong>
                      <span className="hint">{t("uninstall.retainSummary")}</span>
                    </span>
                  </label>
                  <label className={`choice-card is-danger${purge ? " is-selected" : ""}`}>
                    <input type="radio" name="uninstall-mode" checked={purge} onChange={() => selectMode(true)} />
                    <span className="choice-copy">
                      <strong>{t("uninstall.purgeTitle")}</strong>
                      <span className="hint">{t("uninstall.purgeSummary")}</span>
                    </span>
                  </label>
                </fieldset>

                <details className="uninstall-what-changes">
                  <summary>{t("uninstall.whatChanges")}</summary>
                  <div className="risk-summary" role="group" aria-label={t("uninstall.riskSummary")}>
                    <div className="risk-column">
                      <h3>{t("uninstall.kept")}</h3>
                      <ul>{risk.kept.map((item) => <li key={item}>{item}</li>)}</ul>
                    </div>
                    <div className="risk-column">
                      <h3>{t("uninstall.removed")}</h3>
                      <ul>{risk.removed.map((item) => <li key={item}>{item}</li>)}</ul>
                    </div>
                  </div>
                  <p className="boundary-note">{risk.protected.join(" ")}</p>
                </details>
              </>
            )}

            {stage === "reviewed" && (
              <div className="review-block">
                <h3 ref={reviewHeadingRef} tabIndex={-1}>{t("uninstall.reviewTitle")}</h3>
                <ul>{risk.removed.map((item) => <li key={item}>{item}</li>)}</ul>
                <p className="hint">{t("uninstall.keptInline", { items: risk.kept.join("; ") })}</p>

                {impact && (
                  <div className="uninstall-impact" data-testid="uninstall-impact">
                    <h4>{t("uninstall.impactTitle")}</h4>

                    {impact.blockers.length > 0 && (
                      <div className="form-error" role="alert" data-testid="uninstall-blockers">
                        <p>{t("uninstall.blockers")}</p>
                        <ul>
                          {impact.blockers.map((issue, index) => (
                            <li key={`blocker-${index}`}>{uninstallIssueText(issue, language)}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {impact.warnings.length > 0 && (
                      <div data-testid="uninstall-warnings">
                        <p><strong>{t("uninstall.warnings")}</strong></p>
                        <ul>
                          {impact.warnings.map((issue, index) => (
                            <li key={`warning-${index}`}>{uninstallIssueText(issue, language)}</li>
                          ))}
                        </ul>
                      </div>
                    )}

                    <h4>{t("uninstall.loaders")}</h4>
                    {impact.loaders.length === 0 ? (
                      <p className="hint">{t("uninstall.loader.empty")}</p>
                    ) : (
                      <ul>
                        {dedupeUninstallLoaderSummaries(impact.loaders).map((loader, index) => (
                          <li key={`loader-${index}`}>
                            {t("uninstall.loader.summary", {
                              shells: uninstallLoaderShellsText(loader.shells, language),
                              state: uninstallLoaderStateLabel(loader.state, language),
                            })}
                          </li>
                        ))}
                      </ul>
                    )}

                    <details className="technical-details">
                      <summary>{t("uninstall.technicalDetails")}</summary>
                      <h4>{t("uninstall.loader.technicalHeading")}</h4>
                      {impact.loaders.length === 0 ? (
                        <p className="hint">{t("uninstall.loader.empty")}</p>
                      ) : (
                        <ul>
                          {impact.loaders.map((loader, index) => (
                            <li key={`loader-path-${index}`}>
                              {t("uninstall.loader.line", {
                                shells: uninstallLoaderShellsText(loader.shells, language),
                                state: uninstallLoaderStateLabel(loader.state, language),
                                target: loader.target,
                              })}
                              {loader.willBackup && loader.backupDir && (
                                <span className="hint">
                                  {" "}
                                  {t("uninstall.loader.backup", { dir: loader.backupDir, keep: impact.backupKeep })}
                                </span>
                              )}
                            </li>
                          ))}
                        </ul>
                      )}
                      {impact.mode === "purge" ? (
                        <>
                          <h4>{t("uninstall.purgeDeletions", { count: impact.purgeDeletions.length })}</h4>
                          <ul>
                            {impact.purgeDeletions.map((path) => <li key={`delete-${path}`}>{path}</li>)}
                          </ul>
                        </>
                      ) : (
                        <>
                          <h4>{t("uninstall.retainedData", { count: retainedData.length })}</h4>
                          <ul>
                            {retainedData.map((path) => <li key={`keep-${path}`}>{path}</li>)}
                          </ul>
                        </>
                      )}
                      <h4>{t("uninstall.retainedBackups")}</h4>
                      {impact.retainedBackups.length === 0 ? (
                        <p className="hint">{t("uninstall.retainedBackups.empty")}</p>
                      ) : (
                        <ul>
                          {impact.retainedBackups.map((path) => <li key={`backup-${path}`}>{path}</li>)}
                        </ul>
                      )}
                      <p className="hint">{t("uninstall.retainedConfig", { path: impact.configFile })}</p>
                    </details>
                    <p className="boundary-note">{t("uninstall.targetsNeverDeleted")}</p>
                  </div>
                )}

                {impact && !impact.canApply && (
                  <p className="form-error" role="alert">{t("uninstall.blockedConfirm")}</p>
                )}
              </div>
            )}

            {stage === "done" && (
              <>
                <div className="review-block uninstall-done" role="status">
                  <span className="empty-state-icon is-success" aria-hidden="true"><Icon name="circle-check" size={24} /></span>
                  <h3 ref={doneHeadingRef} tabIndex={-1}>{t("uninstall.doneTitle")}</h3>
                  <p>{uninstallOutcomeText(purge, language)}</p>
                </div>
                {postErrors.length > 0 && (
                  <div className="form-error" role="alert" data-testid="uninstall-partial-errors">
                    <p>
                      {t(
                        postErrors.length === 1 ? "uninstall.partialHeadingOne" : "uninstall.partialHeadingMany",
                        { count: postErrors.length },
                      )}
                    </p>
                    <ul>
                      {postErrors.map((issue, index) => (
                        <li key={`uninstall-post-error-${index}`}>{uninstallIssueText(issue, language)}</li>
                      ))}
                    </ul>
                  </div>
                )}
              </>
            )}

            {error && <p ref={errorRef} className="form-error" role="alert" tabIndex={-1}>{error.render(language, t)}</p>}
          </div>

          <ModalFooter>
            {stage === "idle" && (
              <>
                <button type="button" className="btn-secondary" onClick={closeDialog} disabled={busy}>
                  {t("common.cancel")}
                </button>
                <button type="button" className="btn-primary" ref={reviewButtonRef} onClick={() => void review()} disabled={busy} aria-busy={busy || undefined}>
                  {busy ? t("uninstall.loadingImpact") : (purge ? t("uninstall.reviewPurge") : t("uninstall.reviewUninstall"))}
                </button>
              </>
            )}
            {stage === "reviewed" && (
              <>
                {purge && impact?.canApply && (
                  <label className="check-row purge-confirm-check">
                    <input
                      type="checkbox"
                      name="uninstall-purge-acknowledge"
                      checked={purgeAcknowledged}
                      onChange={(event) => setPurgeAcknowledged(event.target.checked)}
                      disabled={busy}
                    />
                    <span>{t("uninstall.purgeCheck")}</span>
                  </label>
                )}
                <button type="button" className="btn-secondary" onClick={reset} disabled={busy} aria-label={t("uninstall.cancelReviewAria")}>
                  {t("common.cancel")}
                </button>
                <button
                  ref={confirmButtonRef}
                  type="button"
                  className="btn-danger btn-danger-solid"
                  onClick={() => void confirm()}
                  disabled={busy || !impact || !impact.canApply || (purge && !purgeAcknowledged)}
                >
                  {busy ? t("uninstall.working") : (purge ? t("uninstall.confirmPurge") : t("uninstall.confirmUninstall"))}
                </button>
              </>
            )}
            {stage === "done" && (
              <button type="button" className="btn-primary" onClick={closeDialog}>
                {t("uninstall.close")}
              </button>
            )}
          </ModalFooter>
        </Modal>
      )}
    </section>
  );
}

export default UninstallPanel;
