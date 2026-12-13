#!/usr/bin/env python3
"""Build the Windows x64 SDK and exercise its public C ABI."""

from pathlib import Path

from sdk_tooling.manifest import read_section
from sdk_tooling.windows_delivery import accept_x64

ROOT = Path(__file__).resolve().parents[1]


def main():
    fixture = read_section(ROOT, "checks")["bindings"]["abi_fixture"]
    host = accept_x64(ROOT, c_fixture=fixture, c_standard="c11", workspace_checks=False)
    print(f"Windows x64 preset-documents C acceptance passed on {host}.")


if __name__ == "__main__":
    main()
