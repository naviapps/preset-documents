#!/usr/bin/env python3
"""Build the Windows x64 SDK and exercise its public C ABI."""

import subprocess
from pathlib import Path

from sdk_tooling import artifacts, windows
from sdk_tooling.adapters import support_inputs
from sdk_tooling.binding_checks import check_c
from sdk_tooling.c_headers import prepare_generated
from sdk_tooling.native_plan import ffi_product
from sdk_tooling.windows_delivery import (
    TARGET,
    acceptance_source,
    locked_fetch_args,
    stage_verified_library,
)
from sdk_tooling.workspaces import temporary_workspace

ROOT = Path(__file__).resolve().parents[1]


def main():
    source = acceptance_source(ROOT, match_actions=True)
    support = support_inputs(ROOT)
    host = windows.host_architecture()
    env, tools = windows.native_msvc_environment(host, target_architecture="x64")
    subprocess.run(locked_fetch_args(), cwd=ROOT, env=env, check=True)
    prepare_generated(ROOT, env=env)
    native = ffi_product(ROOT)
    built = windows.build_library(native, env, tools, "x64", native_host=host)
    output_dir = ROOT / ".native-build"
    with temporary_workspace(output_dir, prefix="win-x64-candidate-") as candidate:
        with artifacts.build_lock(output_dir):
            verified, receipt = windows.verify_artifact(native, "x64", environment=env)
            toolchain = {"backend": "msvc", "host": windows.MSVC_TARGETS[host], "target": TARGET}
            if verified != built or receipt.get("toolchain") != toolchain:
                raise ValueError("Windows x64 library differs from the selected host build")
            dll, import_library = stage_verified_library(native, built, candidate, receipt)
        check_c(
            source=native.ffi / "tests/c/abi.c",
            include_dirs=(native.ffi / "include",),
            library=dll,
            work_parent=output_dir,
            argv=("--windows-architecture", "x64"),
        )
        if any(
            artifacts.file_sha256(path) != receipt["outputs"][path.name]
            for path in (dll, import_library)
        ):
            raise ValueError("Staged native files changed during C acceptance")
        if source != acceptance_source(ROOT, match_actions=True) or support != support_inputs(ROOT):
            raise ValueError("Windows x64 acceptance source or support files changed")
    print(f"Windows x64 preset-documents C acceptance passed on {host}.")


if __name__ == "__main__":
    main()
