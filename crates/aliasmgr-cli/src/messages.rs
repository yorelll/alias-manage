//! Common CLI user messages, rendered in the detected language mode.
//!
//! The translation table lives in [`crate::cli_i18n`]; this module keeps the
//! call sites readable.

use crate::cli_i18n::{self, Msg};

pub fn reload_required() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::ReloadRequired)
}

pub fn non_interactive() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::NonInteractive)
}

pub fn alias_added() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::AliasAdded)
}

pub fn alias_removed() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::AliasRemoved)
}

pub fn alias_enabled() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::AliasEnabled)
}

pub fn alias_disabled() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::AliasDisabled)
}

pub fn alias_updated() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::AliasUpdated)
}

pub fn alias_renamed() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::AliasRenamed)
}

pub fn uninstall_completed() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::UninstallCompleted)
}

pub fn doctor_no_changes() -> &'static str {
    cli_i18n::msg(cli_i18n::current_language(), Msg::DoctorNoChanges)
}
