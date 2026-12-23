# First-release guide on the current main of the components, 2026-12-23

This records a run of the rehearsal of the
[first-release guide](first-signed-release.md) with the components built from
source rather than installed as releases. The repository, the signing keys and
the release owner in it are fictional. No person performed the release.

## Components

| Component | Release | Used for |
| --- | --- | --- |
| Engineering Assurance | 0.20.0 | built at `4f7adcc04dc1` |
| Engineering Assurance module | 4f7adcc04dc1b7496a5d74ea633c0cc01bbc50f8 | installed from that commit; calls itself 0.20.0 |
| Quoin | 0.54.0 | built at `86b1001be188` |
| Quoin for the release steps | 0.2.0-84-g366ea9eb | Dossier, built at `366ea9ebdfa7`, a change not yet on its main |
| Quire | 0.59.0 | built at `d7eb315ecfd1`, engine 0.73.1 |
| ix-flow | 0.3.5 | built at `569900e3ed` |

## Result

With the programs of the table the rehearsal passed: one test, none failed, in
51 seconds.

With Dossier built from its main at `9705d2c7`, and with Quoin 0.46.0, it failed
at the release steps. Both refused a run record that Quoin 0.54.0 wrote:
``unknown field `source` ``. So the run does not show that the current mains
work together. It shows that they will once Dossier reads that field, and it has
to be repeated when that change is on the Dossier main.

The releases of the guide's version table have not been run.

The report renderer of `assurance-package prepare` was tried separately: with a
release build of Dossier from its main at `a7a2dc6a` the test passed. A debug
build is larger than the 256 MiB that `prepare` accepts for a renderer.
