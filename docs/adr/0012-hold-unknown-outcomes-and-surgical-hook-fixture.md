# ADR 0012: Keep uncertain outcomes held and isolate the negative hook stimulus

Status: The original authorization covered one disposable offline M0 slice.
Existing docs, normal CI, pre-push, RustSec rules and the M0 gate stay unchanged.

## Durable observation

A timeout or ambiguous supervisor return does not reopen an attempt. Add a
forward-only SQLite v2 observation table without changing v1 attempt
rows. Only a claimed ID can record its first observation, and the record
is append-only in this interface. A held ID stays claimed and cannot
complete through the ordinary terminal-result route, even after reopen.
The bounded fixture does not retry if persistence fails; the existing
durable claim and private reservation still prevent a second request.
Do not interpret a timeout observation as proof of OS quiescence or
automatic reconciliation. Explicit authorized reconciliation and restore
fencing, the full native timeout layers and verified Windows fixture
admission remain necessary.

## Negative hook fixture

The step-14 smoke rejection fixture may change only the bare CLI success
return in a private proof clone. Replacing the whole main would also
break the pinned dispatch witness, masking the intended smoke failure.
Require exactly one matching bare-success site. Retain all ordinary
lint, pre-push, deny, unfiltered nextest, baseline-ref and specific
smoke-assertion requirements. The verified offline cache does not
substitute for the unchanged hook's ordinary advisory fetch.
