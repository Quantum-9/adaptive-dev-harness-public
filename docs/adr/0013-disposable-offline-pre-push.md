# ADR 0013: Pinned RustSec for the disposable offline hook proof only

Status: Explicit owner approval, 2026-12-21. Disposable clone only.
This is not permission to change the live checkout, existing docs, the
ordinary hook gate, GitHub, or M0 acceptance.

Ordinary pre-push still executes the ordinary check. Only the verified
offline CI proof driver sets the fixture context for its own local Git
pushes. The alternate route requires the exact two local remote arguments
for the private proof bare repository and its paired scratch worktree,
under a canonical owned mode-0700 direct child of the approved temporary
parent. Other remote destinations always execute the ordinary gate, even
with unrelated inherited values. Recognized but invalid offline contexts
fail, not refresh or succeed. No bypass exists for ordinary remote pushes.

Within that local scope run the same ordered check tasks with the pinned
offline advisory step in place of ordinary refresh. The advisory step
repeats the existing exact archive/identity/freshness validation, locked
deny check and normal failure propagation at every invocation. The proof
continues to require the real Git hooks, a successful target ref baseline,
the non-advanced target ref on the negative push and its named smoke
assertion in the ordinary unfiltered Nextest run. Do not mutate or filter
the original normal gate, policy, test inventory or RustSec recovery.
The offline pass is evidence only, not ordinary hosted CI or a Windows
controller admission or M0 sign-off.
