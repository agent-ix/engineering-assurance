---
id: ea_signature_grade
title: SignatureGrade
type: enumeration
object: enumeration
---
# SignatureGrade

The statuses that grading adds to a signature verdict. Grading starts only from
a signature that FR-036 or FR-040 classified `signed_valid` with a mapped
signer, so each value below replaces `signed_valid` and none of them accepts,
approves, releases, verifies or rates anything. A grading step that cannot
complete gives `unverifiable` with a reason instead, which is not listed here
because it is an existing status. The grade machine fixes which value applies.

## Values

| Value | Description |
|---|---|
| second_signature_bad | The tag carries a second signature that is malformed, that the selected `ssh-keygen` rejects for the signer's principal while reading every trusted entry, or that was made by the same key as the tag signature |
| key_type_mismatch | The verifying run reports a key type for a valid signature that is not the one written in that key's enrollment entry |
| role_mismatch | An enrolled key signed for a principal other than the mapped one, or the tag or commit signature was made by a key enrolled as a companion, or the second signature by a key enrolled as a primary or by any key other than the principal's enrolled companion |
| second_signature_missing | The signer's principal has an enrolled companion key and the annotated tag carries no second signature |
| weak_algorithm | The rule that applies does not list the key type the verifying run reports for a valid SSH signature |
| below_policy | The highest tier among the valid signatures is below the minimum tier of the rule in force |
| post_quantum_missing | The rule in force requires post-quantum at the evaluation instant and no valid signature has tier post_quantum_dual |
