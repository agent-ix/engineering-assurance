.PHONY: real-tool-test github-root-integration selftest-runner syft-preflight syft-integration windows-sbom-step-integration osv-scanner-integration quoin-releases quoin-releases-integration cedar-integration cedar-analysis-integration gitsign-integration fido-integration fido-approval-integration composite-key-integration converter-integration rust-features rust-feature-list lint content-rights-tree service-tests test manifest-validate package-audit validate-docs rust-format rust-clippy rust-toolchain rust-tests rust-docs rust-deps rust-audit rust-foundation-gate agent-evals agent-evals-aggregate integration-traceability integration-gate release-gate

EVAL_AGENT ?= codex
EVAL_RUN ?= canary
EVAL_MODEL ?=
EVAL_FILTER ?=
EVAL_KEEP ?= 1
EVAL_REPORT ?= evals/reports/$(EVAL_AGENT)-$(EVAL_RUN).json
EVAL_REPORTS ?=
EVAL_AGGREGATE_REPORT ?=
EVAL_WORKSPACE_ROOT ?=
MANIFEST_SCHEMA_ROOT ?=
MANIFEST_REGISTRY_ROOT ?=
QUIRE ?= quire
QUIRE_MODULE_ARGS ?=
CARGO ?= cargo
# Optional build wrapper, run as `$(LOCKED_BUILD) <target-dir> cargo ...`.
LOCKED_BUILD ?=
real_tool_cargo_test = $(if $(LOCKED_BUILD),$(LOCKED_BUILD) "$(1)") $(CARGO) test --locked --features full,real-tool-tests -j 4

# FR-121: every real external-tool lane that needs no person; each runs even when
# another fails. A missing tool or input fails its lane; each target below says
# what it needs. Syft needs EA_TEST_SYFT; OSV-Scanner needs EA_TEST_OSV_SCANNER
# and EA_TEST_OSV_DB; gitsign needs v0.18.0 on PATH and the FR_040_LIVE_* and
# FR_041_LIVE_* inputs.
real-tool-test:
	$(MAKE) -k syft-integration osv-scanner-integration gitsign-integration \
		windows-sbom-step-integration quoin-releases-integration cedar-integration \
		cedar-analysis-integration composite-key-integration github-root-integration \
		converter-integration

# FR-101-AC-7. Fetches from tuf-repo.github.com.
github-root-integration:
	$(call real_tool_cargo_test,$(CURDIR)/target) --bin engineering-assurance \
		-- --include-ignored --test-threads=4 the_live_github_root_has_authorities_valid_now

gitsign-integration:
	$(call real_tool_cargo_test,$(CURDIR)/target) --no-fail-fast \
		--test signature_verify_gitsign --test approval_verify_gitsign \
		-- --include-ignored --test-threads=4

# The published Quoin releases that FR-094-AC-11, FR-099-AC-25 and FR-105-AC-5
# run: the last one with the commands they need and a later one without them, and
# the releases on each side of the first one with `quoin events`.
QUOIN_RELEASES ?= $(CURDIR)/target/quoin-releases

quoin-releases:
	for version in 0.43.0 0.45.1 0.46.0 0.51.0; do \
		npm install --no-audit --no-fund --prefix "$(QUOIN_RELEASES)/$$version" "@agent-ix/quoin@$$version" || exit 1; \
	done

quoin-releases-integration:
	EA_TEST_QUOIN_RELEASES="$(QUOIN_RELEASES)" $(call real_tool_cargo_test,$(CURDIR)/target) --no-fail-fast \
		--test release_commands_cli --test assurance_package_requests --test agent_workflows \
		-- --test-threads=4 published_quoin_

# The release asset with the runner files of `selftest` (FR-118). Name the program
# of the same release: the runners are checked against it. The last line of the
# output is for SHA256SUMS. Needs `readelf`.
SELFTEST_PROGRAM ?= $(CURDIR)/target/release/engineering-assurance
SELFTEST_OUTPUT ?= $(CURDIR)/target/selftest-asset

selftest-runner:
	$(CARGO) run --locked --quiet --features full -j 4 --example package_selftest_runner -- \
		--program "$(SELFTEST_PROGRAM)" --output "$(SELFTEST_OUTPUT)"

