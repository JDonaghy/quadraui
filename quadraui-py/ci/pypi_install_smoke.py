"""Checks a real, already-published PyPI install of ``quadraui``.

Run by ``.github/workflows/quadraui-py-release.yml``'s ``pypi-install-smoke``
job, after a plain ``pip install quadraui==<version> --index-url
https://pypi.org/simple`` on a fresh ``ubuntu-latest``/``macos-latest``/
``windows-latest`` runner -- the exact install path a downstream user runs,
as opposed to installing from a local wheel/sdist artifact the way the other
jobs in that workflow do. This is the check that catches PyPI quietly
serving an sdist-only release on a platform with no prebuilt wheel: pip
falls back to building from source with maturin's default features (``pyo3/
extension-module`` only, no ``macos``/``win``/``gtk`` feature), producing an
extension whose ``run_native`` is permanently unavailable even though the
install itself "succeeds".

    python pypi_install_smoke.py linux
    python pypi_install_smoke.py macos
    python pypi_install_smoke.py windows

macOS and Windows wheels carry exactly one native feature each, so a
successful wheel install always reports a non-``None`` ``_NATIVE_BACKEND``;
a ``None`` there means the installed extension did not come from a native
wheel. Linux ships both a GTK-enabled and a GTK-free wheel side by side (see
``linux_wheel_smoke.py``'s own module doc), and a CI runner may or may not
have GTK 4 installed, so the expected value there depends on what this host
actually has: ``"gtk"`` if GTK 4 is loadable, ``None`` otherwise.
"""

import ctypes
import os
import sys

import quadraui


def check(condition: bool, message: str) -> None:
    if not condition:
        print(f"FAIL: {message}", file=sys.stderr)
        sys.exit(1)
    print(f"ok: {message}")


def gtk_loadable() -> bool:
    try:
        ctypes.CDLL("libgtk-4.so.1")
    except OSError:
        return False
    return True


def main(platform: str) -> None:
    ext = quadraui._quadraui
    backend = getattr(ext, "_NATIVE_BACKEND", "<missing>")
    print(f"quadraui {quadraui.__version__} from {os.path.dirname(quadraui.__file__)}")
    print(f"extension module: {ext.__name__}, native backend: {backend!r}")

    if platform == "macos":
        check(backend == "macos", f"native backend is 'macos' (got {backend!r})")
    elif platform == "windows":
        check(backend == "win", f"native backend is 'win' (got {backend!r})")
    elif platform == "linux":
        if gtk_loadable():
            check(backend == "gtk", f"GTK 4 is loadable, so native backend should be 'gtk' (got {backend!r})")
        else:
            check(backend is None, f"no GTK 4 on this host, so native backend should be None (got {backend!r})")
    else:
        sys.exit(f"unknown platform {platform!r}")


if __name__ == "__main__":
    main(sys.argv[1])
