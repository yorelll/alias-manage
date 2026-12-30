// modern-ui.test.ts — contracts for the modernized GUI shell, modal dialog,
// controls, dialogs and design tokens. All assertions are source or pure-data
// checks (the UI suite runs in Node without a DOM runtime).

import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import {
  LANGUAGES,
  t,
  translationIssues,
  translationKeys,
  untranslatedKeys,
} from "./i18n.ts";
import {
  autoSyncToastText,
  clearAliasFilters,
  displayHomePath,
  fileNameFromPath,
  importItemTotal,
  isAliasNameConflictError,
  normalizeAutoSync,
  storageErrorMessage,
} from "./lib.ts";

const ui = (path: string) => new URL(`./${path}`, import.meta.url);

/** Read source/CSS/guide text with LF line endings so contracts are stable on Windows checkouts (autocrlf). */
async function readNormalized(url: URL): Promise<string> {
  const text = await readFile(url, "utf8");
  return text.split(String.fromCharCode(13) + String.fromCharCode(10)).join(String.fromCharCode(10));
}

async function source(name: string): Promise<string> {
  return readNormalized(ui(`components/${name}.tsx`));
}

async function styles(): Promise<string> {
  return readNormalized(ui("styles.css"));
}

function ruleBody(css: string, selector: string): string {
  const index = css.indexOf(selector);
  assert.ok(index >= 0, `missing CSS rule ${selector}`);
  const open = css.indexOf("{", index);
  const close = css.indexOf("}", open);
  assert.ok(open > index && close > open, `malformed CSS rule ${selector}`);
  return css.slice(open + 1, close);
}

test("i18n: every new copy key exists, is translated, and keeps terminology consistent", () => {
  assert.deepEqual(translationIssues(), []);
  assert.deepEqual(untranslatedKeys(), []);
  const required = [
    "nav.groupWorkspace", "nav.groupSystem", "nav.doctorAlertAria",
    "status.footerReady", "status.footerUnavailable", "status.openDetails",
    "status.copyConfigPath", "status.openConfigFolder",
    "aliases.subtitle", "aliases.newAlias", "aliases.importAliases",
    "aliases.fuzzyHint", "aliases.tagsFilter", "aliases.statusFilter",
    "aliases.emptyTitle", "aliases.emptyDescription", "aliases.skeletonAria",
    "table.enabledSwitchAria", "table.rowMenuAria", "table.deleteTitle",
    "table.deleteBody", "table.deleteConfirm", "table.detailsSheetTitle",
    "wizard.subtitleCreate", "wizard.subtitleEdit", "wizard.sectionBasics",
    "wizard.sectionBehavior", "wizard.sectionAdvanced", "wizard.sectionPreview",
    "wizard.closeAria", "wizard.saveAlias", "wizard.saveChanges",
    "wizard.targetTypeShortHint", "wizard.runsCommand", "wizard.previewOnlyNote",
    "wizard.savingToast", "wizard.editSaveToast", "wizard.workingDirectoryShort",
    "settings.sectionGeneral", "settings.sectionShell", "settings.sectionData",
    "settings.sectionAdvanced", "settings.sectionDanger",
    "settings.navData", "settings.navAdvanced", "settings.navDanger",
    "settings.languageImmediate", "settings.languageChanged",
    "settings.allowRelativePathsHint", "settings.autoSyncHint",
    "settings.dataImportTitle", "settings.dataImportAction", "settings.dataExportTitle",
    "settings.dataExportAction", "settings.configFolder", "settings.copyPath",
    "settings.howToChangeConfig", "settings.savedToast", "settings.stickyBarAria",
    "settings.otherChangesHint",
    "shellSetup.loaderOk", "shellSetup.loaderMissingBadge", "shellSetup.loaderInvalidBadge",
    "shellSetup.detectedBadge", "shellSetup.notDetectedBadge", "shellSetup.toggleAria",
    "shellSetup.moreActionsAria", "shellSetup.stepChoose", "shellSetup.stepPreview",
    "shellSetup.stepResult", "shellSetup.next", "shellSetup.back", "shellSetup.finish",
    "shellSetup.resultDone", "shellSetup.resultDoneBody",
    "sync.subtitle", "sync.statusTitle", "sync.howItWorks", "sync.howItWorksBody",
    "sync.generatedCard", "sync.generatedCardHint", "sync.reloadCard",
    "import.dialogTitle", "import.dialogSubtitle", "import.stepChoose", "import.stepReview",
    "import.stepDone", "import.stepsAria", "import.dropHint", "import.chooseAnother",
    "import.invalidTitle", "import.readyToImport", "import.doneTitle", "import.importButton",
    "import.technicalDetails", "import.importedCount", "import.skippedCount",
    "import.warningsCount", "import.unsupportedCount",
    "export.dialogTitle", "export.dialogSubtitle", "export.secretsNote", "export.secretsDetail",
    "export.confirm", "export.exporting", "export.doneToastOne", "export.doneToastMany",
    "doctor.subtitle", "doctor.healthyTitle", "doctor.healthyDescription",
    "doctor.howActionsWork", "doctor.actionsExplain", "doctor.filterAll",
    "doctor.showDetails", "doctor.purposeShort",
    "uninstall.dangerTitle", "uninstall.dangerHint", "uninstall.open", "uninstall.dialogTitle",
    "uninstall.retainTitle", "uninstall.retainSummary", "uninstall.purgeTitle",
    "uninstall.purgeSummary", "uninstall.whatChanges", "uninstall.technicalDetails",
    "uninstall.proceed", "uninstall.doneTitle", "uninstall.purgeCheck",
    "toast.region", "toast.dismiss",
  ] as const;
  for (const key of required) {
    assert.ok((translationKeys() as string[]).includes(key), `missing i18n key ${key}`);
    assert.ok(t("en", key).trim().length > 0, `en:${key} is empty`);
    assert.ok(t("zh", key).trim().length > 0, `zh:${key} is empty`);
    assert.notEqual(t("en", key), t("zh", key), `${key} must be translated`);
  }
  // Copy guards across the whole dictionary (already enforced for legacy keys).
  for (const key of translationKeys()) {
    assert.doesNotMatch(t("en", key), /\(s\)/, `en:${key} uses a mechanical plural`);
    assert.equal(t("zh", key).includes("重载"), false, `zh:${key} uses 重载 instead of 重新加载`);
  }
  // The new implementation-facing copy must not leak file names or argv jargon.
  assert.doesNotMatch(t("en", "uninstall.donePurge"), /aliases\.db|operation\.journal|\.lock|config\.toml/);
  assert.doesNotMatch(t("zh", "uninstall.donePurge"), /aliases\.db|operation\.journal|\.lock|config\.toml/);
  assert.doesNotMatch(t("en", "aliases.subtitle"), /argv|PATH|ExecutionPolicy/);
  assert.doesNotMatch(t("en", "sync.subtitle"), /argv|PATH|ExecutionPolicy|database/);
});

test("Icon: the inline icon set covers every literal icon used by the UI", async () => {
  const icon = await source("Icon");
  assert.match(icon, /viewBox="0 0 16 16"/);
  assert.match(icon, /strokeWidth="1\.5"/);
  assert.match(icon, /aria-hidden="true"/);
  const names = new Set(Array.from(icon.matchAll(/^  (?:"([a-z-]+)"|([a-z]+)): /gm)).map((match) => match[1] ?? match[2]));
  for (const expected of [
    "plus", "x", "chevron-up", "chevron-down", "chevron-right", "terminal", "upload",
    "download", "search", "edit", "trash", "copy", "check", "alert-triangle", "alert-circle",
    "info", "circle-check", "circle-x", "circle", "dots", "refresh", "rotate", "play",
    "stethoscope", "settings", "list", "folder", "database", "file-text", "shield",
    "arrow-left", "power", "globe", "tag", "clock", "sliders", "eye", "archive", "save",
    "external-link", "help",
  ]) {
    assert.ok(names.has(expected), `Icon.tsx is missing the ${expected} icon`);
  }
  const files = [
    "App.tsx",
    "components/AliasTable.tsx",
    "components/AliasWizard.tsx",
    "components/DoctorPanel.tsx",
    "components/ExportDialog.tsx",
    "components/GeneratedFilePanel.tsx",
    "components/ImportPanel.tsx",
    "components/Menu.tsx",
    "components/Modal.tsx",
    "components/PageHeader.tsx",
    "components/SettingsPanel.tsx",
    "components/ShellSettingsPanel.tsx",
    "components/ShellSetupWizard.tsx",
    "components/ShellStartupBanner.tsx",
    "components/TagFacet.tsx",
    "components/TagInput.tsx",
    "components/Toast.tsx",
    "components/UninstallPanel.tsx",
  ];
  for (const file of files) {
    const text = await readNormalized(ui(file));
    for (const match of text.matchAll(/<Icon\s+name="([a-z-]+)"/g)) {
      assert.ok(names.has(match[1]), `${file} uses unknown icon ${match[1]}`);
    }
  }
  // No package dependency was added for icons or UI primitives.
  const pkg = JSON.parse(await readNormalized(ui("../package.json")));
  assert.deepEqual(Object.keys(pkg.dependencies).sort(), ["@tauri-apps/api", "react", "react-dom"]);
});