# Rehearse `selftest` of this source in a container with no network, then with a
# seeded fault that it must report (FR-118-AC-23). Needs Docker and `readelf`.
.PHONY: verify-selftest-container
verify-selftest-container:
	$(CARGO) run --locked --quiet --features full -j 4 --example verify_selftest_container

# FR-111-AC-13 needs EA_TEST_PWSH, the absolute path of a PowerShell 7.
windows-sbom-step-integration:
	$(call real_tool_cargo_test,$(CURDIR)/target) --test release_attestation_workflow \
		-- --test-threads=4 powershell_runs_the_windows_sbom_step_to_its_end

# FR-084-AC-8 needs a FIDO security key and EA_FIDO_KEY, EA_FIDO_VERIFY_REQUIRED_KEY and
# EA_FIDO_NO_TOUCH_KEY; see docs/how-to-test-with-a-fido-key.md. One thread,
# because touch prompts must not interleave.
fido-integration:
	$(call real_tool_cargo_test,$(CURDIR)/target) --test fido_gesture_live \
		-- --include-ignored --test-threads=1

# FR-086-AC-7 runs the already built test in the caller's foreground terminal.
fido-approval-integration:
	"$(EA_GUIDED_APPROVAL_TEST)" --exact a_registered_touch_approval_matches_the_ordinary_verdict \
		--ignored --nocapture --test-threads=4

# Needs OpenSSH 10.4 or later first on PATH (mldsa44-ed25519), and later on PATH
# an ssh-keygen without that key type.
composite-key-integration:
	$(call real_tool_cargo_test,$(CURDIR)/target) --no-fail-fast \
		--test signature_verify_cli --test approval_verify_cli \
		--test approval_tag_cli --test release_commands_cli \
		-- --include-ignored --test-threads=4 \
		a_tool_without_the_key_type_reports_unverifiable_and_a_capable_one_decides \
		a_tag_signed_by_a_composite_post_quantum_key_is_approved \
		a_composite_second_signature_makes_a_post_quantum_dual_set \
		a_tool_without_the_key_type_leaves_a_composite_second_signature_undecided \
		a_composite_companion_makes_an_approved_post_quantum_dual_tag \
		a_release_rule_requiring_post_quantum_is_met_by_an_enrolled_companion

lint: rust-format rust-clippy

content-rights-tree:
	CARGO_BUILD_JOBS=2 cargo run --locked --quiet --features full -- content-rights-tree --root .

# The two service crates are workspaces of their own. The controls service tests
# run the root executable built from this checkout.
service-tests:
	CARGO_BUILD_JOBS=2 cargo build --locked --features full --bin engineering-assurance
	CARGO_BUILD_JOBS=2 cargo build --locked --manifest-path production-controls-service/Cargo.toml \
		--features verifier-fixtures --bin production-controls-verifier-fixture
	CARGO_BUILD_JOBS=2 EA_CONTROL_VERIFIER="$${CARGO_TARGET_DIR:-$(CURDIR)/target}/debug/engineering-assurance" \
		EA_CONTROL_TIMEOUT_FIXTURE="$${CARGO_TARGET_DIR:-$(CURDIR)/production-controls-service/target}/debug/production-controls-verifier-fixture" \
		cargo test --locked --manifest-path production-controls-service/Cargo.toml --features verifier-fixtures -- --test-threads=4
	CARGO_BUILD_JOBS=2 cargo test --locked --manifest-path client-evidence-service/Cargo.toml -- --test-threads=4

test: content-rights-tree service-tests
	CARGO_BUILD_JOBS=2 cargo test --locked --features full --test python_port -- --nocapture

