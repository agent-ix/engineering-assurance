---
id: FR-019
title: "Execute declared producers through one bounded Rust boundary"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/US-005"
    type: "implements"
  - target: "ix://agent-ix/engineering-assurance/ADR-002"
    type: "requires"
---

# FR-019: Execute declared producers through one bounded Rust boundary

## Description

Engineering Assurance SHALL expose one public Rust library boundary that
executes a caller-declared producer directly under explicit identity, input,
environment, confinement, concurrency, time, and output bounds and returns a
typed result to the caller-owned response adapter.

The release-attestation workflow's Windows x86-64 Syft job uses a scoped
runner-native adapter. That job is outside the native export confinement
contract below.
That adapter SHALL launch the pinned Syft executable directly with
`Start-Process`, capture stdout and stderr, apply a 120-second deadline, kill
the process tree on timeout, and publish no SBOM unless Syft exits normally and
the resulting CycloneDX document validates. No other producer may use this
exception.

## Inputs

- One closed `engineering-assurance.producer-execution-request/v1` request
  containing:
  - a stable producer name and exact version;
  - an absolute producer executable path;
  - an exact kind/version binding for the caller's domain
    request or context;
  - an exact kind/version binding for the response adapter;
  - a direct procedure, explicit capability root, ordered argument bindings,
    normalized environment map, ordered input bindings, closed stdin binding,
    ordered output-artifact bindings, cooperative-confinement contract, exact
    cancellation authority/event, execution limits, and response protocol;
  - an exit policy that is either every normal exit code or a normalized set of
    exact normal exit codes admitted to the response adapter.
- One caller-owned Rust response adapter whose exact implementation binding and
  response protocol equal the request and which converts a completed bounded
  process observation into the consumer's typed serializable domain result.
- One cancellation handle carrying the request's exact authority/event binding.

Argument, input and output collections are significant ordered lists.
Environment keys and exact admitted exit codes are normalized sets represented
in deterministic key or numeric order. Input-role and output-role names are
unique within their respective request collections.

## Outputs

- RFC 8785 canonical JSON bytes for the complete closed result artifact.
  Canonicalization includes every portable result field and the caller-owned
  serializable observation when present; it excludes only live
  operating-system handles whose role, path and length are represented in the
  canonical artifact. An observation that cannot be represented canonically
  produces a typed encoding refusal and no canonical bytes.
- Structurally invalid input produces a typed `InvalidExecutionRequest` and no
  execution result.
- A structurally valid request produces one
  `ProducerExecutionResult<T>` carrying producer provenance, monotonic timing,
  cancellation binding/event, optional bounded raw process evidence, exact
  output-artifact references with immutable retained-byte readers, and
  one closed execution state. A launched Linux result also carries the
  executor-observed host context when every required host field can be sampled:
  operating system, kernel release, architecture, CPU model, available CPU
  count, physical memory and runtime class. When ARM CPU-ID
  tuples supply the processor model, the executor SHALL use the CPUs in the
  process's affinity set and withhold host context if their tuples differ or
  any selected CPU is missing. An unavailable field makes the complete context
  absent; consumers cannot infer same-host comparability from the context or
  from caller-supplied values.
- Every launched-process state may carry bounded raw process evidence and
  validated output-artifact references. Only `completed` carries the caller
  adapter's typed domain observation.

## Behavior

- The executor SHALL validate the closed request structure before launch. Empty, over-limit, internally inconsistent, non-relative artifact,
  or unsupported protocol fields are structurally invalid.
- For a structurally valid request, the executor SHALL open the absolute
  capability root and executable without following symbolic links in any path
  component, refuse an executable that is not a regular file, and otherwise
  execute the absolute path without ambient `PATH` resolution.
- The executor SHALL open each declared input relative to the retained
  capability-root descriptor without following symbolic links, copy its exact
  observed bytes into an immutable retained descriptor. Descriptor arguments
  and stdin SHALL expose the same input snapshots.
- For campaign source-tree binding, the capability root SHALL still contain
  every tracked Git symlink at preflight. The resolver reads its target bytes
  without following the link and records the path as omitted link metadata.
- Before launch the executor removes any existing file at each declared fixed
  output path beneath the capability root, without following links, so each
  declared fixed output is absent when the producer starts.
  The producer creates its own declared output parents and trees, and
  overwriting an existing file is permitted. Concurrent requests over the same
  capability root share that directory, so one run's declared outputs can be
  overwritten by another. The executor SHALL enforce output-artifact count and
  aggregate byte bounds and, after termination, open each artifact at its
  declared path relative to the retained capability-root descriptor without
  following links, reporting whatever bytes are there. A required output tree
  that is absent after execution is an executor failure. It SHALL copy each
  exact observed output into an immutable retained descriptor and return the
  role, declared relative path and byte length from that same snapshot. Each returned output artifact SHALL provide
  the response adapter and caller a reader for that retained snapshot without
  reopening the producer pathname.
