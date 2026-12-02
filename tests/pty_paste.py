"""Linux PTY driver for terminal_paste.rs. Uses only the Python standard library."""

import fcntl
import os
import pty
import signal
import struct
import sys
import termios
import time


def expect(fd, marker):
    received = bytearray()
    while marker not in received:
        received.extend(os.read(fd, 4096))


def paste(text):
    return b"\x1b[200~" + text.encode() + b"\x1b[201~"


def timeout(*_):
    raise TimeoutError("Timed out driving Snepit during terminal paste regression")


def run(binary, vault, body, notes):
    pid, fd = pty.fork()
    if pid == 0:
        fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 100, 0, 0))
        os.execl(binary, binary, "--vault", vault)

    signal.signal(signal.SIGALRM, timeout)
    signal.alarm(20)
    try:
        expect(fd, b"Vault passphrase:")
        # Wait until rpassword has disabled echo, not just printed its prompt.
        while termios.tcgetattr(fd)[3] & termios.ECHO:
            time.sleep(0.005)
        os.write(fd, b"PTY fixture only\n")
        expect(fd, b"\x1b[?2004h")  # terminal has been asked for bracketed paste
        os.write(fd, b"aiExample\t\t" + paste(body) + b"\t" + paste(notes) + b"\x13q")
        expect(fd, b"\x1b[?2004l")  # drain redraws through normal terminal teardown
        _, status = os.waitpid(pid, 0)
    except BaseException:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        raise
    finally:
        signal.alarm(0)
        os.close(fd)
    if status:
        raise RuntimeError(f"Snepit exited with status {status}")


if __name__ == "__main__":
    run(*sys.argv[1:])