syft-preflight:
	@set -eu; \
	case "$$EA_TEST_SYFT" in /*) test -f "$$EA_TEST_SYFT" && test -x "$$EA_TEST_SYFT" ;; *) false ;; esac || { \
		echo "EA_TEST_SYFT must name the absolute path of an executable Syft binary" >&2; \
		exit 2; \
	}; \
	grep -Eq '"name"[[:space:]]*:[[:space:]]*"syft"' spec/fixtures/syft-supported-release.json || { \
		echo "Syft support pin must name syft" >&2; exit 2; \
	}; \
	expected=$$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([0-9][0-9.]*\)".*/\1/p' spec/fixtures/syft-supported-release.json); \
	test -n "$$expected" || { echo "Syft support pin has no numeric version" >&2; exit 2; }; \
	output=$$(timeout 5 "$$EA_TEST_SYFT" --version) || { \
		echo "EA_TEST_SYFT $$EA_TEST_SYFT --version failed or timed out" >&2; exit 2; \
	}; \
	version=$$(printf '%s\n' "$$output" | awk 'NR == 1 && $$0 ~ /^syft [0-9]+\.[0-9]+\.[0-9]+$$/ { print $$2; found = 1 } END { if (NR != 1 || !found) exit 1 }') || { \
		echo "EA_TEST_SYFT $$EA_TEST_SYFT --version output is malformed" >&2; exit 2; \
	}; \
	test "$$version" = "$$expected" || { \
		echo "EA_TEST_SYFT $$EA_TEST_SYFT reports $$version; supported Syft release is $$expected" >&2; exit 2; \
	}; \
	echo "Syft integration preflight accepted $$version"

syft-integration: syft-preflight
	$(call real_tool_cargo_test,$(CURDIR)/target/syft-integration) --test syft_producer_cli -- --test-threads=4

osv-scanner-integration:
	@case "$$EA_TEST_OSV_SCANNER" in /*) test -f "$$EA_TEST_OSV_SCANNER" && test -x "$$EA_TEST_OSV_SCANNER" ;; *) false ;; esac || { \
		echo "EA_TEST_OSV_SCANNER must name the absolute path of an executable OSV-Scanner binary" >&2; \
		exit 2; \
	}
	@case "$$EA_TEST_OSV_DB" in /*) test -d "$$EA_TEST_OSV_DB" ;; *) false ;; esac || { \
		echo "EA_TEST_OSV_DB must name the absolute path of a local database directory" >&2; \
		exit 2; \
	}
	@found=false; for database in "$$EA_TEST_OSV_DB"/osv-scalibr/*/all.zip; do \
		if test -f "$$database"; then found=true; break; fi; \
	done; test "$$found" = true || { \
		echo "EA_TEST_OSV_DB must contain osv-scalibr/<ecosystem>/all.zip" >&2; \
		exit 2; \
	}
	$(call real_tool_cargo_test,$(CURDIR)/target) --test osv_scanner_producer_cli -- --test-threads=4

