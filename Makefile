SDK_TOOLING ?= mise run sdk-tooling --

.DEFAULT_GOAL := check
SWIFT_FLAGS := -Xswiftc -warnings-as-errors
.PHONY: check check-source test-managed check-distribution lint format native native-verify check-header generate-header test test-consumer test-installed-consumers test-rust test-distribution-tools test-bindings test-native-bindings clean

# Run binding acceptance once. A full distribution goal takes priority over a native-only goal.
override binding_targets := $(sort $(filter check-distribution test-bindings test-native-bindings,$(MAKECMDGOALS)))
ifeq ($(binding_targets),test-native-bindings)
override binding_mode := --no-package
else
override binding_mode :=
endif

check: check-source test test-consumer

check-source: lint check-header test-rust test-managed
check-distribution: test-distribution-tools test-bindings test-installed-consumers
lint:
	$(SDK_TOOLING) quality check --dotnet
native:
	$(SDK_TOOLING) xcframework
generate-header:
	$(SDK_TOOLING) c-headers generate
test:
	swift test $(SWIFT_FLAGS)
test-consumer:
	$(SDK_TOOLING) swift-consumer
# Keep header preparation ordered when other checks share this invocation.
test-installed-consumers: | $(if $(filter-out test-installed-consumers,$(MAKECMDGOALS)),check-header)
	$(SDK_TOOLING) rust-c-consumers
test-distribution-tools:
	$(SDK_TOOLING) python -m unittest discover -s distribution/tests -v
test-rust:
	cargo clippy --workspace --all-targets --locked --offline -- -D warnings
	cargo test --workspace --locked --offline
test-native-bindings: test-bindings
test-bindings:
	$(SDK_TOOLING) python -m distribution.verify_bindings $(binding_mode)

format:
	$(SDK_TOOLING) quality format --dotnet

ifneq ($(binding_targets),)
# Binding acceptance verifies the same headers and framework before testing them.
check-header native-verify test-managed: test-bindings
else
ifneq ($(filter native-verify,$(MAKECMDGOALS)),)
# Framework verification checks the same retained C declarations.
check-header: native-verify
else
check-header:
	$(SDK_TOOLING) c-headers check
endif
native-verify:
	$(SDK_TOOLING) xcframework --verify

test-managed:
	$(SDK_TOOLING) python -m distribution.verify_bindings --managed-only
endif

clean:
	$(SDK_TOOLING) clean target .build .native-build \
		bindings/dotnet/src/NaviApps.PresetDocuments/bin \
		bindings/dotnet/src/NaviApps.PresetDocuments/obj \
		bindings/dotnet/tests/PresetDocuments.Tests/bin \
		bindings/dotnet/tests/PresetDocuments.Tests/obj
