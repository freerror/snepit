"""Answer real rpassword prompts with the PUBLIC test fixture, never a live key."""
import os
import pty
import signal
import sys
import termios
import time


def answer(fd, prompt, key):
    seen = b""
    while prompt not in seen:
        seen += os.read(fd, 1024)
    while termios.tcgetattr(fd)[3] & termios.ECHO:
        time.sleep(0.01)
    os.write(fd, key + b"\n")


def timeout(*_):
    raise TimeoutError("CLI prompt timed out")


def main():
    key = sys.argv[1].encode()
    trace = os.dup(2)
    pid, terminal = pty.fork()
    if pid == 0:
        os.dup2(trace, 2)  # strace -> Rust; rpassword -> controlling terminal
        os.execvp(sys.argv[2], sys.argv[2:])
    os.close(trace)
    signal.signal(signal.SIGALRM, timeout)
    signal.alarm(30)
    try:
        answer(terminal, b"New vault passphrase: ", key)
        answer(terminal, b"Confirm passphrase: ", key)
        _, status = os.waitpid(pid, 0)
    except BaseException:
        os.killpg(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        raise
    finally:
        signal.alarm(0)
        os.close(terminal)
    return os.waitstatus_to_exitcode(status)


if __name__ == "__main__":
    sys.exit(main())
