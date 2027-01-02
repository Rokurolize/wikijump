#!/usr/bin/env python3

import argparse
import os
from pathlib import Path
import re
import secrets
import stat
import tempfile


TOKEN_NAME = "DEEPWELL_RPC_TOKEN"
TOKEN_LINE = re.compile(r"^\s*(?:export\s+)?DEEPWELL_RPC_TOKEN\s*=\s*(.*?)\s*$")
TOKEN_VALUE = re.compile(r"[0-9a-f]{64}")


def chdir_wikijump():
    # Determine where this script is
    full_path = __file__
    if not os.path.abspath(full_path):
        full_path = os.path.join(os.getcwd(), full_path)

    # The directory it's located in should be install/local/
    # So we should change to that
    install_local_dir = os.path.dirname(full_path)
    os.chdir(install_local_dir)


def unquote_env_value(value):
    if len(value) >= 2 and value[0] == value[-1] and value[0] in ("'", '"'):
        return value[1:-1]
    return value


def write_environment_file(path, content):
    mode = stat.S_IMODE(path.stat().st_mode) if path.exists() else 0o600
    descriptor, temporary_name = tempfile.mkstemp(prefix=".env.", dir=path.parent)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as temporary:
            temporary.write(content)
        os.chmod(temporary_name, mode)
        os.replace(temporary_name, path)
    except BaseException:
        try:
            os.unlink(temporary_name)
        except FileNotFoundError:
            pass
        raise


def ensure_local_environment(path):
    try:
        content = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        content = ""

    lines = content.splitlines(keepends=True)
    matches = []
    for index, line in enumerate(lines):
        match = TOKEN_LINE.match(line)
        if match:
            matches.append((index, match.group(1).strip()))

    if len(matches) > 1:
        raise SystemExit(f"deploy.py: {path} contains duplicate {TOKEN_NAME} entries")

    if matches:
        index, raw_value = matches[0]
        value = unquote_env_value(raw_value)
        if TOKEN_VALUE.fullmatch(value):
            return False
        if value:
            raise SystemExit(
                f"deploy.py: {path} has an invalid {TOKEN_NAME}; expected 64 lowercase hexadecimal characters"
            )
        lines[index] = f"{TOKEN_NAME}={secrets.token_hex(32)}\n"
    else:
        if lines and not lines[-1].endswith(("\n", "\r")):
            lines[-1] += "\n"
        lines.append(f"{TOKEN_NAME}={secrets.token_hex(32)}\n")

    write_environment_file(path, "".join(lines))
    return True


if __name__ == "__main__":
    # Parse arguments
    argparser = argparse.ArgumentParser()
    argparser.add_argument(
        "-s",
        "--sudo",
        action="store_true",
        help="Runs the docker-compose command using sudo",
    )
    argparser.add_argument(
        "-d",
        "--no-dev",
        action="store_true",
        help="Do not use the docker-compose.dev.yaml convenience bindings",
    )
    argparser.add_argument(
        "-x",
        "--no-chdir",
        action="store_true",
        help="Do not change directory before attempting to run docker-compose",
    )
    argparser.add_argument("command", nargs=argparse.REMAINDER)
    args = argparser.parse_args()

    # Get into the right context
    if not args.no_chdir:
        chdir_wikijump()

    ensure_local_environment(Path.cwd() / ".env")

    # Build command-line argument list
    cmdline = [
        "docker",
        "compose",
        "-p",
        "wikijump",
        "-f",
        "docker-compose.yaml",
    ]

    if args.sudo:
        cmdline.insert(0, "sudo")

    if not args.no_dev:
        cmdline.extend(("-f", "docker-compose.dev.yaml"))

    cmdline.extend(args.command)

    # We use exec instead of subprocess since this is just a launch script,
    # it doesn't need to do any work after starting docker-compose.
    print(" ".join(cmdline))
    os.execvp(cmdline[0], cmdline)
