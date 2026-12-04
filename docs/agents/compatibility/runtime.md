# Candidate and standing runtime

## Validation

Develop in the local incremental stack. GitHub targeted PR checks are the merge gate. Run `scripts/preflight.sh --final` locally only for standing-sensitive or operator-requested work. `--base` picks the comparison ref and `--groups` runs named groups regardless of the diff.

## Candidates

Use the maintained candidate build/start helpers. Candidates never publish port 443 and are disposable: remove their containers and images when the run ends.

## Promotion

Promote only a normal two-parent merge with `install/standing/promote.py`; the script owns migration rehearsal, render-ahead, canary/parity failure rollback, and protected-volume handling.

## Saved-page freshness

`install/standing/refresh.py` derives the expected `compiled_generator`; increment the renderer epoch when persisted HTML semantics change. Activation requires zero stale active pages.

## Cleanup

Keep the active runtime and one rollback set. Remove other task-owned runtime resources once no running process needs them.
