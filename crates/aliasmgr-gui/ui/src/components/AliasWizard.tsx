import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import type {
  AliasDraftField,
  AliasDto,
  AliasPreflight,
  AliasSaveFocusTarget,
  EnvRow,
  LocalizedMessage,
  PathRestriction,
  PreviewSnippet,
  RestrictionMode,
  SaveAliasOutcome,
  ShellStatus,
} from "../lib";
import {
  SHELLS,
  TARGET_TYPES,
  aliasArgvPreview,
  aliasDraftIssues,
  aliasSaveErrorMessage,
  aliasSaveFocusTarget,
  cwdPlaceholder,
  defaultNewAliasDraft,
  detectPathPlatform,
  emptyAliasDraft,
  environmentToRows,
  finalizeAliasDraft,
  fixedArgsPlaceholderHint,
  foldRestrictionPath,
  isAbsolutePath,
  isAliasConflictError,
  isAliasNameConflictError,
  isImeComposing,
  latestPreviewResponse,
  localized,
  normalizePreviewSnippets,
  normalizeShellStatuses,
  preflightDisabledShells,
  preflightMessage,
  previewAliasArgs,
  resolveBusyTrigger,
  resultCountLabel,
  rowsToEnvironment,
  shellLabel,
  shellLoaderLabel,
  shellOptionState,
  shellOptionStateLabel,
  targetExecutableWarning,
  targetTypeExplanation,
  targetTypeLabel,
  tauriInvoke,
  toggleShell,
  validateAliasDraft,
  wizardEnterSubmits,
} from "../lib";
import { useI18n } from "../language";
import { useBusyFocus } from "../useBusyFocus";
import type { BusyFocusRequest } from "../useBusyFocus";
import { Icon } from "./Icon";
import { InfoTip } from "./InfoTip";
import { Modal, ModalFooter, ModalHeader } from "./Modal";
import { Switch } from "./Switch";
import { TagInput } from "./TagInput";

interface AliasWizardProps {
  initial?: AliasDto;
  tags: string[];
  onCancel: () => void;
  onSave: (alias: AliasDto) => Promise<SaveAliasOutcome>;
  /** Reports the stored record after Reload latest so the owner saves with its new revision. */
  onReloaded?: (alias: AliasDto) => void;
  /** Navigate to the shared shell setup flow, keeping this wizard mounted. */
  onOpenShellSetup?: () => void;
  /** Status rows already loaded by App; avoids a second detection probe. */
  shellStatuses?: ShellStatus[];
  /** Shared `runtime.allow_relative_paths` setting governing working directories. */
  allowRelativePaths?: boolean;
}

/** Canonical snapshot used to detect unsaved wizard changes. */
function draftSnapshot(alias: AliasDto): string {
  return JSON.stringify(finalizeAliasDraft(alias));
}

