#!/usr/bin/env python3
"""Verify that `enable -d flyline` does not crash Bash from startup files or PROMPT_COMMAND (#1101)."""

import argparse
import errno
import fcntl
import os
from pathlib import Path
import pty
import select
import shlex
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time


DEVICE_ATTRIBUTES_QUERY = b"\x1b[>c"
DEVICE_ATTRIBUTES_RESPONSE = b"\x1b[>0;1;0c"
CURSOR_POSITION_QUERY = b"\x1b[6n"
CURSOR_POSITION_RESPONSE = b"\x1b[1;1R"


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bash", default="/bin/bash", type=Path)
    parser.add_argument("--flyline", required=True, type=Path)
    return parser.parse_args()


def bash_version_tuple(bash_path: Path) -> tuple[int, int]:
    out = subprocess.check_output(
        [str(bash_path), "-c", 'printf "%s.%s" "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}"'],
        text=True,
    )
    major, minor = out.strip().split(".")
    return int(major), int(minor)


def run_pty_case(
    name: str,
    bash_path: Path,
    flyline_path: Path,
    rc_content: str,
    extra_files: dict[str, str],
    inputs: list[str],
    expect_marker: bytes,
) -> None:
    lib_q = shlex.quote(str(flyline_path))
    with tempfile.TemporaryDirectory(prefix=f"flyline-unload-{name}-") as tmp:
        rc_path = Path(tmp) / "rc"
        rc_path.write_text(
            "PS1='READY> '\n" + rc_content.format(lib=lib_q, tmp=tmp),
            encoding="utf-8",
        )
        for rel_name, content in extra_files.items():
            (Path(tmp) / rel_name).write_text(
                content.format(lib=lib_q, tmp=tmp),
                encoding="utf-8",
            )

        child_pid, master_fd = pty.fork()
        if child_pid == 0:
            env = os.environ | {
                "COLUMNS": "80",
                "LINES": "24",
                "NO_COLOR": "1",
                "TERM": "xterm-256color",
            }
            os.execve(
                str(bash_path),
                [str(bash_path), "--noprofile", "--rcfile", str(rc_path), "-i"],
                env,
            )

        fcntl.ioctl(master_fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
        output = bytearray()
        handled_da = 0
        handled_cpr = 0

        def drain(duration: float) -> None:
            nonlocal handled_da, handled_cpr
            deadline = time.monotonic() + duration
            while time.monotonic() < deadline:
                readable, _, _ = select.select([master_fd], [], [], 0.05)
                if readable:
                    try:
                        chunk = os.read(master_fd, 65_536)
                        if not chunk:
                            break
                        output.extend(chunk)
                    except OSError as error:
                        if error.errno != errno.EIO:
                            raise
                        break

                da_count = output.count(DEVICE_ATTRIBUTES_QUERY)
                for _ in range(da_count - handled_da):
                    os.write(master_fd, DEVICE_ATTRIBUTES_RESPONSE)
                handled_da = da_count

                cpr_count = output.count(CURSOR_POSITION_QUERY)
                for _ in range(cpr_count - handled_cpr):
                    os.write(master_fd, CURSOR_POSITION_RESPONSE)
                handled_cpr = cpr_count

        try:
            drain(0.6)
            for cmd in inputs:
                try:
                    os.write(master_fd, (cmd + "\n").encode("utf-8"))
                except OSError:
                    break
                drain(0.5)

            wait_deadline = time.monotonic() + 3.0
            status = None
            while time.monotonic() < wait_deadline:
                pid, st = os.waitpid(child_pid, os.WNOHANG)
                if pid == child_pid:
                    status = st
                    break
                drain(0.05)

            if status is None:
                os.kill(child_pid, signal.SIGKILL)
                _, status = os.waitpid(child_pid, 0)
                raise AssertionError(f"{name}: timed out waiting for bash to exit\n{output!r}")
        finally:
            os.close(master_fd)

        if not os.WIFEXITED(status) or os.WEXITSTATUS(status) != 0:
            sig = os.WTERMSIG(status) if os.WIFSIGNALED(status) else None
            code = os.WEXITSTATUS(status) if os.WIFEXITED(status) else None
            raise AssertionError(
                f"{name}: bash failed (exit={code}, signal={sig})\n{output.decode('utf-8', errors='replace')[-500:]}"
            )
        if expect_marker not in output:
            raise AssertionError(
                f"{name}: missing marker {expect_marker!r} in output\n{output.decode('utf-8', errors='replace')[-500:]}"
            )


def main() -> int:
    args = parse_arguments()
    version = bash_version_tuple(args.bash)
    if version < (4, 4):
        print(f"Skipping unload test on Bash {version[0]}.{version[1]} (< 4.4 has no builtin unload hook)")
        return 0

    lib_q = shlex.quote(str(args.flyline))

    cases = [
        (
            "rcfile_load_and_unload",
            "enable -f {lib} flyline\nenable -d flyline\necho RC_DONE\n",
            {},
            ["echo AFTER_RC_UNLOAD", "exit 0"],
            b"AFTER_RC_UNLOAD",
        ),
        (
            "rcfile_nested_source_unload",
            "enable -f {lib} flyline\nsource '{tmp}/disable.sh'\necho OUTER_RC_OK\n",
            {"disable.sh": "enable -d flyline\necho INNER_OK\n"},
            ["echo AFTER_NESTED_UNLOAD", "exit 0"],
            b"AFTER_NESTED_UNLOAD",
        ),
        (
            "prompt_command_unload",
            "enable -f {lib} flyline\nPROMPT_COMMAND='enable -d flyline; unset PROMPT_COMMAND; echo PC_OK'\n",
            {},
            ["echo AFTER_PC_UNLOAD", "exit 0"],
            b"AFTER_PC_UNLOAD",
        ),
        (
            "rcfile_load_prompt_unload",
            "enable -f {lib} flyline\n",
            {},
            ["enable -d flyline", "echo AFTER_PROMPT_UNLOAD", "exit 0"],
            b"AFTER_PROMPT_UNLOAD",
        ),
        (
            "prompt_load_eval_unload_and_reload",
            "",
            {},
            [
                f"enable -f {lib_q} flyline",
                "eval 'enable -d flyline'",
                "echo AFTER_EVAL_UNLOAD",
                f"enable -f {lib_q} flyline",
                "enable -d flyline",
                "echo AFTER_RELOAD_UNLOAD",
                "exit 0",
            ],
            b"AFTER_RELOAD_UNLOAD",
        ),
    ]

    for name, rc_content, extra_files, inputs, marker in cases:
        run_pty_case(name, args.bash, args.flyline, rc_content, extra_files, inputs, marker)
        print(f"PASS: {name}")

    return 0


if __name__ == "__main__":
    sys.exit(main())
