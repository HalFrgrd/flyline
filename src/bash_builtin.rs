use libc::{c_char, c_int};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(feature = "pre_bash_4_4")]
use ctor::ctor;

use crate::shell::bash::{funcs as bash_funcs, symbols as bash_symbols};
use crate::{LongLived, SigchldGuard, app, cli, logging, settings};

// Global state for our custom input stream
static FLYLINE_INSTANCE_PTR: Mutex<Option<Box<Flyline>>> = Mutex::new(None);

/// PID of the shell that owns [`FLYLINE_INSTANCE_PTR`], or 0 when unloaded.
///
/// The getter below runs for the whole interactive session and therefore holds
/// [`FLYLINE_INSTANCE_PTR`] for that entire time. Bash forks for subshells,
/// command substitution and completion functions, and a forked child inherits
/// both the stream getter and the locked mutex. If a child then reads from the
/// inherited stream (bash does this while parsing a completion function whose
/// matches need quoting, e.g. filenames containing a backtick), it blocks on a
/// mutex whose owner does not exist in that process and the prompt hangs on
/// "Loading completions…" forever. Only the owning process may drive the
/// editor; children get EOF instead.
static FLYLINE_OWNER_PID: AtomicI32 = AtomicI32::new(0);

fn claim_owner_pid() {
    FLYLINE_OWNER_PID.store(std::process::id() as i32, Ordering::SeqCst);
}

/// Release the editor on unload. Bash 3.2 has no unload hook, so this is only
/// reachable with the modern builtin interface.
#[cfg(not(feature = "pre_bash_4_4"))]
fn release_owner_pid() {
    FLYLINE_OWNER_PID.store(0, Ordering::SeqCst);
}

/// True when the calling process is the shell that loaded flyline.
///
/// Forked children must not enter the editor: they would either deadlock on the
/// inherited [`FLYLINE_INSTANCE_PTR`] lock or start a nested editor.
fn owns_instance() -> bool {
    let owner = FLYLINE_OWNER_PID.load(Ordering::SeqCst);
    owner != 0 && owner == std::process::id() as i32
}

fn catch_unwind_safe<T>(f: impl FnOnce() -> T) -> Result<T, ()> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| ())
}

fn report_stderr_no_panic(message: &str) {
    let _ = catch_unwind_safe(|| {
        eprintln!("{message}");
    });
}

fn report_error_no_panic(message: &str) {
    let _ = catch_unwind_safe(|| {
        log::error!("{message}");
    });
}

// C-compatible getter function that bash will call
extern "C" fn flyline_get_char() -> c_int {
    // A forked child inherits this getter together with a possibly-locked
    // FLYLINE_INSTANCE_PTR, so it must never touch the editor. See FLYLINE_OWNER_PID.
    if !owns_instance() {
        return bash_symbols::EOF;
    }
    if let Some(boxed) = FLYLINE_INSTANCE_PTR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        match catch_unwind_safe(|| boxed.get()) {
            Ok(c) => c,
            Err(_) => {
                // writing to stderr can panic if master pty side has been closed.
                report_stderr_no_panic(
                    "flyline: app panicked; recovering with EOF. Please create an issue with the steps to reproduce at https://github.com/HalFrgrd/flyline/issues.",
                );
                report_error_no_panic("app panicked; recovering with EOF");

                std::thread::sleep(std::time::Duration::from_millis(1000));
                bash_symbols::EOF
            }
        }
    } else {
        report_stderr_no_panic("flyline_get_char: FLYLINE_INSTANCE_PTR is None");
        bash_symbols::EOF
    }
}

// C-compatible ungetter function that bash will call
extern "C" fn flyline_unget_char(c: c_int) -> c_int {
    // Same fork reasoning as flyline_get_char: only the owning shell may reach
    // the editor's buffer.
    if !owns_instance() {
        return c;
    }
    if let Some(boxed) = FLYLINE_INSTANCE_PTR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        return match catch_unwind_safe(|| boxed.unget(c)) {
            Ok(unget_char) => unget_char,
            Err(_) => {
                report_stderr_no_panic("flyline: unget handler panicked; ignoring.");
                report_error_no_panic("flyline_unget_char panicked; returning original character");
                c
            }
        };
    }
    report_stderr_no_panic("flyline_unget_char: FLYLINE_INSTANCE_PTR is None");
    c
}

