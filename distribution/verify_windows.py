#!/usr/bin/env python3
"""Validate the Windows x64 SDK and clean NuGet consumption on Windows."""

import argparse
import json
import platform
from pathlib import Path

from sdk_tooling import windows_delivery as delivery
from sdk_tooling.adapters import load, support_inputs
from sdk_tooling.c_headers import prepare_generated
from sdk_tooling.native_plan import ffi_product
from sdk_tooling.nuget import pack_declared
from sdk_tooling.windows_delivery import RID, TARGET, X64Acceptance
from sdk_tooling.workspaces import temporary_workspace

from distribution.verify_bindings import check_managed, consume

ROOT = Path(__file__).resolve().parents[1]
RECEIPT = "preset-documents-windows.json"
NATIVE_RECEIPT = "native-build.json"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument(
        "--export-native",
        action="store_true",
        help="Export the accepted Windows build for a combined NuGet package",
    )
    args = parser.parse_args(argv)
    artifact_root = load("vm_environment").artifacts_dir()
    if args.export_native and artifact_root is None:
        parser.error("--export-native requires an owned artifact directory")
    source = delivery.acceptance_source(ROOT, match_actions=True)
    support = support_inputs(ROOT)
    windows = load("windows")
    artifact_tooling = load("artifacts")
    acceptance = X64Acceptance(ROOT)
    prepare_generated(ROOT)
    native = ffi_product(ROOT)

    built = acceptance.build(native)
    env, dotnet = acceptance.env, acceptance.dotnet
    output_dir = ROOT / ".native-build"
    output_dir.mkdir(exist_ok=True)
    with temporary_workspace(output_dir, prefix="win-x64-candidate-") as candidate:
        with artifact_tooling.build_lock(output_dir):
            dll, import_library, native_receipt = acceptance.stage(native, built, candidate)
            native_digest = artifact_tooling.file_sha256(built / NATIVE_RECEIPT)
        expected = windows.verify_library(
            dll,
            native.headers,
            native.symbol_prefix,
            acceptance.tools,
            env,
            "x64",
        )
        acceptance.run_c(
            native.ffi / "tests/c/abi.c",
            include_directory=native.ffi / "include",
            import_library=import_library,
        )
        check_managed(dotnet, dll, root=ROOT, env=env, runtime=RID)
        package = pack_declared(
            ROOT, (RID,), environment=dict(env, DOTNET_BIN=str(dotnet)), native=native
        )
        package_receipt = package.with_suffix(".nupkg.json")
        receipt_bytes = package_receipt.read_bytes()
        packaged = json.loads(receipt_bytes)
        package_hash = artifact_tooling.file_sha256(package)
        if packaged.get("sha256") != package_hash or packaged.get("nativeReceipts") != {
            RID: native_digest
        }:
            raise ValueError("Windows package differs from the accepted x64 build")
        consume(
            package,
            "--windows-architecture",
            "x64",
            dotnet=dotnet,
            root=ROOT,
            env=env,
            exclude_paths=(ROOT / "target", built, candidate),
        )
        if (
            package_receipt.read_bytes() != receipt_bytes
            or artifact_tooling.file_sha256(package) != package_hash
        ):
            raise ValueError("Windows package changed during installed consumer acceptance")
        dll_hash = native_receipt["outputs"][dll.name]
        if artifact_tooling.file_sha256(dll) != dll_hash:
            raise ValueError("Staged DLL changed during Windows acceptance")
        if source != delivery.acceptance_source(ROOT, match_actions=True):
            raise ValueError("Windows x64 acceptance source changed")
        if support != support_inputs(ROOT):
            raise ValueError("Windows x64 acceptance support files changed")
        commit, fingerprint = source
        receipt = {
            "source": commit,
            "workspaceFingerprint": fingerprint,
            "target": TARGET,
            "runtime": RID,
            "os": platform.platform(),
            "exports": sorted(expected),
            "version": native.version,
            "toolchain": acceptance.toolchain,
            "toolInputs": support,
            "dotnetVersion": acceptance.dotnet_version,
            "execution": "x64-emulated-on-arm64" if acceptance.host == "arm64" else "x64-native",
            "run": env.get("GITHUB_RUN_ID"),
            "attempt": env.get("GITHUB_RUN_ATTEMPT"),
            "acceptance": [
                "Rust document/format/Unicode/limits",
                "C ownership",
                ".NET document contracts",
                "clean NuGet consumers with and without JSON reflection",
            ],
            "packages": {package.name: package_hash},
            "dllSha256": dll_hash,
        }
        delivery.publish_x64(
            package,
            receipt,
            receipt_name=RECEIPT,
            output_dir=output_dir,
            artifact_root=artifact_root,
            tooling=artifact_tooling,
        )
        if args.export_native:
            with artifact_tooling.build_lock(output_dir):
                delivery.export_native(
                    built,
                    {**native_receipt["outputs"], NATIVE_RECEIPT: native_digest},
                    artifact_root,
                )
    print(f"Windows x64 preset-documents acceptance passed on {acceptance.host}.")


if __name__ == "__main__":
    main()