test("Modal: shared primitive supplies dialog semantics, focus trap, inert background and focus return", async () => {
  const modal = await source("Modal");
  for (const fragment of [
    'role={role}', 'aria-modal="true"', "aria-labelledby={labelledBy}", "aria-describedby={describedBy}",
    "aria-busy={busy || undefined}", "tabIndex={-1}",
    "initialFocusRef?.current", "(initial as HTMLButtonElement).disabled",
    "document.addEventListener(\"keydown\", onKeyDown)", "if (event.defaultPrevented) return;",
    "if (isImeComposing(event)) return;", 'if (event.key === "Escape") {', "if (busyRef.current) return;",
    "onRequestCloseRef.current?.();", 'if (event.key !== "Tab") return;',
    "resolveFocusTrapIndex({ currentIndex, count: focusable.length, shiftKey: event.shiftKey })",
    "if (focusable.length === 0) {", "dialog.focus();",
    "isolateBackground", 'setAttribute("inert", "")', 'setAttribute("aria-hidden", "true")',
    "restoreBackground();", "if (opener?.isConnected && opener !== document.body && !opener.hasAttribute(\"disabled\")) opener.focus();",
    "const scroller = document.querySelector<HTMLElement>(\".main-scroll\");", 'scroller.style.overflowY = "hidden";',
    "if (busy) dialogRef.current?.focus();", "onBackdropMouseDown", "if (event.target === backdropRef.current) onRequestCloseRef.current?.();",
    "export function ModalHeader", "export function ModalFooter",
  ]) {
    assert.ok(modal.includes(fragment), `Modal is missing ${fragment}`);
  }
  assert.equal(/eval\(|new Function|dangerouslySetInnerHTML/.test(modal), false);
  // Focus trap selector: summary toggles are tabbable; explicit tabindex=-1
  // controls (hidden file inputs, programmatic headings) are excluded.
  assert.ok(modal.includes("export const MODAL_FOCUSABLE_SELECTOR = ["), "the focusable selector is exported for tests");
  assert.ok(modal.includes("'summary:not([tabindex=\"-1\"])'"), "summary toggles stay in the modal Tab order");
  for (const control of ["button", "a[href]", "input", "select", "textarea"]) {
    assert.ok(modal.includes(`'${control}:not([disabled]):not([tabindex="-1"])'`)
      || modal.includes(`'${control}:not([tabindex="-1"])'`),
      `${control} controls must exclude explicit tabindex=-1`);
  }
  assert.ok(modal.includes("dialog.querySelectorAll<HTMLElement>(MODAL_FOCUSABLE_SELECTOR)"),
    "the trap uses the exported selector");
  assert.equal(modal.includes("input:not([disabled])\""), false, "unfiltered input selector would include hidden file inputs");
});

test("Switch: role=switch, aria-checked, busy/disabled gating and aria-label", async () => {
  const sw = await source("Switch");
  for (const fragment of [
    'role="switch"', "aria-checked={checked}", "aria-label={label}", "aria-busy={busy || undefined}",
    "disabled={disabled || busy}", "onChange(!checked)", "switch-thumb", "switch-${size}",
    "disabled || busy",
  ]) {
    assert.ok(sw.includes(fragment), `Switch is missing ${fragment}`);
  }
  assert.equal(sw.includes("<input"), false, "the switch is a real button with role=switch");
});

test("Menu: WAI-ARIA menu button pattern with keyboard navigation and outside click close", async () => {
  const menu = await source("Menu");
  for (const fragment of [
    'aria-haspopup="menu"', "aria-expanded={open}", 'role="menu"', 'role="menuitem"',
    "aria-label={label}", "aria-busy={busy || undefined}", "aria-describedby={describedBy}",
    'event.key === "ArrowDown"', 'event.key === "ArrowUp"', 'event.key === "Home"', 'event.key === "End"',
    'event.key === "Escape"', "close(true)", 'event.key === "Tab"',
    "if (open && event.key === \"Escape\")", "if (firstEnabled >= 0) itemRefs.current[firstEnabled]?.focus();",
    "else menuRef.current?.focus();", "ref={menuRef}", "tabIndex={-1}",
    'document.addEventListener("pointerdown", onPointerDown)', "menu-item-danger",
    "item.onSelect()",
  ]) {
    assert.ok(menu.includes(fragment), `Menu is missing ${fragment}`);
  }
  assert.equal(menu.includes("close(false)"), false,
    "Tab must restore focus to the trigger before leaving the menu, never drop it to <body>");
  assert.equal(menu.includes("eval("), false);
});

test("Toast: app-wide notifications use live roles, auto-dismiss success and keep errors", async () => {
  const toast = await source("Toast");
  for (const fragment of [
    "ToastProvider", "useToast", "createContext", "toast-region", 'role="region"',
    'aria-label={t("toast.region")}', "aria-live=\"polite\"", 'data-testid="toast"',
    'role={toast.tone === "danger" ? "alert" : "status"}',
    "if (tone !== \"danger\")", "setTimeout", "clearTimeout", "TOAST_DURATION_MS",
    "message: input.message", "dismiss(toast.id)", 'aria-label={t("toast.dismiss")}',
    "toast.action", "render(language, t)", "clearTimeout(timer)",
  ]) {
    assert.ok(toast.includes(fragment), `Toast is missing ${fragment}`);
  }
  const app = await readNormalized(ui("App.tsx"));
  assert.ok(app.includes("<ToastProvider>") && app.includes("</ToastProvider>"));
  assert.ok(app.includes("const toast = useToast();"));
  assert.ok(app.includes('toast.push({') && app.includes("tone: \"success\""));
});

test("Alert, Badge, EmptyState, InfoTip and PageHeader primitives expose their ARIA roles", async () => {
  const alert = await source("Alert");
  for (const fragment of ['role={role ?? (tone === "danger" || tone === "warning" ? "alert" : "status")}', "alert-icon", "alert-title", "alert-dismiss", "alert-${tone}"]) {
    assert.ok(alert.includes(fragment), `Alert is missing ${fragment}`);
  }
  const badge = await source("Badge");
  for (const fragment of ["BadgeTone", 'tone = "neutral"', "badge-${tone}", "status-dot", "StatusDot"]) {
    assert.ok(badge.includes(fragment), `Badge is missing ${fragment}`);
  }
  const empty = await source("EmptyState");
  for (const fragment of ["empty-state", "empty-state-icon", "empty-state-title", "empty-state-description", "empty-state-action"]) {
    assert.ok(empty.includes(fragment), `EmptyState is missing ${fragment}`);
  }
  const info = await source("InfoTip");
  for (const fragment of [
    "aria-expanded={open}", 'aria-controls={open ? popoverId : undefined}', 'role="dialog"',
    'document.addEventListener("pointerdown"', 'event.key !== "Escape"',
    "const openRef = useRef(open);", "openRef.current = open;",
    'document.addEventListener("keydown", onKeyDown, true);',
    'document.removeEventListener("keydown", onKeyDown, true);',
    "if (!openRef.current) return;", "event.preventDefault();", "event.stopPropagation();",
    "buttonRef.current?.focus();",
    'root.closest("[inert], [hidden]")',
    "'[role=\"dialog\"][aria-modal=\"true\"], [role=\"alertdialog\"][aria-modal=\"true\"]'",
    "if (activeModal && !activeModal.contains(root)) return;",
  ]) {
    assert.ok(info.includes(fragment), `InfoTip is missing ${fragment}`);
  }
  assert.equal(info.includes("onKeyDown={(event) => {"), false,
    "Escape is handled by the mounted capture listener, not only when focus stays inside the tip");
  const infoHandlerStart = info.indexOf("const onKeyDown = (event: KeyboardEvent) => {");
  const infoHandlerEnd = info.indexOf("document.addEventListener(\"keydown\", onKeyDown, true);", infoHandlerStart);
  const infoHandler = info.slice(infoHandlerStart, infoHandlerEnd);
  assert.ok(
    infoHandler.indexOf('root.closest("[inert], [hidden]")') < infoHandler.indexOf("event.preventDefault();")
      && infoHandler.indexOf("!activeModal.contains(root)") < infoHandler.indexOf("event.preventDefault();")
      && infoHandler.indexOf("!activeModal.contains(root)") < infoHandler.indexOf("event.stopPropagation();"),
    "the active-layer checks run before the capture listener claims or stops Escape",
  );
  const modal = await source("Modal");
  assert.ok(modal.includes("if (event.defaultPrevented) return;"),
    "the modal ignores Escape already handled by an inner popover");
  const header = await source("PageHeader");
  for (const fragment of ["<header className=\"page-header\">", "page-heading", "page-title", "page-subtitle", "page-actions"]) {
    assert.ok(header.includes(fragment), `PageHeader is missing ${fragment}`);
  }
});

test("App shell: grouped sidebar with Doctor badge, status popover and no status drawer", async () => {
  const app = await readNormalized(ui("App.tsx"));
  for (const fragment of [
    "const NAV_GROUPS", "nav.groupWorkspace", "nav.groupSystem",
    "doctorAlerts", "refreshDoctorAlerts", 't("nav.doctorAlertAria"', "nav-badge",
    "function SidebarStatus", "sidebar-footer", "sidebar-status-button", "status-popover",
    "status.config_directory", 'copyToClipboard(status.config_directory, language)',
    'tauriInvoke("open_config_dir")', "statusShellText(status, language)",
    'className="skip-link"', 'href="#main-content"',
    "const navigate = (id: Page) => {", "if (id !== page) { refreshSharedData(); scheduleShellStateRefresh(); }",
  ]) {
    assert.ok(app.includes(fragment), `App shell is missing ${fragment}`);
  }
  assert.equal(app.includes("StatusDrawer"), false, "the bottom status drawer is removed");
  const css = await styles();
  const sidebar = ruleBody(css, ".sidebar {");
  assert.match(sidebar, /width:\s*240px;/);
  assert.match(sidebar, /background:\s*var\(--surface-sidebar\);/);
  assert.match(ruleBody(css, ".sidebar-nav-item.active {"), /background:\s*var\(--surface-sidebar-active\);/);
  assert.match(ruleBody(css, ".sidebar-group-label {"), /text-transform:\s*uppercase;/);
  const compact = css.slice(css.indexOf("@media (max-width: 900px)"));
  assert.match(compact, /\.sidebar \{[^}]*flex-direction:\s*row;/);
  assert.match(compact, /\.sidebar-groups \{[^}]*flex-direction:\s*row;/);
});

test("Aliases page: single-row toolbar with tags popover, status filter and conditional reset", async () => {
  const app = await readNormalized(ui("App.tsx"));
  const aliases = app.slice(app.indexOf("export function AliasesPage"), app.indexOf("export function PlaceholderPage"));
  for (const fragment of [
    'className="alias-toolbar"', 'className="alias-toolbar-filters"', "<SearchBar", "<TagFacet",
    'name="alias-status-filter"', 't("aliases.statusFilter")', 't("aliases.statusEnabled")', 't("aliases.statusDisabled")',
    "statusFilter !== \"all\"", "displayAliases", "{filtersOn && (", 'data-testid="alias-count"',
    "aliasCountLabel(displayAliases.length, language)", 'data-testid="result-limit-notice"',
    "aliases.importHint", 'aria-describedby="aliases-import-hint"', 'id="aliases-import-hint"',
    'className="btn-primary btn-add-alias"', "aliases.emptyTitle", "aliases.emptyDescription",
    "aliases.noMatches", "alias-skeleton", "aliases.skeletonAria",
    "onOpenImport", "t(\"aliases.clearFilters\")",
  ]) {
    assert.ok(aliases.includes(fragment), `AliasesPage is missing ${fragment}`);
  }
  assert.ok(aliases.indexOf('data-testid="result-limit-notice"') < aliases.indexOf("<AliasTable"));
  assert.equal(aliases.includes('className="btn-add-alias"'), false, "the add CTA uses the shared primary button variant");
});

test("Aliases dialog flow: create/edit share one centered Dialog; delete uses AlertDialog", async () => {
  const app = await readNormalized(ui("App.tsx"));
  const aliases = app.slice(app.indexOf("export function AliasesPage"), app.indexOf("export function PlaceholderPage"));
  const wizard = await source("AliasWizard");
  const table = await source("AliasTable");
  const confirm = await source("ConfirmDialog");
  for (const fragment of [
    "const [wizard, setWizard] = useState<WizardState | null>(null);",
    "setWizard({ mode: \"create\" })", "setWizard({ mode: \"edit\", alias })",
    "<AliasWizard", "onSave={saveAlias}", "onCancel={() => setWizard(null)}",
    "const [pendingDelete, setPendingDelete] = useState<AliasDto | null>(null);",
    "onDelete={requestDelete}", "<ConfirmDialog", 'testId="delete-alias-dialog"',
    "await tauriInvoke(\"delete_alias\", { id: alias.id })",
  ]) {
    assert.ok(aliases.includes(fragment), `AliasesPage dialog flow is missing ${fragment}`);
  }
  for (const fragment of [
    "<Modal", 'labelledBy="alias-wizard-title"', "describedBy=\"alias-wizard-desc\"", "size=\"lg\"",
    "busy={saving}", "initialFocusRef={nameRef}", "onRequestClose={handleRequestClose}",
    "<ModalHeader", "<ModalFooter", "ModalHeader", "wizard.closeAria",
    "wizard.sectionBasics", "wizard.sectionBehavior", "wizard.sectionAdvanced", "wizard.sectionPreview",
    "wizard.targetTypeShortHint", "targetTypeExplanation(language)", "InfoTip",
    "aria-expanded={advanced}", "aria-expanded={previewOpen}", "hidden={!previewOpen}",
    "alias-wizard-advanced", "alias-wizard-preview", "wizard.previewOnlyNote",
    'className="alias-wizard-form"', 'className="modal-body alias-wizard-body"',
    "wizard.saveAlias", "wizard.saveChanges", "wizard.workingDirectoryShort", "wizard.workingDirectoryHint",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard dialog is missing ${fragment}`);
  }
  assert.equal(wizard.includes('className="alias-wizard"'), false, "the wizard is no longer an inline page section");
  for (const fragment of [
    'className="alias-name-button"', "aria-haspopup=\"dialog\"", "AliasDetailsSheet",
    'variant="sheet"', "table.detailsSheetTitle", "table.closeDetails", "table.editFromSheet",
    "<Switch", "table.enabledSwitchAria", "<Menu", "table.rowMenuAria",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable contract is missing ${fragment}`);
  }
  for (const fragment of [
    "setAliasEnabledArgs(alias.id, !alias.enabled)",
    'title={t("table.deleteTitle", { name: pendingDelete.name })}',
    'description={t("table.deleteBody")}', 'confirmLabel={t("table.deleteConfirm")}',
    "const [deleteError, setDeleteError] = useState<LocalizedMessage | null>(null);",
    "setDeleteError(localized((lang) => aliasSaveErrorMessage(reason, lang)));",
    "error={deleteError ? deleteError.render(language, t) : null}",
    "onOpenShellSetup={onOpenShellSetup ? () => { setWizard(null); onOpenShellSetup(); } : undefined}",
    "<ConfirmDialog", 'testId="delete-alias-dialog"',
  ]) {
    assert.ok(app.includes(fragment), `App dialog contract is missing ${fragment}`);
  }
  for (const fragment of [
    'role="alertdialog"', "initialFocusRef={cancelRef}", "onRequestClose={onCancel}", "onConfirm", "onCancel",
    "error?: ReactNode", 'data-testid="confirm-dialog-error"', "if (error) errorRef.current?.focus({ preventScroll: true });",
    "{error && (", "confirm-dialog-row",
  ]) {
    assert.ok(confirm.includes(fragment), `ConfirmDialog is missing ${fragment}`);
  }
  const css = await styles();
  const modal = ruleBody(css, ".modal {");
  assert.match(modal, /max-height:\s*calc\(100vh - 64px\);/);
  assert.match(ruleBody(css, ".modal-center.modal-lg {"), /width:\s*min\(720px, 100%\);/);
  assert.match(ruleBody(css, ".modal-sheet {"), /width:\s*min\(500px, 100vw\);/);
  assert.match(ruleBody(css, ".modal-backdrop {"), /background:\s*var\(--backdrop\);/);
  assert.match(ruleBody(css, ".modal-backdrop {"), /backdrop-filter:\s*blur\(2px\);/);
  assert.match(ruleBody(css, ".modal-footer {"), /position:\s*sticky;/);
  assert.match(ruleBody(css, ".modal-body {"), /overflow-y:\s*auto;/);
});

test("Aliases table: five columns, switch status, tag overflow, sticky header and details sheet", async () => {
  const table = await source("AliasTable");
  const headers = Array.from(table.matchAll(/<th scope="col"[^>]*>\{t\("([^"]+)"\)\}/g)).map((match) => match[1]);
  assert.deepEqual(headers, ["table.name", "table.description", "table.tags", "table.status", "table.actions"]);
  assert.ok(table.includes('className="cell-actions-head">{t("table.actions")}</th>'),
    "the Actions column has a visible header label");
  assert.equal(table.includes("t(\"table.target\")"), true, "target is secondary metadata inside the name cell");
  for (const fragment of [
    "TAG_PREVIEW_LIMIT = 2", "alias.tags.slice(0, TAG_PREVIEW_LIMIT)", "tag-chip-more",
    "+{extraTags}", "title={alias.tags.join(\", \")}", "table.tagsOverflowAria",
    "cell-clamp", "environmentDisplayValue", "alias.shells.map", "fixed_args", "working_directory",
    "pathModeLabel", "pathOriginLabel", "restrictionModeLabel", "targetTypeLabel",
    "table.showDetails", "table.closeDetails", "Modal", 'variant="sheet"',
    "aria-busy={rowBusy ? true : undefined}", "shouldRestoreRowFocus", "toggleFocusRef",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable is missing ${fragment}`);
  }
  const css = await styles();
  assert.match(ruleBody(css, ".alias-table {"), /table-layout:\s*fixed;/);
  assert.match(ruleBody(css, ".alias-table thead th {"), /position:\s*sticky;/);
  assert.match(ruleBody(css, ".cell-clamp {"), /-webkit-line-clamp:\s*2;/);
  assert.match(ruleBody(css, ".alias-table .col-name {"), /width:\s*26%;/);
  assert.match(ruleBody(css, ".alias-table .col-status {"), /width:\s*92px;/);
  assert.match(ruleBody(css, ".alias-table .col-actions {"), /width:\s*88px;/);
  assert.equal(css.includes(".col-details"), false);
  const rowHeight = ruleBody(css, ".alias-table th, .alias-table td {");
  assert.match(rowHeight, /padding:\s*var\(--space-2\) var\(--space-2\);/);
});

test("Settings IA: two-level navigation, General with Language first, Data dialogs, Advanced, Danger zone", async () => {
  const settings = await source("SettingsPanel");
  const app = await readNormalized(ui("App.tsx"));
  assert.equal(settings.includes("page-section-nav"), false);
  for (const fragment of [
    "SETTINGS_NAV", 'id: "general"', 'id: "shell"', 'id: "data"', 'id: "advanced"', 'id: "danger"',
    "settings.navGeneral", "settings.navShell", "settings.navData", "settings.navAdvanced", "settings.navDanger",
    'className="settings-nav"', 'className="settings-layout"', 'className="settings-content"',
    'id="settings-general-title"', 'id="settings-data-title"', 'id="settings-advanced-title"',
    "settings.languageImmediate", "settings.languageChanged", "toast.push(",
    "settings.allowRelativePathsHint", "settings.autoSyncHint", "settings.otherChangesHint",
    "settings.dataImportAction", "settings.dataExportAction", "onOpenImport", "onOpenExport",
    'name="config-directory"', "readOnly", "settings.copyPath", "settings.howToChangeConfig",
    "configDirExampleCommand", "ShellSettingsPanel", "UninstallPanel", "onUninstalled",
    "settings.stickyBarAria", 'className="settings-save-bar"',
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel is missing ${fragment}`);
  }
  const general = settings.slice(settings.indexOf('data-settings-section="general"'), settings.indexOf('data-settings-section="shell"'));
  assert.ok(general.indexOf("settings.languageImmediate") > 0);
  assert.ok(general.indexOf('name="language"') < general.indexOf('name="default-shell"'));
  assert.ok(general.indexOf('name="default-shell"') < general.indexOf('name="allow-relative-paths"'));
  assert.ok(general.indexOf('name="allow-relative-paths"') < general.indexOf('name="auto-sync"'));
  // M-24: General ends at Auto-sync; retention fields moved to Data & backup.
  assert.equal(general.includes('name="backup-keep"'), false);
  assert.equal(general.includes('name="log-keep"'), false);
  const dataSection = settings.slice(settings.indexOf('data-settings-section="data"'), settings.indexOf('data-settings-section="advanced"'));
  assert.ok(dataSection.includes('id="settings-data-title"'));
  assert.ok(dataSection.includes("data-testid=\"settings-data-retention\""));
  assert.ok(dataSection.indexOf('name="backup-keep"') > 0 && dataSection.indexOf('name="log-keep"') > dataSection.indexOf('name="backup-keep"'));
  assert.ok(dataSection.indexOf('name="config-directory"') > dataSection.indexOf('name="log-keep"'));
  const shellSection = settings.slice(settings.indexOf('data-settings-section="shell"'), settings.indexOf('data-settings-section="data"'));
  assert.ok(shellSection.includes("<ShellSettingsPanel"));
  const danger = settings.slice(settings.indexOf('data-settings-section="danger"'));
  assert.ok(danger.includes("<UninstallPanel"));
  assert.ok(app.includes("onUninstalled={invalidateAliasData}"));
  assert.ok(app.includes("<ImportPanel onClose={() => setImportOpen(false)} onImported={invalidateAliasData} />"));
  assert.ok(app.includes("<ExportDialog onClose={() => setExportOpen(false)} />"));
  const css = await styles();
  assert.equal(css.includes(".page-section-nav"), false);
  assert.match(ruleBody(css, ".settings-layout {"), /grid-template-columns:\s*220px minmax\(0, 760px\);/);
  assert.match(ruleBody(css, ".settings-save-bar {"), /position:\s*static;/);
  assert.match(ruleBody(css, ".settings-sections {"), /overflow-y:\s*auto;/);
  assert.match(ruleBody(css, "input[type=\"checkbox\"], input[type=\"radio\"] {"), /accent-color:\s*var\(--accent\);/);
});

test("Sync, Doctor, Setup, Import, Export and Uninstall follow the modern IA", async () => {
  const generated = await source("GeneratedFilePanel");
  const syncStart = generated.indexOf("export function GeneratedFilePanel");
  const syncBody = generated.slice(syncStart);
  assert.equal(syncBody.includes("export_aliases"), false);
  assert.equal(syncBody.includes("ImportPanel"), false);
  for (const fragment of [
    "generated.syncNow", "generated.showFile", "generated.showReload", "sync.generatedCard",
    "sync.reloadCard", "sync.howItWorks", "sync.howItWorksBody", "InfoTip", "<EmptyState",
    "sync-result-list", "sync-status-line", "generated_preview", "reload_command", "sync_aliases",
  ]) {
    assert.ok(generated.includes(fragment), `GeneratedFilePanel is missing ${fragment}`);
  }

  const importer = await source("ImportPanel");
  for (const fragment of [
    "<Modal", 'labelledBy="import-dialog-title"', "step-indicator", "step === 0", "step === 1", "import.stepChoose",
    "import.stepReview", "import.stepDone", "import.invalidTitle", "import.readyToImport",
    "import.doneTitle", "stat-chips", "import.importedCount", "import.skippedCount",
    "import.warningsCount", "import.unsupportedCount", "import.chooseFile", "import.importButton",
    "import.technicalDetail",
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel dialog is missing ${fragment}`);
  }

  const exporter = await source("ExportDialog");
  for (const fragment of [
    "<Modal", "export.dialogTitle", "export.dialogSubtitle", "export.secretsNote", "export.secretsDetail",
    "InfoTip", "export.confirm", "export.exporting", "export.failed", "useToast",
    "export.doneToastOne", "export.doneToastMany", 'tauriInvoke("export_aliases")',
  ]) {
    assert.ok(exporter.includes(fragment), `ExportDialog is missing ${fragment}`);
  }

  const doctor = await source("DoctorPanel");
  for (const fragment of [
    "<PageHeader", "doctor.subtitle", "doctor.howActionsWork", "InfoTip", "doctor.purposeShort",
    "doctor.healthyTitle", "doctor.healthyDescription", "<EmptyState", "severity-summary",
    "severity-chip", "doctor.filterAll", "SEVERITY_ICONS", "finding-row", "finding-more",
    "doctor.showDetails", "visibleFindings", "severityFilter", "overriddenCount",
  ]) {
    assert.ok(doctor.includes(fragment), `DoctorPanel is missing ${fragment}`);
  }
  assert.ok(doctor.indexOf("doctor.healthyTitle") < doctor.indexOf("finding-list"),
    "the result summary precedes the detail list");

  const wizard = await source("ShellSetupWizard");
  for (const fragment of [
    "<Modal", 'labelledBy="shell-setup-title"', "step-indicator", 'step === "choose"',
    'step === "preview"', 'step === "result"', "shellSetup.stepChoose", "shellSetup.stepPreview",
    "shellSetup.stepResult", "shellSetup.next", "shellSetup.apply", "shellSetup.skip",
    "shellSetup.resultDone", "shellSetup.finish", "shell-setup-${status.shell}-selected",
    "shellSetup.detectedBadge", "shellSetup.notDetectedBadge", "shell-row-details",
    "shellSetup.targetFile",
  ]) {
    assert.ok(wizard.includes(fragment), `ShellSetupWizard is missing ${fragment}`);
  }
  assert.equal((wizard.match(/<h2/g) || []).length, 1, "onboarding keeps one h2 title");

  const uninstall = await source("UninstallPanel");
  for (const fragment of [
    'className="panel danger-zone"', 'className="danger-zone-row"', "uninstall.dangerTitle",
    "uninstall.dangerHint", "uninstall.open", "<Modal", "uninstall.dialogTitle", "uninstall.dialogIntro",
    'className="field-group uninstall-mode"', "uninstall.retainTitle", "uninstall.retainSummary",
    "uninstall.purgeTitle", "uninstall.purgeSummary", "uninstall.whatChanges", "technical-details",
    "uninstall.technicalDetails", "uninstall.purgeCheck", "uninstall.blockers",
    "uninstall.warnings", "uninstall.targetsNeverDeleted", "uninstall.doneTitle",
    "uninstallOutcomeText(purge, language)", "stage !== \"reviewed\"", "uninstall_confirm",
  ]) {
    assert.ok(uninstall.includes(fragment), `UninstallPanel is missing ${fragment}`);
  }
  assert.equal(uninstall.includes("aliases.db.open.lock"), false);
  assert.equal(uninstall.includes("operation.journal"), false);
});

test("Visual system: tokens, button hierarchy, semantic states, focus rings and reduced motion", async () => {
  const css = await styles();
  const rootEnd = css.indexOf("}", css.indexOf(":root {")) + 1;
  const root = css.slice(0, rootEnd);
  const rules = css.slice(rootEnd);
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(rules), false, "raw hex colours live only in :root");
  assert.equal(/rgba?\(/.test(rules), false, "raw shadows/overlays live only in :root");
  assert.equal(/border-radius:\s*\d/.test(rules), false, "radii use tokens");
  assert.equal(/font-size:\s*\d/.test(rules), false, "font sizes use tokens");
  const defined = new Set(Array.from(root.matchAll(/--([a-z0-9-]+)\s*:/g)).map((match) => match[1]));
  for (const match of rules.matchAll(/var\(--([a-z0-9-]+)\)/g)) {
    assert.ok(defined.has(match[1]), `undefined CSS variable --${match[1]}`);
  }
  for (const token of [
    "accent", "accent-strong", "accent-soft", "danger", "danger-bg", "warning", "warning-bg",
    "success", "success-bg", "info", "info-bg", "neutral-fg", "neutral-bg",
    "status-dot-success", "status-dot-warning", "status-dot-danger", "status-dot-neutral",
    "switch-track-off", "switch-track-on", "shadow-xs", "shadow-md", "shadow-dialog", "backdrop",
    "radius-control", "radius-card", "radius-overlay", "font-page", "font-section",
    "control-h-sm", "control-h-md", "z-dialog", "z-toast",
  ]) {
    assert.ok(defined.has(token), `missing design token --${token}`);
  }
  assert.match(root, /--text-muted:\s*#5b6475;/, "muted text contrast fix");
  assert.match(root, /--warning:\s*#b45309;/, "warning semantic pair");
  assert.match(root, /--danger:\s*#b91c1c;/, "danger semantic pair");
  assert.match(root, /--success:\s*#166534;/, "success semantic pair");
  for (const selector of [
    ".btn-primary, .btn-add-alias {", ".btn-secondary {", ".btn-ghost {", ".btn-danger {",
    ".icon-button {", ".switch {", ".badge {", ".alert {", ".toast {", ".modal-backdrop {",
    ".empty-state {", ".alias-skeleton {", ".status-popover {", ".info-popover {", ".menu-popover {",
  ]) {
    ruleBody(css, selector);
  }
  assert.match(ruleBody(css, ".btn-primary, .btn-add-alias {"), /background:\s*var\(--accent\);/);
  assert.match(ruleBody(css, ".btn-ghost {"), /background:\s*transparent;/);
  assert.match(ruleBody(css, ".btn-danger-solid,\n.btn-danger.btn-danger-solid {"), /background:\s*var\(--danger\);/);
  assert.match(css, /:where\(button, input, select, textarea, summary, a, \[tabindex\]\):focus-visible \{\s*outline: 3px solid var\(--focus-ring\);\s*outline-offset: 2px;\s*\}/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{/);
  assert.match(ruleBody(css, ".status-text.is-disabled {"), /color:\s*var\(--text-muted\);/);
  assert.equal(rules.includes("status-text.is-disabled { color: var(--warning"), false);
  assert.equal(css.includes("@keyframes"), false);
  assert.equal(css.includes("animation:"), false);
  // Dark palette tokens are defined but only applied via explicit data-theme.
  assert.ok(css.includes(':root[data-theme="dark"] {'));
  assert.equal(css.includes("prefers-color-scheme: dark"), false);
});

test("Responsive layout: compact top bar and table at 900px, single-column report grid at 640px", async () => {
  const css = await styles();
  const compact = css.slice(css.indexOf("@media (max-width: 900px)"));
  assert.match(compact, /\.app-layout \{ flex-direction: column; \}/);
  assert.match(compact, /\.settings-layout \{ grid-template-columns: minmax\(0, 1fr\); grid-template-rows: auto minmax\(0, 1fr\); \}/);
  assert.match(compact, /\.settings-nav \{[^}]*flex-direction: row;/);
  assert.match(compact, /\.alias-table \{ min-width: 0; table-layout: fixed; \}/);
  assert.match(compact, /\.alias-table colgroup \{ display: none; \}/);
  assert.match(compact, /\.alias-table thead th:nth-child\(4\), \.alias-table tbody td:nth-child\(4\) \{ width: 96px; \}/);
  assert.match(compact, /\.alias-table thead th:nth-child\(5\), \.alias-table tbody td:nth-child\(5\) \{ width: 88px; \}/);
  assert.match(compact, /\.alias-table thead th \{ white-space: nowrap; \}/);
  assert.match(compact, /\.modal-sheet \{ width: 100vw; \}/);
  const small = css.slice(css.indexOf("@media (max-width: 640px)"));
  assert.match(small, /\.report-grid \{ grid-template-columns: minmax\(0, 1fr\); \}/);
  assert.match(small, /\.risk-summary \{ grid-template-columns: minmax\(0, 1fr\); \}/);
  assert.equal(css.includes("@media (max-width: 760px)"), false);
  assert.equal(css.includes("@media (max-width: 980px)"), false);
});

test("Regression: dialog-adjacent navigation, errors, focus and Escape ownership are fixed", async () => {
  const app = await readNormalized(ui("App.tsx"));
  const wizard = await source("AliasWizard");
  const setup = await source("ShellSetupWizard");
  const settings = await source("SettingsPanel");
  const table = await source("AliasTable");
  const tagFacet = await source("TagFacet");
  const importer = await source("ImportPanel");
  const css = await styles();

  // 1. "Open shell setup" from the alias dialog closes the modal before
  // navigating so the Settings page is not left inert behind it.
  assert.ok(app.includes("onOpenShellSetup={onOpenShellSetup ? () => { setWizard(null); onOpenShellSetup(); } : undefined}"));
  assert.ok(app.indexOf("setWizard(null); onOpenShellSetup();") > 0);
  assert.equal(/draft stays here/i.test(t("en", "wizard.noEnabledShellBody")), false,
    "copy must not claim the draft survives closing the dialog");
  assert.equal(/draft is kept/i.test(t("en", "preflight.draftKept")), false);
  assert.equal(/create the alias again/i.test(t("en", "preflight.draftKept")), false,
    "M-15: the save-blocked copy must not repeat the enable/open-setup instruction");
  assert.equal(/save again/i.test(t("en", "preflight.draftKept")), false,
    "the preflight copy must not imply the closed dialog's draft can be saved again");
  assert.match(t("en", "preflight.draftKept"), /nothing was written/i);
  assert.match(t("zh", "preflight.draftKept"), /未向别名数据库写入/);
  assert.equal(/草稿会保留|草稿已保留|重新保存/.test(t("zh", "wizard.noEnabledShellBody") + t("zh", "preflight.draftKept")), false);

  // 2. Delete failures surface inside the AlertDialog (background is inert).
  assert.ok(app.includes("error={deleteError ? deleteError.render(language, t) : null}"));
  assert.ok(app.includes("const [deleteError, setDeleteError] = useState<LocalizedMessage | null>(null);"));
  assert.ok(app.includes("setDeleteError(null);"));
  const confirm = await source("ConfirmDialog");
  assert.ok(confirm.includes('className="form-error confirm-dialog-error"'));
  assert.ok(confirm.includes('role="alert"'));
  assert.ok(confirm.indexOf('data-testid="confirm-dialog-error"') < confirm.indexOf("<ModalFooter>"),
    "the error lives inside the dialog body above the footer");
  assert.match(ruleBody(css, ".confirm-dialog-body {"), /flex-direction:\s*column;/);

  // 3. Modal Tab order includes summary toggles and excludes tabindex=-1 controls.
  const modal = await source("Modal");
  assert.ok(modal.includes("'summary:not([tabindex=\"-1\"])'"));
  assert.ok(modal.includes("'input:not([disabled]):not([tabindex=\"-1\"])'"));
  assert.ok(modal.includes("'select:not([disabled]):not([tabindex=\"-1\"])'"));
  assert.ok(modal.includes("'textarea:not([disabled]):not([tabindex=\"-1\"])'"));
  assert.ok(modal.includes("'button:not([disabled]):not([tabindex=\"-1\"])'"));

  // 4. InfoTip closes on Escape from anywhere while open (mounted capture
  // listener with openRef), and TagFacet never swallows a modal's Escape.
  const info = await source("InfoTip");
  assert.ok(info.includes("const openRef = useRef(open);"));
  assert.ok(info.includes("if (!openRef.current) return;"));
  assert.ok(info.includes('document.addEventListener("keydown", onKeyDown, true);'));
  assert.ok(info.includes("event.preventDefault();") && info.includes("event.stopPropagation();"));
  assert.ok(info.includes("buttonRef.current?.focus();"));
  assert.ok(info.includes('root.closest("[inert], [hidden]")'),
    "hidden/background tooltips ignore Escape in the capture listener");
  assert.ok(info.includes("!activeModal.contains(root)"),
    "a tooltip outside an open modal never claims the modal's Escape");
  assert.ok(modal.includes("if (event.defaultPrevented) return;"));
  assert.ok(tagFacet.includes("if (event.defaultPrevented || isImeComposing(event)) return;"));
  assert.ok(tagFacet.includes("document.querySelector('[role=\"dialog\"][aria-modal=\"true\"]')"),
    "the tag popover ignores Escape while a modal dialog is open");
  assert.equal(tagFacet.includes("event.preventDefault()"), false,
    "the tag Escape listener must not swallow the modal's first Escape");
  assert.ok(app.includes("if (event.defaultPrevented || isImeComposing(event)) return;"));

  // 5. Closing first-run onboarding via X/Escape/overlay persists the skip.
  assert.ok(setup.includes("const requestClose = () => {"));
  assert.ok(setup.includes("if (busy !== null) return;"));
  assert.ok(setup.includes("if (applied) {") && setup.includes("onClose();") && setup.includes("void skip();"));
  assert.ok(setup.includes("onRequestClose={requestClose}"));
  assert.ok(setup.includes("onClick={requestClose}"));
  assert.ok(setup.includes('await tauriInvoke("shell_setup_skip");'));

  // 6. Deleting a row restores focus to the adjacent row action, then heading.
  for (const fragment of [
    "rowActionButtons", "nextDeleteFocusTarget(previousIds, deletedAliasId)",
    "const target = targetId ? rowActionButtons.current.get(targetId) : null;",
    "if (target?.isConnected) target.focus();", "else onDeleteFocusFallback?.();",
  ]) {
    assert.ok(table.includes(fragment), `AliasTable delete focus is missing ${fragment}`);
  }

  // 7. Saving/discarding/reloading Settings restores focus after the bar unmounts.
  for (const fragment of [
    'const barFocusIntentRef = useRef<"save" | "cancel" | "reload" | null>(null);',
    "const focusAfterBarUnmount = (intent: \"save\" | \"cancel\" | \"reload\") => {",
    'document.getElementById("settings-title")?.focus();',
    "barFocusIntentRef.current = \"save\";",
    "barFocusIntentRef.current = \"cancel\";",
    "barFocusIntentRef.current = \"reload\";",
    "if (busy || draftDirty) return;",
    "}, [draftDirty, busy]);",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel focus restoration is missing ${fragment}`);
  }
  const focusHelperStart = settings.indexOf("const focusAfterBarUnmount");
  assert.ok(focusHelperStart > 0
    && settings.indexOf('document.getElementById("settings-title")?.focus();', focusHelperStart) > focusHelperStart,
    "the fallback anchor is the Settings title heading");

  // 8. Menu Tab restores focus; all-disabled menus focus the container.
  const menu = await source("Menu");
  assert.ok(menu.includes("else menuRef.current?.focus();"));
  assert.ok(menu.includes("if (open && event.key === \"Escape\")"));
  assert.equal(menu.includes("close(false)"), false);

  // 9. Tags popover: Done returns focus to the trigger; no aria-pressed on checkboxes.
  assert.ok(tagFacet.includes("setOpen(false);\n                triggerRef.current?.focus();"));
  assert.equal(tagFacet.includes("aria-pressed"), false);

  // 10. Import Cancel works while a file is being picked/previewed.
  assert.ok(importer.includes("if (busy === \"confirm\") return;"));
  assert.ok(importer.includes("reset();\n    onClose();"));
  assert.ok(importer.includes('disabled={busy === "confirm"}'));
});

test("Round 3 N-01/N-04/N-05/N-06/N-17: popover clipping, sticky header, compact tags, one-row toolbar and headers", async () => {
  const css = await styles();
  const facet = await source("TagFacet");
  assert.ok(facet.includes('className="tag-filter"'));
  assert.equal(facet.includes("tag-facet tag-filter"), false, "the outer trigger wrapper must not share the inner list class");
  const tagFilter = ruleBody(css, ".tag-filter {");
  assert.match(tagFilter, /overflow:\s*visible;/);
  assert.equal(tagFilter.includes("overflow-y"), false);
  assert.equal(/(^|\n)\.tag-facet\s*\{/.test(css), false,
    "no bare .tag-facet rule may reintroduce overflow clipping on the trigger wrapper");
  const tagList = ruleBody(css, ".filter-popover .tag-facet {");
  assert.match(tagList, /flex-direction:\s*column;/);
  assert.match(tagList, /overflow-y:\s*auto;/);
  assert.match(ruleBody(css, ".filter-popover {"), /width:\s*min\(300px, calc\(100vw - 32px\)\);/);
  assert.match(ruleBody(css, ".filter-popover {"), /max-height:\s*320px;/);

  // N-04 sticky header: no intermediate scroll container and no table clipping.
  assert.match(ruleBody(css, ".table-scroll {"), /overflow:\s*visible;/);
  assert.equal(ruleBody(css, ".alias-table {").includes("overflow: hidden"), false);
  const head = ruleBody(css, ".alias-table thead th {");
  assert.match(head, /position:\s*sticky;/);
  assert.match(head, /top:\s*0;/);
  assert.match(ruleBody(css, ".main-scroll {"), /overflow-y:\s*auto;/);
  assert.ok(css.includes("@media (max-width: 1100px) {\n  .alias-table { min-width: 0; }\n}"),
    "narrower desktops shrink columns instead of creating a horizontal scroll container");

  // N-05 tags stay one line and the column has enough width at 1100px.
  assert.match(ruleBody(css, ".alias-table .col-tags {"), /width:\s*24%;/);
  assert.match(ruleBody(css, ".alias-table .col-name {"), /width:\s*26%;/);
  assert.match(ruleBody(css, ".cell-tags {"), /white-space:\s*nowrap;/);
  assert.match(ruleBody(css, ".cell-tags .tag-chip-list {"), /flex-wrap:\s*nowrap;/);
  assert.match(ruleBody(css, ".cell-tags .tag-chip {"), /text-overflow:\s*ellipsis;/);
  const table = await source("AliasTable");
  assert.ok(table.includes('className="tag-chip" key={tag} title={tag}'));

  // N-06 one-row toolbar and a fixed right-aligned count.
  assert.match(ruleBody(css, ".alias-toolbar {"), /flex-wrap:\s*nowrap;/);
  assert.match(ruleBody(css, ".alias-toolbar-filters {"), /flex-wrap:\s*nowrap;/);
  assert.match(ruleBody(css, ".search-bar {"), /flex-wrap:\s*nowrap;/);
  assert.match(ruleBody(css, ".alias-count {"), /margin: 0 0 0 auto;/);
  const app = await readNormalized(ui("App.tsx"));
  assert.equal(app.includes('`${t("aliases.statusFilter")}: '), false,
    "the status filter shows short option labels with an aria-label instead of repeating Status");
  assert.ok(app.includes('<option value="all">{t("aliases.statusAll")}</option>'));

  // N-17 distinct General icon and visible Actions header.
  const settings = await source("SettingsPanel");
  assert.ok(settings.includes('{ id: "general", labelKey: "settings.navGeneral", icon: "dashboard" }'));
  const icon = await source("Icon");
  assert.ok(icon.includes('"dashboard"'));
  assert.ok(table.includes('className="cell-actions-head">{t("table.actions")}</th>'));
});

test("Round 3 N-02/N-03: compact shell cards, unified zh terminology and one reload hint", async () => {
  const css = await styles();
  const shellPanel = await source("ShellSettingsPanel");
  assert.equal(shellPanel.includes("shell-row-loader"), false, "no duplicate loader status text beside the badge");
  assert.ok(shellPanel.includes('<details className="shell-row-details">'));
  assert.ok(shellPanel.includes('t("shellSetup.detailsToggle")'));
  assert.equal(shellPanel.includes("shell-row-meta\">\n                {status.detected"), false,
    "PATH/version metadata is no longer shown by default");
  assert.match(ruleBody(css, ".shell-row-sub {"), /display:\s*flex;/);
  assert.match(ruleBody(css, ".shell-row-sub > p {"), /text-overflow:\s*ellipsis;/);
  for (const key of translationKeys()) {
    assert.equal(t("zh", key).includes("加载块"), false, `zh:${key} still uses 加载块`);
    assert.equal(t("zh", key).includes("加载器区块"), false, `zh:${key} still uses 加载器区块`);
    assert.equal(t("zh", key).includes("无 profile 目标"), false, `zh:${key} still has an untranslated profile target`);
  }
  assert.equal(t("zh", "shellSetup.loader.unavailable"), "未设置配置文件");
  assert.match(t("zh", "shellSetup.loader.installed"), /加载器/);
  assert.equal(t("zh", "shellSetup.loaderTarget").startsWith("加载器目标"), true);

  const generated = await source("GeneratedFilePanel");
  const resultsStart = generated.indexOf('<div className="sync-results">');
  const resultsEnd = generated.indexOf('<details className="sync-more">', resultsStart);
  assert.ok(resultsStart > 0 && resultsEnd > resultsStart, "sync results precede the collapsed static cards");
  const results = generated.slice(resultsStart, resultsEnd);
  assert.ok(results.includes('className="hint sync-reload-hint">{t("generated.reloadRequired")}'));
  assert.ok(results.includes('t("generated.reloadTitle")'));
  assert.equal(results.includes("reloadCommandExplanation"), false, "the reload explanation is not repeated per shell");
  assert.equal(results.includes('<p className="reload-command-label">{reloadCommandLabel'), false);
  assert.doesNotMatch(t("en", "generated.syncComplete"), /revision/i);
  assert.doesNotMatch(t("zh", "generated.syncComplete"), /revision|修订/i);
});

test("Round 3 N-07/N-13: single toast, sanitized copy and immediately persisted language", async () => {
  const toast = await source("Toast");
  assert.ok(toast.includes("setToasts([record])"), "a new toast replaces older ones (single slot)");
  assert.ok(toast.includes("for (const timer of timers.current.values()) clearTimeout(timer);"));
  const sample = normalizeAutoSync({
    attempted: true,
    run: {
      revision: 9,
      failed: false,
      results: [
        { shell: "bash", status: "ok", reload_command: "source /bash.sh", loader_installed: true },
        { shell: "zsh", status: "ok", reload_command: "source /zsh.sh", loader_installed: true },
      ],
    },
  });
  assert.equal(autoSyncToastText(sample, "save", "en"), "Saved and synced 2 shells.");
  assert.equal(autoSyncToastText(sample, "delete", "zh"), "已删除并同步 2 个 Shell。");
  assert.doesNotMatch(autoSyncToastText(sample, "toggle", "en"), /revision|\//);
  const idle = normalizeAutoSync({ attempted: false });
  assert.equal(autoSyncToastText(idle, "save", "en"), "Saved.");
  assert.equal(autoSyncToastText(idle, "import", "zh"), "已导入。");
  assert.equal(fileNameFromPath("/tmp/aliasmgr-ux3/fixtures/export-r3-en.json"), "export-r3-en.json");
  assert.equal(fileNameFromPath("C:\\Users\\me\\out.toml"), "out.toml");
  assert.equal(fileNameFromPath("plain.json"), "plain.json");
  assert.equal(t("en", "settings.saved"), "Settings saved.");
  assert.equal(t("zh", "settings.saved"), "设置已保存。");
  assert.equal(t("en", "export.doneToastMany", { count: 3, file: "export.json" }), "Exported 3 aliases to export.json.");

  const app = await readNormalized(ui("App.tsx"));
  assert.ok(app.includes("autoSyncToastText(autoSync, operation, lang)"));
  assert.equal(app.includes("autoSyncNotice(autoSync, lang, operation).text"), false);
  assert.ok(app.includes('toast.push({ tone: "success", message: localized((_lang, translateFn) => translateFn("status.configCopied")) })'));
  const settings = await source("SettingsPanel");
  assert.ok(settings.includes('toast.push({ tone: "success", message: localized((_lang, translateFn) => translateFn("settings.pathCopied")) })'));
  assert.equal(settings.includes("setPathCopied"), false, "copy-path feedback is a toast, not inline state");
  assert.equal(settings.includes("const [pathCopied"), false);
  const exporter = await source("ExportDialog");
  assert.ok(exporter.includes("fileNameFromPath(source.path)"));
  assert.ok(exporter.includes("{ count, file }"));
  const rustCommands = await readNormalized(new URL("../../src-tauri/src/commands.rs", import.meta.url));
  assert.ok(rustCommands.includes("selected.extension().is_none()"),
    "the backend only appends .json when the chosen save path has no extension");
  assert.equal(/(count|path)/.test(t("en", "export.doneToastMany")), true);

  // N-13 language applies immediately and persists without dirtying the editor.
  const [languageSavingLine] = settings.split("\n").filter((line) => line.includes("const [languageSaving"));
  assert.ok(languageSavingLine && languageSavingLine.includes("useState(false)"));
  assert.ok(settings.includes("setLoaded({ ...loaded, language: next });"));
  assert.ok(settings.includes('tauriInvoke("config_save", { settings: { language: next } })'));
  assert.equal(settings.includes("edit({ language: next })"), false);
  assert.ok(settings.includes('"settings.languageChangedFailed"'));
  const css = await styles();
  assert.match(ruleBody(css, ".settings-sections {"), /padding-bottom:\s*var\(--space-6\);/);
  assert.equal(css.includes(".settings-save-bar"), true);
});

test("Round 3 N-08/N-09/N-10/N-14/N-15/N-16/N-18: details, Doctor header, errors, validation and banners", async () => {
  const css = await styles();
  const table = await source("AliasTable");
  const technicalStart = table.indexOf('<details className="detail-technical">');
  assert.ok(technicalStart > 0);
  for (const field of ['t("detail.pathMode")', 't("detail.pathOrigin")', 't("detail.revision")', 't("detail.id")']) {
    assert.ok(table.indexOf(field) > technicalStart, `${field} belongs inside technical details`);
  }
  assert.ok(table.indexOf('t("detail.technicalDetails")') < table.indexOf('t("detail.revision")'));
  assert.ok(table.indexOf('t("detail.environment")') < technicalStart, "user-level fields stay visible by default");

  const doctor = await source("DoctorPanel");
  assert.ok(doctor.includes('<div className="doctor-page" ref={panelRef}>'));
  assert.ok(doctor.indexOf("<PageHeader") < doctor.indexOf('<section className="panel doctor-panel">'),
    "Doctor page header sits on the page background like other pages");
  assert.match(ruleBody(css, ".doctor-panel {"), /margin-top:\s*0;/);
  for (const key of ["doctor.chipError", "doctor.chipWarning", "doctor.chipInfo"]) {
    assert.ok(doctor.includes(key), `DoctorPanel is missing ${key}`);
  }
  assert.equal(t("en", "doctor.chipError"), "Errors");
  assert.equal(t("en", "doctor.chipWarning"), "Warnings");
  assert.equal(t("en", "doctor.chipInfo"), "Info");

  // N-10 localized storage errors + deduplicated corrupt-DB alert.
  const db = storageErrorMessage("database error: file is not a database", "en");
  assert.match(db.message, /database could not be read/i);
  assert.equal(db.detail, "database error: file is not a database");
  const dbZh = storageErrorMessage("database error: file is not a database", "zh");
  assert.match(dbZh.message, /数据库/);
  assert.doesNotMatch(dbZh.message, /database error/);
  const readOnly = storageErrorMessage("I/O error: target is read-only: /tmp/x/config.toml", "en");
  assert.match(readOnly.message, /read-only/i);
  assert.equal(readOnly.message.includes("/tmp"), false);
  assert.equal(readOnly.detail, "I/O error: target is read-only: /tmp/x/config.toml");
  assert.equal(storageErrorMessage("something unusual", "en").detail, null);
  assert.equal(storageErrorMessage("something unusual", "en").message, "something unusual");
  const app = await readNormalized(ui("App.tsx"));
  const aliasesStart = app.indexOf("export function AliasesPage");
  const aliases = app.slice(aliasesStart, app.indexOf("export function PlaceholderPage", aliasesStart));
  for (const fragment of [
    "storageErrorMessage(reason, lang).message", "loadErrorDetail", "common.technicalDetails",
    "{error && !loadFailed && (", 'role="alert" className="load-error-title"',
  ]) {
    assert.ok(aliases.includes(fragment), `AliasesPage error UI is missing ${fragment}`);
  }
  assert.equal(aliases.includes("t(\"aliases.loadError\", { error: String(reason) })"), false,
    "raw backend errors are never rendered directly in the load error");
  assert.ok(app.includes('page !== "doctor"'),
    "the shell startup error banner is suppressed on Doctor so the same error is not shown twice");
  const settings = await source("SettingsPanel");
  assert.ok(settings.includes("storageErrorMessage(error, language)"));
  const shellPanel = await source("ShellSettingsPanel");
  assert.ok(shellPanel.includes("storageErrorMessage(reason, _lang).message"));
  assert.ok(doctor.includes("storageErrorMessage(error, language)"));

  // N-14 duplicate names are field-level errors and dirty confirmation hides stale summary.
  assert.equal(isAliasNameConflictError("exact alias name already exists: a"), true);
  assert.equal(isAliasNameConflictError("PowerShell case-fold alias conflict: a"), true);
  assert.equal(isAliasNameConflictError("alias conflict: a"), false);
  assert.equal(isAliasNameConflictError("lock acquisition timed out"), false);
  const wizard = await source("AliasWizard");
  for (const fragment of [
    "const [nameConflict, setNameConflict] = useState<LocalizedMessage | null>(null);",
    "isAliasNameConflictError(result.error)",
    "const nameError = fieldErrors.name ?? (nameConflict ? nameConflict.render(language, t) : undefined);",
    "aria-invalid={nameError ? true : undefined}",
    'aria-describedby={nameError ? "alias-name-error" : undefined}',
    "{error && !pendingDiscard && (",
  ]) {
    assert.ok(wizard.includes(fragment), `AliasWizard validation UI is missing ${fragment}`);
  }

  // N-15 single aggregated shell banner with dismiss.
  const banner = await source("ShellStartupBanner");
  for (const fragment of [
    "const showOutcomes = outcomes.length > 0;",
    "const showInvalid = !showOutcomes && invalid.length > 0;",
    "const showNotConfigured = !showOutcomes && !showInvalid && notConfigured && !dismissedNotConfigured;",
    "const showDetected = !showOutcomes && !showInvalid && !showNotConfigured && detected.length > 0;",
    'data-testid="shell-invalid-banner"',
    "shellSetup.invalidBodyMany",
    "reenableInvalid",
    "ignoreInvalid",
    "invalid.forEach((shell) => onIgnore(shell));",
    'aria-label={t("common.dismiss")}',
  ]) {
    assert.ok(banner.includes(fragment), `ShellStartupBanner is missing ${fragment}`);
  }
  for (const fragment of [
    "disableInvalid",
    "shell_set_shell_enabled",
    "shellSetShellEnabledArgs(shell, false)",
    "shellSetup.disableShell",
    "shellSetup.disableShellAria",
    "shellSetup.disableShellBusyAria",
    "shellSetup.ignoreVsDisableHint",
  ]) {
    assert.ok(banner.includes(fragment), `M-03: attention banner is missing ${fragment}`);
  }
  assert.equal((banner.match(/shell-banner-warning/g) ?? []).length >= 2, true);

  // N-16 export secrets note shown once.
  const exporter = await source("ExportDialog");
  assert.equal(exporter.includes("export.summary"), false);
  assert.equal((exporter.match(/<span>\{t\("export\.secretsNote"\)\}<\/span>/g) ?? []).length, 1);
});

test("Round 3 N-11/N-12: Setup/repair code is collapsed, import preview is filterable with a dropzone", async () => {
  const css = await styles();
  const setup = await source("ShellSetupWizard");
  const previewStart = setup.indexOf('step === "preview"');
  const previewEnd = setup.indexOf('step === "result"', previewStart);
  const preview = setup.slice(previewStart, previewEnd);
  assert.ok(preview.includes('<details className="shell-preview-code">'));
  assert.ok(preview.indexOf('t("shellSetup.showShellCode")') < preview.indexOf("{plan.loaderBlock}</pre>"),
    "the managed block shell code is collapsed in Setup preview");
  const result = setup.slice(setup.indexOf('step === "result"'));
  assert.ok(result.includes('t("shellSetup.resultLoaderInstalledShort")'));
  assert.ok(result.includes('t("shellSetup.copyReload")'));
  assert.ok(result.includes('outcome.reloadCommand && !failed'));
  assert.ok(result.indexOf('<details className="shell-result-details">') < result.indexOf("shellSetupOutcomeLines(outcome, language)"),
    "path-heavy outcome lines are collapsed under Details");
  assert.equal(result.includes("target: ${"), false);
  const loaderDialog = await source("ShellLoaderDialog");
  assert.ok(loaderDialog.includes('<details className="shell-loader-code">'));
  assert.ok(loaderDialog.indexOf('t("shellSetup.showShellCode")') < loaderDialog.indexOf("{plan.currentBlock}</pre>"));
  assert.match(ruleBody(css, ".shell-preview-code > summary, .shell-loader-code > summary, .shell-result-details > summary"), /cursor:\s*pointer;/);

  const importer = await source("ImportPanel");
  for (const fragment of [
    'className="import-dropzone"', "onDrop=", "previewDroppedFile", "DragEvent<HTMLDivElement>",
    'className="import-table"', 'aria-label={t("import.filterAria")}',
    "aria-pressed={filter === status}", "visibleRows", "stat-chip",
    "body.scrollTop = 0", "autoSyncToastText(report.auto_sync", "import.columnItem",
    "import.columnStatus", "import.columnReason", "import.statusWarning",
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel is missing ${fragment}`);
  }
  assert.ok(importer.indexOf("autoSyncToastText(report.auto_sync") < importer.indexOf('className="import-table-wrap"'),
    "the sync warning renders above the details table, not under the footer");
  assert.equal(importer.includes("report-grid"), false, "the old 2x2 bullet cards were replaced by the filterable table");
  assert.equal(importer.includes("ReportList"), false);
  assert.match(ruleBody(css, ".import-dropzone {"), /border:\s*1px dashed var\(--border-dashed\);/);
  assert.match(ruleBody(css, ".import-table-wrap {"), /overflow:\s*auto;/);
  assert.match(ruleBody(css, ".import-dialog .modal-body {"), /padding-bottom:\s*var\(--space-8\);/);
});

test("Follow-up: language/save concurrency, toast layer, import totals, reload hint and icon distinctness", async () => {
  const settings = await source("SettingsPanel");
  for (const fragment of [
    "if (!isLanguage(value) || !loaded || languageSaving || busy) return;",
    "disabled={busy || languageSaving}",
    "aria-busy={busy || languageSaving || undefined}",
    "onDirtyChange?.(draftDirty || busy || languageSaving);",
    "if (languageSaving || !externalSettings || !shouldAdoptExternalSettings(loaded, draft, busy)) return;",
  ]) {
    assert.ok(settings.includes(fragment), `SettingsPanel concurrency guard is missing ${fragment}`);
  }

  const modal = await source("Modal");
  assert.ok(modal.includes('sibling.classList.contains("toast-region") || sibling.hasAttribute("data-toast-layer")'),
    "isolateBackground leaves the toast layer live above modals");
  assert.ok(modal.indexOf("toast-region") < modal.indexOf('setAttribute("inert", "")'),
    "the toast-layer exclusion runs before siblings are made inert");
  const toast = await source("Toast");
  assert.ok(toast.includes('data-toast-layer="true"'));

  assert.equal(importItemTotal({ imported: 3, skipped: 0, unsupported: 0 }), 3);
  assert.equal(importItemTotal({ imported: 0, skipped: 2, unsupported: 1 }), 3);
  const importer = await source("ImportPanel");
  for (const fragment of [
    "const totalItems = counts ? importItemTotal(counts) : 0;",
    'const itemRows = rows.filter((row) => row.status !== "warning");',
    'const warningRows = rows.filter((row) => row.status === "warning");',
    'const visibleRows = filter === "all" ? itemRows : rows.filter((row) => row.status === filter);',
    "import.filterAll",
    "${totalItems}",
    'data-testid="import-warnings"',
    '{t("import.warnings")} ({warningRows.length})',
  ]) {
    assert.ok(importer.includes(fragment), `ImportPanel totals are missing ${fragment}`);
  }
  assert.equal(importer.includes("${rows.length}"), false,
    "the All chip count no longer includes independent warning rows");
  assert.ok(importer.indexOf("data-testid=\"import-warnings\"") < importer.indexOf('className="import-table-wrap"'),
    "independent warnings are listed separately above the item table");

  const generated = await source("GeneratedFilePanel");
  assert.ok(generated.includes("{syncRun.results.some(showsSyncReloadCommand) && ("));
  assert.ok(generated.indexOf("syncRun.results.some(showsSyncReloadCommand)") < generated.indexOf('className="hint sync-reload-hint"'),
    "the shared reload hint only renders when at least one shell can be reloaded");

  assert.ok(settings.includes('{ id: "general", labelKey: "settings.navGeneral", icon: "dashboard" }'));
  assert.ok(settings.includes('{ id: "advanced", labelKey: "settings.navAdvanced", icon: "sliders" }'));
  const icon = await source("Icon");
  assert.equal(icon.includes('"tune"'), false);
  const dashIdx = icon.indexOf("dashboard: (");
  const sliderIdx = icon.indexOf("sliders: (");
  assert.ok(dashIdx > 0 && sliderIdx > 0);
  const dashBlock = icon.slice(dashIdx, icon.indexOf("},", dashIdx));
  const sliderBlock = icon.slice(sliderIdx, icon.indexOf("},", sliderIdx));
  assert.ok(dashBlock.includes("<rect") && sliderBlock.includes("<circle") && dashBlock !== sliderBlock,
    "General (grid) and Advanced (sliders) use clearly different glyphs");

  const guide = await readNormalized(new URL("../../../../docs/user-guide.md", import.meta.url));
  assert.ok(guide.includes("暂时忽略（仅本次会话）"));
  assert.ok(guide.includes("禁用（持久化）"), "M-03: banner documents the persistent Disable action");
  assert.ok(guide.includes("“不再提示”"));
  assert.ok(guide.includes("Not configured / 未配置"));
});

test("Docs and language list: user guide covers the redesigned GUI flows", async () => {
  assert.deepEqual(LANGUAGES.map((option) => option.value), ["zh", "en"]);
  const guide = await readNormalized(new URL("../../../../docs/user-guide.md", import.meta.url));
  for (const term of [
    "New alias", "Import", "Export", "Settings", "Data & backup", "Danger zone",
    "Details", "Doctor", "Shell integration", "Aliases", "Sync",
    "Review uninstall", "Review purge", "I understand this permanently deletes my aliases.",
  ]) {
    assert.ok(guide.includes(term), `user-guide.md should mention ${term}`);
  }
  assert.equal(guide.includes("Review impact"), false,
    "user-guide quotes the shipped uninstall button copy, not an unused string");
  assert.equal(t("en", "uninstall.purgeCheck").includes("purge"), false,
    "the purge acknowledgement is user language");
  assert.equal(t("en", "uninstall.purgeCheck"), "I understand this permanently deletes my aliases.");
  assert.equal(t("zh", "uninstall.purgeCheck"), "我了解这会永久删除我的别名。");
});

// ── Round 4 review fixes ──────────────────────────────────────────

test("Round 4 N-22: shell cards shrink inside the panel column and long paths ellipsize", async () => {
  const css = await styles();
  assert.match(ruleBody(css, ".shell-list {"), /grid-template-columns:\s*minmax\(0, 1fr\);/,
    "an explicit minmax(0, 1fr) column prevents grid items from widening the column");
  const row = ruleBody(css, ".shell-row {");
  assert.match(row, /min-width:\s*0;/);
  assert.match(row, /max-width:\s*100%;/);
  assert.match(ruleBody(css, ".shell-row-header {"), /min-width:\s*0;/);
  assert.match(ruleBody(css, ".shell-row-title {"), /min-width:\s*0;/);
  assert.match(ruleBody(css, ".shell-row-title strong {"), /overflow-wrap:\s*anywhere;/);
  assert.match(ruleBody(css, ".shell-row-controls {"), /min-width:\s*0;/);
  const sub = ruleBody(css, ".shell-row-sub {");
  assert.match(sub, /min-width:\s*0;/);
  assert.match(sub, /flex-wrap:\s*wrap;/);
  const subLine = ruleBody(css, ".shell-row-sub > p {");
  assert.match(subLine, /min-width:\s*0;/);
  assert.match(subLine, /overflow:\s*hidden;/);
  assert.match(subLine, /text-overflow:\s*ellipsis;/);
  assert.match(subLine, /white-space:\s*nowrap;/);
  assert.match(ruleBody(css, ".shell-row p {"), /overflow-wrap:\s*anywhere;/);
  assert.match(ruleBody(css, ".shell-settings {"), /padding:\s*var\(--space-5\);/);

  // Both shell lists (Settings cards and the Setup wizard) use the bounded grid.
  const settings = await source("ShellSettingsPanel");
  const setup = await source("ShellSetupWizard");
  assert.ok(settings.includes('<ul className="shell-list">'));
  assert.ok(setup.includes('<ul className="shell-list">'));
  // The full loader path stays reachable via title and Details while the
  // default row shows a compact home-relative path.
  assert.ok(settings.includes('title={status.loader_target}'));
  assert.ok(settings.includes('t("shellSetup.loaderTarget", { path: displayHomePath(status.loader_target, status.shell) })'));
  assert.ok(settings.includes('status.loader_target ? ` — ${status.loader_target}` : ""'));
});

test("Round 4 N-19: narrow tables drop the colgroup so Status/Actions headers cannot overlap", async () => {
  const css = await styles();
  const compact = css.slice(css.lastIndexOf("@media (max-width: 900px)"));
  assert.match(compact, /\.alias-table \{ min-width: 0; table-layout: fixed; \}/);
  assert.match(compact, /\.alias-table colgroup \{ display: none; \}/,
    "hidden columns must not keep reserving colgroup widths");
  assert.match(compact, /\.alias-table thead th:nth-child\(2\), \.alias-table tbody td:nth-child\(2\),\s+\.alias-table thead th:nth-child\(3\), \.alias-table tbody td:nth-child\(3\) \{ display: none; \}/);
  assert.match(compact, /\.alias-table thead th:nth-child\(4\), \.alias-table tbody td:nth-child\(4\) \{ width: 96px; \}/);
  assert.match(compact, /\.alias-table thead th:nth-child\(5\), \.alias-table tbody td:nth-child\(5\) \{ width: 88px; \}/);
  assert.match(compact, /\.alias-table thead th \{ white-space: nowrap; \}/);
  // The 860x560 acceptance width is inside this breakpoint (min window 860).
  const table = await source("AliasTable");
  assert.ok(table.includes('<th scope="col">{t("table.status")}</th>'));
  assert.ok(table.includes('className="cell-actions-head">{t("table.actions")}</th>'));
});

test("Round 4 N-03: Sync results collapse the static preview/reload cards into one disclosure", async () => {
  const generated = await source("GeneratedFilePanel");
  assert.ok(generated.includes("const hasSyncResults = Boolean(syncRun && syncRun.results.length > 0);"));
  assert.ok(generated.includes('<details className="sync-more">'));
  assert.ok(generated.includes('<summary>{t("sync.moreTools")}</summary>'));
  assert.ok(generated.includes("{hasSyncResults ? ("));
  assert.ok(generated.includes(") : (\n        syncCards\n      )}"),
    "empty state keeps the static cards directly visible");
  // The cards still exist for the empty state, but are not rendered above the
  // fold alongside the shared reload hint once results arrive.
  const resultsIndex = generated.indexOf('<div className="sync-results">');
  const moreIndex = generated.indexOf('<details className="sync-more">', resultsIndex);
  assert.ok(resultsIndex > 0 && moreIndex > resultsIndex);
  const css = await styles();
  assert.match(ruleBody(css, ".sync-more {"), /margin-top:\s*var\(--space-4\);/);
  assert.match(ruleBody(css, ".sync-more > summary {"), /cursor:\s*pointer;/);
  assert.notEqual(t("en", "sync.moreTools"), t("zh", "sync.moreTools"));
  assert.ok(t("en", "sync.moreTools").length > 0);
});

test("Round 4 R-1/D-13: uninstall impact preview summarizes loaders; raw paths live in Technical details", async () => {
  const uninstall = await source("UninstallPanel");
  const impactStart = uninstall.indexOf('data-testid="uninstall-impact"');
  const technicalStart = uninstall.indexOf('<details className="technical-details">', impactStart);
  const technicalEnd = uninstall.indexOf("</details>", technicalStart);
  assert.ok(impactStart > 0 && technicalStart > impactStart && technicalEnd > technicalStart);
  const summary = uninstall.slice(impactStart, technicalStart);
  assert.ok(summary.includes('t("uninstall.loader.summary"'),
    "default loader rows use the user-language summary");
  assert.equal(summary.includes("loader.target"), false,
    "default impact preview must not print profile paths");
  assert.equal(summary.includes("loader.backupDir"), false,
    "default impact preview must not print backup paths");
  assert.equal(summary.includes('t("uninstall.loader.line"'), false);
  assert.equal(summary.includes('t("uninstall.loader.backup"'), false);
  const technical = uninstall.slice(technicalStart, technicalEnd);
  assert.ok(technical.includes('t("uninstall.loader.technicalHeading")'));
  assert.ok(technical.includes('t("uninstall.loader.line"'));
  assert.ok(technical.includes("loader.target"));
  assert.ok(technical.includes('t("uninstall.loader.backup"'));
  assert.ok(technical.includes("loader.backupDir"));

  assert.equal(t("en", "uninstall.loader.summary", { shells: "Bash", state: "x" }), "Bash: x");
  assert.equal(t("zh", "uninstall.loader.summary", { shells: "Bash", state: "x" }), "Bash：x");
  assert.equal(t("en", "uninstall.loader.state.missing"), "no Alias Manager block (nothing to remove)");
  assert.equal(t("zh", "uninstall.loader.state.missing"), "没有 Alias Manager 片段（无需移除）");
  for (const language of ["en", "zh"] as const) {
    for (const state of ["missing", "present", "shared", "unsafe", "unreadable"]) {
      const label = t(language, `uninstall.loader.state.${state}` as never);
      assert.doesNotMatch(label, /no managed block|没有受管区块|\/tmp|\/home/i, `${language}:${state}`);
    }
  }
});

test("Round 4 R4-01: Import Review says Ready to import; only Done says Imported", async () => {
  const importer = await source("ImportPanel");
  assert.ok(importer.includes('status === "imported" && !confirmed ? "import.ready" as const : ROW_STATUS[status].labelKey'));
  assert.ok(importer.includes('status === "imported" && !confirmed ? "import.readyCount" as const : CHIP_LABEL_KEY[status]'));
  assert.ok(importer.includes("{t(labelKeyFor(row.status))}"));
  assert.ok(importer.includes("{t(chipKeyFor(status), { count: countFor(status) })}"));
  assert.equal(t("en", "import.ready"), "Ready to import");
  assert.equal(t("zh", "import.ready"), "待导入");
  assert.equal(t("en", "import.readyCount"), "Ready {count}");
  assert.equal(t("zh", "import.readyCount"), "待导入 {count}");
  assert.equal(t("en", "import.imported"), "Imported");
  assert.equal(t("zh", "import.imported"), "已导入");
  assert.equal(t("en", "import.imported").includes("Ready"), false);
  assert.equal(t("zh", "import.ready").includes("已导入"), false);
});

test("Round 4 R4-03: re-enable setup results show a concise summary, Copy reload and collapsed details", async () => {
  const banner = await source("ShellStartupBanner");
  const start = banner.indexOf('data-testid="shell-setup-outcomes"');
  const end = banner.indexOf("{showInvalid && (", start);
  assert.ok(start > 0 && end > start);
  const block = banner.slice(start, end);
  const details = block.indexOf('<details className="shell-result-details">');
  assert.ok(details > 0, "raw outcome lines are collapsed");
  assert.ok(block.indexOf("shellSetupOutcomeLines(outcome, language)") > details);
  assert.ok(block.indexOf("<pre className=\"code-block\">{outcome.reloadCommand}</pre>") > details);
  const summary = block.slice(0, details);
  assert.equal(summary.includes("shellSetupOutcomeLines"), false, "no raw path lines in the default result");
  assert.ok(summary.includes('t("shellSetup.resultConfigSaved"'));
  assert.ok(summary.includes('t("shellSetup.resultLoaderInstalledShort")'));
  assert.ok(summary.includes('t("shellSetup.resultSyncOk"'));
  assert.ok(summary.includes('t("shellSetup.copyReload")'));
  assert.ok(summary.includes("copyReload(outcome.reloadCommand as string)"));
  assert.ok(block.includes('t("shellSetup.detailsToggle")'));
  assert.equal(summary.includes("</pre>"), false, "the reload command code block stays collapsed");
  assert.ok(banner.includes('shellSetup.reloadCopied'));

  // Agent B follow-up: loader failures keep their localized reason visible
  // outside the text-only live region, matching the Setup wizard result.
  assert.ok(banner.includes("outcome.loaderError && ("));
  assert.ok(banner.includes('<p className="form-error" role="alert">{setupOutcomeLoaderErrorText(outcome, language)}</p>'));
  // Single-shell results must not repeat the shell name inside the actions
  // block; multi-shell results keep it as a group label for the controls.
  assert.match(banner, /\{outcomes\.length > 1 && <p className="shell-result-shell">\{shellText\}<\/p>\}/);
  assert.equal((banner.match(/<p className="shell-result-shell">\{shellText\}<\/p>/g) ?? []).length, 2,
    "one unconditional summary label plus one multi-shell actions label");
  const liveStart = banner.indexOf('<div className="shell-result-summary"');
  const liveEnd = banner.indexOf('className="shell-result-actions"', liveStart);
  assert.ok(liveStart > 0 && liveEnd > liveStart);
  const liveRegion = banner.slice(liveStart, liveEnd);
  assert.equal((liveRegion.match(/role=/g) ?? []).length, 1);
  for (const forbidden of ["<button", "<details", "<summary", "<pre", 'role="alert"']) {
    assert.equal(liveRegion.includes(forbidden), false, `live region must not contain ${forbidden}`);
  }
});

test("Round 4 nits: Reset filters, Setup cards, terminology, Repair copy, banner title and Sync empty state", async () => {
  const css = await styles();
  const app = await readNormalized(ui("App.tsx"));
  const resetRule = ruleBody(css, ".alias-toolbar-filters > .alias-reset-filters {");
  assert.match(resetRule, /white-space:\s*nowrap;/);
  assert.match(resetRule, /flex:\s*0 0 auto;/);
  assert.ok(app.includes('className="btn-ghost btn-sm alias-reset-filters"'));
  assert.deepEqual(clearAliasFilters(), { query: "", fuzzy: false, tags: [] });
  assert.ok(app.includes("setFuzzy(cleared.fuzzy);"), "Reset also clears the Fuzzy match modifier");

  // N-21: Not-detected appears once in the Setup card; detected paths show ~/.
  assert.equal(displayHomePath("/home/alice/.bashrc"), "~/.bashrc");
  assert.equal(displayHomePath("/Users/alice/.zshrc"), "~/.zshrc");
  assert.equal(displayHomePath("/home/alice"), "~");
  assert.equal(displayHomePath("C:\\Users\\Alice\\Documents\\PowerShell\\profile.ps1"), "~\\Documents\\PowerShell\\profile.ps1");
  assert.equal(displayHomePath("C:\\Users\\Alice\\Documents\\PowerShell\\profile.ps1", "powershell7"), "~\\Documents\\PowerShell\\profile.ps1");
  // M-19: POSIX shells format home paths with `/`, never `~\.bashrc`.
  assert.equal(displayHomePath("C:\\Users\\Alice\\Documents\\PowerShell\\profile.ps1", "bash"), "~/Documents/PowerShell/profile.ps1");
  assert.equal(displayHomePath("c:\\users\\alice\\.bashrc"), "~/.bashrc");
  assert.equal(displayHomePath("c:\\users\\alice\\.bashrc", "bash"), "~/.bashrc");
  assert.equal(displayHomePath("c:/users/Alice/.zshrc", "zsh"), "~/.zshrc");
  assert.equal(displayHomePath("C:/Users/Alice/.bashrc", "bash"), "~/.bashrc");
  assert.equal(displayHomePath("C:/Users/Alice/Documents/PowerShell/profile.ps1", "powershell7"), "~\\Documents\\PowerShell\\profile.ps1");
  assert.equal(displayHomePath("/HOME/Alice/.bashrc"), "~/.bashrc");
  assert.equal(displayHomePath("/USERS/alice/.zshrc"), "~/.zshrc");
  assert.equal(displayHomePath("/opt/custom/profile"), "/opt/custom/profile");
  assert.equal(displayHomePath(""), "");
  const wizard = await source("ShellSetupWizard");
  const chooseStart = wizard.indexOf('step === "choose" && (');
  const chooseEnd = wizard.indexOf('step === "preview" && (', chooseStart);
  const choose = wizard.slice(chooseStart, chooseEnd);
  assert.ok(chooseStart > 0 && chooseEnd > chooseStart);
  assert.ok(choose.includes("(detected || status.wsl) && ("));
  assert.ok(choose.includes('displayHomePath(status.loader_target ?? status.executable ?? "—", status.shell)'));
  const targetLine = choose.slice(choose.indexOf("</Badge>"));
  assert.equal(targetLine.includes("shellSetup.notDetectedBadge"), false,
    "the not-detected badge is not repeated as a second line");
  const preview = wizard.slice(chooseEnd, wizard.indexOf('step === "result" && (', chooseEnd));
  assert.ok(preview.includes('displayHomePath(plan.previewTarget, plan.shell)'));

  // R-2/D-25: Chinese General terminology is unified between nav and card.
  assert.equal(t("zh", "settings.navGeneral"), "通用");
  assert.equal(t("zh", "settings.sectionGeneral"), "通用");
  assert.equal(t("en", "settings.navGeneral"), "General");
  assert.equal(t("en", "settings.sectionGeneral"), "General");

  // R4-04: Repair dialog no longer repeats "profile is not rewritten".
  const backupNoneZh = t("zh", "shellSetup.loaderAction.backupNone");
  const backupNoneEn = t("en", "shellSetup.loaderAction.backupNone");
  assert.equal(backupNoneZh.includes("不会重写"), false);
  assert.equal(/not be rewritten/i.test(backupNoneEn), false);
  assert.match(t("zh", "shellSetup.loaderAction.change.none"), /不会重写配置文件/);
  assert.equal(t("zh", "shellSetup.loaderAction.backupNone"), "无需备份配置文件。");
  assert.equal(t("en", "shellSetup.loaderAction.backupNone"), "No profile backup needed.");

  // R4-07: aggregated banner title and body no longer repeat "needs attention".
  const manyEn = t("en", "shellSetup.invalidBodyMany", { shells: "Bash, Zsh" });
  const manyZh = t("zh", "shellSetup.invalidBodyMany", { shells: "Bash、Zsh" });
  assert.equal(/need attention/i.test(manyEn), false);
  assert.equal(manyZh.includes("需要处理"), false);
  assert.equal(manyEn, "Bash, Zsh integration is invalid or missing.");
  assert.equal(manyZh, "Bash、Zsh 的 Shell 集成无效或缺失。");

  // R-5: Sync empty-state cards no longer repeat their titles on the buttons.
  const generated = await source("GeneratedFilePanel");
  assert.notEqual(t("en", "sync.generatedCard").toLowerCase(), t("en", "generated.showFile").toLowerCase());
  assert.notEqual(t("en", "sync.reloadCard").toLowerCase(), t("en", "generated.showReload").toLowerCase());
  assert.notEqual(t("zh", "sync.generatedCard"), t("zh", "generated.showFile"));
  assert.notEqual(t("zh", "sync.reloadCard"), t("zh", "generated.showReload"));
  assert.notEqual(t("en", "sync.reloadCard").toLowerCase(), t("en", "generated.reloadEmptyTitle").toLowerCase());
  assert.notEqual(t("zh", "sync.reloadCard"), t("zh", "generated.reloadEmptyTitle"));
  assert.ok(t("en", "generated.previewEmpty").length > 0 && t("en", "generated.previewEmpty").length < 80);
  assert.equal(translationKeys().includes("generated.hint" as never), false,
    "the long unused generated.hint paragraph is removed");
  assert.ok(generated.includes('description={t("generated.previewEmpty")}'));
  assert.ok(generated.includes('title={t("generated.reloadEmptyTitle")}'));
  assert.ok(generated.includes('{t("generated.reloadCardHint")}'));
  assert.ok(generated.includes('t("generated.showFile")'));
  assert.ok(generated.includes('t("generated.showReload")'));
});

test("M-20/M-22: compact two-column shell pickers and OS-unavailable label", async () => {
  const css = await styles();
  assert.match(ruleBody(css, ".shell-choice-chips {"), /display:\s*grid;/);
  assert.match(ruleBody(css, ".shell-choice-chips {"), /grid-template-columns:\s*repeat\(2, minmax\(0, 1fr\)\);/);
  assert.match(ruleBody(css, ".shell-setup-wizard .shell-list {"), /grid-template-columns:\s*repeat\(2, minmax\(0, 1fr\)\);/);
  assert.match(ruleBody(css, ".alias-wizard-body {"), /gap:\s*var\(--space-4\);/);
  assert.match(ruleBody(css, ".alias-wizard-body .form-section {"), /gap:\s*var\(--space-2-5\);/);
  const settings = await source("ShellSettingsPanel");
  const setup = await source("ShellSetupWizard");
  assert.ok(settings.includes('status.loader_status === "unavailable"') && settings.includes("shellSetup.notAvailableOnOs"));
  assert.ok(setup.includes('status.loader_status === "unavailable"') && setup.includes("shellSetup.notAvailableOnOs"));
  assert.equal(t("en", "shellSetup.notAvailableOnOs"), "Not available on this OS");
  assert.equal(t("zh", "shellSetup.notAvailableOnOs"), "此操作系统不可用");
});

test("M-18: Settings save bar is an in-flow footer under the scrolling sections", async () => {
  const settings = await source("SettingsPanel");
  assert.ok(settings.includes('className="settings-sections"'));
  assert.ok(
    settings.indexOf('className="settings-sections"') < settings.indexOf('className="settings-save-bar"'),
    "sections scroll above the save bar row",
  );
  const css = await styles();
  assert.match(ruleBody(css, ".settings-content {"), /flex:\s*1 1 auto;/);
  assert.match(ruleBody(css, ".settings-sections {"), /overflow-y:\s*auto;/);
  assert.match(ruleBody(css, ".settings-save-bar {"), /position:\s*static;/);
  assert.equal(ruleBody(css, ".settings-save-bar {").includes("sticky"), false);
  // Review fix: flex page with auto inline margins must not shrink-to-fit;
  // the nav column must not stretch to the full row height; no duplicate
  // narrow-nav rule.
  assert.match(ruleBody(css, ".page-area > [data-page=\"settings\"]:not([hidden]) {"), /width:\s*100%;/);
  assert.match(ruleBody(css, ".settings-nav {"), /align-self:\s*start;/);
  assert.equal((css.match(/\.settings-nav \{ position: static/g) ?? []).length, 1,
    "only one narrow-layout settings-nav override should exist");
});