# FR-112. Any Cedar release; the target reports which one it runs.
cedar-integration:
	@case "$$EA_TEST_CEDAR" in /*) test -f "$$EA_TEST_CEDAR" && test -x "$$EA_TEST_CEDAR" ;; *) false ;; esac || { \
		echo "EA_TEST_CEDAR must name the absolute path of an executable Cedar CLI" >&2; \
		exit 2; \
	}
	@"$$EA_TEST_CEDAR" --version
	$(call real_tool_cargo_test,$(CURDIR)/target) --test cedar_validate_producer_cli -- --test-threads=4

# FR-115 to FR-117. Needs the Cedar CLI 4.14.1 built with `--features analyze`
# and cvc5 1.3.1.
cedar-analysis-integration:
	@case "$$EA_TEST_CEDAR" in /*) test -f "$$EA_TEST_CEDAR" && test -x "$$EA_TEST_CEDAR" ;; *) false ;; esac || { \
		echo "EA_TEST_CEDAR must name the absolute path of an executable Cedar CLI" >&2; \
		exit 2; \
	}
	@case "$$EA_TEST_CVC5" in /*) test -f "$$EA_TEST_CVC5" && test -x "$$EA_TEST_CVC5" ;; *) false ;; esac || { \
		echo "EA_TEST_CVC5 must name the absolute path of an executable cvc5 solver" >&2; \
		exit 2; \
	}
	$(call real_tool_cargo_test,$(CURDIR)/target) --test cedar_analysis_cli --test cedar_change_impact_cli \
		-- --test-threads=4

converter-integration:
	@case "$$EA_TEST_PANDOC" in /*) test -x "$$EA_TEST_PANDOC" ;; *) false ;; esac || { \
		echo "EA_TEST_PANDOC must name the absolute path of an executable pandoc binary" >&2; \
		exit 2; \
	}
	@case "$$EA_TEST_TYPST" in /*) test -x "$$EA_TEST_TYPST" ;; *) false ;; esac || { \
		echo "EA_TEST_TYPST must name the absolute path of an executable typst binary" >&2; \
		exit 2; \
	}
	CARGO_BUILD_JOBS=2 cargo test --locked --features full --test document_converter_producer_cli -- --ignored

manifest-validate:
	@test -n "$(strip $(MANIFEST_SCHEMA_ROOT))" || { \
		echo "MANIFEST_SCHEMA_ROOT is required for explicit manifest validation" >&2; \
		exit 2; \
	}
	@test -n "$(strip $(MANIFEST_REGISTRY_ROOT))" || { \
		echo "MANIFEST_REGISTRY_ROOT is required for explicit manifest validation" >&2; \
		exit 2; \
	}
	CARGO_BUILD_JOBS=2 $(CARGO) run --locked --quiet --features full -- manifest-validate \
		--root . \
		--schema-root "$(MANIFEST_SCHEMA_ROOT)" \
		--registry-root "$(MANIFEST_REGISTRY_ROOT)"

package-audit:
	CARGO_BUILD_JOBS=2 cargo run --locked --quiet --features full -- package-audit --root .

# Repeat --module <path> in QUIRE_MODULE_ARGS to use an isolated module set;
# explicit module paths replace discovery and do not alter shared installs.
validate-docs:
	$(QUIRE) validate $(QUIRE_MODULE_ARGS) --scope "$(CURDIR)" --okf --severity trace:feature-without-risk-rating=error
	$(QUIRE) validate $(QUIRE_MODULE_ARGS) --scope "$(CURDIR)" "spec/**/*.md" "plan/**/*.md" "reviews/**/*.md"

rust-format:
	$(CARGO) fmt -- --check

rust-clippy:
	$(CARGO) clippy --workspace --all-targets --all-features --locked -- -D warnings

rust-toolchain:
	$(CARGO) check --workspace --all-targets --all-features --locked

rust-tests:
	$(CARGO) test --workspace --all-targets --all-features --locked

rust-docs:
	RUSTDOCFLAGS="-D warnings" $(CARGO) doc --workspace --all-features --no-deps --locked

rust-deps:
	$(CARGO) deny --locked check

rust-audit:
	$(CARGO) audit

# Feature matrix (EA-20): every capability feature must compile ALONE, with
# default features off, so a module gated on the wrong feature cannot hide
# behind `--all-features`. The list is read from Cargo.toml via `cargo
# metadata` (the `engineering-assurance` package's features, minus `default`
# and the `full` umbrella), so a newly declared feature is checked without
# editing this file. Scope: `--lib` only (the binary needs `full`), both
# `check`, building its unit tests (`test --no-run`) and a warning-free
# `doc`; it needs jq for
# the derivation. No workflow file runs this target
# directly; CI enforces it through `make rust-foundation-gate` -> `rust-tests`,
# which runs tests/feature_matrix.rs, which runs this target.
# The derivation is a `$(shell)` so `make -n` prints the commands without
# running them; an empty or failed derivation is an error, not a pass. Cargo
# parallelism is set by CARGO_BUILD_JOBS, so no `+` jobserver prefix (it
# would make `make -n` execute the cargo lines).
EA_FEATURES = $(shell $(CARGO) metadata --no-deps --format-version 1 --locked 2>/dev/null | jq -r '.packages[] | select(.name == "engineering-assurance") | .features | keys[] | select(. != "default" and . != "full")' 2>/dev/null)

rust-feature-list:
	@printf '%s\n' $(EA_FEATURES)

