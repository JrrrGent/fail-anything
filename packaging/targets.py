"""Names shared by native archive creation and smoke testing."""
import platform
import sys


def target(os_name, machine):
    system = {"win32": "windows", "linux": "linux", "darwin": "macos"}.get(os_name)
    arch = {"amd64": "x86_64", "x86_64": "x86_64",
            "arm64": "aarch64", "aarch64": "aarch64"}.get(machine.lower())
    if not system or not arch or (system == "windows" and arch != "x86_64"):
        raise ValueError(f"No native release target for {os_name}/{machine}")
    return f"{system}-{arch}"


NATIVE = target(sys.platform, platform.machine())