export function AliasWizard({
  initial,
  tags,
  onCancel,
  onSave,
  onReloaded,
  onOpenShellSetup,
  shellStatuses: initialShellStatuses = [],
  allowRelativePaths = false,
}: AliasWizardProps) {
  const { language, t } = useI18n();
  const [platform] = useState(() => detectPathPlatform());
  const [draft, setDraft] = useState<AliasDto>(() => (
    // New alias: start with only shells enabled in shell integration (F2-07).
    initial ?? defaultNewAliasDraft(initialShellStatuses)
  ));
  /** Set once the user toggles any shell checkbox; stops default re-adoption. */
  const shellsTouchedRef = useRef(false);
  const [envRows, setEnvRows] = useState<EnvRow[]>(() => environmentToRows((initial ?? emptyAliasDraft()).environment));
  const [advanced, setAdvanced] = useState(() => Boolean(initial && (
    initial.fixed_args.length > 0 || Object.keys(initial.environment).length > 0
  )));
  const [previewOpen, setPreviewOpen] = useState(false);
  const [error, setError] = useState<LocalizedMessage | null>(null);
  const [conflict, setConflict] = useState<LocalizedMessage | null>(null);
  const [reloadBusy, setReloadBusy] = useState(false);
  const [nameConflict, setNameConflict] = useState<LocalizedMessage | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Partial<Record<AliasDraftField, string>>>({});
  const [errorFocusTarget, setErrorFocusTarget] = useState<AliasSaveFocusTarget>("error");
  const [errorFocusToken, setErrorFocusToken] = useState(0);
  const [preflight, setPreflight] = useState<AliasPreflight | null>(null);
  const [shellStatuses, setShellStatuses] = useState<ShellStatus[]>(() => normalizeShellStatuses(initialShellStatuses));
  const [previewError, setPreviewError] = useState<LocalizedMessage | null>(null);
  const [previews, setPreviews] = useState<PreviewSnippet[] | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [restrictionPath, setRestrictionPath] = useState("");
  const [restrictionPathInvalid, setRestrictionPathInvalid] = useState(false);
  const [pendingDiscard, setPendingDiscard] = useState(false);
  const keepEditingRef = useRef<HTMLButtonElement | null>(null);
  const cancelButtonRef = useRef<HTMLButtonElement | null>(null);
  const discardReturnFocus = useRef(false);
  // The initial snapshot uses the same default-shell initializer as the draft
  // state; using emptyAliasDraft() here marked an untouched new dialog dirty.
  const initialSnapshot = useRef<string>(draftSnapshot(
    initial ?? defaultNewAliasDraft(initialShellStatuses),
  ));
  const previewToken = useRef(0);
  const savingRef = useRef(false);
  const nameRef = useRef<HTMLInputElement | null>(null);
  const errorSummaryRef = useRef<HTMLParagraphElement | null>(null);
  const preflightRef = useRef<HTMLDivElement | null>(null);
  const conflictRef = useRef<HTMLParagraphElement | null>(null);
  const previewFocusRef = useRef<BusyFocusRequest | null>(null);

  // A failed save moves focus to the summary (error copy or blocking
  // preflight) and scrolls it into view, so a keyboard user at the bottom of
  // the form lands on the explanation.
  useEffect(() => {
    if (errorFocusToken === 0) return;
    const summary = conflict
      ? conflictRef.current
      : errorFocusTarget === "preflight"
        ? preflightRef.current
        : errorSummaryRef.current;
    if (!summary) return;
    summary.focus({ preventScroll: true });
    summary.scrollIntoView?.({ block: "center" });
  }, [errorFocusToken, errorFocusTarget, conflict]);

  // Active validation/preview errors and the structured preflight block are
  // kept and re-translated on a language switch instead of disappearing.
  useEffect(() => {
    if (Object.keys(fieldErrors).length === 0) return;
    const issues = aliasDraftIssues(finalizeAliasDraft(currentDraft()), language, { allowRelativePaths, platform });
    if (issues.length === 0) return;
    const next: Partial<Record<AliasDraftField, string>> = {};
    for (const issue of issues) next[issue.field] = issue.message;
    setFieldErrors(next);
    setError(localized((_lang, translate) => translate("wizard.validationSummary")));
  }, [language]);

  // Inline discard confirmation: opening focuses the safe "Keep editing"
  // action; closing returns focus to the Cancel button that opened it.
  useEffect(() => {
    if (pendingDiscard) {
      keepEditingRef.current?.focus();
      return;
    }
    if (discardReturnFocus.current) {
      discardReturnFocus.current = false;
      cancelButtonRef.current?.focus();
    }
  }, [pendingDiscard]);

  // Disabling "Render preview" while it runs drops focus to <body>; return it
  // to the button when the preview settles unless focus moved elsewhere.
  useBusyFocus(previewing, previewFocusRef);

  // Adopt the enabled-shell defaults for a new alias whose statuses arrive
  // after mount. The untouched snapshot moves with them so Cancel/Esc/X on a
  // form the user has not edited closes cleanly (F2-07 regression).
  const adoptDefaultShells = (normalized: ShellStatus[]) => {
    if (initial || shellsTouchedRef.current) return;
    const defaults = defaultNewAliasDraft(normalized);
    initialSnapshot.current = draftSnapshot(defaults);
    setDraft((current) => ({ ...current, shells: defaults.shells }));
  };

  // Shell availability labels (enabled / disabled / not installed) come from
  // the same core-backed status command the setup panels use. Prefer App's
  // shared rows; only fetch when they are unavailable.
  useEffect(() => {
    if (initialShellStatuses.length > 0) {
      const normalized = normalizeShellStatuses(initialShellStatuses);
      setShellStatuses(normalized);
      adoptDefaultShells(normalized);
      return;
    }
    let cancelled = false;
    tauriInvoke("shell_status")
      .then((value) => {
        if (cancelled) return;
        const normalized = normalizeShellStatuses(value);
        setShellStatuses(normalized);
        adoptDefaultShells(normalized);
      })
      .catch(() => undefined);
    return () => { cancelled = true; };
  }, [initialShellStatuses]);

  const invalidatePreview = () => {
    previewToken.current += 1;
    setPreviews(null);
    setPreviewError(null);
    setPreviewing(false);
  };

  const update = (patch: Partial<AliasDto>) => {
    setDraft((value) => ({ ...value, ...patch }));
    setError(null);
    setConflict(null);
    setNameConflict(null);
    setFieldErrors({});
    setPendingDiscard(false);
    setPreflight(null);
    invalidatePreview();
  };

  const updateEnvRows = (rows: EnvRow[]) => {
    setEnvRows(rows);
    update({ environment: rowsToEnvironment(rows) });
  };

  const currentDraft = () => foldRestrictionPath(
    { ...draft, environment: rowsToEnvironment(envRows) },
    restrictionPath,
  );

  const restriction = draft.restriction ?? null;
  const setRestriction = (next: PathRestriction | null) => update({ restriction: next });
  const addRestrictionPath = () => {
    const path = restrictionPath.trim();
    if (!restriction || !path) return;
    // Immediate feedback: relative restriction directories are rejected here
    // instead of silently joining the list and only failing at save time.
    if (!isAbsolutePath(path, platform)) {
      setRestrictionPathInvalid(true);
      return;
    }
    setRestrictionPathInvalid(false);
    if (!restriction.paths.includes(path)) {
      setRestriction({ ...restriction, paths: [...restriction.paths, path] });
    }
    setRestrictionPath("");
  };

  const save = async () => {
    if (saving || savingRef.current) return;
    const finalized = finalizeAliasDraft(currentDraft());
    const issues = aliasDraftIssues(finalized, language, { allowRelativePaths, platform });
    if (issues.length > 0) {
      const next: Partial<Record<AliasDraftField, string>> = {};
      for (const issue of issues) next[issue.field] = issue.message;
      setFieldErrors(next);
      // Field messages already render inline; the summary only points at them.
      setError(localized((_lang, translate) => translate("wizard.validationSummary")));
      setErrorFocusTarget("error");
      setErrorFocusToken((value) => value + 1);
      return;
    }
    savingRef.current = true;
    setFieldErrors({});
    setSaving(true);
    setError(null);
    setConflict(null);
    setNameConflict(null);
    setPreflight(null);
    try {
      const result = await onSave(finalized);
      setPreflight(result.preflight);
      if (result.error) {
        if (isAliasConflictError(result.error)) {
          // M-12: conflict is pinned in a header banner with a reload action,
          // never buried in the scrolling dialog body or revision jargon.
          setConflict(localized((lang) => aliasSaveErrorMessage(result.error, lang)));
        } else {
          setError(localized((lang) => aliasSaveErrorMessage(result.error, lang)));
          if (isAliasNameConflictError(result.error)) {
            // Duplicate names are field-level errors on Name, in addition to the
            // dialog summary; editing the name clears both.
            setNameConflict(localized((lang) => aliasSaveErrorMessage(result.error, lang)));
          }
        }
      }
      const focusTarget = aliasSaveFocusTarget(result);
      if (focusTarget) {
        setErrorFocusTarget(focusTarget);
        setErrorFocusToken((value) => value + 1);
      }
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  // Replace the draft with the current stored record after a conflict, so the
  // user can re-apply their edit without closing the dialog.
  const reloadLatest = async () => {
    if (!initial || reloadBusy || saving) return;
    setReloadBusy(true);
    setError(null);
    setPreflight(null);
    try {
      const list = await tauriInvoke("list_aliases");
      const found = Array.isArray(list)
        ? (list as AliasDto[]).find((alias) => alias && alias.id === initial.id)
        : undefined;
      if (!found) {
        setConflict(localized((_lang, translate) => translate("wizard.reloadLatestMissing")));
        return;
      }
      const next: AliasDto = {
        ...emptyAliasDraft(),
        ...found,
        fixed_args: found.fixed_args ?? [],
        environment: found.environment ?? {},
        shells: found.shells ?? [],
        tags: found.tags ?? [],
      };
      // M-12: propagate the fresh record (including its revision) to the
      // owner; saveAlias merges against the owner's snapshot, so without this
      // the next save would resend the stale revision and conflict again.
      onReloaded?.(next);
      setDraft(next);
      setEnvRows(environmentToRows(next.environment));
      setAdvanced(Boolean(next.fixed_args.length > 0 || Object.keys(next.environment).length > 0));
      setRestrictionPath("");
      setRestrictionPathInvalid(false);
      setConflict(null);
      setError(null);
      setFieldErrors({});
      setNameConflict(null);
      setPendingDiscard(false);
      invalidatePreview();
      initialSnapshot.current = draftSnapshot(next);
    } catch (reason) {
      setConflict(localized((lang, translate) => translate("wizard.reloadLatestFailed", { error: String(reason) })));
    } finally {
      setReloadBusy(false);
    }
  };

  // Enter in a plain text field submits the form; editors that already own
  // Enter (tag input, row editors, preview and textareas) opt out.
  const handleFormKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    if (isImeComposing(event)) return;
    const target = event.target instanceof HTMLInputElement ? event.target : null;
    const inEditor = Boolean(target?.closest(".row-editor, .tag-input, .preview-block"));
    if (!wizardEnterSubmits({
      key: event.key,
      keyCode: event.keyCode,
      shiftKey: event.shiftKey,
      defaultPrevented: event.defaultPrevented,
      isComposing: event.nativeEvent.isComposing,
      target: target ? { tagName: target.tagName, type: target.type, inEditor } : null,
    })) return;
    event.preventDefault();
    void save();
  };

  const runPreview = async (trigger?: Element | null) => {
    const token = ++previewToken.current;
    const finalized = finalizeAliasDraft(currentDraft());
    const errors = validateAliasDraft(finalized, language, { allowRelativePaths, platform });
    if (errors.length > 0) {
      setPreviewing(false);
      setPreviewError(localized((lang) => validateAliasDraft(finalized, lang, { allowRelativePaths, platform }).join(" ")));
      setPreviews(null);
      return;
    }
    previewFocusRef.current = { target: resolveBusyTrigger(trigger) };
    setPreviewing(true);
    setPreviewError(null);
    setPreviews(null);
    try {
      const result = await tauriInvoke("preview_alias", previewAliasArgs(finalized));
      const snippets = normalizePreviewSnippets(result);
      const latest = latestPreviewResponse(previewToken.current, token, snippets);
      if (latest) setPreviews(latest);
    } catch (reason) {
      if (previewToken.current === token) setPreviewError(localized(() => String(reason)));
    } finally {
      if (previewToken.current === token) setPreviewing(false);
    }
  };

  const dirty = draftSnapshot(currentDraft()) !== initialSnapshot.current;
  const requestCancel = () => {
    if (dirty) {
      setPendingDiscard(true);
      return;
    }
    onCancel();
  };
  // Escape / overlay click: close the inline discard confirmation first, ask
  // when the draft is dirty, or close cleanly. Modal gates this while saving.
  const handleRequestClose = () => {
    if (saving) return;
    if (pendingDiscard) {
      discardReturnFocus.current = true;
      setPendingDiscard(false);
    } else if (dirty) {
      setPendingDiscard(true);
    } else {
      onCancel();
    }
  };
  const noEnabledShells = shellStatuses.length > 0 && shellStatuses.every((status) => !status.enabled);
  const disabledPreflightShells = preflight && !preflight.ok ? preflightDisabledShells(preflight) : [];
  const workingDirectoryValue = (draft.working_directory ?? "").trim();
  const unknownShells = draft.shells.filter((shell) => !(SHELLS as readonly string[]).includes(shell));
  const targetTypeHint = targetTypeExplanation(language);
  const executableWarning = targetExecutableWarning(draft, language);
  const argvPreview = aliasArgvPreview(draft, t("wizard.argvUserArgs"));
  // Announce only a short preview result; the generated code itself is not a
  // live region, so screen readers are not forced to read whole snippets.
  const previewStatus = previewing
    ? t("wizard.rendering")
    : previewError
      ? ""
      : previews
        ? (previews.length === 0 ? t("wizard.noPreview") : t("wizard.previewReady", { results: resultCountLabel(previews.length, language) }))
        : "";
  const title = initial ? t("wizard.editTitle", { name: initial.name }) : t("wizard.addTitle");
  const subtitle = initial ? t("wizard.subtitleEdit") : t("wizard.subtitleCreate");
  const nameError = fieldErrors.name ?? (nameConflict ? nameConflict.render(language, t) : undefined);

  return (
    <Modal
      labelledBy="alias-wizard-title"
      describedBy="alias-wizard-desc"
      size="lg"
      busy={saving}
      initialFocusRef={nameRef}
      onRequestClose={handleRequestClose}
      testId="alias-wizard"
      className="alias-wizard-dialog"
    >
      <ModalHeader
        id="alias-wizard-title"
        title={title}
        description={subtitle}
        descriptionId="alias-wizard-desc"
        closeLabel={t("wizard.closeAria")}
        onClose={handleRequestClose}
        busy={saving}
      />
      {conflict && (
        <div className="alias-conflict-banner" role="alert" data-testid="wizard-conflict-banner">
          <p ref={conflictRef} className="form-error" tabIndex={-1}>
            {conflict.render(language, t)}
          </p>
          {initial && (
            <button
              type="button"
              className="btn-secondary btn-sm"
              onClick={() => void reloadLatest()}
              disabled={reloadBusy || saving}
              aria-busy={reloadBusy || undefined}
            >
              {reloadBusy ? t("wizard.reloadingLatest") : t("wizard.reloadLatest")}
            </button>
          )}
        </div>
      )}
      <form
        className="alias-wizard-form"
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
        onKeyDown={handleFormKeyDown}
      >
        <div className="modal-body alias-wizard-body">
          {error && !pendingDiscard && (
            <p
              ref={errorSummaryRef}
              className="form-error"
              role="alert"
              tabIndex={-1}
              data-testid="wizard-error-summary"
            >
              {t("wizard.unableToSave", { error: error.render(language, t) })}
            </p>
          )}

          {pendingDiscard && (
            <div className="discard-confirm" data-testid="wizard-discard-confirm">
              <p className="hint warning" role="alert">{t("wizard.discardConfirm")}</p>
              <div className="form-actions">
                <button
                  type="button"
                  ref={keepEditingRef}
                  onClick={() => {
                    discardReturnFocus.current = true;
                    setPendingDiscard(false);
                  }}
                >
                  {t("wizard.discardConfirmKeep")}
                </button>
                <button type="button" className="btn-danger" onClick={onCancel}>
                  {t("wizard.discardConfirmAction")}
                </button>
              </div>
            </div>
          )}

          {preflight && !preflight.ok && (
            <div
              ref={preflightRef}
              className="preflight-block"
              role="alert"
              tabIndex={-1}
              data-testid="alias-preflight-block"
            >
              <p className="form-error">{preflightMessage(preflight, language)}</p>
              <p className="hint">{t("preflight.draftKept")}</p>
              {onOpenShellSetup && (
                <button type="button" className="btn-primary" onClick={onOpenShellSetup}>
                  {disabledPreflightShells.length > 0
                    ? t("preflight.enableShellAction", {
                        shell: disabledPreflightShells.map((shell) => shellLabel(shell, language)).join(", "),
                      })
                    : t("preflight.openSetup")}
                </button>
              )}
            </div>
          )}

          <section className="form-section" aria-labelledby="alias-section-basics">
            <h3 id="alias-section-basics" className="form-section-title">{t("wizard.sectionBasics")}</h3>
            <div className="field-grid">
              <div className="field">
                <label className="field-label" htmlFor="alias-name">{t("wizard.name")}</label>
                <input
                  id="alias-name"
                  name="alias-name"
                  ref={nameRef}
                  value={draft.name}
                  onChange={(event) => update({ name: event.target.value })}
                  placeholder={t("wizard.namePlaceholder")}
                  autoComplete="off"
                  autoCapitalize="off"
                  spellCheck={false}
                  aria-invalid={nameError ? true : undefined}
                  aria-describedby={nameError ? "alias-name-error" : undefined}
                />
                {nameError && <span id="alias-name-error" className="field-error">{nameError}</span>}
              </div>

              <div className="field">
                <label className="field-label" htmlFor="alias-target-type">{t("wizard.targetType")}</label>
                <select
                  id="alias-target-type"
                  name="alias-target-type"
                  autoComplete="off"
                  value={draft.target_type}
                  aria-invalid={fieldErrors.target_type ? true : undefined}
                  aria-describedby={fieldErrors.target_type ? "alias-target-type-error alias-target-type-hint" : "alias-target-type-hint"}
                  onChange={(event) => update({ target_type: event.target.value })}
                >
                  {TARGET_TYPES.map((option) => <option key={option.value} value={option.value}>{targetTypeLabel(option.value, language)}</option>)}
                </select>
                {fieldErrors.target_type && (
                  <span id="alias-target-type-error" className="field-error">{fieldErrors.target_type}</span>
                )}
                {!TARGET_TYPES.some((option) => option.value === draft.target_type) && (
                  <span className="hint">
                    {t("wizard.unsupportedType", { type: targetTypeLabel(draft.target_type, language) })}
                  </span>
                )}
                <span id="alias-target-type-hint" className="hint field-hint">
                  {t("wizard.targetTypeShortHint")}
                  <InfoTip label={t("wizard.targetType")} text={targetTypeHint} />
                </span>
              </div>

              <div className="field field-full">
                <label className="field-label" htmlFor="alias-target">{t("wizard.targetLabel")}</label>
                <input
                  id="alias-target"
                  name="alias-target"
                  value={draft.executable}
                  onChange={(event) => update({ executable: event.target.value })}
                  placeholder={t("wizard.targetPlaceholder")}
                  autoComplete="off"
                  autoCapitalize="off"
                  spellCheck={false}
                  aria-invalid={fieldErrors.executable ? true : undefined}
                  aria-describedby={[
                    fieldErrors.executable ? "alias-target-error" : null,
                    executableWarning ? "target-executable-warning" : null,
                  ].filter(Boolean).join(" ") || undefined}
                />
                {fieldErrors.executable && (
                  <span id="alias-target-error" className="field-error">{fieldErrors.executable}</span>
                )}
                {executableWarning && (
                  <span id="target-executable-warning" className="hint warning" role="status">
                    {executableWarning}
                  </span>
                )}
              </div>

              <label className="field field-full">
                <span>{t("wizard.description")}</span>
                <textarea
                  name="alias-description"
                  autoComplete="off"
                  value={draft.description}
                  placeholder={t("wizard.descriptionPlaceholder")}
                  onChange={(event) => update({ description: event.target.value })}
                  rows={2}
                />
              </label>

              <div className="field field-full">
                <TagInput label={t("wizard.tags")} tags={draft.tags} suggestions={tags} onChange={(next) => update({ tags: next })} />
              </div>
            </div>
          </section>

          <section className="form-section" aria-labelledby="alias-section-behavior">
            <h3 id="alias-section-behavior" className="form-section-title">{t("wizard.sectionBehavior")}</h3>
            <div className="field-grid">
              <fieldset
                className="field-group field-full shell-choice-group"
                aria-describedby={fieldErrors.shells ? "alias-shells-error" : undefined}
              >
                <legend>{t("wizard.shells")}</legend>
                <p className="hint">{t("wizard.shellsHint")}</p>
                {noEnabledShells && (
                  <div className="inline-notice" role="status" data-testid="wizard-no-enabled-shell">
                    <p><strong>{t("wizard.noEnabledShellTitle")}</strong></p>
                    <p className="hint">{t("wizard.noEnabledShellBody")}</p>
                    {onOpenShellSetup && (
                      <button type="button" className="btn-secondary" onClick={onOpenShellSetup}>
                        {t("preflight.openSetup")}
                      </button>
                    )}
                  </div>
                )}
                <div className="check-group shell-choice-chips">
                  {SHELLS.map((shell) => {
                    const status = shellStatuses.find((entry) => entry.shell === shell);
                    return (
                      <label className="check-row shell-chip" key={shell}>
                        <input
                          type="checkbox"
                          name="alias-shells"
                          value={shell}
                          aria-label={shellLabel(shell, language)}
                          aria-describedby={status ? `alias-shell-${shell}-status` : undefined}
                          checked={draft.shells.includes(shell)}
                          onChange={() => {
                            shellsTouchedRef.current = true;
                            update({ shells: toggleShell(draft.shells, shell) });
                          }}
                        />
                        <span>{shellLabel(shell, language)}</span>
                        {status && (
                          <span
                            id={`alias-shell-${shell}-status`}
                            className="hint shell-chip-status"
                            data-shell-status={shell}
                          >
                            {shellOptionStateLabel(shellOptionState(status), language)}
                            {status.enabled ? ` · ${shellLoaderLabel(status.loader_status, language)}` : ""}
                          </span>
                        )}
                      </label>
                    );
                  })}
                </div>
                {fieldErrors.shells && (
                  <p id="alias-shells-error" className="field-error">{fieldErrors.shells}</p>
                )}
                {unknownShells.length > 0 && (
                  <p className="hint">{t("wizard.alsoTargets", { shells: unknownShells.map((shell) => shellLabel(shell, language)).join(", ") })}</p>
                )}
              </fieldset>

              <div className="switch-field">
                <span className="field-label">{t("wizard.passArgs")}</span>
                <Switch
                  checked={draft.pass_args}
                  label={t("wizard.passArgs")}
                  name="alias-pass-args"
                  onChange={(checked) => update({ pass_args: checked })}
                />
              </div>

              <div className="field field-full">
                <label className="field-label" htmlFor="alias-working-directory">{t("wizard.workingDirectory")}</label>
                <input
                  id="alias-working-directory"
                  name="alias-working-directory"
                  value={draft.working_directory ?? ""}
                  onChange={(event) => update({ working_directory: event.target.value.trim() ? event.target.value : null })}
                  placeholder={cwdPlaceholder(language, platform)}
                  aria-invalid={fieldErrors.working_directory ? true : undefined}
                  aria-describedby={[
                    "alias-working-directory-hint",
                    fieldErrors.working_directory ? "alias-working-directory-error" : null,
                  ].filter(Boolean).join(" ")}
                  autoComplete="off"
                  spellCheck={false}
                />
                {fieldErrors.working_directory && (
                  <span id="alias-working-directory-error" className="field-error">{fieldErrors.working_directory}</span>
                )}
                <span id="alias-working-directory-hint" className="hint field-hint">
                  {allowRelativePaths && workingDirectoryValue && !isAbsolutePath(workingDirectoryValue, platform) && !workingDirectoryValue.startsWith("~")
                    ? t("wizard.workingDirectoryRelativeAllowed")
                    : (<>{t("wizard.workingDirectoryShort")} <InfoTip label={t("wizard.workingDirectory")} text={t("wizard.workingDirectoryHint")} /></>)}
                </span>
              </div>

              <div className="switch-field field-full">
                <span id="alias-restriction-label" className="field-label">{t("wizard.restriction")}</span>
                <Switch
                  checked={restriction !== null}
                  label={t("wizard.restriction")}
                  name="alias-restriction-enabled"
                  onChange={(checked) => {
                    if (!checked) setRestrictionPath("");
                    update({
                      restriction: checked
                        ? { mode: "whitelist", paths: [] }
                        : null,
                    });
                  }}
                />
                <span className="hint field-hint">{t("wizard.restrictionShortHint")}</span>
              </div>

              {restriction && (
                <div
                  className="field field-full restriction-editor"
                  role="group"
                  aria-labelledby="alias-restriction-label"
                  aria-describedby={`alias-restriction-hint${fieldErrors.restriction ? " alias-restriction-error" : ""}`}
                  data-testid="restriction-editor"
                >
                  <p className="hint" id="alias-restriction-hint">{t("wizard.restrictionHint")}</p>
                  <label className="field">
                    <span>{t("wizard.restrictionMode")}</span>
                    <select
                      name="alias-restriction-mode"
                      autoComplete="off"
                      value={restriction.mode}
                      onChange={(event) => setRestriction({
                        ...restriction,
                        mode: event.target.value as RestrictionMode,
                      })}
                    >
                      <option value="whitelist">{t("wizard.restrictionWhitelist")}</option>
                      <option value="blacklist">{t("wizard.restrictionBlacklist")}</option>
                    </select>
                  </label>
                  <div className="field">
                    <span>{t("wizard.restrictionPaths")}</span>
                    <div className="row-editor">
                      {restriction.paths.length === 0 && <p className="hint">{t("wizard.noRestrictionPaths")}</p>}
                      {restriction.paths.map((path, index) => (
                        <div className="row-editor-row" key={path}>
                          <code className="restriction-path">{path}</code>
                          <button
                            type="button"
                            className="btn-ghost btn-sm"
                            aria-label={t("wizard.removeRestrictionPathAria", { index: index + 1 })}
                            onClick={() => setRestriction({
                              ...restriction,
                              paths: restriction.paths.filter((_, position) => position !== index),
                            })}
                          >
                            <Icon name="x" size={14} />
                            <span>{t("common.remove")}</span>
                          </button>
                        </div>
                      ))}
                      <div className="row-editor-row">
                        <input
                          aria-label={t("wizard.restrictionPathAria", { index: restriction.paths.length + 1 })}
                          name="alias-restriction-path"
                          aria-invalid={fieldErrors.restriction || restrictionPathInvalid ? true : undefined}
                          aria-describedby={[
                            "alias-restriction-hint",
                            fieldErrors.restriction ? "alias-restriction-error" : null,
                            restrictionPathInvalid ? "alias-restriction-input-error" : null,
                          ].filter(Boolean).join(" ")}
                          value={restrictionPath}
                          onChange={(event) => { setRestrictionPath(event.target.value); setRestrictionPathInvalid(false); }}
                          onKeyDown={(event) => {
                            if (isImeComposing(event)) return;
                            if (event.key === "Enter") {
                              event.preventDefault();
                              addRestrictionPath();
                            }
                          }}
                          placeholder={t("wizard.restrictionPathPlaceholder")}
                          autoComplete="off"
                          spellCheck={false}
                        />
                        <button type="button" className="btn-secondary" onClick={addRestrictionPath}>
                          {t("wizard.addRestrictionPath")}
                        </button>
                      </div>
                    </div>
                    {restrictionPathInvalid && (
                      <p id="alias-restriction-input-error" className="field-error" role="alert">
                        {t("wizard.restrictionPathAbsolute")}
                      </p>
                    )}
                    {fieldErrors.restriction && (
                      <p id="alias-restriction-error" className="field-error">{fieldErrors.restriction}</p>
                    )}
                  </div>
                </div>
              )}
            </div>
          </section>

          <section className="form-section form-section-collapsible">
            <button
              type="button"
              className="collapsible-toggle advanced-toggle"
              aria-expanded={advanced}
              aria-controls="alias-wizard-advanced"
              aria-label={t("wizard.sectionAdvanced")}
              onClick={() => setAdvanced((value) => !value)}
            >
              <Icon name={advanced ? "chevron-down" : "chevron-right"} size={14} />
              <span>{advanced ? t("wizard.hideAdvanced") : t("wizard.showAdvanced")}</span>
              <span className="collapsible-meta">{t("wizard.advancedSummary")}</span>
            </button>

            {advanced && (
              <div id="alias-wizard-advanced" className="advanced-section">
                <div className="field-grid">
                  <div className="field">
                    <span>{t("wizard.fixedArguments")}</span>
                    <p className="hint">{fixedArgsPlaceholderHint(language)}</p>
                    <div className="row-editor">
                      {draft.fixed_args.length === 0 && <p className="hint">{t("wizard.noFixedArguments")}</p>}
                      {draft.fixed_args.map((argument, index) => (
                        <div className="row-editor-row" key={index}>
                          <input
                            name={`alias-fixed-arg-${index + 1}`}
                            aria-label={t("wizard.fixedArgumentAria", { index: index + 1 })}
                            value={argument}
                            onChange={(event) => {
                              const next = [...draft.fixed_args];
                              next[index] = event.target.value;
                              update({ fixed_args: next });
                            }}
                            placeholder={t("wizard.argumentPlaceholder")}
                            autoComplete="off"
                            spellCheck={false}
                          />
                          <button
                            type="button"
                            className="icon-button"
                            aria-label={t("wizard.removeFixedArgumentAria", { index: index + 1 })}
                            onClick={() => update({ fixed_args: draft.fixed_args.filter((_, position) => position !== index) })}
                          >
                            <Icon name="trash" size={14} />
                          </button>
                        </div>
                      ))}
                      <button type="button" className="btn-secondary" onClick={() => update({ fixed_args: [...draft.fixed_args, ""] })}>
                        <Icon name="plus" size={14} />
                        <span>{t("wizard.addArgument")}</span>
                      </button>
                    </div>
                  </div>

                  <div className="field">
                    <span>{t("wizard.environmentVariables")}</span>
                    <div className="row-editor">
                      {envRows.length === 0 && <p className="hint">{t("wizard.noEnvironmentVariables")}</p>}
                      {envRows.map((row, index) => (
                        <div className="row-editor-row" key={index}>
                          <input
                            name={`alias-env-key-${index + 1}`}
                            aria-label={t("wizard.envKeyAria", { index: index + 1 })}
                            value={row.key}
                            onChange={(event) => {
                              const next = [...envRows];
                              next[index] = { ...next[index], key: event.target.value };
                              updateEnvRows(next);
                            }}
                            placeholder={t("wizard.envKeyPlaceholder")}
                            autoComplete="off"
                            spellCheck={false}
                          />
                          <input
                            name={`alias-env-value-${index + 1}`}
                            aria-label={t("wizard.envValueAria", { index: index + 1 })}
                            value={row.value}
                            onChange={(event) => {
                              const next = [...envRows];
                              next[index] = { ...next[index], value: event.target.value };
                              updateEnvRows(next);
                            }}
                            placeholder={t("wizard.envValuePlaceholder")}
                            autoComplete="off"
                            spellCheck={false}
                          />
                          <button
                            type="button"
                            className="icon-button"
                            aria-label={t("wizard.removeEnvAria", { index: index + 1 })}
                            onClick={() => updateEnvRows(envRows.filter((_, position) => position !== index))}
                          >
                            <Icon name="trash" size={14} />
                          </button>
                        </div>
                      ))}
                      <button type="button" className="btn-secondary" onClick={() => updateEnvRows([...envRows, { key: "", value: "" }])}>
                        <Icon name="plus" size={14} />
                        <span>{t("wizard.addVariable")}</span>
                      </button>
                    </div>
                  </div>

                  <div className="field field-full">
                    <span className="field-label">{t("wizard.commandPreview")}</span>
                    <span className="hint" data-testid="argv-preview">
                      {t("wizard.commandPreview")}: <code>{JSON.stringify(argvPreview)}</code>
                    </span>
                  </div>
                </div>
              </div>
            )}
          </section>

          <section className="form-section form-section-collapsible">
            <h3 className="form-section-heading">
              <button
                type="button"
                className="collapsible-toggle"
                aria-expanded={previewOpen}
                aria-controls="alias-wizard-preview"
                onClick={() => setPreviewOpen((value) => !value)}
              >
                <Icon name={previewOpen ? "chevron-down" : "chevron-right"} size={14} />
                <span>{t("wizard.sectionPreview")}</span>
              </button>
            </h3>
            <div id="alias-wizard-preview" className="preview-block" hidden={!previewOpen}>
              <p className="hint field-hint">
                {t("wizard.previewOnlyNote")}
                <InfoTip label={t("wizard.sectionPreview")} text={`${t("wizard.previewHint")} ${t("wizard.previewMaskedHint")}`} />
              </p>
              <div className="preview-header">
                <h4>{t("wizard.preview")}</h4>
                <button type="button" className="btn-secondary" onClick={(event) => void runPreview(event.currentTarget)} disabled={previewing}>
                  {previewing ? t("wizard.rendering") : t("wizard.renderPreview")}
                </button>
              </div>
              <p className="visually-hidden" role="status" data-testid="wizard-preview-status">{previewStatus}</p>
              {previewError && <p className="form-error" role="alert">{t("wizard.previewFailed", { error: previewError.render(language, t) })}</p>}
              {previews && previews.length === 0 && <p className="hint">{t("wizard.noPreview")}</p>}
              {previews?.map((snippet, index) => (
                <section className="preview-snippet" key={`${snippet.shell}-${index}`}>
                  <h4>{snippet.shell ? shellLabel(snippet.shell, language) : t("wizard.shellFallback")}</h4>
                  {snippet.error
                    ? <p className="form-error" role="alert">{snippet.error}</p>
                    : <pre className="code-block">{snippet.content}</pre>}
                </section>
              ))}
            </div>
          </section>
        </div>

        <ModalFooter>
          <button type="button" className="btn-secondary" ref={cancelButtonRef} onClick={requestCancel} disabled={saving}>
            {t("common.cancel")}
          </button>
          <button type="button" className="btn-primary" onClick={save} disabled={saving} aria-busy={saving}>
            {saving ? t("common.saving") : (initial ? t("wizard.saveChanges") : t("wizard.saveAlias"))}
          </button>
        </ModalFooter>
      </form>
    </Modal>
  );
}

export default AliasWizard;
