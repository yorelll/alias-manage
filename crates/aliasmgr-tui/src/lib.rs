//! Interactive terminal front end for Alias Manager.
//!
//! The TUI is a thin presentation layer: aliases, validation, sync, doctor,
//! loaders, and the one SQLite database all come from `aliasmgr-core`, exactly
//! like the CLI and GUI. The generated shell files and the current shell
//! session are never modified behind the user's back.

mod app;
mod data;
mod i18n;
mod import_export;
mod input;
mod keybar;
mod model;
mod settings;
mod shell_setup_ui;
mod terminal;
mod text;
mod theme;
mod ui;
mod uninstall_ui;

pub use app::App;
pub use shell_setup_ui::run_shell_setup;
pub use theme::Theme;

use aliasmgr_core::{config::AppPaths, error::AliasError};
use std::{io::IsTerminal, path::PathBuf};

/// Runs the interactive UI against one config root.
///
/// Returns an error before touching the terminal when stdin/stdout are not
/// interactive, so `aliasmgr tui` in a pipeline or CI job fails clearly instead
/// of hanging. The alternate screen and raw mode are restored on every exit
/// path, including a panic.
pub fn run(config_dir: Option<PathBuf>) -> Result<(), AliasError> {
    let root = AppPaths::discover(config_dir.as_deref()).root;
    // Read the shared language permissively before the TTY check so a non-TTY
    // rejection is localized in the same mode as the CLI/config.
    let language = i18n::language_for_root(&root);
    terminal::check_interactive(
        language,
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
    )?;
    let mut app = App::new(root)?;
    app.start_shell_startup();
    terminal::install_panic_hook();
    let mut session = match terminal::TerminalSession::enter() {
        Ok(session) => session,
        Err(error) => {
            terminal::restore_panic_hook();
            return Err(AliasError::Io(error));
        }
    };
    let result = event_loop(session.terminal_mut(), &mut app);
    drop(session);
    terminal::restore_panic_hook();
    result
}

fn event_loop(
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>,
    app: &mut App,
) -> Result<(), AliasError> {
    use crossterm::event::{self, Event};
    use std::time::Duration;

    loop {
        if app.dirty {
            terminal.draw(|frame| ui::render(frame, app))?;
            app.dirty = false;
        }
        if app.should_quit {
            break;
        }
        // 250 ms keeps background jobs and external-change polling responsive
        // without a busy loop; no event means no redraw.
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) => app.handle_key(key),
                Event::Paste(text) => app.handle_paste(text),
                Event::Resize(_, _) => app.on_resize(),
                _ => {}
            }
        }
        app.poll_jobs();
        app.poll_shell_scan();
        app.poll_external_changes();
    }
    Ok(())
}

/// Shared isolation for tests that plan or apply uninstall, because
/// `integration::loader_candidates` always appends the platform-default
/// HOME/USERPROFILE profile candidates. Tests must never rewrite the
/// developer's real shell profiles, so every such test takes the shared lock
/// and redirects both HOME and USERPROFILE to a private temp directory.
#[cfg(test)]
pub(crate) mod test_support {
    use std::{
        ffi::OsString,
        fs,
        path::PathBuf,
        sync::{Mutex, MutexGuard},
    };

    pub(crate) static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Marks a fake shell executable runnable on Unix (detection checks the
    /// execute bits there; Windows only checks file presence).
    pub(crate) fn mark_executable(path: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(not(unix))]
        {
            let _ = path;
        }
    }

    pub(crate) struct HomeGuard {
        root: PathBuf,
        userprofile: Option<OsString>,
        home: Option<OsString>,
        _lock: MutexGuard<'static, ()>,
    }

    impl HomeGuard {
        pub(crate) fn new(label: &str) -> Self {
            let lock = ENV_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let root = std::env::temp_dir().join(format!(
                "aliasmgr-tui-test-home-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_nanos())
                    .unwrap_or_default()
            ));
            fs::create_dir_all(&root).unwrap();
            let userprofile = std::env::var_os("USERPROFILE");
            let home = std::env::var_os("HOME");
            std::env::set_var("USERPROFILE", &root);
            std::env::set_var("HOME", &root);
            Self {
                root,
                userprofile,
                home,
                _lock: lock,
            }
        }
    }

    impl Drop for HomeGuard {
        fn drop(&mut self) {
            match self.userprofile.take() {
                Some(value) => std::env::set_var("USERPROFILE", value),
                None => std::env::remove_var("USERPROFILE"),
            }
            match self.home.take() {
                Some(value) => std::env::set_var("HOME", value),
                None => std::env::remove_var("HOME"),
            }
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}
