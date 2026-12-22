---
id: ea_ssh_signature_verdict_machine
title: SshSignatureVerdict
type: state_machine
object: state_machine
---
# SshSignatureVerdict

How a failed SSH signature check on a commit or annotated tag reaches its
verdict under FR-036. A check has failed when git grades a commit `B`, or when
both `git verify-tag` and the delegated signature check reject a tag. An
`ssh-keygen` that does not implement the signing key's type reports the same
outcome as a forged signature, so a failed check is not yet a verdict.

The question that separates the two is whether the selected `ssh-keygen` reads
every entry of the run's trusted allowed-signers bytes. Nothing from the
signature or the signed object enters it, so neither can change the answer.

An entry is a line that is neither blank nor a comment, and its fields are
separated by white space. Every base64 OpenSSH public key begins with `AAAA`, so
a candidate key of an entry is a field that begins with it, together with the
field before it. An entry is read when `ssh-keygen -l -f` exits 0 for a file
holding one of its candidates, those two fields alone. An entry with no
candidate is unread. The entries are taken in file order, each distinct
candidate is run once however many entries hold it, and the first unread entry
ends the reading. A file with no entry has no unread entry.

One reading answers for every failed check that one command makes against the
same captured allowed-signers bytes, and the limits apply to that one reading.

Every terminal state is one verdict. The statuses `signed_valid`,
`signed_untrusted` and `unsigned`, and every `unverifiable` reason not named
here, are reached as FR-036 defines without asking the question.

## Limits

- A signature by a key type the tool does not implement, whose key is not in the
  trusted bytes, reaches `signed_bad`: nothing trusted shows that the tool lacks
  the type.
- With one unread entry in the trusted bytes, a forged signature by any key
  reaches `unverifiable`. A forgery is therefore not ruled out by that verdict;
  it is reported as unchecked rather than as bad. An entry damaged so that no
  `ssh-keygen` reads it has the same effect. The rule is not narrowed by the key
  type the signature claims, because the signature controls that value.
- An unread entry whose other text also holds a key that the tool does read
  counts as read, because the line is not parsed beyond its fields.
- Reading a key does not establish that the tool verifies every signature of
  its type.
- No state reached from a failed check is `signed_valid` or `signed_untrusted`.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| check_failed | Boolean | 1..1 | |
| every_entry_read | Boolean | 1..1 | |
| entry_unread | Boolean | 1..1 | |
| keygen_started | Boolean | 1..1 | |
| limit_reached | Boolean | 1..1 | |
| output_bound_passed | Boolean | 1..1 | |
| read_unobserved | Boolean | 1..1 | |

## Invariants

### CheckFailed

```filament
self.check_failed
```

### EveryEntryRead

```filament
self.every_entry_read
```

### EntryUnread

```filament
self.entry_unread
```

### KeygenNotStarted

```filament
not self.keygen_started
```

### LimitReached

```filament
self.limit_reached
```

### OutputBoundPassed

```filament
self.output_bound_passed
```

### ReadUnobserved

```filament
self.read_unobserved
```

## Operations

### check_signature

### read_trusted_entries

## States

| State | Description |
|---|---|
| observed | Git's outcome has been captured and not yet classified |
| bad_candidate | A signature check failed and the trusted entries have not been read |
| signed_bad | The check failed with a tool that reads every trusted entry |
| unverifiable_unsupported_key_type | The tool does not read some trusted entry |
| unverifiable_ssh_keygen_not_started | An entry read could not start |
| unverifiable_timeout | The reads reached their wall-clock limit or their run limit |
| unverifiable_output_exceeded | A read exceeded its capture bound |
| unverifiable_unrecognized_output | A read could not be prepared, or ended in no observable exit status |

## Transitions

| From | To | Trigger | Guard | Emits |
|---|---|---|---|---|
| observed | bad_candidate | check_signature | CheckFailed | |
| bad_candidate | signed_bad | read_trusted_entries | EveryEntryRead | |
| bad_candidate | unverifiable_unsupported_key_type | read_trusted_entries | EntryUnread | |
| bad_candidate | unverifiable_ssh_keygen_not_started | read_trusted_entries | KeygenNotStarted | |
| bad_candidate | unverifiable_timeout | read_trusted_entries | LimitReached | |
| bad_candidate | unverifiable_output_exceeded | read_trusted_entries | OutputBoundPassed | |
| bad_candidate | unverifiable_unrecognized_output | read_trusted_entries | ReadUnobserved | |
