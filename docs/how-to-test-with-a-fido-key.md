---
type: how-to
title: Test the signing gesture with a FIDO security key
description: Create three FIDO SSH keys and run the hardware tests that check the gesture a signature evidences.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Test the signing gesture with a FIDO security key

Run the tests that sign with a real FIDO security key and check the gesture
that Engineering Assurance reports (FR-084-AC-8 and FR-086-AC-7). Without a
key, or with an environment variable unset, each test fails with
"not executed: <variable> unset" and is never counted as passed.

## Before you start

You need a FIDO2 security key such as a YubiKey, OpenSSH 8.2 or later, a
terminal you can type a PIN into, and a checkout of this repository. The key
needs a PIN set for the `verify-required` key.

## Steps

1. Create three keys. Each command asks you to touch the key; the second also
   asks for the PIN.

   ```sh
   mkdir -p ~/fido-test
   ssh-keygen -t ed25519-sk -N '' -f ~/fido-test/plain
   ssh-keygen -t ed25519-sk -O verify-required -N '' -f ~/fido-test/verify-required
   ssh-keygen -t ed25519-sk -O no-touch-required -N '' -f ~/fido-test/no-touch
   ```

2. Run the tests from the repository root. Touch the key when it blinks and
   enter the PIN when asked:

   ```sh
   EA_FIDO_KEY=~/fido-test/plain \
   EA_FIDO_VERIFY_REQUIRED_KEY=~/fido-test/verify-required \
   EA_FIDO_NO_TOUCH_KEY=~/fido-test/no-touch \
   make fido-integration
   ```

The four tests run one at a time. The plain key signs twice (once for the
tag gesture, once for the approval tag), so expect two touches for it.

## Result

All four tests pass: a touched key reports `device_touch`, the
`verify-required` key with its PIN reports `device_touch_and_pin`, the
`no-touch-required` key reports `none`, and an approval tag made with the
gesture `device_touch` is `approved` with `signature.gesture.evidenced` equal
to `device_touch`.