extern "C" fn flyline_call_command(words: *const bash_symbols::WordList) -> c_int {
    let result = catch_unwind_safe(|| cli::call(words));
    match result {
        Ok(code) => code,
        Err(_) => {
            report_stderr_no_panic("flyline: command handler panicked; ignoring.");
            report_error_no_panic("flyline_call_command panicked; returning failure");
            bash_symbols::BuiltinExitCode::Usage as c_int
        }
    }
}

#[derive(Debug)]
pub(crate) struct Flyline {
    content: Vec<u8>,
    position: usize,
    pub(crate) long_lived: LongLived,
}

impl Flyline {
    fn new() -> Self {
        Self {
            content: vec![],
            position: 0,
            long_lived: LongLived::default(),
        }
    }

    fn get(&mut self) -> c_int {
        // This is meant to mimic yy_readline_get.
        if self.content.is_empty() || self.position >= self.content.len() {
            log::info!("---------------------- Starting app ------------------------");

            let settings = crate::settings();

            if settings.history_backend == crate::settings::HistoryBackend::Flyline {
                self.long_lived
                    .history_manager
                    .set_jsonl_history_path(settings.history_jsonl_path.clone());
                let exit_status = unsafe { bash_symbols::last_command_exit_value };
                let pipestatus = bash_funcs::get_pipestatus();
                self.long_lived
                    .history_manager
                    .record_last_command_end(exit_status, pipestatus);
            }

            unsafe {
                if bash_symbols::job_control != 0 {
                    bash_symbols::give_terminal_to(bash_symbols::shell_pgrp, 0);
                }
            }

            // In yy_readline_get, Bash has some SIGINT handling.
            // But we put the terminal in raw mode so we're unlikely to receive SIGINTs.
            // So I don't bother with this logic.

            // I haven't bothered replicating this line either:
            //   sh_unset_nodelay_mode (fileno (rl_instream));	/* just in case */
            // Reset SIGCHLD to SIG_DFL so child process spawning works without ECHILD;
            // SigchldGuard restores Bash's original handler upon drop.
            let _sigchld_guard = SigchldGuard::new();

            let result = app::get_command(&mut self.long_lived);

            settings.last_app_closed_at = Some(std::time::Instant::now());

            // unsafe {
            //     // This doesn't seem to be strictly necessary but yy_readline_get does it here.
            //     // I think something upstream will handle it if we don't run this here.
            //     let sig = bash_symbols::terminating_signal;
            //     if sig != 0 {
            //         log::info!(
            //             "Terminating signal {} received, exiting immediately",
            //             app::signal_to_str(sig)
            //         );
            //         bash_symbols::termsig_handler(sig);
            //     }
            // }

            self.content = match result {
                app::ExitState::WithCommand(cmd) => {
                    if settings.history_backend == crate::settings::HistoryBackend::Flyline {
                        let should_add_to_history = bash_funcs::check_add_history(&cmd);
                        if should_add_to_history {
                            let cmd_id = self
                                .long_lived
                                .history_manager
                                .push_entry_and_jsonl_append(cmd.clone());
                            if !cmd.trim().is_empty() {
                                self.long_lived
                                    .history_manager
                                    .set_last_submitted_command(cmd_id, std::time::Instant::now());
                            }
                        }
                    }
                    if settings.tutorial_step.is_active() && cmd.trim().is_empty() {
                        settings.tutorial_step.next();
                        log::info!("Tutorial step advanced to {:?}", settings.tutorial_step);
                        if !settings.tutorial_step.is_active() {
                            settings.run_tutorial = false;
                        }
                    }

                    cmd.into_bytes()
                }
                app::ExitState::Eof => {
                    log::info!("App signaled EOF");
                    return bash_symbols::EOF;
                }
                app::ExitState::WithoutCommand => vec![],
            };
            log::info!("---------------------- App finished ------------------------");
            self.content.push(b'\n');
            self.position = 0;
        }

        if let Some(byte) = self.content.get(self.position) {
            self.position += 1;
            *byte as c_int
        } else {
            log::info!("End of input stream reached, returning EOF");
            bash_symbols::EOF
        }
    }

    fn unget(&mut self, _c: c_int) -> c_int {
        if self.position > 0 {
            self.position -= 1;
            self.content[self.position] as c_int
        } else {
            _c
        }
    }
}

struct SyncPtrs([*const c_char; 4]);
unsafe impl Sync for SyncPtrs {}

