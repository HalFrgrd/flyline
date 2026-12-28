use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::io::FromRawFd;

/// Runs `func` with stdout redirected into an unlinked temporary file and
/// returns its result together with everything it wrote to stdout.
///
/// A temporary file is used instead of a pipe: a pipe only buffers a bounded
/// amount of data, so writing more than that into it while nothing is draining
/// it would block forever (for example when printing the attributes of a shell
/// variable that holds a large value).
pub(crate) fn with_redirected_stdout<F, R>(func: F) -> (R, String)
where
    F: FnOnce() -> R,
{
    // Create an anonymous temporary file to capture stdout
    let mut template = std::env::temp_dir()
        .join("flyline-stdout-XXXXXX")
        .into_os_string()
        .into_vec();
    template.push(0);
    let capture_fd = unsafe { libc::mkstemp(template.as_mut_ptr() as *mut libc::c_char) };
    if capture_fd < 0 {
        return (func(), String::new());
    }
    unsafe {
        libc::unlink(template.as_ptr() as *const libc::c_char);
        libc::fcntl(capture_fd, libc::F_SETFD, libc::FD_CLOEXEC);
    }

    // Save original stdout
    let original_stdout = unsafe { libc::dup(libc::STDOUT_FILENO) };
    if original_stdout < 0 {
        unsafe { libc::close(capture_fd) };
        return (func(), String::new());
    }

    // Flush any previously buffered stdio output before redirecting, then
    // redirect stdout to the temporary file
    unsafe {
        libc::fflush(std::ptr::null_mut());
        libc::dup2(capture_fd, libc::STDOUT_FILENO);
    };

    // Call the provided function
    let result = func();

    // Flush stdout to ensure all data is written to the file
    unsafe { libc::fflush(std::ptr::null_mut()) };

    // Restore original stdout
    unsafe {
        libc::dup2(original_stdout, libc::STDOUT_FILENO);
        libc::close(original_stdout);
    };

    // Read what was written, from the start of the file
    let mut bytes = Vec::new();
    unsafe {
        libc::lseek(capture_fd, 0, libc::SEEK_SET);
        let mut capture_file = std::fs::File::from_raw_fd(capture_fd);
        let _ = capture_file.read_to_end(&mut bytes);
    };
    let output = String::from_utf8_lossy(&bytes).into_owned();

    (result, output)
}

#[cfg(test)]
mod tests {
    use super::with_redirected_stdout;
    use rusty_fork::rusty_fork_test;
    use std::io::Write;

    rusty_fork_test! {
        #![rusty_fork(timeout_ms = 5000)]

        #[test]
        fn captures_output_larger_than_the_pipe_buffer() {
            let payload = "x".repeat(1 << 20);
            let ((), output) = with_redirected_stdout(|| {
                let mut stdout = std::io::stdout();
                stdout.write_all(payload.as_bytes()).unwrap();
                stdout.flush().unwrap();
            });
            assert_eq!(output, payload);
        }
    }
}
