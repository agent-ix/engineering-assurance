---
type: how-to
title: Test the signing gesture with a FIDO security key
description: Check an approval signed by a Signet-registered FIDO key and exercise the raw signature gesture tests.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Test the signing gesture with a FIDO security key

## Check a Signet-registered approval

For FR-086-AC-7, use the EA executable built with `guided-approval`, an
existing Signet-registered YubiKey touch set, and an independently provisioned
Signet verifier-only enrollment directory for that set. Attach the supported
device and run in a local foreground terminal:

```sh
target/debug/engineering-assurance approval-tag --check-device-touch \
  --verifier-policy-dir /path/to/independent-receiver
```

The check creates a disposable approval and Signet shows the matching
registered identity and exact tag. Follow Signet's prompts and touch the
device when requested. EA verifies both signatures when a companion is
enrolled. A pass prints the ordinary approval verification result with
`approved`, the registered approver, the tag object ID, and both the declared
and evidenced gesture as `device_touch`. Retain the displayed verdict,
OpenSSH selection and version, EA source revision, and exit status together.

The verifier directory is distinct from Signet's algorithm policy file.
Signet uses its normal home and OpenSSH settings. Use `--signet-home` or
`--signet-keygen` to select a different existing home or OpenSSH installation
for this invocation. If Signet refuses the receiver, check that the selected
directory was provisioned independently and matches one existing registered
touch set. If the device or prerequisite is unavailable, the check cannot
pass. Cancellation leaves no tag.

Build the CLI and the traceable hardware test in an admitted compile-only run
from the repository root:

```sh
CARGO_TARGET_DIR="$PWD/target" ix-build run --class block -- \
  cargo test --locked --features guided-approval,real-tool-tests -j 4 \
  --test guided_approval_live --no-run
```

Use the test executable path reported by Cargo to run the registered criterion
through the test harness. Run this in the foreground terminal:

```sh
EA_SIGNET_VERIFIER_DIR=/path/to/independent-receiver \
EA_GUIDED_APPROVAL_TEST=/path/to/guided_approval_live-test-executable \
  make fido-approval-integration
```

## Check raw signing gestures

The separate FR-084-AC-8 tests verify the gesture that each raw signature
evidences. With an environment variable unset or with no device answering,
the affected test reports that it did not execute and does not pass.

## Before you start

The tests run on Linux, with util-linux `script`, and on macOS, with the
system `script`. They fail early with "not executed" when neither is
available. On macOS put an OpenSSH with FIDO support first on `PATH` (for
example Homebrew `openssh`), because Apple's `ssh-keygen` cannot create or use
`-sk` keys.

You need a FIDO2 security key such as a YubiKey, OpenSSH 8.2 or later, a
terminal you can type a PIN into, and a checkout of this repository. The key
needs a PIN set for the `verify-required` key.

## Steps

1. Create three keys. Each command asks you to touch the key; the second also
   asks for the PIN.

   ```sh
   mkdir -p "$HOME/fido-test"
   ssh-keygen -t ed25519-sk -N '' -f "$HOME/fido-test/plain"
   ssh-keygen -t ed25519-sk -O verify-required -N '' -f "$HOME/fido-test/verify-required"
   ssh-keygen -t ed25519-sk -O no-touch-required -N '' -f "$HOME/fido-test/no-touch"
   ```

2. Run the tests from the repository root. Touch the key when it blinks and
   enter the PIN when asked:

   ```sh
   EA_FIDO_KEY="$HOME/fido-test/plain" \
   EA_FIDO_VERIFY_REQUIRED_KEY="$HOME/fido-test/verify-required" \
   EA_FIDO_NO_TOUCH_KEY="$HOME/fido-test/no-touch" \
   make fido-integration
   ```

The three tests run one at a time.

## Result

All three tests pass when a touched key reports `device_touch`, the
`verify-required` key with its PIN reports `device_touch_and_pin`, the
`no-touch-required` key reports `none`.