- When a valid slot is available, the executor SHALL launch the executable path named in the
  request directly with the ordered resolved arguments, no shell, the
  capability root as working directory, an empty inherited
  environment, only the request's environment entries, and the exact null or
  retained-input stdin binding.
- The supported `process-group-v1` confinement profile SHALL require an exact
  producer confinement-contract binding that prohibits session/group escape,
  daemonization and untracked descendants. The executor SHALL establish an
  invocation-owned process group, terminate and reap that group before return,
  and return `containment_failure` if the host cannot establish the profile or
  if it observes a descendant leaving the group. When the executor observes a
  descendant outside the invocation-owned process group, the executor SHALL
  keep that process tracked for cleanup. When cleanup runs, the executor SHALL
  terminate each observed descendant as well as the invocation-owned group.
  When the request deadline is reached, the executor SHALL complete process
  cleanup, reap the direct child, and finish both invocation stream-reader
  workers within 1,000 milliseconds of that deadline. While cleanup remains
  pending, the executor SHALL NOT return with an observed fixture descendant
  alive or an invocation stream-reader worker still running. This profile SHALL
  NOT claim
  adversarial full-tree containment: it does not guarantee cleanup of a
  descendant that was never observed, and a consumer requiring that stronger
  property must use a separately accepted provider mechanism.
- The executor SHALL enforce non-zero finite wall-clock, stdout, stderr, input-
  byte, output-artifact-count, output-artifact-byte, and executor-wide
  concurrency limits at their exact admitted boundaries.
- The executor SHALL reject structurally a request whose timeout exceeds 86,400
  seconds, whose stdout or stderr limit exceeds 8,388,608 bytes, whose selected
  input or output-artifact byte limit exceeds 1,073,741,824 bytes, whose
  argument population exceeds 4,096, whose input or output population exceeds
  4,096, whose observable descendant population exceeds 4,096, whose
  environment population exceeds 512, or whose executor
  concurrency limit is outside one through 64.
- The response adapter SHALL receive every bounded normal terminal exit admitted
  by the request exit policy, including admitted non-zero exits. A rejected
  normal exit, signal termination, capture failure, or artifact failure is an
  executor `failed` result rather than a domain observation.
- The executor SHALL release its concurrency slot and invocation-owned process
  resources before returning on every path.
- A consumer SHALL remain the owner of its response schema, satisfaction,
  violation, stopping-rule, replay, oracle, and domain-failure semantics.
- Existing Engineering Assurance binary adapters SHALL reuse the same bounded
  process kernel rather than retaining a second process runner.
- The Cargo package SHALL expose a `producer-execution` feature usable with
  default features disabled. That feature SHALL compile the public producer
  API without activating any direct dependency used solely for package/archive,
  onboarding, CLI, YAML, regex, or source-audit behavior; dependencies shared
  with the producer API remain admissible. The `full` Engineering
  Assurance package SHALL preserve its existing library and CLI surface.
- Normal Cargo dependency requirements SHALL be compatible caret ranges rather
  than exact `=` requirements, so a downstream library can select one
  semver-compatible version for its complete graph. Engineering Assurance's
  own `Cargo.lock` SHALL continue to record the exact versions exercised by its
  repository gates.
- First-party executable fixtures for the producer execution tests SHALL be Rust
  binaries. Foreign-language/runtime producers remain supported inputs to the
  public protocol, but the tests SHALL NOT execute Python, JavaScript, or shell
  fixture programs as first-party evidence for this implementation.

## Native export confinement

For the `quire.export-containment` version `1` contract on Windows and macOS,
the full distribution SHALL support direct execution with null stdin, no
declared input artifacts, one fixed output and disabled cancellation. The request
and result protocol versions stay the same. The executor SHALL refuse other
requests on these hosts before producer launch when it cannot establish their
required containment or artifact semantics.

The executor SHALL establish the native confinement before producer code can
run. Windows SHALL use a private Job Object with kill-on-close and no
breakaway, with bounded capture, deadline and confirmed cleanup. A successful
Windows invocation SHALL have no more total job members than the configured
descendant bound plus the job's leader. Windows SHALL require a directly
executable image and a fixed output in a nested directory so it can guard the
working-directory ancestry through launch and output observation.

