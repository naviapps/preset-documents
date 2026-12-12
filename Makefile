SDK_TOOLING ?= mise run sdk-tooling --

.DEFAULT_GOAL := check
.PHONY: check check-source check-distribution lint format prepare-native native native-verify check-header generate-header test-c test-installed-consumers test-rust clean

check: check-source
check-source: lint test-rust test-c
check-distribution: check-source test-installed-consumers

lint:
	$(SDK_TOOLING) quality check
format:
	$(SDK_TOOLING) quality format
prepare-native:
	$(SDK_TOOLING) xcframework --ensure
native: prepare-native
native-verify:
	$(SDK_TOOLING) xcframework --verify
check-header:
	$(SDK_TOOLING) c-headers check
generate-header:
	$(SDK_TOOLING) c-headers generate
test-c: prepare-native
	$(SDK_TOOLING) check-binding c
test-installed-consumers: prepare-native
	$(SDK_TOOLING) rust-c-consumers
test-rust:
	cargo clippy --workspace --all-targets --locked --offline -- -D warnings
	cargo test --workspace --locked --offline

clean:
	$(SDK_TOOLING) clean target .native-build Artifacts