static FLYLINE_LONG_DOC: SyncPtrs = SyncPtrs([
    c"Advanced command line editing for Bash.\n".as_ptr(),
    c"Refer to `flyline --help` for more help.\n".as_ptr(),
    std::ptr::null(),
    std::ptr::null(),
]);

/* Exported builtin struct */
#[unsafe(no_mangle)]
pub static mut flyline_struct: bash_symbols::BashBuiltin = bash_symbols::BashBuiltin {
    name: c"flyline".as_ptr(),
    function: Some(flyline_call_command),
    flags: bash_symbols::BUILTIN_ENABLED,
    long_doc: FLYLINE_LONG_DOC.0.as_ptr(),
    short_doc: c"flyline [option] ... [subcommand]".as_ptr(),
    handle: std::ptr::null(),
};

// On pre-bash-4.4 builds, register a shared-library constructor so that flyline
// is initialised as soon as the library is loaded via `enable -f`.
// On newer versions of bash `flyline_builtin_load` is called automatically by bash during enable.
#[cfg(feature = "pre_bash_4_4")]
#[ctor(unsafe)]
fn flyline_builtin_load_ctor() {
    let _ = flyline_load_common();
}

#[cfg(not(feature = "pre_bash_4_4"))]
#[unsafe(no_mangle)]
pub extern "C" fn flyline_builtin_load(_arg: *const c_char) -> c_int {
    flyline_load_common()
}

const FLYLINE_ENV_VAR_NAME: &str = "FLYLINE_VERSION";
const FLYLINE_ENV_VAR_VALUE: &str = env!("CARGO_PKG_VERSION");

