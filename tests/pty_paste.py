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
    return received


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
        modes = expect(fd, b"\x1b[?2004h")
        assert b"\x1b[?1002h" in modes and b"\x1b[?1006h" in modes
        assert b"\x1b[?1004h" in modes  # receive focus loss even if release is missed
        assert b"\x1b[?1003h" not in modes  # never subscribe to hover
        os.write(fd, b"aiExample\t\t" + paste(body) + b"\t" + paste(notes) + b"\x13v")
        # In the preview the first line begins at column 4 with two spaces then 'fn'.
        os.write(fd, b"\x1b[<0;6;4M\x1b[<32;7;4M\x1b[<0;7;4m")
        expect(fd, b"\x1b]52;c;Zm4=\x1b\\")  # OSC 52 payload decodes to 'fn'
        # Lose and regain focus with the button held. The late release must not copy.
        os.write(fd, b"\x1b[<0;6;4M\x1b[<32;7;4M\x1b[O\x1b[I\x1b[<0;7;4mqq")
        teardown = expect(fd, b"\x1b[?1049l")
        assert b"\x1b]52;" not in teardown
        assert b"\x1b[?2004l" in teardown and b"\x1b[?1004l" in teardown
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