macOS SHALL use kernel-enforced denial of child creation and bounded capture
and reaping of the producer. The native CLI's bootstrap SHALL enter the
retained working directory under that kernel profile before starting the
producer with null stdin and the exact request environment. The macOS
launcher and bootstrap SHALL carry producer environment entries as data
until they start the confined producer. Windows SHALL refuse an environment
whose names cannot be represented distinctly under native name comparison.
The launcher SHALL refuse when the kernel profile
or the bound CLI bootstrap is unavailable. These mechanisms preserve the
descendant and cleanup limits for every admitted native execution.

Native execution SHALL open the root, executable and declared output parents
without following symbolic links or reparse points and retain custody of the
root and parents across execution. Every declared output path SHALL be absent
before launch. The executor SHALL read only checked regular output files from
the retained parents, enforce the output count and byte budgets, and retain
immutable snapshots of the admitted bytes. The Windows read-only handle SHALL
exclude writes and deletion while retained, including through independently
opened snapshot readers. The macOS executor SHALL copy bytes to an unlinked
scratch file and return independently positioned read-only snapshots to readers.
Native refusal for an unavailable executable, inadmissible capability root
or inadmissible output SHALL use the corresponding closed state below. A
failure to establish native confinement SHALL use `containment_failure` and
identify the missing guarantee through the CLI diagnostic. The Linux execution
profile remains applicable to its existing request forms.

## Closed state boundaries

| State | Exact boundary |
| --- | --- |
| `unavailable` | A structurally valid request selects an executable that cannot be opened or the executable named in the request cannot be launched. |
| `refused` | A request fails a pre-launch capability, adapter, input, output-parent, cancellation-binding, or concurrency admission check, or an entry at a declared fixed output path cannot be removed before launch (for example a directory). |
| `failed` | A launched process has a rejected normal exit, signal termination, stream overflow/read failure, process observation failure, or output-artifact failure. |
| `timed_out` | Monotonic elapsed execution time reaches the request deadline before terminal observation. |
| `malformed_response` | The exact request-bound caller adapter rejects an otherwise admitted bounded terminal response. |
| `containment_failure` | The selected confinement profile cannot be established or an escaping descendant/group breach is observed. |
| `cancelled` | The exact bound cancellation event is observed before completion and all observable invocation resources are terminated/reaped. |
| `completed` | The exact adapter accepts an admitted bounded terminal response and returns `T`; this is the only state carrying `T`. |

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-019-CON-1 | The executor SHALL NOT invoke a shell or inherit the ambient process environment. | Security | Test |
| FR-019-CON-2 | The executor SHALL NOT persist evidence, infer evidence sufficiency, qualify a producer, or make a human disposition. | Responsibility | Test |
| FR-019-CON-3 | The implementation SHALL remain a module of the existing `engineering_assurance` crate unless a separately accepted isolation requirement justifies another crate. | Architecture | Inspection |
| FR-019-CON-4 | The `process-group-v1` profile SHALL NOT be represented as adversarial full-descendant containment. | Safety | Test |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-019-AC-1 | A valid Rust synthetic producer request executes once through the public Rust library, and the typed completed result carries producer provenance, bounded raw evidence, monotonic timing, immutable retained output artifacts, and adapter-produced observation, and serializes to canonical RFC 8785 bytes. | Test |
| FR-019-AC-2 | Every request field is significant, ordered and set collections have their declared semantics, structurally invalid input produces no result, a capability, input, adapter, or cancellation mismatch refuses before producer launch, and a declared input changed after preflight is still read as the preflight snapshot through its descriptor argument. | Test |
| FR-019-AC-3 | Unavailable, refused, failed, timed-out, malformed-response, containment-failure, cancelled, and completed remain distinguishable and canonically serializable; launched failures retain bounded raw evidence where observable; and only completed carries `T`. | Test |
| FR-019-AC-4 | Exact wall-clock, stream, input-byte, output-count/byte and concurrency boundaries are admitted while the next value is structurally invalid or terminated; an admitted non-zero exit reaches the adapter; ordinary descendants are reaped; an escaping-descendant mutant produces `containment_failure`; and when an observed nested descendant leaves the invocation process group, keeps an invocation stream open, and remains alive past the request deadline, the executor terminates it, completes both stream-reader workers, and returns within 1,000 milliseconds after the deadline with no surviving fixture descendant or reader worker. | Test |
| FR-019-AC-5 | A caller-owned typed response adapter receives the exact bound terminal evidence without requiring the consumer to parse CLI stdout, and Engineering Assurance contains no domain oracle, qualification verdict, evidence store, or Quoin record clone. | Test |
| FR-019-AC-7 | A minimal consumer compiles the existing crate with default features disabled, only `producer-execution` enabled, and an exact semver-compatible shared-dependency version older than Engineering Assurance's locked version; every normal Engineering Assurance dependency declares a compatible range rather than an exact `=` requirement; Engineering Assurance activates no direct dependency used solely for package/archive, onboarding, CLI, YAML, regex, or source-audit behavior, while dependencies shared with the producer API remain admissible and the `full` feature preserves the existing package library and CLI gates. | Test |
| FR-019-AC-8 | For a launched Linux invocation, the executor samples a complete, bounded host context before launch and carries it in the result; heterogeneous or missing selected ARM CPU-ID tuples withhold context, and unavailable host context is explicit and cannot substantiate comparability. | Test |
| FR-019-AC-9 | The FCD-generated procedure and campaign records have closed wire fields; procedures validate roles and bounds, campaign plans resolve at exact versions, and dependency graphs are finite and acyclic. | Test |
| FR-019-AC-10 | Declared fixed and tree output roles, dynamic input prefixes, executable path, arguments, environment, and response adapter are carried by one exact FR-019 request; near-match undeclared roles refuse. | Test |
| FR-019-AC-11 | A campaign run refuses unknown attempts; a source projection expands the complete Git tree inventory and reads every file or omitted symlink before request creation. | Test |
| FR-019-AC-12 | Retained producer-request parsing preserves every field through typed round-trip serialization and validates the request structure; unknown fields and explicit elided defaults refuse. A campaign verifier can compare this exact request with a source-bound reconstructed request. | Test |
| FR-019-AC-13 | A producer executed through the executor sees its own executable path, `argv[0]` and a script's `$0` as the executable path exactly as named in the request, so a producer that locates a sibling executable next to itself and one that re-executes itself both complete. | Test |
| FR-019-AC-14 | The native Windows binary host returns the direct exit and both exact bounded streams from a successful invocation. On normal leader exit, timeout and output overflow, it finishes cleanup within 1,000 milliseconds with no active job member or open capture stream. Fixtures cover descendants with and without inherited capture handles. | Test |
| FR-019-AC-15 | A failed assignment or resume returns a process error, records unconfirmed cleanup separately, and leaves no live child when cleanup is confirmed. Abrupt owner termination after successful adoption exits the job's descendants. | Test |
| FR-019-AC-16 | On each native export host, a supported direct request returns a bounded result and a retained regular output with independently positioned readers. An unavailable executable, inadmissible path, unsupported request or failed confinement setup uses its closed refusal state before producer launch. | Test |
| FR-019-AC-17 | The native export runner enforces per-stream limits and the wall deadline, and completes bounded capture and child cleanup on refusal or failure. A Windows job has no surviving member after cleanup. The macOS kernel denies attempts to create a child. | Test |