rust-features:
	@features="$(EA_FEATURES)"; test -n "$$features" || { echo "rust-features: could not derive the feature list from cargo metadata (empty or failed)" >&2; exit 1; }
	CARGO_BUILD_JOBS=2 $(CARGO) check --lib --no-default-features --locked
	@for f in $(EA_FEATURES); do \
		echo "cargo check --lib --no-default-features --features $$f"; \
		CARGO_BUILD_JOBS=2 $(CARGO) check --lib --no-default-features --features $$f --locked || exit 1; \
		echo "cargo test --lib --no-run --no-default-features --features $$f"; \
		CARGO_BUILD_JOBS=2 $(CARGO) test --lib --no-run --no-default-features --features $$f --locked || exit 1; \
		echo "cargo doc --no-deps --no-default-features --features $$f"; \
		RUSTDOCFLAGS='-D warnings' CARGO_BUILD_JOBS=2 $(CARGO) doc --no-deps --no-default-features --features $$f --locked || exit 1; \
	done

rust-foundation-gate: rust-format rust-clippy rust-toolchain rust-tests rust-docs rust-deps rust-audit

agent-evals:
	CARGO_BUILD_JOBS=2 $(CARGO) run --locked --quiet --features full -- agent-evals --root . \
		--agent "$(EVAL_AGENT)" \
		--run "$(EVAL_RUN)" \
		$(if $(strip $(EVAL_FILTER)),--filter "$(EVAL_FILTER)") \
		$(if $(strip $(EVAL_MODEL)),--model "$(EVAL_MODEL)") \
		$(if $(filter 1 true yes,$(EVAL_KEEP)),--keep) \
		--report "$(EVAL_REPORT)"

agent-evals-aggregate:
	@test -n "$(strip $(EVAL_REPORTS))" || { \
		echo "EVAL_REPORTS is required for retained evaluation aggregation" >&2; \
		exit 2; \
	}
	@test -n "$(strip $(EVAL_AGGREGATE_REPORT))" || { \
		echo "EVAL_AGGREGATE_REPORT is required for retained evaluation aggregation" >&2; \
		exit 2; \
	}
	@test -n "$(strip $(EVAL_WORKSPACE_ROOT))" || { \
		echo "EVAL_WORKSPACE_ROOT is required for retained transcript confinement" >&2; \
		exit 2; \
	}
	CARGO_BUILD_JOBS=2 $(CARGO) run --locked --quiet --features full -- evaluation-aggregate \
		--root . \
		--workspace-root "$(EVAL_WORKSPACE_ROOT)" \
		$(foreach report,$(EVAL_REPORTS),--report "$(report)") \
		--output "$(EVAL_AGGREGATE_REPORT)"

integration-traceability:
	CARGO_BUILD_JOBS=2 $(CARGO) run --locked --quiet --features full -- integration-evidence \
		--root . \
		--quire "$(QUIRE)"

integration-gate: lint content-rights-tree package-audit validate-docs rust-foundation-gate
# python_port runs once, inside rust-foundation-gate -> rust-tests; `test` is the
# CI entry point that runs it standalone.

release-gate: integration-gate integration-traceability

# =============================================================================
# ix module
# =============================================================================
# `ix assurance` runs the released engineering-assurance. The package format, digest and index
# come from ix-module-release of quire-cli. Put one built binary for each platform
# in $(MODULE_BINARIES)/<target>/ first.

IX_MODULE_RELEASE_REV ?= b9104a0b1f789e0452831a81945ed9b8580d51f8
MODULE_BINARIES ?= dist/bin
MODULE_OUT ?= dist/ix-module
MODULE_TOOLS ?= $(CURDIR)/target/module-tools

# make module-package VERSION=X.Y.Z
.PHONY: module-package
module-package:
	@test -n "$(VERSION)" || { echo "name the version: make module-package VERSION=<X.Y.Z>"; exit 2; }
	$(CARGO) install --locked --git https://github.com/agent-ix/quire-cli --rev $(IX_MODULE_RELEASE_REV) --root $(MODULE_TOOLS) ix-module-release
	$(MODULE_TOOLS)/bin/ix-module-release package --version "$(VERSION)" --module module --out $(MODULE_OUT) \
		linux/x86_64=$(MODULE_BINARIES)/x86_64-unknown-linux-gnu/engineering-assurance \
		linux/aarch64=$(MODULE_BINARIES)/aarch64-unknown-linux-gnu/engineering-assurance \
		macos/x86_64=$(MODULE_BINARIES)/x86_64-apple-darwin/engineering-assurance \
		macos/aarch64=$(MODULE_BINARIES)/aarch64-apple-darwin/engineering-assurance
