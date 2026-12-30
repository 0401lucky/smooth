"""Scope synthetic notification-sender containers to a disposable x64 fork PR job.

This does not register senders or alter notification permission. The children are
owned and removed by the calling Rust/PowerShell fixtures. A pre-existing parent
is never changed or deleted. New parents are removed non-recursively, only
when still empty. Unexpected contents are retained and fail the test.
"""
from contextlib import contextmanager
import ctypes as C
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import re
import struct
import sys


_REPO = "0401lucky/smooth"
_ROOTS = ("CLSID", "AppUserModelId")


def _check_context():
    env = os.environ
    expects = {
        "GITHUB_ACTIONS": "true",
        "GITHUB_EVENT_NAME": "pull_request",
        "GITHUB_SERVER_URL": "https://github.com",
        "GITHUB_REPOSITORY": _REPO,
        "RUNNER_ENVIRONMENT": "github-hosted",
        "RUNNER_OS": "Windows",
        "RUNNER_ARCH": "X64",
    }
    if (sys.platform != "win32" or struct.calcsize("P") != 8
            or any(env.get(k) != v for k, v in expects.items())
            or env.get("GH_TOKEN") or env.get("GITHUB_TOKEN")):
        raise RuntimeError("BLOCKED: only the native x64, token-free, GitHub-hosted fork PR may create fixture parents")
    # In a hosted job these are the runner's own event metadata, not caller-supplied paths.
    # Do not confuse validating that context and the two repository identities with
    # cryptographic verification of a webhook. A release/local script never reaches this.
    temporary = Path(env["RUNNER_TEMP"]).resolve(strict=True)
    event_file = Path(env["GITHUB_EVENT_PATH"]).resolve(strict=True)
    if (not temporary.is_dir() or not event_file.is_relative_to(temporary)
            or event_file.name != "event.json" or event_file.stat().st_size > 2 * 1024 * 1024):
        raise RuntimeError("BLOCKED: not the disposable runner PR event file")
    event = json.loads(event_file.read_text(encoding="utf-8"))
    repo = event["repository"]
    pr = event["pull_request"]
    number = event["number"]
    identity = str(repo["id"])
    def sha(value):
        return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{40}", value)

    if (repo["full_name"] != _REPO or repo["private"] is not False
            or env.get("GITHUB_REPOSITORY_ID") != identity
            or pr["state"] != "open" or pr["number"] != number
            or env.get("GITHUB_REF") != f"refs/pull/{number}/merge"
            or not sha(env.get("GITHUB_SHA"))):
        raise RuntimeError("BLOCKED: event identity does not match the public fork PR")
    for side in ("head", "base"):
        endpoint = pr[side]
        if (endpoint["repo"]["full_name"] != _REPO or endpoint["repo"]["private"] is not False
                or str(endpoint["repo"]["id"]) != identity
                or env.get(f"GITHUB_{side.upper()}_REF") != endpoint["ref"]
                or not sha(endpoint["sha"])):
            raise RuntimeError("BLOCKED: external, private, or mismatched PR endpoint")
    # An x64 process emulated on ARM64 is not this fixture's native-host job.
    kernel = C.WinDLL("kernel32", use_last_error=True)
    current = kernel.GetCurrentProcess
    current.argtypes, current.restype = [], W.HANDLE
    detect = kernel.IsWow64Process2
    detect.argtypes = [W.HANDLE, C.POINTER(W.WORD), C.POINTER(W.WORD)]
    detect.restype = W.BOOL
    process, native = W.WORD(), W.WORD()
    if not detect(current(), C.byref(process), C.byref(native)):
        raise C.WinError(C.get_last_error())
    if process.value != 0 or native.value != 0x8664:
        raise RuntimeError("BLOCKED: fixture must run on native x64 Windows")


class _Registry:
    """Windows implementation. No setting, value, permission, or unrelated key is written."""

    def __init__(self):
        import winreg as R
        self.r = R
        self.rights = R.KEY_READ | R.KEY_WRITE
        # Obtain the creation disposition atomically; winreg.CreateKeyEx does not expose it.
        self.create_key = C.WinDLL("advapi32").RegCreateKeyExW
        self.create_key.argtypes = [W.HKEY, W.LPCWSTR, W.DWORD, W.LPWSTR, W.DWORD,
                                    W.DWORD, C.c_void_p, C.POINTER(W.HKEY), C.POINTER(W.DWORD)]
        self.create_key.restype = W.LONG

    def open_base(self):
        return self.r.OpenKey(self.r.HKEY_CURRENT_USER, r"Software\Classes", 0, self.rights)

    def create(self, base, name):
        handle, disposition = W.HKEY(), W.DWORD()
        # Nonvolatile: the independent PowerShell fixture can create its ordinary children.
        # Existing keys are just opened; no class, ACL, or values are supplied.
        status = self.create_key(int(base), name, 0, None, 0, self.rights, None,
                                 C.byref(handle), C.byref(disposition))
        if status != 0:
            raise C.WinError(status)
        # REG_CREATED_NEW_KEY / REG_OPENED_EXISTING_KEY.
        if disposition.value not in (1, 2):
            self.r.CloseKey(handle.value)
            raise RuntimeError("Unrecognized registry creation disposition; refusing cleanup")
        return handle.value, disposition.value == 1

    def counts(self, key):
        children, values, _ = self.r.QueryInfoKey(key)
        return children, values

    def remove_empty(self, base, name):
        # DeleteKey is deliberately not DeleteTree. Never remove a descendant.
        self.r.DeleteKey(base, name)

    def absent(self, base, name):
        try:
            with self.r.OpenKey(base, name, 0, self.r.KEY_READ):
                return False
        except FileNotFoundError:
            return True

    def close(self, key):
        self.r.CloseKey(key)


@contextmanager
def _manage_roots(registry):
    base = registry.open_base()  # This pre-existing broad container must already exist.
    created = []
    try:
        for name in _ROOTS:
            key, new = registry.create(base, name)
            if new:
                # Retain the original handle. If it was deleted or replaced during the
                # fixture, querying this old handle fails and we leave the current name alone.
                created.append((name, key))
            else:
                registry.close(key)
        yield
    finally:
        failures = []
        for name, key in reversed(created):
            deleted = False
            try:
                if registry.counts(key) != (0, 0):
                    raise RuntimeError(f"Fixture {name} parent unexpectedly populated; retained")
                # On this dedicated, sequential job all owned child fixtures are finished.
                # Check emptiness at deletion, never enumerate or recursively delete children.
                registry.remove_empty(base, name)
                deleted = True
            except Exception as exc:
                failures.append(f"{name}: {exc}")
            finally:
                try:
                    registry.close(key)
                except Exception as exc:
                    failures.append(f"{name} handle: {exc}")
            # Windows only finishes deleting a registry key when its last handle closes.
            if deleted:
                try:
                    if not registry.absent(base, name):
                        raise RuntimeError(f"Fixture {name} parent still exists; retained")
                except Exception as exc:
                    failures.append(f"{name}: {exc}")
        try:
            registry.close(base)
        except Exception as exc:
            failures.append(f"fixture base handle: {exc}")
        if failures:
            # The original exception, if any, is preserved as Python exception context.
            raise RuntimeError("Fixture parent cleanup failed: " + "; ".join(failures))


@contextmanager
def fixture_roots():
    """Wrap only the two owned-sender probes in the existing fork PR driver."""
    _check_context()
    with _manage_roots(_Registry()):
        yield