## Windows binary host

Where the native Windows CLI runs a captured verifier command, the shared
binary process host SHALL create the child suspended and assign it to a
private Windows Job Object before resuming it. Closing the job's last handle
terminates its processes. The host SHALL use bounded output capture and
apply the invocation's configured wall-clock deadline. On leader exit, timeout
or capture failure, the host SHALL terminate any remaining job members and
confirm direct child exit and job emptiness within 1,000 milliseconds. The
host SHALL report unconfirmed cleanup as an observation failure. The host
SHALL attempt to terminate both the job and the direct child on any normal
assignment or resume failure and SHALL confirm their cleanup within the same
bound. Abrupt owner death before successful assignment is outside this
profile. The public producer executor also uses the Windows containment
mechanism for the native export confinement contract above.

## Dependencies

- **Upstream**: accepted [ADR-002](../assets/adr/0002-rust-native-engineering-assurance.md), the versioned Rust boundary in [FR-014](./FR-014-versioned-rust-boundary.md), and [NFR-004](../non-functional/NFR-004-no-parallel-assurance-framework.md).
- **Downstream**: [IT-006](../integration/IT-006-producer-execution-consumer.md) and the consumer-owned `filament-verification` qualification cases.
  The retired FR-019-AC-6 asserted that the real `filament-verification` consumer
  had adopted this boundary. Every technical claim it made about Engineering
  Assurance is proven here already — the feature-gated compile and dependency
  census by FR-019-AC-7, the caller-owned adapter with no stdout parsing by
  FR-019-AC-5, and the distinguishable non-completion states by FR-019-AC-3.
  What remained was the consumer's identity, which is adoption by another
  repository rather than a guarantee this one can make or verify, so it is
  recorded here as a dependency instead of as an acceptance criterion that
  could never be discharged locally. Criterion numbering is left unchanged;
  renumbering would silently re-point every existing reference to AC-7.