fn flyline_load_common() -> c_int {
    log::info!("flyline_builtin_load called, initializing flyline");
    // Returning 0 means the load fails
    const SUCCESS: c_int = 1;
    const FAILURE: c_int = 0;

    let already_initialized = FLYLINE_INSTANCE_PTR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    if already_initialized {
        log::info!("flyline_builtin_load: already initialized, skipping");
        return SUCCESS;
    }

    logging::init().unwrap_or_else(|e| {
        eprintln!("Flyline failed to setup logging: {}", e);
    });

    // When do we want to set up flyline's input stream?
    // shell.c:main:792:set_bash_input: sets up readline if interactive && no_line_editing

    // unsafe {
    //     log::trace!(
    //         "interactive: {}, interactive_shell: {}, no_line_editing: {}",
    //         bash_symbols::interactive,
    //         bash_symbols::interactive_shell,
    //         bash_symbols::no_line_editing
    //     );
    // }

    unsafe {
        if bash_symbols::interactive_shell == 0 || bash_symbols::no_line_editing != 0 {
            log::warn!("Not an interactive shell, flyline will not be loaded");
            log::info!(
                "To avoid loading flyline in non-interactive shells, add the following to your .bashrc before the flyline enable line:\nif [[ $- != *i* ]]; then return; fi"
            );
            logging::print_logs_stderr();
            return FAILURE;
        }
    }

    // This is how we ensure that our custom input stream is used by bash instead of readline.
    // This code is run during `run_startup_files` so we can't modify bash_input directly.
    // `bash_input` is being used to read the rc files at this point. set_bash_input() has yet to be called.
    // `stream_list` contains only a sentinel input stream at this point.
    // Normally when it is popped off the list after rc files are read, readline stdin is added since
    // `with_input_from_stdin` sees that the current bash_input is of type st_stdin.
    // So we modify the sentinel node before that happens so that in set_bash_input,
    // with_input_from_stdin will see that the current bash_input is fit for purpose and not add readline stdin.

    let setup_bash_input = |bash_input: *mut bash_symbols::BashInput| {
        let old_name = unsafe { (*bash_input).name };
        // Bash expects name to be heap allocated so it can free it later
        let name = c"flyline";
        let name_ptr = unsafe { bash_symbols::locked_xmalloc_cstr(name) };
        unsafe {
            (*bash_input).stream_type = bash_symbols::StreamType::Stdin;
            (*bash_input).name = name_ptr;
            (*bash_input).getter = Some(flyline_get_char);
            (*bash_input).ungetter = Some(flyline_unget_char);
            if !old_name.is_null() {
                bash_symbols::locked_xfree(old_name as *mut libc::c_void);
            }
        }

        // Store the Arc globally so C callbacks can access it
        settings::reset_settings();
        *FLYLINE_INSTANCE_PTR
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Box::new(Flyline::new()));
        // Claim the editor for this shell before bash can fork anything that
        // would run the inherited stream getter.
        claim_owner_pid();

        bash_funcs::export_env_var(FLYLINE_ENV_VAR_NAME, FLYLINE_ENV_VAR_VALUE).unwrap_or_else(
            |e| {
                log::error!(
                    "Failed to export environment variable '{}': {}",
                    FLYLINE_ENV_VAR_NAME,
                    e
                );
            },
        );

        let load_dir_var = "FLYLINE_LOAD_DIR";
        let is_load_dir_set = bash_funcs::get_envvar_value(load_dir_var).is_some();

        if !is_load_dir_set && let Some(path) = get_library_directory() {
            let path_str = if let Ok(abs_path) = std::fs::canonicalize(&path) {
                abs_path.to_string_lossy().into_owned()
            } else {
                path.to_string_lossy().into_owned()
            };
            if let Err(e) = bash_funcs::export_env_var(load_dir_var, &path_str) {
                log::error!(
                    "Failed to export environment variable '{}': {}",
                    load_dir_var,
                    e
                );
            } else {
                log::info!("Exported {} to '{}'", load_dir_var, path_str);
            }
        }
    };

    unsafe {
        if !bash_symbols::bash_input.name.is_null() {
            let current_input_name =
                std::ffi::CStr::from_ptr(bash_symbols::bash_input.name).to_string_lossy();

            if current_input_name.starts_with("readline") {
                log::trace!("current bash input is readline, replacing it with flyline input");
                setup_bash_input(&raw mut bash_symbols::bash_input);
                log::set_max_level(log::LevelFilter::Info);
                return SUCCESS;
            } else if current_input_name.starts_with("flyline") {
                log::trace!("current bash input is already flyline, overriding callbacks");
                setup_bash_input(&raw mut bash_symbols::bash_input);
                log::set_max_level(log::LevelFilter::Info);
                return SUCCESS;
            } else {
                log::trace!("current bash input is {}", current_input_name);
            }
        }

        if !bash_symbols::stream_list.is_null() {
            // iterate through the list
            // if we find a stream of type StStdin or StNone that is already flyline, override callbacks
            // if we find a stream of type StStdin or StNone that is not flyline, replace it with flyline
            let mut current = bash_symbols::stream_list;
            let mut idx = 0;
            while !current.is_null() {
                let stream = &*current;
                let name = if stream.bash_input.name.is_null() {
                    "?".to_string()
                } else {
                    std::ffi::CStr::from_ptr(stream.bash_input.name)
                        .to_string_lossy()
                        .into_owned()
                };
                log::trace!(
                    "stream_list[{}]: name: {}, type: {:?}",
                    idx,
                    name,
                    stream.bash_input.stream_type
                );
                if stream.bash_input.stream_type == bash_symbols::StreamType::Stdin
                    || stream.bash_input.stream_type == bash_symbols::StreamType::None
                {
                    if name.starts_with("flyline") {
                        log::trace!(
                            "Found existing flyline input stream in stream_list, overriding callbacks"
                        );
                        setup_bash_input(&raw mut (*current).bash_input);
                        log::set_max_level(log::LevelFilter::Info);
                        return SUCCESS;
                    }
                    // Replace it with flyline
                    log::trace!(
                        "Found stream_list entry with type {:?}, setting flyline input stream on this node",
                        stream.bash_input.stream_type
                    );
                    setup_bash_input(&raw mut (*current).bash_input);
                    log::set_max_level(log::LevelFilter::Info);
                    return SUCCESS;
                }

                current = stream.next;
                idx += 1;
            }
            log::error!("Could not setup flyline");
            logging::print_logs_stderr();
            return FAILURE;
        }
    }

    log::set_max_level(log::LevelFilter::Info);
    SUCCESS
}

#[cfg(not(feature = "pre_bash_4_4"))]
unsafe fn is_flyline_input(input: *const bash_symbols::BashInput) -> bool {
    let name = unsafe { (*input).name };
    if name.is_null() {
        return false;
    }
    unsafe {
        std::ffi::CStr::from_ptr(name)
            .to_string_lossy()
            .starts_with("flyline")
    }
}

