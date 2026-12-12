#!/usr/bin/env python3
"""Validate C ownership and managed contracts against the native macOS library."""

import argparse
import os
import subprocess
import sys
from pathlib import Path

from sdk_tooling.adapters import load
from sdk_tooling.c_headers import prepare_generated
from sdk_tooling.check_options import select_dotnet_host
from sdk_tooling.distribution import ordinary_file
from sdk_tooling.dotnet import subprocess_environment
from sdk_tooling.manifest import read_section
from sdk_tooling.native_plan import sdk_relative_path
from sdk_tooling.nuget import pack_declared
from sdk_tooling.xcframework import xcframework

ROOT = Path(__file__).resolve().parents[1]
MACOS_RUNTIMES = ("osx-arm64", "osx-x64")


def check_managed(dotnet, library, *, root, env, runtime=None, verify_style=True):
    (project,) = read_section(root, "checks")["windows_bindings"]["projects"]
    properties = {"PresetDocumentsNativeLibrary": str(library)}
    if not verify_style:
        # Keep the compiler local, in addition to disabling MSBuild's servers.
        properties["UseSharedCompilation"] = "false"
    load("dotnet").run_managed(
        dotnet,
        ordinary_file(root, project),
        cwd=root,
        env=env,
        runtime=runtime,
        properties=properties,
        verify_style=verify_style,
    )


def consume(package, *arguments, dotnet, root, env, exclude_paths):
    # The standalone consumer must load from its restored package, even if the
    # producer put a preinstalled native library on PATH.
    roots = tuple(Path(path).resolve() for path in exclude_paths)
    clean = dict(env, DOTNET_BIN=str(dotnet))
    for key in clean:
        if key.casefold() == "path":
            clean[key] = os.pathsep.join(
                part
                for part in clean[key].split(os.pathsep)
                if not any(Path(part).resolve().is_relative_to(path) for path in roots)
            )
    command = load("consumers.nuget").command(package, *arguments, root=root)
    subprocess.run(command, cwd=root, env=clean, check=True)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--managed-only", action="store_true", help="Run the managed source tests")
    modes.add_argument("--no-package", action="store_true", help="Run the C and managed tests only")
    args = parser.parse_args(argv)
    if sys.platform != "darwin":
        raise SystemExit("Run distribution/verify_windows.py in the owned Windows worker")
    env = subprocess_environment()
    dotnet, _, _ = select_dotnet_host(env, None)
    if args.managed_only:
        settings = read_section(ROOT, "checks")["rust_c"]["c"]
        framework = ROOT / sdk_relative_path(ROOT, settings["framework"], "C framework")
        if framework.suffix != ".framework":
            raise ValueError("Select a PresetDocuments framework bundle")
        check_managed(dotnet, framework / framework.stem, root=ROOT, env=env, verify_style=False)
        return
    prepare_generated(ROOT, env=env, verify=True)
    native = xcframework(ROOT)
    native.verify(env)
    framework_dir = native.artifact / "macos-arm64_x86_64"
    library = framework_dir / (native.module + ".framework") / native.module
    load("binding_checks").check_c(
        source=native.ffi / "tests/c/abi.c",
        include_dirs=(native.ffi / "include",),
        library=library,
        work_parent=ROOT / ".native-build/macos",
        argv=(),
    )
    check_managed(dotnet, library, root=ROOT, env=env)
    if not args.no_package:
        package = pack_declared(
            ROOT, MACOS_RUNTIMES, environment=dict(env, DOTNET_BIN=dotnet), native=native
        )
        consume(
            package,
            dotnet=dotnet,
            root=ROOT,
            env=env,
            exclude_paths=(ROOT / "target", library.parent),
        )
    print("C ownership and managed contracts passed.")


if __name__ == "__main__":
    main()
