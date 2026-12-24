---
id: FR-120
title: "Show why a program that Engineering Assurance started failed"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-017"
    type: "extends"
  - target: "ix://agent-ix/engineering-assurance/FR-094"
    type: "extends"
---

# FR-120: Show why a program that Engineering Assurance started failed

## Description

Tracked by Linear PLAT-2852. Many commands start another program: git,
ssh-keygen, gitsign, gh, curl, Quire, Quoin, ix-flow, Cedar, cvc5, a package
tool or an evaluation runner. A command that refuses because such a program failed keeps its machine
error code and also says why the program failed, so that the person who ran the
command can act on it.

## Behavior

- When a started program cannot be run to its end, or ends in a way the command
  does not expect, Engineering Assurance SHALL write one line to standard error
  with the program name and either why the program could not be run to its end,
  or its exit status or signal and the text of its standard error, else of its
  standard output, else that it wrote nothing. A command whose error message
  already holds that text need not write the line.
- The text SHALL be one line with control characters replaced by spaces, and
  SHALL hold at most the first and the last 1,000 characters.
- Before the text is cut, Engineering Assurance SHALL replace every value of
  `ASSURANCE_PROTECTED_TOKENS`, `GH_TOKEN`, `GITHUB_TOKEN` and `STORE_TOKEN`,
  and the user information of every URL, with `[masked]`. A protected token is
  one that FR-017 splits out of the value and is matched by case folding as
  FR-017 matches it; occurrences that overlap are masked as one.
- The line SHALL NOT hold the arguments or the environment of the program.
- An exit status that a command reads as an answer, such as git saying that a
  ref does not exist, SHALL NOT write a line.
- A program that a command succeeds without, and that is not installed, SHALL
  NOT write a line: a version query of the onboarding summary, and a Quire run of
  the onboarding inventory. The result states that the program is missing. The
  runs that a command needs keep their line.
- The companion-key signing run of FR-098 SHALL NOT write a line, because what
  `ssh-keygen` says in it names the key file.
- A line about a git run of the private record store SHALL NOT hold what git
  wrote on standard output, because that is the content and the paths of private
  records.
- A command that tries a write again SHALL NOT write a line for a try that a
  later try makes good. When the write finally fails, it SHALL write one line,
  for the last failed run.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-120-AC-1 | The text for a failed program holds the exit status or signal and what the program wrote, or why it could not be run, on one bounded line; a status that the caller expects writes nothing. | Test |
| FR-120-AC-2 | A protected token and the user information of a URL do not appear in the text, also where the cut would divide them. | Test |
| FR-120-AC-3 | A failed git or ssh-keygen run of the release, release verification, release setup, approval tag, approval publication, release attestation, receipt, content-rights and feature-rating commands, of a gitsign verification, of the approval publication's ref transaction, of the private record store and of the policy change-impact git reads shows the program's reason, including a rejected push and an unreadable `origin`. | Test |
| FR-120-AC-4 | A failed Quire, Quoin, ix-flow, package tool, evaluation runner or gh run of the evidence, onboarding, workflow, assurance-package, package-audit, agent-evaluation and receipt commands, and a Cedar or cvc5 run that establishes no version, shows the program's reason. | Test |
| FR-120-AC-5 | A failed git run of the private record store does not show what git wrote on standard output, also when a `git show` of a record ends with status 0 and more output than a record may hold. | Test |
| FR-120-AC-6 | A write that the private record store or the tag-receipt notes retry writes no line when a later try succeeds, and one line with the last reason when it fails. | Test |
| FR-120-AC-7 | A successful onboarding summary or inventory writes no line for a Quoin or Quire that is not installed; a validation or publication that needs the missing Quire shows the reason. | Test |

## Dependencies

- **Upstream**: [FR-017](./FR-017-rust-evaluation-and-qualification.md), [FR-094](./FR-094-release-command.md).