/// Ask Bash's `with_input_from_stdin()` to build a fresh readline `BashInput`
/// without disturbing the currently active `bash_input` or `stream_list`.
#[cfg(not(feature = "pre_bash_4_4"))]
unsafe fn build_readline_bash_input() -> bash_symbols::BashInput {
    unsafe {
        let saved_bash_input = std::ptr::read(&raw const bash_symbols::bash_input);
        let saved_stream_list = bash_symbols::stream_list;

        // Temporarily clear both globals so `with_input_from_stdin()` neither
        // frees `saved_bash_input.name` nor bails early when an existing
        // `st_stdin` entry is present in `stream_list`.
        std::ptr::write_bytes(&raw mut bash_symbols::bash_input, 0, 1);
        bash_symbols::stream_list = std::ptr::null_mut();

        bash_symbols::with_input_from_stdin();
        let fresh = std::ptr::read(&raw const bash_symbols::bash_input);

        std::ptr::write(&raw mut bash_symbols::bash_input, saved_bash_input);
        bash_symbols::stream_list = saved_stream_list;

        fresh
    }
}

/// Replace `target` in place with a fresh readline `BashInput`, freeing the
/// previous heap-allocated `name` if present.
#[cfg(not(feature = "pre_bash_4_4"))]
unsafe fn replace_with_readline(target: *mut bash_symbols::BashInput) {
    unsafe {
        let fresh = build_readline_bash_input();
        let old_name = (*target).name;
        std::ptr::write(target, fresh);
        if !old_name.is_null() {
            bash_symbols::locked_xfree(old_name as *mut libc::c_void);
        }
    }
}

// Its easier to just not unload on older bash versions
// Maybe I could use a fini_array function to unload, but I doubt its worth the effort.
#[cfg(not(feature = "pre_bash_4_4"))]
#[unsafe(no_mangle)]
pub extern "C" fn flyline_builtin_unload() {
    log::info!("flyline_builtin_unload called, unloading flyline");

    // A forked child must not take a lock its parent may still hold.
    if !owns_instance() {
        log::warn!("flyline_builtin_unload called from a forked child; ignoring");
        return;
    }

    bash_funcs::unset_env_var(FLYLINE_ENV_VAR_NAME).unwrap_or_else(|e| {
        log::error!(
            "Failed to unset environment variable '{}': {}",
            FLYLINE_ENV_VAR_NAME,
            e
        );
    });

    let had_instance = FLYLINE_INSTANCE_PTR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .is_some();

    if !had_instance {
        return;
    }

    // Never call `pop_stream()` here: when `enable -d flyline` runs inside a
    // startup file, `source`, `eval`, or `PROMPT_COMMAND`, `bash_input` holds
    // `parse_and_execute`'s active string stream and popping it corrupts that
    // stream (SIGSEGV). Instead, replace every flyline `BashInput` in place
    // (whether active in `bash_input` or saved inside `stream_list`).
    unsafe {
        let _guard = bash_symbols::BASH_LOCK.lock();

        if is_flyline_input(&raw const bash_symbols::bash_input) {
            log::trace!("Active bash_input is flyline; restoring readline in place");
            replace_with_readline(&raw mut bash_symbols::bash_input);
        }

        let mut current = bash_symbols::stream_list;
        let mut idx = 0;
        while !current.is_null() {
            if is_flyline_input(&raw const (*current).bash_input) {
                log::trace!(
                    "Found flyline input at stream_list[{}]; restoring readline in place",
                    idx
                );
                replace_with_readline(&raw mut (*current).bash_input);
            }
            current = (*current).next;
            idx += 1;
        }
    }

    release_owner_pid();
}

#[repr(C)]
struct Dl_info {
    dli_fname: *const libc::c_char,
    dli_fbase: *mut libc::c_void,
    dli_sname: *const libc::c_char,
    dli_saddr: *mut libc::c_void,
}

unsafe extern "C" {
    fn dladdr(addr: *const libc::c_void, info: *mut Dl_info) -> libc::c_int;
}

fn get_library_directory() -> Option<std::path::PathBuf> {
    unsafe {
        let mut info = std::mem::zeroed::<Dl_info>();
        let addr = flyline_load_common as *const libc::c_void;
        if dladdr(addr, &mut info) != 0 && !info.dli_fname.is_null() {
            let path_str = std::ffi::CStr::from_ptr(info.dli_fname).to_string_lossy();
            let path = std::path::Path::new(path_str.as_ref());
            if let Some(parent) = path.parent() {
                return Some(parent.to_path_buf());
            }
        }
    }
    None
}
